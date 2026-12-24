//! Unified storage and directory abstraction for Richmark across native desktop,
//! browser WebStorage VFS, in-memory workspaces, and future networked backends.
//!
//! Storage identity ([`StorageKind`], [`StorageLocation`], [`StorageCapabilities`]) remains
//! explicit so application chrome and persistence can distinguish storage semantics (such as
//! singular browser `localStorage` versus multi-root native folders), while directory tree
//! operations, book indexing, and asset loading share the async [`DirectoryBackend`] trait
//! addressed by normalized relative [`VfsPath`] values.

pub mod backend;
pub mod memory;
#[cfg(not(target_family = "wasm"))]
pub mod native;
pub mod path;
pub mod registry;
#[cfg(test)]
mod tests;
pub mod web_storage;

pub use self::backend::{
    DeleteMode, DirEntry, DirectoryBackend, DirectoryEvent, EntryId, EntryKind, EntryMetadata,
    ReadFileResult, Revision, WalkEntry, WalkOptions, WriteCondition, WriteResult,
    sort_dir_entries,
};
pub use self::memory::MemoryDirectoryBackend;
#[cfg(not(target_family = "wasm"))]
pub use self::native::NativeDirectoryBackend;
pub use self::path::{VfsPath, validate_entry_name};
pub use self::registry::StorageRegistry;

use gpui_kit::SharedString;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, RwLock};

/// Heap-allocated `Send` future returned by async [`DirectoryBackend`] and [`StorageRegistry`] methods.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Result alias for [`DirectoryBackend`] operations.
pub type StorageResult<T> = Result<T, StorageError>;

/// Discriminant identifying the concrete backing storage type of a directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageKind {
    /// Local OS filesystem directory.
    Native,
    /// Singular browser `localStorage`-backed virtual filesystem.
    WebStorage,
    /// Ephemeral in-memory virtual filesystem.
    Memory,
    /// A book mounted by the embedding host.
    Host,
}

impl StorageKind {
    /// Returns a concise user-facing label for this storage kind.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Native => "Local Folder",
            Self::WebStorage => "Browser Storage",
            Self::Memory => "Memory",
            Self::Host => "Host Book",
        }
    }
}

/// Multiplicity semantics governing how the app opens, switches, and lists roots of a storage type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageMultiplicity {
    /// Single canonical root per environment (excluded from folder pickers and recent lists).
    Singular,
    /// Arbitrary user-selected roots supporting Open Folder, Close Folder, and recent history.
    MultiRoot,
    /// Reserved for configured remote profiles (such as S3, WebDAV, or Git).
    Configured,
}

/// How deletion behaves for a storage backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeleteCapability {
    /// Moves entries into the operating system trash.
    Trash,
    /// Permanently removes entries without a system trash bin.
    Permanent,
}

/// External change notification model supported by a storage backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchCapability {
    /// Native OS filesystem watcher (`notify`).
    NativeFs,
    /// Cross-tab browser `storage` events.
    CrossTab,
    /// Remote server push notifications.
    RemotePush,
    /// Explicit manual refresh only.
    ManualOnly,
}

/// Capability matrix describing UI and behavioral affordances for a [`DirectoryBackend`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageCapabilities {
    pub kind: StorageKind,
    pub multiplicity: StorageMultiplicity,
    pub delete: DeleteCapability,
    pub watch: WatchCapability,
    pub supports_native_reveal: bool,
    pub supports_open_in_default_app: bool,
    pub supports_standalone_files: bool,
    pub supports_copy_absolute_path: bool,
    pub supports_read_only_detection: bool,
    pub quota_constrained: bool,
    pub is_remote: bool,
}

impl StorageCapabilities {
    /// Capabilities for a local OS filesystem directory.
    pub const fn native() -> Self {
        Self {
            kind: StorageKind::Native,
            multiplicity: StorageMultiplicity::MultiRoot,
            delete: DeleteCapability::Trash,
            watch: WatchCapability::NativeFs,
            supports_native_reveal: true,
            supports_open_in_default_app: true,
            supports_standalone_files: true,
            supports_copy_absolute_path: true,
            supports_read_only_detection: true,
            quota_constrained: false,
            is_remote: false,
        }
    }

