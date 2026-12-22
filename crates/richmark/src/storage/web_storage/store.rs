//! Pure-Rust inode-backed virtual filesystem store over any [`KeyValueStorage`] (such as browser
//! `window.localStorage` or an in-memory quota-limited test store).

use crate::storage::{
    BoxFuture, DeleteMode, DirEntry, DirectoryBackend, DirectoryEvent, EntryId, EntryKind,
    EntryMetadata, ReadFileResult, Revision, StorageCapabilities, StorageError, StorageLocation,
    StorageResult, StorageUsage, VfsPath, WalkEntry, WalkOptions, WriteCondition, WriteResult,
    sort_dir_entries,
};
use async_channel::{Receiver, Sender};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use gpui_kit::SharedString;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

/// Manifest key storing the directory tree index and file metadata.
pub const VFS_MANIFEST_KEY: &str = "richmark.vfs.v1.manifest";

/// Key prefix for per-file content blobs addressed by stable internal node ID.
pub const VFS_BLOB_PREFIX: &str = "richmark.vfs.v1.blob.";

/// Conservative browser `localStorage` budget displayed in Settings.
pub const DEFAULT_WEB_STORAGE_QUOTA_BYTES: usize = 5 * 1024 * 1024;

const MANIFEST_SCHEMA_VERSION: u32 = 1;

/// Failure returned by a [`KeyValueStorage`] implementation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyValueError {
    QuotaExceeded,
    Unavailable(String),
}

