//! Per-process local IPC endpoint resolution, naming, and session discovery.

use interprocess::local_socket::{GenericFilePath, Name, ToFsName as _};
#[cfg(windows)]
use interprocess::local_socket::{GenericNamespaced, ToNsName as _};
use std::fs;
use std::path::{Path, PathBuf};

/// Environment variable overriding the runtime directory used for IPC session sockets.
pub const RUNTIME_DIR_ENV: &str = "RICHMARK_RUNTIME_DIR";
/// Environment variable specifying an explicit IPC socket path or named pipe name.
pub const SOCKET_ENV: &str = "RICHMARK_SOCKET";
/// Environment variable specifying a target Richmark process ID.
pub const PID_ENV: &str = "RICHMARK_PID";

const APP_DIR_NAME: &str = "richmark";
const ENDPOINT_PREFIX: &str = "richmark-";
#[cfg(not(windows))]
const ENDPOINT_SUFFIX: &str = ".sock";
#[cfg(windows)]
const ENDPOINT_SUFFIX: &str = ".session";

/// How a CLI invocation selects which running Richmark session to contact.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum EndpointTarget {
    /// Contact the session owning a specific process ID.
    Pid(u32),
    /// Contact an explicit socket path or Windows named pipe name.
    Explicit(String),
    /// Discover a unique session whose window title fuzzy-matches this query.
    Title(String),
    /// Resolve from environment variables or auto-discover a single running session.
    #[default]
    Auto,
}

/// Identifies one Richmark process's local IPC endpoint and its cleanup file on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessEndpoint {
    /// Process ID if known (`None` for arbitrary explicit socket paths).
    pub pid: Option<u32>,
    /// Human-readable socket path or named pipe name.
    pub display: String,
    /// Filesystem path to remove when the server shuts down or is found stale.
    cleanup_path: Option<PathBuf>,
    #[cfg(windows)]
    pipe_name: Option<String>,
}

impl ProcessEndpoint {
    /// Builds the per-process IPC endpoint for the currently running process.
    pub fn for_current_process() -> Result<Self, String> {
        Self::for_pid(std::process::id())
    }

    /// Builds the per-process IPC endpoint for `pid` inside the resolved runtime directory.
    pub fn for_pid(pid: u32) -> Result<Self, String> {
        let directory = runtime_dir()?;
        Ok(Self::for_pid_in_dir(pid, &directory))
    }

    /// Builds the per-process IPC endpoint for `pid` inside an explicit `directory`.
    pub fn for_pid_in_dir(pid: u32, directory: &Path) -> Self {
        let file_name = format!("{ENDPOINT_PREFIX}{pid}{ENDPOINT_SUFFIX}");
        let file_path = directory.join(file_name);

        #[cfg(not(windows))]
        {
            Self {
                pid: Some(pid),
                display: file_path.display().to_string(),
                cleanup_path: Some(file_path),
            }
        }

        #[cfg(windows)]
        {
            let pipe_name = format!("{ENDPOINT_PREFIX}{pid}");
            Self {
                pid: Some(pid),
                display: format!(r"\\.\pipe\{pipe_name}"),
                cleanup_path: Some(file_path),
                pipe_name: Some(pipe_name),
            }
        }
    }

    /// Builds an endpoint from an explicit socket path or pipe name supplied by the user.
    pub fn from_explicit(raw: impl Into<String>) -> Self {
        let raw = raw.into();
        #[cfg(not(windows))]
        {
            let path = PathBuf::from(&raw);
            let pid = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(parse_endpoint_pid);
            Self {
                pid,
                display: raw,
                cleanup_path: Some(path),
            }
        }

        #[cfg(windows)]
        {
            let stripped = raw.strip_prefix(r"\\.\pipe\").unwrap_or(&raw).to_owned();
            let pid = stripped
                .strip_prefix(ENDPOINT_PREFIX)
                .and_then(|rest| rest.parse::<u32>().ok());
            Self {
                pid,
                display: raw,
                cleanup_path: None,
                pipe_name: Some(stripped),
            }
        }
    }

    /// Converts this endpoint into an `interprocess` local socket [`Name`].
    pub fn to_socket_name(&self) -> Result<Name<'static>, String> {
        #[cfg(not(windows))]
        {
            PathBuf::from(&self.display)
                .to_fs_name::<GenericFilePath>()
                .map(Name::into_owned)
                .map_err(|error| format!("invalid socket path '{}': {error}", self.display))
        }

        #[cfg(windows)]
        {
            if let Some(pipe_name) = &self.pipe_name {
                pipe_name
                    .as_str()
                    .to_ns_name::<GenericNamespaced>()
                    .map(Name::into_owned)
                    .map_err(|error| format!("invalid named pipe '{}': {error}", self.display))
            } else {
                PathBuf::from(&self.display)
                    .to_fs_name::<GenericFilePath>()
                    .map(Name::into_owned)
                    .map_err(|error| format!("invalid named pipe '{}': {error}", self.display))
            }
        }
    }