    /// Capabilities for the singular browser `localStorage` VFS.
    pub const fn web_storage() -> Self {
        Self {
            kind: StorageKind::WebStorage,
            multiplicity: StorageMultiplicity::Singular,
            delete: DeleteCapability::Permanent,
            watch: WatchCapability::CrossTab,
            supports_native_reveal: false,
            supports_open_in_default_app: false,
            supports_standalone_files: false,
            supports_copy_absolute_path: false,
            supports_read_only_detection: false,
            quota_constrained: true,
            is_remote: false,
        }
    }

    /// Capabilities for an ephemeral in-memory VFS.
    pub const fn memory() -> Self {
        Self {
            kind: StorageKind::Memory,
            multiplicity: StorageMultiplicity::MultiRoot,
            delete: DeleteCapability::Permanent,
            watch: WatchCapability::NativeFs,
            supports_native_reveal: false,
            supports_open_in_default_app: false,
            supports_standalone_files: false,
            supports_copy_absolute_path: false,
            supports_read_only_detection: false,
            quota_constrained: false,
            is_remote: false,
        }
    }
}

/// Public, serializable identity of an open directory root.
///
/// Never carries secret credentials so it can be persisted safely in `state.json`,
/// `localStorage`, recent lists, and RPC payloads.
#[cfg_attr(not(target_family = "wasm"), derive(schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StorageLocation {
    /// Local OS filesystem directory root.
    Native { path: PathBuf },
    /// Singular browser `localStorage`-backed workspace root.
    WebStorage,
    /// Ephemeral in-memory workspace identified by a logical name.
    Memory { id: String },
    /// A book bound to the host session.
    Host { id: String },
}

impl StorageLocation {
    /// Returns the storage kind discriminant for this location.
    pub const fn kind(&self) -> StorageKind {
        match self {
            Self::Native { .. } => StorageKind::Native,
            Self::WebStorage => StorageKind::WebStorage,
            Self::Memory { .. } => StorageKind::Memory,
            Self::Host { .. } => StorageKind::Host,
        }
    }

    /// Returns the multiplicity rule for this storage location.
    pub const fn multiplicity(&self) -> StorageMultiplicity {
        match self {
            Self::Native { .. } | Self::Memory { .. } => StorageMultiplicity::MultiRoot,
            Self::WebStorage => StorageMultiplicity::Singular,
            Self::Host { .. } => StorageMultiplicity::Configured,
        }
    }

    /// Returns `true` when this storage type has a single built-in root per environment.
    pub const fn is_singular(&self) -> bool {
        matches!(self.multiplicity(), StorageMultiplicity::Singular)
    }

    /// Returns the underlying OS root directory path if this location is native.
    pub fn native_root(&self) -> Option<&Path> {
        match self {
            Self::Native { path } => Some(path.as_path()),
            Self::WebStorage | Self::Memory { .. } | Self::Host { .. } => None,
        }
    }

    /// Returns a human-readable header label for this storage root.
    pub fn default_display_name(&self) -> SharedString {
        match self {
            Self::Native { path } => path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| path.display().to_string())
                .into(),
            Self::WebStorage => SharedString::from("Browser Storage"),
            Self::Host { id } => SharedString::from(id.clone()),
            Self::Memory { id } => {
                if id.is_empty() {
                    SharedString::from("Memory")
                } else {
                    SharedString::from(id.clone())
                }
            }
        }
    }
}

/// Identifies where an open document tab or navigation target resides.
#[cfg_attr(not(target_family = "wasm"), derive(schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DocumentLocation {
    /// A file addressed by a relative [`VfsPath`] inside a specific [`StorageLocation`].
    Entry {
        storage: StorageLocation,
        path: VfsPath,
    },
    /// A desktop file opened outside any mounted directory.
    StandaloneNative { path: PathBuf },
}

impl DocumentLocation {
    /// Constructs a directory-scoped document location.
    pub fn entry(storage: StorageLocation, path: VfsPath) -> Self {
        Self::Entry { storage, path }
    }

    /// Constructs a standalone native file location.
    pub fn standalone_native(path: PathBuf) -> Self {
        Self::StandaloneNative { path }
    }

    /// Returns the file name component (with extension), if present.
    pub fn file_name(&self) -> Option<&str> {
        match self {
            Self::Entry { path, .. } => path.file_name(),
            Self::StandaloneNative { path } => path.file_name().and_then(|name| name.to_str()),
        }
    }