/// Minimal key-value storage abstraction implemented by browser `localStorage` and unit test mocks.
pub trait KeyValueStorage: Send + Sync + 'static {
    fn get_item(&self, key: &str) -> Result<Option<String>, KeyValueError>;
    fn set_item(&self, key: &str, value: &str) -> Result<(), KeyValueError>;
    fn remove_item(&self, key: &str) -> Result<(), KeyValueError>;
    fn keys(&self) -> Result<Vec<String>, KeyValueError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ContentEncoding {
    Utf8,
    Base64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ManifestEntry {
    Dir {
        id: String,
    },
    File {
        id: String,
        encoding: ContentEncoding,
        size: usize,
        revision: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct VfsManifest {
    version: u32,
    revision: u64,
    next_id: u64,
    entries: BTreeMap<VfsPath, ManifestEntry>,
}

impl Default for VfsManifest {
    fn default() -> Self {
        Self {
            version: MANIFEST_SCHEMA_VERSION,
            revision: 0,
            next_id: 1,
            entries: BTreeMap::new(),
        }
    }
}

impl VfsManifest {
    fn allocate_id(&mut self) -> String {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        id.to_string()
    }

    fn ensure_parent_dir_exists(&self, path: &VfsPath) -> StorageResult<()> {
        let Some(parent) = path.parent() else {
            return Ok(());
        };
        if parent.is_root() {
            return Ok(());
        }
        match self.entries.get(&parent) {
            Some(ManifestEntry::Dir { .. }) => Ok(()),
            Some(ManifestEntry::File { .. }) => Err(StorageError::NotADirectory(parent)),
            None => Err(StorageError::NotFound(parent)),
        }
    }

    fn create_dir_recursive(&mut self, path: &VfsPath) -> StorageResult<()> {
        if path.is_root() {
            return Ok(());
        }
        let mut current = VfsPath::root();
        for segment in path.as_str().split('/') {
            current = current.join_segment(segment)?;
            match self.entries.get(&current) {
                Some(ManifestEntry::Dir { .. }) => {}
                Some(ManifestEntry::File { .. }) => {
                    return Err(StorageError::NotADirectory(current));
                }
                None => {
                    let id = self.allocate_id();
                    self.entries
                        .insert(current.clone(), ManifestEntry::Dir { id });
                }
            }
        }
        Ok(())
    }
}

struct WebStorageInner<S: KeyValueStorage> {
    kv: S,
    cached_manifest: VfsManifest,
    subscribers: Vec<Sender<DirectoryEvent>>,
}

impl<S: KeyValueStorage> WebStorageInner<S> {
    fn load_manifest(&mut self) -> StorageResult<VfsManifest> {
        let raw = self.kv.get_item(VFS_MANIFEST_KEY).map_err(map_kv_error)?;
        let Some(raw) = raw else {
            self.cached_manifest = VfsManifest::default();
            return Ok(self.cached_manifest.clone());
        };
        let manifest: VfsManifest = serde_json::from_str(&raw)
            .map_err(|error| StorageError::Io(format!("corrupt WebStorage manifest: {error}")))?;
        if manifest.version != MANIFEST_SCHEMA_VERSION {
            return Err(StorageError::Io(format!(
                "unsupported WebStorage manifest version {}",
                manifest.version
            )));
        }
        self.cached_manifest = manifest.clone();
        Ok(manifest)
    }

    fn save_manifest(&mut self, mut manifest: VfsManifest) -> StorageResult<VfsManifest> {
        manifest.revision = manifest.revision.saturating_add(1);
        let serialized = serde_json::to_string(&manifest)
            .map_err(|error| StorageError::Io(format!("failed to serialize manifest: {error}")))?;
        self.kv
            .set_item(VFS_MANIFEST_KEY, &serialized)
            .map_err(map_kv_error)?;
        self.cached_manifest = manifest.clone();
        Ok(manifest)
    }

    fn read_blob(
        &self,
        id: &str,
        encoding: ContentEncoding,
        path: &VfsPath,
    ) -> StorageResult<Vec<u8>> {
        let key = blob_key(id);
        let raw = self
            .kv
            .get_item(&key)
            .map_err(map_kv_error)?
            .ok_or_else(|| StorageError::NotFound(path.clone()))?;
        match encoding {
            ContentEncoding::Utf8 => Ok(raw.into_bytes()),
            ContentEncoding::Base64 => BASE64_STANDARD.decode(raw.as_bytes()).map_err(|error| {
                StorageError::Io(format!("corrupt base64 blob for {path}: {error}"))
            }),
        }
    }

    fn emit(&mut self, event: DirectoryEvent) {
        self.subscribers
            .retain(|sender| !sender.is_closed() && sender.try_send(event.clone()).is_ok());
    }
}

/// Singular WebStorage VFS [`DirectoryBackend`] parameterized over [`KeyValueStorage`].
pub struct WebStorageBackend<S: KeyValueStorage> {
    location: StorageLocation,
    display_name: SharedString,
    quota_bytes: Option<usize>,
    inner: Arc<RwLock<WebStorageInner<S>>>,
}

impl<S: KeyValueStorage> WebStorageBackend<S> {
    /// Initializes a WebStorage VFS backed by `kv`, loading any existing manifest.
    pub fn new(kv: S, quota_bytes: Option<usize>) -> StorageResult<Self> {
        let mut inner = WebStorageInner {
            kv,
            cached_manifest: VfsManifest::default(),
            subscribers: Vec::new(),
        };
        inner.load_manifest()?;
        let location = StorageLocation::WebStorage;
        let display_name = location.default_display_name();
        Ok(Self {
            location,
            display_name,
            quota_bytes,
            inner: Arc::new(RwLock::new(inner)),
        })
    }

    /// Re-reads the manifest after an external cross-tab `storage` notification, emitting
    /// file-change events for modified files plus a full tree refresh signal.
    pub fn notify_external_storage_change(&self) {
        let Ok(mut guard) = self.inner.write() else {
            return;
        };
        let previous = guard.cached_manifest.clone();
        let Ok(latest) = guard.load_manifest() else {
            guard.emit(DirectoryEvent::FullRefreshNeeded);
            return;
        };
        if previous == latest {
            return;
        }

        let mut changed_files = Vec::new();
        for (path, entry) in &latest.entries {
            if let ManifestEntry::File { id, revision, .. } = entry {
                let changed = match previous.entries.get(path) {
                    Some(ManifestEntry::File {
                        id: prev_id,
                        revision: prev_rev,
                        ..
                    }) => prev_id != id || prev_rev != revision,
                    _ => true,
                };
                if changed {
                    changed_files.push(path.clone());
                }
            }
        }
        if !changed_files.is_empty() {
            guard.emit(DirectoryEvent::FilesChanged(changed_files));
        }
        guard.emit(DirectoryEvent::FullRefreshNeeded);
    }
}

impl<S: KeyValueStorage> DirectoryBackend for WebStorageBackend<S> {
    fn location(&self) -> &StorageLocation {
        &self.location
    }

    fn display_name(&self) -> SharedString {
        self.display_name.clone()
    }

    fn capabilities(&self) -> StorageCapabilities {
        StorageCapabilities::web_storage()
    }

    fn list_dir(&self, path: &VfsPath) -> BoxFuture<'static, StorageResult<Vec<DirEntry>>> {
        let inner = Arc::clone(&self.inner);
        let directory = path.clone();
        Box::pin(async move {
            let mut guard = inner
                .write()
                .map_err(|_| StorageError::Io("WebStorage lock poisoned".to_owned()))?;
            let manifest = guard.load_manifest()?;
            if !directory.is_root() {
                match manifest.entries.get(&directory) {
                    Some(ManifestEntry::Dir { .. }) => {}
                    Some(ManifestEntry::File { .. }) => {
                        return Err(StorageError::NotADirectory(directory));
                    }
                    None => return Err(StorageError::NotFound(directory)),
                }
            }

            let mut children = Vec::new();
            for (entry_path, node) in &manifest.entries {
                if entry_path.parent().as_ref() != Some(&directory) {
                    continue;
                }
                let Some(name) = entry_path.file_name() else {
                    continue;
                };
                let (kind, entry_id) = match node {
                    ManifestEntry::Dir { id } => (EntryKind::Directory, Some(EntryId(id.clone()))),
                    ManifestEntry::File { id, .. } => (EntryKind::File, Some(EntryId(id.clone()))),
                };
                children.push(DirEntry {
                    path: entry_path.clone(),
                    name: SharedString::from(name.to_owned()),
                    kind,
                    is_hidden: entry_path.is_hidden(),
                    entry_id,
                });
            }
            sort_dir_entries(&mut children);
            Ok(children)
        })
    }

    fn walk_entries(
        &self,
        options: WalkOptions,
    ) -> BoxFuture<'static, StorageResult<Vec<WalkEntry>>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let mut guard = inner
                .write()
                .map_err(|_| StorageError::Io("WebStorage lock poisoned".to_owned()))?;
            let manifest = guard.load_manifest()?;
            let mut walked = Vec::new();
            for (entry_path, node) in &manifest.entries {
                if walked.len() >= options.max_entries {
                    break;
                }
                if should_skip_walk_path(entry_path, node, options) {
                    continue;
                }
                let (kind, size) = match node {
                    ManifestEntry::Dir { .. } => (EntryKind::Directory, 0),
                    ManifestEntry::File { size, .. } => (EntryKind::File, *size as u64),
                };
                walked.push(WalkEntry {
                    path: entry_path.clone(),
                    kind,
                    size,
                });
            }
            Ok(walked)
        })
    }

    fn stat(&self, path: &VfsPath) -> BoxFuture<'static, StorageResult<EntryMetadata>> {
        let inner = Arc::clone(&self.inner);
        let target = path.clone();
        Box::pin(async move {
            if target.is_root() {
                return Ok(EntryMetadata {
                    kind: EntryKind::Directory,
                    size: 0,
                    read_only: false,
                    revision: None,
                    entry_id: None,
                });
            }
            let mut guard = inner
                .write()
                .map_err(|_| StorageError::Io("WebStorage lock poisoned".to_owned()))?;
            let manifest = guard.load_manifest()?;
            match manifest.entries.get(&target) {
                Some(ManifestEntry::Dir { id }) => Ok(EntryMetadata {
                    kind: EntryKind::Directory,
                    size: 0,
                    read_only: false,
                    revision: None,
                    entry_id: Some(EntryId(id.clone())),
                }),
                Some(ManifestEntry::File {
                    id, size, revision, ..
                }) => Ok(EntryMetadata {
                    kind: EntryKind::File,
                    size: *size as u64,
                    read_only: false,
                    revision: Some(Revision(revision.to_string())),
                    entry_id: Some(EntryId(id.clone())),
                }),
                None => Err(StorageError::NotFound(target)),
            }
        })
    }

    fn read_file(&self, path: &VfsPath) -> BoxFuture<'static, StorageResult<ReadFileResult>> {
        let inner = Arc::clone(&self.inner);
        let target = path.clone();
        Box::pin(async move {
            if target.is_root() {
                return Err(StorageError::IsADirectory(target));
            }
            let mut guard = inner
                .write()
                .map_err(|_| StorageError::Io("WebStorage lock poisoned".to_owned()))?;
            let manifest = guard.load_manifest()?;
            match manifest.entries.get(&target) {
                Some(ManifestEntry::File {
                    id,
                    encoding,
                    revision,
                    ..
                }) => {
                    let bytes = guard.read_blob(id, *encoding, &target)?;
                    let size = bytes.len() as u64;
                    Ok(ReadFileResult {
                        bytes,
                        metadata: EntryMetadata {
                            kind: EntryKind::File,
                            size,
                            read_only: false,
                            revision: Some(Revision(revision.to_string())),
                            entry_id: Some(EntryId(id.clone())),
                        },
                    })
                }
                Some(ManifestEntry::Dir { .. }) => Err(StorageError::IsADirectory(target)),
                None => Err(StorageError::NotFound(target)),
            }
        })
    }

    fn write_file(
        &self,
        path: &VfsPath,
        bytes: Vec<u8>,
        condition: WriteCondition,
    ) -> BoxFuture<'static, StorageResult<WriteResult>> {
        let inner = Arc::clone(&self.inner);
        let target = path.clone();
        Box::pin(async move {
            if target.is_root() {
                return Err(StorageError::IsADirectory(target));
            }
            let mut guard = inner
                .write()
                .map_err(|_| StorageError::Io("WebStorage lock poisoned".to_owned()))?;
            let mut manifest = guard.load_manifest()?;
            manifest.ensure_parent_dir_exists(&target)?;

            let existing = manifest.entries.get(&target).cloned();
            let is_new = existing.is_none();

            match (&existing, condition) {
                (Some(ManifestEntry::Dir { .. }), _) => {
                    return Err(StorageError::IsADirectory(target));
                }
                (Some(_), WriteCondition::CreateNew) => {
                    return Err(StorageError::AlreadyExists(target));
                }
                (
                    Some(ManifestEntry::File {
                        id,
                        encoding,
                        revision,
                        ..
                    }),
                    WriteCondition::IfRevisionMatches(expected),
                ) => {
                    let current_rev = Revision(revision.to_string());
                    if current_rev != expected {
                        let current_bytes = guard.read_blob(id, *encoding, &target).ok();
                        return Err(StorageError::Conflict {
                            path: target,
                            current_bytes,
                            current_revision: Some(current_rev),
                        });
                    }
                }
                (None, WriteCondition::IfRevisionMatches(_)) => {
                    return Err(StorageError::Conflict {
                        path: target,
                        current_bytes: None,
                        current_revision: None,
                    });
                }
                (
                    Some(ManifestEntry::File {
                        id,
                        encoding,
                        revision,
                        ..
                    }),
                    WriteCondition::IfContentMatches {
                        saved_bytes,
                        dismissed_external,
                    },
                ) => {
                    let current_bytes = guard.read_blob(id, *encoding, &target)?;
                    if current_bytes == bytes {
                        return Ok(WriteResult {
                            revision: Some(Revision(revision.to_string())),
                            unchanged: true,
                        });
                    }
                    if current_bytes != saved_bytes
                        && dismissed_external.as_deref() != Some(current_bytes.as_slice())
                    {
                        return Err(StorageError::Conflict {
                            path: target,
                            current_bytes: Some(current_bytes),
                            current_revision: Some(Revision(revision.to_string())),
                        });
                    }
                }
                _ => {}
            }

            let (encoding, encoded_payload) = encode_blob_payload(&bytes);
            let new_blob_id = manifest.allocate_id();
            let new_key = blob_key(&new_blob_id);

            // Write the new blob before touching the manifest so QuotaExceeded leaves existing
            // state completely intact.
            guard
                .kv
                .set_item(&new_key, &encoded_payload)
                .map_err(map_kv_error)?;

            let (old_blob_id, next_revision) = match existing {
                Some(ManifestEntry::File { id, revision, .. }) => (Some(id), revision + 1),
                _ => (None, 1),
            };
            manifest.entries.insert(
                target.clone(),
                ManifestEntry::File {
                    id: new_blob_id,
                    encoding,
                    size: bytes.len(),
                    revision: next_revision,
                },
            );

            if let Err(error) = guard.save_manifest(manifest) {
                if let Err(cleanup_error) = guard.kv.remove_item(&new_key) {
                    eprintln!("richmark: failed to roll back blob {new_key}: {cleanup_error:?}");
                }
                return Err(error);
            }

            if let Some(old_id) = old_blob_id
                && let Err(cleanup_error) = guard.kv.remove_item(&blob_key(&old_id))
            {
                eprintln!("richmark: failed to remove superseded blob {old_id}: {cleanup_error:?}");
            }

            if is_new && let Some(parent) = target.parent() {
                guard.emit(DirectoryEvent::DirectoriesChanged(vec![parent]));
            }
            guard.emit(DirectoryEvent::FilesChanged(vec![target]));

            Ok(WriteResult {
                revision: Some(Revision(next_revision.to_string())),
                unchanged: false,
            })
        })
    }

    fn create_dir(&self, path: &VfsPath, recursive: bool) -> BoxFuture<'static, StorageResult<()>> {
        let inner = Arc::clone(&self.inner);
        let target = path.clone();
        Box::pin(async move {
            if target.is_root() {
                return Ok(());
            }
            let mut guard = inner
                .write()
                .map_err(|_| StorageError::Io("WebStorage lock poisoned".to_owned()))?;
            let mut manifest = guard.load_manifest()?;
            if recursive {
                manifest.create_dir_recursive(&target)?;
            } else {
                manifest.ensure_parent_dir_exists(&target)?;
                if manifest.entries.contains_key(&target) {
                    return Err(StorageError::AlreadyExists(target));
                }
                let id = manifest.allocate_id();
                manifest
                    .entries
                    .insert(target.clone(), ManifestEntry::Dir { id });
            }
            guard.save_manifest(manifest)?;
            if let Some(parent) = target.parent() {
                guard.emit(DirectoryEvent::DirectoriesChanged(vec![parent]));
            }
            Ok(())
        })
    }

    fn rename(&self, from: &VfsPath, to: &VfsPath) -> BoxFuture<'static, StorageResult<()>> {
        let inner = Arc::clone(&self.inner);
        let source = from.clone();
        let target = to.clone();
        Box::pin(async move {
            if source.is_root() || target.is_root() {
                return Err(StorageError::InvalidPath(
                    "cannot rename directory root".to_owned(),
                ));
            }
            if source == target {
                return Ok(());
            }
            if target.is_strict_descendant_of(&source) {
                return Err(StorageError::InvalidPath(
                    "cannot move a folder inside itself".to_owned(),
                ));
            }
            let mut guard = inner
                .write()
                .map_err(|_| StorageError::Io("WebStorage lock poisoned".to_owned()))?;
            let mut manifest = guard.load_manifest()?;
            if !manifest.entries.contains_key(&source) {
                return Err(StorageError::NotFound(source));
            }
            manifest.ensure_parent_dir_exists(&target)?;
            if manifest.entries.contains_key(&target) {
                return Err(StorageError::AlreadyExists(target));
            }

            // O(1) blob cost: only manifest path keys are remapped; blob IDs stay untouched.
            let moved_keys: Vec<VfsPath> = manifest
                .entries
                .keys()
                .filter(|path| path.is_within(&source))
                .cloned()
                .collect();
            let mut remapped = Vec::with_capacity(moved_keys.len());
            for old_key in moved_keys {
                if let Some(node) = manifest.entries.remove(&old_key)
                    && let Some(new_key) = old_key.remap_prefix(&source, &target)
                {
                    remapped.push((new_key, node));
                }
            }
            for (new_key, node) in remapped {
                manifest.entries.insert(new_key, node);
            }

            guard.save_manifest(manifest)?;

            let mut changed_dirs = Vec::new();
            if let Some(old_parent) = source.parent() {
                changed_dirs.push(old_parent);
            }
            if let Some(new_parent) = target.parent()
                && !changed_dirs.contains(&new_parent)
            {
                changed_dirs.push(new_parent);
            }
            guard.emit(DirectoryEvent::DirectoriesChanged(changed_dirs));
            guard.emit(DirectoryEvent::Renamed {
                from: source,
                to: target,
            });
            Ok(())
        })
    }

    fn copy_file(&self, from: &VfsPath, to: &VfsPath) -> BoxFuture<'static, StorageResult<()>> {
        let inner = Arc::clone(&self.inner);
        let source = from.clone();
        let target = to.clone();
        Box::pin(async move {
            if source.is_root() || target.is_root() {
                return Err(StorageError::IsADirectory(VfsPath::root()));
            }
            let mut guard = inner
                .write()
                .map_err(|_| StorageError::Io("WebStorage lock poisoned".to_owned()))?;
            let mut manifest = guard.load_manifest()?;
            let (source_id, encoding, size) = match manifest.entries.get(&source) {
                Some(ManifestEntry::File {
                    id, encoding, size, ..
                }) => (id.clone(), *encoding, *size),
                Some(ManifestEntry::Dir { .. }) => return Err(StorageError::IsADirectory(source)),
                None => return Err(StorageError::NotFound(source)),
            };
            manifest.ensure_parent_dir_exists(&target)?;
            if manifest.entries.contains_key(&target) {
                return Err(StorageError::AlreadyExists(target));
            }
            let payload = guard
                .kv
                .get_item(&blob_key(&source_id))
                .map_err(map_kv_error)?
                .ok_or_else(|| StorageError::NotFound(source.clone()))?;

            let new_id = manifest.allocate_id();
            let new_key = blob_key(&new_id);
            guard
                .kv
                .set_item(&new_key, &payload)
                .map_err(map_kv_error)?;
            manifest.entries.insert(
                target.clone(),
                ManifestEntry::File {
                    id: new_id,
                    encoding,
                    size,
                    revision: 1,
                },
            );
            if let Err(error) = guard.save_manifest(manifest) {
                if let Err(cleanup_error) = guard.kv.remove_item(&new_key) {
                    eprintln!(
                        "richmark: failed to roll back copied blob {new_key}: {cleanup_error:?}"
                    );
                }
                return Err(error);
            }
            if let Some(parent) = target.parent() {
                guard.emit(DirectoryEvent::DirectoriesChanged(vec![parent]));
            }
            Ok(())
        })
    }

    fn delete(&self, path: &VfsPath, _mode: DeleteMode) -> BoxFuture<'static, StorageResult<()>> {
        let inner = Arc::clone(&self.inner);
        let target = path.clone();
        Box::pin(async move {
            if target.is_root() {
                return Err(StorageError::InvalidPath(
                    "cannot delete directory root".to_owned(),
                ));
            }
            let mut guard = inner
                .write()
                .map_err(|_| StorageError::Io("WebStorage lock poisoned".to_owned()))?;
            let mut manifest = guard.load_manifest()?;
            if !manifest.entries.contains_key(&target) {
                return Err(StorageError::NotFound(target));
            }

            let mut removed_blob_ids = Vec::new();
            manifest.entries.retain(|entry_path, node| {
                if entry_path.is_within(&target) {
                    if let ManifestEntry::File { id, .. } = node {
                        removed_blob_ids.push(id.clone());
                    }
                    false
                } else {
                    true
                }
            });

            guard.save_manifest(manifest)?;
            for blob_id in removed_blob_ids {
                if let Err(cleanup_error) = guard.kv.remove_item(&blob_key(&blob_id)) {
                    eprintln!(
                        "richmark: failed to remove deleted blob {blob_id}: {cleanup_error:?}"
                    );
                }
            }
            if let Some(parent) = target.parent() {
                guard.emit(DirectoryEvent::DirectoriesChanged(vec![parent]));
            }
            Ok(())
        })
    }

    fn subscribe_events(&self) -> Option<Receiver<DirectoryEvent>> {
        let (sender, receiver) = async_channel::bounded(128);
        if let Ok(mut guard) = self.inner.write() {
            guard.subscribers.push(sender);
            Some(receiver)
        } else {
            None
        }
    }

    fn usage(&self) -> BoxFuture<'static, StorageResult<Option<StorageUsage>>> {
        let inner = Arc::clone(&self.inner);
        let quota_bytes = self.quota_bytes;
        Box::pin(async move {
            let mut guard = inner
                .write()
                .map_err(|_| StorageError::Io("WebStorage lock poisoned".to_owned()))?;
            let manifest = guard.load_manifest()?;
            let mut file_count = 0usize;
            let mut folder_count = 0usize;
            for node in manifest.entries.values() {
                match node {
                    ManifestEntry::Dir { .. } => folder_count += 1,
                    ManifestEntry::File { .. } => file_count += 1,
                }
            }
            let mut used_bytes = guard
                .kv
                .get_item(VFS_MANIFEST_KEY)
                .map_err(map_kv_error)?
                .map_or(0, |raw| raw.len());
            for key in guard.kv.keys().map_err(map_kv_error)? {
                if key.starts_with(VFS_BLOB_PREFIX)
                    && let Some(raw) = guard.kv.get_item(&key).map_err(map_kv_error)?
                {
                    used_bytes = used_bytes.saturating_add(raw.len());
                }
            }
            Ok(Some(StorageUsage {
                file_count,
                folder_count,
                used_bytes,
                quota_bytes,
            }))
        })
    }

    fn clear_all(&self) -> BoxFuture<'static, StorageResult<()>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let mut guard = inner
                .write()
                .map_err(|_| StorageError::Io("WebStorage lock poisoned".to_owned()))?;
            let keys = guard.kv.keys().map_err(map_kv_error)?;
            for key in keys {
                if (key == VFS_MANIFEST_KEY || key.starts_with(VFS_BLOB_PREFIX))
                    && let Err(remove_error) = guard.kv.remove_item(&key)
                {
                    eprintln!("richmark: failed to clear key {key}: {remove_error:?}");
                }
            }
            guard.save_manifest(VfsManifest::default())?;
            guard.emit(DirectoryEvent::FullRefreshNeeded);
            Ok(())
        })
    }
}

