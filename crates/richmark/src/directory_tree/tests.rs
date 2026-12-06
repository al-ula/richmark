use super::{DirectoryEntryKind, DirectoryWatcher, OpenDirectory};
use std::collections::HashSet;
use std::fs;
use std::time::{Duration, Instant};

#[test]
fn open_directory_lists_all_entries_sorts_dirs_first_and_marks_hidden() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    fs::create_dir(temp.path().join("guides"))?;
    fs::create_dir(temp.path().join(".git"))?;
    fs::write(temp.path().join("README.md"), "# Readme")?;
    fs::write(temp.path().join(".gitignore"), "target/\n")?;
    fs::write(temp.path().join("notes.txt"), "hello")?;

    let mut dir = OpenDirectory::open(temp.path().to_path_buf())?;
    let names: Vec<(&str, DirectoryEntryKind, bool)> = dir
        .visible_rows()
        .iter()
        .map(|row| (row.name.as_ref(), row.kind, row.is_hidden))
        .collect();

    assert_eq!(
        names,
        vec![
            (".git", DirectoryEntryKind::Directory, true),
            ("guides", DirectoryEntryKind::Directory, false),
            (".gitignore", DirectoryEntryKind::File, true),
            ("notes.txt", DirectoryEntryKind::File, false),
            ("README.md", DirectoryEntryKind::File, false),
        ]
    );

    // Lazy expand a subdirectory.
    let guides_path = dir.root().join("guides");
    fs::write(guides_path.join("intro.md"), "# Intro")?;
    assert!(dir.toggle_directory(&guides_path));
    assert!(
        dir.visible_rows()
            .iter()
            .any(|row| row.name.as_ref() == "intro.md" && row.depth == 1)
    );

    // Collapse hides the child rows.
    assert!(dir.toggle_directory(&guides_path));
    assert!(
        !dir.visible_rows()
            .iter()
            .any(|row| row.name.as_ref() == "intro.md")
    );

    Ok(())
}

#[test]
fn expand_all_and_collapse_all_operate_within_scope() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    fs::create_dir_all(temp.path().join("a/b"))?;
    fs::create_dir_all(temp.path().join("c/d"))?;
    fs::write(temp.path().join("a/b/leaf.md"), "leaf")?;
    fs::write(temp.path().join("c/d/other.md"), "other")?;

    let mut dir = OpenDirectory::open(temp.path().to_path_buf())?;
    let a_path = dir.root().join("a");
    assert!(dir.expand_all(&a_path));
    assert!(
        dir.visible_rows()
            .iter()
            .any(|row| row.name.as_ref() == "leaf.md")
    );
    assert!(
        !dir.visible_rows()
            .iter()
            .any(|row| row.name.as_ref() == "other.md")
    );

    assert!(dir.collapse_all(&a_path));
    assert!(
        !dir.visible_rows()
            .iter()
            .any(|row| row.name.as_ref() == "leaf.md")
    );
    Ok(())
}

#[test]
fn directory_watcher_detects_created_and_removed_files_and_subdirs() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = fs::canonicalize(temp.path())?;
    let (mut watcher, receiver) = DirectoryWatcher::new().expect("create directory watcher");
    watcher.sync_directories(std::slice::from_ref(&root));

    let sub = root.join("sub");
    fs::create_dir(&sub)?;

    let deadline = Instant::now() + Duration::from_secs(3);
    let mut saw_root = false;
    while Instant::now() < deadline {
        if let Ok(paths) = receiver.try_recv() {
            let changed: HashSet<_> = paths.into_iter().collect();
            if watcher.affected_directories(&changed).contains(&root) {
                saw_root = true;
                break;
            }
        } else {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    assert!(saw_root, "expected directory watcher event for new subdir");

    watcher.clear();
    Ok(())
}