    /// Returns the file extension (without leading dot), if present.
    pub fn extension(&self) -> Option<&str> {
        match self {
            Self::Entry { path, .. } => path.extension(),
            Self::StandaloneNative { path } => path.extension().and_then(|ext| ext.to_str()),
        }
    }

    /// Returns the display string suitable for tooltips, notifications, and path copies.
    pub fn display_path(&self) -> String {
        match self {
            Self::Entry {
                storage: StorageLocation::Native { path: root },
                path,
            } => root.join(path.to_native_relative()).display().to_string(),
            Self::Entry { path, .. } => path.as_str().to_owned(),
            Self::StandaloneNative { path } => path.display().to_string(),
        }
    }

    /// Returns the OS filesystem path if this document resides on the native filesystem.
    pub fn native_path(&self) -> Option<PathBuf> {
        match self {
            Self::Entry {
                storage: StorageLocation::Native { path: root },
                path,
            } => Some(root.join(path.to_native_relative())),
            Self::Entry { .. } => None,
            Self::StandaloneNative { path } => Some(path.clone()),
        }
    }

    /// Resolves this location as a [`VfsPath`] relative to `active_storage` when it lies inside it.
    pub fn relative_to(&self, active_storage: &StorageLocation) -> Option<VfsPath> {
        match (self, active_storage) {
            (Self::Entry { storage, path }, active) if storage == active => Some(path.clone()),
            (
                Self::Entry {
                    storage: StorageLocation::Native { path: entry_root },
                    path: entry_rel,
                },
                StorageLocation::Native { path: active_root },
            ) => {
                let full_path = entry_root.join(entry_rel.to_native_relative());
                let stripped = full_path.strip_prefix(active_root).ok()?;
                VfsPath::from_relative_os_path(stripped).ok()
            }
            (Self::StandaloneNative { path }, StorageLocation::Native { path: active_root }) => {
                let normalized = normalize_native_path(path);
                let normalized_root = normalize_native_path(active_root);
                let stripped = normalized.strip_prefix(&normalized_root).ok()?;
                VfsPath::from_relative_os_path(stripped).ok()
            }
            _ => None,
        }
    }

    /// Returns `true` when `self` and `other` address the same underlying document.
    pub fn same_document(&self, other: &Self) -> bool {
        if self == other {
            return true;
        }
        match (self.native_path(), other.native_path()) {
            (Some(left), Some(right)) => {
                normalize_native_path(&left) == normalize_native_path(&right)
            }
            _ => false,
        }
    }

    /// Remaps this location when `old_path` inside `storage` is renamed or moved to `new_path`.
    pub fn remap_renamed(
        &self,
        storage: &StorageLocation,
        old_path: &VfsPath,
        new_path: &VfsPath,
    ) -> Option<Self> {
        match self {
            Self::Entry {
                storage: entry_storage,
                path,
            } if entry_storage == storage => {
                path.remap_prefix(old_path, new_path)
                    .map(|updated| Self::Entry {
                        storage: entry_storage.clone(),
                        path: updated,
                    })
            }
            Self::StandaloneNative { path } => {
                let StorageLocation::Native { path: root } = storage else {
                    return None;
                };
                let normalized = normalize_native_path(path);
                let normalized_root = normalize_native_path(root);
                let relative = normalized.strip_prefix(&normalized_root).ok()?;
                let vfs_path = VfsPath::from_relative_os_path(relative).ok()?;
                let updated_vfs = vfs_path.remap_prefix(old_path, new_path)?;
                Some(Self::StandaloneNative {
                    path: normalized_root.join(updated_vfs.to_native_relative()),
                })
            }
            _ => None,
        }
    }
}

/// Usage summary reported by quota-aware or self-contained storage backends (such as `WebStorage`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageUsage {
    pub file_count: usize,
    pub folder_count: usize,
    pub used_bytes: usize,
    pub quota_bytes: Option<usize>,
}

/// Shared handle giving document tabs, asset loaders, and background tasks access to the active
/// [`DirectoryBackend`].
#[derive(Clone, Default)]
pub struct ActiveDirectoryHandle {
    inner: Arc<RwLock<Option<Arc<dyn DirectoryBackend>>>>,
}

impl fmt::Debug for ActiveDirectoryHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let location = self.location();
        formatter
            .debug_struct("ActiveDirectoryHandle")
            .field("location", &location)
            .finish()
    }
}