fn blob_key(id: &str) -> String {
    format!("{VFS_BLOB_PREFIX}{id}")
}

fn encode_blob_payload(bytes: &[u8]) -> (ContentEncoding, String) {
    if !bytes.contains(&0)
        && let Ok(text) = std::str::from_utf8(bytes)
    {
        return (ContentEncoding::Utf8, text.to_owned());
    }
    (ContentEncoding::Base64, BASE64_STANDARD.encode(bytes))
}

fn map_kv_error(error: KeyValueError) -> StorageError {
    match error {
        KeyValueError::QuotaExceeded => StorageError::QuotaExceeded,
        KeyValueError::Unavailable(message) => StorageError::Io(message),
    }
}

fn should_skip_walk_path(path: &VfsPath, node: &ManifestEntry, options: WalkOptions) -> bool {
    let mut segments = path.as_str().split('/').peekable();
    while let Some(segment) = segments.next() {
        let is_last = segments.peek().is_none();
        if options.skip_hidden && segment.starts_with('.') {
            return true;
        }
        let is_directory_segment = !is_last || matches!(node, ManifestEntry::Dir { .. });
        if is_directory_segment
            && options
                .skip_dir_names
                .iter()
                .any(|skipped| segment.eq_ignore_ascii_case(skipped))
        {
            return true;
        }
    }
    false
}
