//! Async [`DirectoryBackend`] trait and shared entry, metadata, concurrency, and event types.

use super::{
    BoxFuture, StorageCapabilities, StorageLocation, StorageResult, StorageUsage, VfsPath,
};
use async_channel::Receiver;
use gpui_kit::SharedString;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Kind of entry stored inside a directory backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Directory,
    File,
}

/// Optional opaque backend-assigned identifier for tracking entries across renames or moves.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EntryId(pub String);

/// Optional opaque backend revision or ETag used for optimistic concurrency checks.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Revision(pub String);

/// A single immediate child returned by [`DirectoryBackend::list_dir`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry {
    pub path: VfsPath,
    pub name: SharedString,
    pub kind: EntryKind,
    pub is_hidden: bool,
    pub entry_id: Option<EntryId>,
}

/// Metadata describing a file or directory inside a backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryMetadata {
    pub kind: EntryKind,
    pub size: u64,
    pub read_only: bool,
    pub revision: Option<Revision>,
    pub entry_id: Option<EntryId>,
}

/// File contents paired with metadata returned by [`DirectoryBackend::read_file`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadFileResult {
    pub bytes: Vec<u8>,
    pub metadata: EntryMetadata,
}

/// Precondition enforced before committing a file write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteCondition {
    /// Overwrite or create unconditionally.
    Unconditional,
    /// Fail with [`super::StorageError::AlreadyExists`] if an entry already exists at `path`.
    CreateNew,
    /// Fail with [`super::StorageError::Conflict`] if the stored revision does not match.
    IfRevisionMatches(Revision),
    /// Fail with [`super::StorageError::Conflict`] if the stored bytes differ from both
    /// `saved_bytes` and `dismissed_external`.
    IfContentMatches {
        saved_bytes: Vec<u8>,
        dismissed_external: Option<Vec<u8>>,
    },
}

/// Outcome of a successful [`DirectoryBackend::write_file`] call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteResult {
    pub revision: Option<Revision>,
    pub unchanged: bool,
}

/// Deletion mode requested by the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteMode {
    Trash,
    Permanent,
}

/// Filtering options for recursive [`DirectoryBackend::walk_entries`] scans (such as book indexing).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalkOptions {
    pub skip_hidden: bool,
    pub skip_dir_names: &'static [&'static str],
    pub max_entries: usize,
}

/// A single entry returned by [`DirectoryBackend::walk_entries`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalkEntry {
    pub path: VfsPath,
    pub kind: EntryKind,
    pub size: u64,
}

/// Asynchronous external change event emitted by a [`DirectoryBackend`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DirectoryEvent {
    /// Structural changes occurred inside the listed watched directories.
    DirectoriesChanged(Vec<VfsPath>),
    /// Content or metadata changes occurred for the listed file paths.
    FilesChanged(Vec<VfsPath>),
    /// An entry was renamed or moved from `from` to `to`.
    Renamed { from: VfsPath, to: VfsPath },
    /// The caller should refresh all expanded directories, active tabs, and the book index.
    FullRefreshNeeded,
}

/// Canonical sidebar ordering: directories first, then case-insensitive name, then exact name.
pub fn sort_dir_entries(entries: &mut [DirEntry]) {
    entries.sort_by_cached_key(|entry| {
        let rank = match entry.kind {
            EntryKind::Directory => 0u8,
            EntryKind::File => 1u8,
        };
        (rank, entry.name.as_ref().to_lowercase(), entry.name.clone())
    });
}

/// Object-safe async contract implemented by every Richmark directory storage backend.
pub trait DirectoryBackend: Send + Sync + 'static {
    /// Public location descriptor identifying this mounted directory root.
    fn location(&self) -> &StorageLocation;

    /// Display label rendered in the Files sidebar header.
    fn display_name(&self) -> SharedString;

    /// Capability matrix describing UI and behavioral affordances for this backend.
    fn capabilities(&self) -> StorageCapabilities;

    /// Resolves `path` to an OS filesystem path when backed by the local filesystem.
    fn native_path(&self, path: &VfsPath) -> Option<PathBuf> {
        let _ = path;
        None
    }

    /// Lists immediate children of the directory at `path`, sorted canonically.
    fn list_dir(&self, path: &VfsPath) -> BoxFuture<'static, StorageResult<Vec<DirEntry>>>;

    /// Recursively walks entries under the root according to `options`.
    fn walk_entries(
        &self,
        options: WalkOptions,
    ) -> BoxFuture<'static, StorageResult<Vec<WalkEntry>>>;

    /// Reads metadata for `path`.
    fn stat(&self, path: &VfsPath) -> BoxFuture<'static, StorageResult<EntryMetadata>>;

    /// Reads the raw bytes and metadata of the file at `path`.
    fn read_file(&self, path: &VfsPath) -> BoxFuture<'static, StorageResult<ReadFileResult>>;

    /// Writes `bytes` to `path`, enforcing `condition`.
    fn write_file(
        &self,
        path: &VfsPath,
        bytes: Vec<u8>,
        condition: WriteCondition,
    ) -> BoxFuture<'static, StorageResult<WriteResult>>;

    /// Creates a directory at `path` (and missing parent directories when `recursive` is true).
    fn create_dir(&self, path: &VfsPath, recursive: bool) -> BoxFuture<'static, StorageResult<()>>;

    /// Renames or moves a file or directory from `from` to `to`.
    fn rename(&self, from: &VfsPath, to: &VfsPath) -> BoxFuture<'static, StorageResult<()>>;

    /// Copies a file from `from` to `to`.
    fn copy_file(&self, from: &VfsPath, to: &VfsPath) -> BoxFuture<'static, StorageResult<()>>;

    /// Deletes a file or directory (recursively) using `mode`.
    fn delete(&self, path: &VfsPath, mode: DeleteMode) -> BoxFuture<'static, StorageResult<()>>;

    /// Updates the set of expanded directories watched for external structural changes.
    fn sync_watched_dirs(&self, dirs: &[VfsPath]) -> BoxFuture<'static, StorageResult<()>> {
        let _ = dirs;
        Box::pin(async { Ok(()) })
    }

    /// Returns a receiver for external change events when the backend supports live watching.
    fn subscribe_events(&self) -> Option<Receiver<DirectoryEvent>> {
        None
    }

    /// Returns storage usage metrics for backends that track capacity (such as `WebStorage`).
    fn usage(&self) -> BoxFuture<'static, StorageResult<Option<StorageUsage>>> {
        Box::pin(async { Ok(None) })
    }

    /// Clears all entries stored in this workspace when supported (used by `ClearWebStorage`).
    fn clear_all(&self) -> BoxFuture<'static, StorageResult<()>> {
        Box::pin(async { Err(super::StorageError::Unsupported("clear_all")) })
    }
}