impl ActiveDirectoryHandle {
    /// Creates an empty handle with no mounted directory.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a cloned handle to the currently mounted [`DirectoryBackend`], if any.
    pub fn get(&self) -> Option<Arc<dyn DirectoryBackend>> {
        self.inner.read().ok().and_then(|guard| guard.clone())
    }

    /// Replaces the currently mounted [`DirectoryBackend`].
    pub fn set(&self, backend: Option<Arc<dyn DirectoryBackend>>) {
        if let Ok(mut guard) = self.inner.write() {
            *guard = backend;
        }
    }

    /// Returns the active [`StorageLocation`], if a directory is open.
    pub fn location(&self) -> Option<StorageLocation> {
        self.get().map(|backend| backend.location().clone())
    }

    /// Returns the capabilities of the currently mounted directory, if any.
    pub fn capabilities(&self) -> Option<StorageCapabilities> {
        self.get().map(|backend| backend.capabilities())
    }
}

/// Structured failure returned by [`DirectoryBackend`] operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StorageError {
    NotFound(VfsPath),
    AlreadyExists(VfsPath),
    NotADirectory(VfsPath),
    IsADirectory(VfsPath),
    PermissionDenied(String),
    ReadOnly(VfsPath),
    Conflict {
        path: VfsPath,
        current_bytes: Option<Vec<u8>>,
        current_revision: Option<Revision>,
    },
    QuotaExceeded,
    AuthRequired,
    Offline,
    Unsupported(&'static str),
    InvalidPath(String),
    Io(String),
}

impl fmt::Display for StorageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(path) => write!(formatter, "not found: {}", path.display_or_root()),
            Self::AlreadyExists(path) => {
                write!(formatter, "already exists: {}", path.display_or_root())
            }
            Self::NotADirectory(path) => {
                write!(formatter, "not a directory: {}", path.display_or_root())
            }
            Self::IsADirectory(path) => {
                write!(formatter, "is a directory: {}", path.display_or_root())
            }
            Self::PermissionDenied(message) => write!(formatter, "permission denied: {message}"),
            Self::ReadOnly(path) => write!(formatter, "read-only: {}", path.display_or_root()),
            Self::Conflict { path, .. } => {
                write!(
                    formatter,
                    "file changed externally: {}",
                    path.display_or_root()
                )
            }
            Self::QuotaExceeded => {
                write!(formatter, "browser storage quota exceeded")
            }
            Self::AuthRequired => write!(formatter, "authentication required"),
            Self::Offline => write!(formatter, "storage backend is offline"),
            Self::Unsupported(operation) => write!(formatter, "unsupported operation: {operation}"),
            Self::InvalidPath(message) => write!(formatter, "invalid path: {message}"),
            Self::Io(message) => write!(formatter, "{message}"),
        }
    }
}

impl std::error::Error for StorageError {}

/// Failure returned when mounting a [`StorageLocation`] through [`StorageRegistry`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MountError {
    NotFound(String),
    NotADirectory(String),
    PermissionDenied(String),
    AuthRequired { profile_id: String },
    Offline(String),
    Unsupported(String),
    Io(String),
}

impl fmt::Display for MountError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(detail) => write!(formatter, "not found: {detail}"),
            Self::NotADirectory(detail) => write!(formatter, "not a directory: {detail}"),
            Self::PermissionDenied(detail) => write!(formatter, "permission denied: {detail}"),
            Self::AuthRequired { profile_id } => {
                write!(formatter, "authentication required for {profile_id}")
            }
            Self::Offline(detail) => write!(formatter, "offline: {detail}"),
            Self::Unsupported(detail) => write!(formatter, "unsupported storage: {detail}"),
            Self::Io(detail) => write!(formatter, "{detail}"),
        }
    }
}

impl std::error::Error for MountError {}

/// Normalizes a native filesystem path for reliable comparison across platforms and symlinks.
pub fn normalize_native_path(path: &Path) -> PathBuf {
    #[cfg(not(target_family = "wasm"))]
    {
        if let Ok(canonical) = std::fs::canonicalize(path) {
            return canonical;
        }
        if let (Some(parent), Some(file_name)) = (path.parent(), path.file_name())
            && let Ok(canonical_parent) = std::fs::canonicalize(parent)
        {
            return canonical_parent.join(file_name);
        }
    }
    path.to_path_buf()
}
