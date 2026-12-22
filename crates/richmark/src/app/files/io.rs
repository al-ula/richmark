//! Native filesystem helpers for permission-aware atomic saves and read-only detection.

use std::fs::{File, OpenOptions};
use std::io::{Error, ErrorKind, Result, Seek as _, SeekFrom, Write as _};
use std::path::Path;

/// Returns whether an existing file at `path` cannot be opened for writing by the current user.
///
/// Resolves symlinks to inspect the target file. Returns `false` when `path` does not exist yet.
pub(crate) fn is_path_read_only(path: &Path) -> bool {
    let resolved = path.canonicalize().ok();
    let target = resolved.as_deref().unwrap_or(path);
    let Ok(metadata) = target.metadata() else {
        return false;
    };
    if metadata.is_dir() {
        return false;
    }
    if metadata.permissions().readonly() {
        return true;
    }
    match OpenOptions::new().write(true).open(target) {
        Ok(_) => false,
        Err(error) => error.kind() == ErrorKind::PermissionDenied,
    }
}

/// Writes `source` to `path`, enforcing write permissions, preserving symlinks, hard links,
/// ownership, and permissions, and using atomic temp-file replacement when safe.
pub(crate) fn write_markdown(path: &Path, source: &str) -> Result<()> {
    write_bytes(path, source.as_bytes())
}

/// Writes raw `bytes` to `path`, enforcing write permissions, preserving symlinks, hard links,
/// ownership, and permissions, and using atomic temp-file replacement when safe.
pub(crate) fn write_bytes(path: &Path, bytes: &[u8]) -> Result<()> {
    // Replace the target, not a symlink the user opened to reach it.
    let resolved_path = match path.canonicalize() {
        Ok(resolved) => Some(resolved),
        Err(error) if error.kind() == ErrorKind::NotFound => match path.symlink_metadata() {
            Err(missing) if missing.kind() == ErrorKind::NotFound => None,
            Ok(_) => return Err(error),
            Err(error) => return Err(error),
        },
        Err(error) => return Err(error),
    };
    let target = resolved_path.as_deref().unwrap_or(path);

    if resolved_path.is_none() {
        // Create new files directly so the OS applies the user's umask instead of tempfile's 0600.
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(target)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        return Ok(());
    }

    let metadata = target.metadata()?;
    let existing_permissions = metadata.permissions();
    // Atomic rename on Unix checks directory permissions, so verify
    // the target file itself is writable before replacing it.
    if existing_permissions.readonly() {
        return Err(Error::new(ErrorKind::PermissionDenied, "file is read-only"));
    }
    let mut existing_file = OpenOptions::new().write(true).open(target)?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if metadata.nlink() > 1 {
            return write_in_place(&mut existing_file, bytes);
        }
    }

    let directory = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    let mut temp_file = match tempfile::NamedTempFile::new_in(directory) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::PermissionDenied => {
            return write_in_place(&mut existing_file, bytes);
        }
        Err(error) => return Err(error),
    };

    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if temp_file.as_file().metadata()?.uid() != metadata.uid() {
            drop(temp_file);
            return write_in_place(&mut existing_file, bytes);
        }
    }

    // Release the existing file handle before persist so Windows does not reject the rename.
    drop(existing_file);

    temp_file.write_all(bytes)?;
    temp_file.as_file().set_permissions(existing_permissions)?;
    temp_file.as_file().sync_all()?;
    temp_file.persist(target)?;
    Ok(())
}

fn write_in_place(file: &mut File, bytes: &[u8]) -> Result<()> {
    file.set_len(0)?;
    file.seek(SeekFrom::Start(0))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::{is_path_read_only, write_markdown};
    use std::fs;
    use std::io::ErrorKind;
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};

    #[test]
    fn save_preserves_a_symlink_and_writes_exact_markdown() -> std::io::Result<()> {
        let directory = tempfile::tempdir()?;
        let target = directory.path().join("original.md");
        let link = directory.path().join("document.md");
        let source = "\u{feff}# Résumé\r\n\r\nA hard break.  \r\nLast line";
        fs::write(&target, "longer old contents\n".repeat(8))?;
        symlink(&target, &link)?;

        write_markdown(&link, source)?;

        assert_eq!(fs::read_link(&link)?, target);
        assert_eq!(fs::read(&target)?, source.as_bytes());
        Ok(())
    }

    #[test]
    fn save_rejects_read_only_file() -> std::io::Result<()> {
        let directory = tempfile::tempdir()?;
        let target = directory.path().join("readonly.md");
        fs::write(&target, "original\n")?;
        let mut permissions = fs::metadata(&target)?.permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&target, permissions)?;

        assert!(is_path_read_only(&target));
        let error = write_markdown(&target, "modified\n").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
        assert_eq!(fs::read_to_string(&target)?, "original\n");
        Ok(())
    }

    #[test]
    fn save_preserves_hard_link_inode() -> std::io::Result<()> {
        let directory = tempfile::tempdir()?;
        let first = directory.path().join("first.md");
        let second = directory.path().join("second.md");
        fs::write(&first, "before\n")?;
        fs::hard_link(&first, &second)?;
        let original_inode = fs::metadata(&first)?.ino();

        write_markdown(&first, "after\n")?;

        assert_eq!(fs::metadata(&first)?.ino(), original_inode);
        assert_eq!(fs::metadata(&second)?.ino(), original_inode);
        assert_eq!(fs::read_to_string(&second)?, "after\n");
        Ok(())
    }

    #[test]
    fn save_writable_file_in_read_only_directory() -> std::io::Result<()> {
        let directory = tempfile::tempdir()?;
        let target = directory.path().join("notes.md");
        fs::write(&target, "before\n")?;
        fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o555))?;

        let result = write_markdown(&target, "after\n");

        // Restore write permission so tempdir cleanup succeeds even on assertion failure.
        fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o755))?;
        result?;
        assert_eq!(fs::read_to_string(&target)?, "after\n");
        Ok(())
    }

    #[test]
    fn save_new_file_matches_process_umask() -> std::io::Result<()> {
        let directory = tempfile::tempdir()?;
        let created = directory.path().join("created.md");
        let reference = directory.path().join("reference.md");
        fs::write(&reference, "ref\n")?;

        write_markdown(&created, "hello\n")?;

        let created_mode = fs::metadata(&created)?.permissions().mode() & 0o777;
        let reference_mode = fs::metadata(&reference)?.permissions().mode() & 0o777;
        assert_eq!(created_mode, reference_mode);
        assert_eq!(fs::read_to_string(&created)?, "hello\n");
        Ok(())
    }
}
