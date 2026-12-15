//! Detached native GUI spawning and launch-configuration handoff over stdin.

use super::LaunchConfig;
use std::ffi::OsString;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Hidden CLI flag passed to the detached child so it reads a JSON [`LaunchConfig`] from stdin.
pub const LAUNCH_CONFIG_STDIN_FLAG: &str = "--launch-config-stdin";

/// Spawns a detached Richmark GUI process and passes `config` over its stdin pipe.
pub fn spawn_detached(config: &LaunchConfig) -> Result<(), String> {
    let payload = serde_json::to_vec(config)
        .map_err(|error| format!("failed to serialize launch configuration: {error}"))?;
    let executable = resolve_detached_executable()?;

    let mut command = Command::new(&executable);
    command
        .arg(LAUNCH_CONFIG_STDIN_FLAG)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    configure_detached_process(&mut command);

    let mut child = command.spawn().map_err(|error| {
        format!(
            "failed to spawn detached Richmark process '{}': {error}",
            executable.display()
        )
    })?;

    let mut child_stdin = child
        .stdin
        .take()
        .ok_or_else(|| "detached Richmark child stdin pipe was unavailable".to_owned())?;
    child_stdin
        .write_all(&payload)
        .and_then(|()| child_stdin.flush())
        .map_err(|error| {
            format!("failed to send launch configuration to detached process: {error}")
        })?;
    drop(child_stdin);

    Ok(())
}

/// Reads and decodes a serialized [`LaunchConfig`] passed over stdin by [`spawn_detached`].
pub fn read_launch_config_from_stdin() -> Result<LaunchConfig, String> {
    let mut buffer = String::new();
    io::stdin()
        .read_to_string(&mut buffer)
        .map_err(|error| format!("could not read launch configuration from stdin: {error}"))?;
    serde_json::from_str::<LaunchConfig>(&buffer)
        .map_err(|error| format!("invalid launch configuration JSON: {error}"))
}

fn resolve_detached_executable() -> Result<PathBuf, String> {
    let current_executable = std::env::current_exe()
        .map_err(|error| format!("could not locate richmark executable: {error}"))?;
    Ok(resolve_executable_from(
        current_executable,
        std::env::var_os("APPIMAGE"),
        std::env::var_os("APPDIR"),
    ))
}

// Re-launch the enclosing AppImage binary when running from inside an AppImage mount so the
// parent runtime can unmount cleanly while the detached GUI owns its own runtime lifecycle.
// Checking `APPDIR` prevents hijacking by an unrelated ancestor AppImage (such as a terminal).
fn resolve_executable_from(
    current_executable: PathBuf,
    appimage: Option<OsString>,
    appdir: Option<OsString>,
) -> PathBuf {
    if let (Some(appimage), Some(appdir)) = (appimage, appdir)
        && !appimage.is_empty()
        && !appdir.is_empty()
    {
        let appimage_path = PathBuf::from(appimage);
        let appdir_path = PathBuf::from(appdir);
        if appimage_path.is_file() && is_inside_directory(&current_executable, &appdir_path) {
            return appimage_path;
        }
    }
    current_executable
}

fn is_inside_directory(path: &Path, directory: &Path) -> bool {
    if path.starts_with(directory) {
        return true;
    }
    match (
        std::fs::canonicalize(path),
        std::fs::canonicalize(directory),
    ) {
        (Ok(canonical_path), Ok(canonical_directory)) => {
            canonical_path.starts_with(canonical_directory)
        }
        _ => false,
    }
}

#[cfg(unix)]
fn configure_detached_process(command: &mut Command) {
    use std::os::unix::process::CommandExt as _;
    // Start a new session in the child so closing the invoking terminal or sending Ctrl-C
    // cannot signal or terminate the GUI process. `setsid` is POSIX async-signal-safe.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

#[cfg(windows)]
fn configure_detached_process(command: &mut Command) {
    use std::os::windows::process::CommandExt as _;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
}

#[cfg(not(any(unix, windows)))]
fn configure_detached_process(_command: &mut Command) {}

#[cfg(test)]
mod tests {
    use super::resolve_executable_from;
    use std::ffi::OsString;
    use std::fs;

    #[test]
    fn prefers_appimage_only_when_current_executable_lives_inside_appdir()
    -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let appdir = temp.path().join("mount_richmark");
        let app_binary = appdir.join("usr/bin/richmark");
        fs::create_dir_all(app_binary.parent().ok_or("missing parent")?)?;
        fs::write(&app_binary, b"")?;

        let appimage_file = temp.path().join("Richmark.AppImage");
        fs::write(&appimage_file, b"")?;

        let unrelated_binary = temp.path().join("local/richmark");
        fs::create_dir_all(unrelated_binary.parent().ok_or("missing parent")?)?;
        fs::write(&unrelated_binary, b"")?;

        // Running from inside the AppImage mount re-launches the outer AppImage wrapper.
        assert_eq!(
            resolve_executable_from(
                app_binary.clone(),
                Some(OsString::from(&appimage_file)),
                Some(OsString::from(&appdir)),
            ),
            appimage_file
        );

        // Inheriting APPIMAGE/APPDIR from an unrelated AppImage host keeps the actual binary.
        assert_eq!(
            resolve_executable_from(
                unrelated_binary.clone(),
                Some(OsString::from(&appimage_file)),
                Some(OsString::from(&appdir)),
            ),
            unrelated_binary
        );

        // Missing APPDIR falls back to the actual binary.
        assert_eq!(
            resolve_executable_from(
                app_binary.clone(),
                Some(OsString::from(&appimage_file)),
                None
            ),
            app_binary
        );

        Ok(())
    }
}