    #[cfg(windows)]
    pub(crate) fn named_pipe_path(&self) -> String {
        self.pipe_name
            .as_ref()
            .map_or_else(|| self.display.clone(), |name| format!(r"\\.\pipe\{name}"))
    }

    /// Ensures the parent directory exists and prepares any platform marker file before binding.
    pub fn prepare_for_bind(&self) -> Result<(), String> {
        if let Some(path) = &self.cleanup_path {
            if let Some(parent) = path.parent() {
                ensure_private_dir(parent)?;
            }
            #[cfg(not(windows))]
            if path.exists() {
                fs::remove_file(path).map_err(|error| {
                    format!(
                        "failed to remove stale socket '{}': {error}",
                        path.display()
                    )
                })?;
            }
            #[cfg(windows)]
            {
                let contents = self.pid.map_or_else(String::new, |pid| pid.to_string());
                fs::write(path, contents).map_err(|error| {
                    format!(
                        "failed to write session marker '{}': {error}",
                        path.display()
                    )
                })?;
            }
        }
        Ok(())
    }

    /// Removes the socket file or Windows session marker file if present.
    pub fn cleanup(&self) {
        if let Some(path) = &self.cleanup_path
            && let Err(error) = fs::remove_file(path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!(
                "richmark: failed to clean up IPC endpoint '{}': {error}",
                path.display()
            );
        }
    }
}

/// Resolves the per-user runtime directory where Richmark stores per-process IPC endpoints.
pub fn runtime_dir() -> Result<PathBuf, String> {
    if let Some(override_dir) = std::env::var_os(RUNTIME_DIR_ENV)
        && !override_dir.is_empty()
    {
        return Ok(PathBuf::from(override_dir));
    }

    #[cfg(not(windows))]
    {
        if let Some(dir) = dirs::runtime_dir() {
            return Ok(dir.join(APP_DIR_NAME));
        }
        let user_suffix = std::env::var("USER")
            .ok()
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "user".to_owned());
        Ok(std::env::temp_dir().join(format!("{APP_DIR_NAME}-{user_suffix}")))
    }

    #[cfg(windows)]
    {
        let base = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir);
        Ok(base.join(APP_DIR_NAME).join("sessions"))
    }
}

/// Discovers candidate per-process endpoints in the runtime directory, sorted by PID.
pub fn discover_endpoints() -> Result<Vec<ProcessEndpoint>, String> {
    let directory = runtime_dir()?;
    discover_endpoints_in_dir(&directory)
}

/// Discovers candidate per-process endpoints inside `directory`, sorted by PID.
pub fn discover_endpoints_in_dir(directory: &Path) -> Result<Vec<ProcessEndpoint>, String> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(format!(
                "could not read runtime directory '{}': {error}",
                directory.display()
            ));
        }
    };

    let mut endpoints = Vec::new();
    for entry_result in entries {
        let entry = match entry_result {
            Ok(entry) => entry,
            Err(_) => continue,
        };
        let file_name = entry.file_name();
        let Some(name_str) = file_name.to_str() else {
            continue;
        };
        let Some(pid) = parse_endpoint_pid(name_str) else {
            continue;
        };
        endpoints.push(ProcessEndpoint::for_pid_in_dir(pid, directory));
    }

    endpoints.sort_by_key(|endpoint| endpoint.pid);
    Ok(endpoints)
}

/// Resolves an optional target from `RICHMARK_SOCKET` / `RICHMARK_PID` environment variables.
pub fn env_target_override() -> Result<Option<EndpointTarget>, String> {
    if let Some(socket) = std::env::var_os(SOCKET_ENV)
        && !socket.is_empty()
    {
        let value = socket.to_string_lossy().into_owned();
        return Ok(Some(EndpointTarget::Explicit(value)));
    }
    if let Some(pid_raw) = std::env::var_os(PID_ENV)
        && !pid_raw.is_empty()
    {
        let text = pid_raw.to_string_lossy();
        let pid = text
            .trim()
            .parse::<u32>()
            .map_err(|error| format!("invalid {PID_ENV} value '{text}': {error}"))?;
        return Ok(Some(EndpointTarget::Pid(pid)));
    }
    Ok(None)
}

fn parse_endpoint_pid(file_name: &str) -> Option<u32> {
    let stripped = file_name
        .strip_prefix(ENDPOINT_PREFIX)?
        .strip_suffix(ENDPOINT_SUFFIX)?;
    if stripped.is_empty() || !stripped.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    stripped.parse::<u32>().ok()
}

fn ensure_private_dir(directory: &Path) -> Result<(), String> {
    fs::create_dir_all(directory).map_err(|error| {
        format!(
            "failed to create runtime directory '{}': {error}",
            directory.display()
        )
    })?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let permissions = fs::Permissions::from_mode(0o700);
        if let Err(error) = fs::set_permissions(directory, permissions) {
            eprintln!(
                "richmark: failed to restrict permissions on '{}': {error}",
                directory.display()
            );
        }
    }

    Ok(())
}
