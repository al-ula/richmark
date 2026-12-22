//! Ephemeral in-memory [`DirectoryBackend`] shared across native and WebAssembly targets.

use super::{
    BoxFuture, DeleteMode, DirEntry, DirectoryBackend, DirectoryEvent, EntryId, EntryKind,
    EntryMetadata, ReadFileResult, Revision, StorageCapabilities, StorageError, StorageLocation,
    StorageResult, StorageUsage, VfsPath, WalkEntry, WalkOptions, WriteCondition, WriteResult,
    sort_dir_entries,
};
use async_channel::{Receiver, Sender};
use gpui_kit::SharedString;
use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

#[derive(Clone, Debug)]
enum MemoryNode {
    Directory {
        id: String,
    },
    File {
        id: String,
        bytes: Vec<u8>,
        revision: u64,
        read_only: bool,
    },
}

#[derive(Default)]
struct MemoryState {
    next_id: u64,
    entries: BTreeMap<VfsPath, MemoryNode>,
    subscribers: Vec<Sender<DirectoryEvent>>,
}

impl MemoryState {
    fn allocate_id(&mut self) -> String {
        self.next_id += 1;
        self.next_id.to_string()
    }

    fn emit(&mut self, event: DirectoryEvent) {
        self.subscribers
            .retain(|sender| !sender.is_closed() && sender.try_send(event.clone()).is_ok());
    }

    fn ensure_parent_dir_exists(&self, path: &VfsPath) -> StorageResult<()> {
        let Some(parent) = path.parent() else {
            return Ok(());
        };
        if parent.is_root() {
            return Ok(());
        }
        match self.entries.get(&parent) {
            Some(MemoryNode::Directory { .. }) => Ok(()),
            Some(MemoryNode::File { .. }) => Err(StorageError::NotADirectory(parent)),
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
                Some(MemoryNode::Directory { .. }) => {}
                Some(MemoryNode::File { .. }) => return Err(StorageError::NotADirectory(current)),
                None => {
                    let id = self.allocate_id();
                    self.entries
                        .insert(current.clone(), MemoryNode::Directory { id });
                }
            }
        }
        Ok(())
    }
}

/// Thread-safe, in-memory [`DirectoryBackend`] suitable for tests and ephemeral workspaces.
pub struct MemoryDirectoryBackend {
    location: StorageLocation,
    display_name: SharedString,
    state: Arc<RwLock<MemoryState>>,
}

impl MemoryDirectoryBackend {
    /// Creates an empty in-memory workspace identified by `id`.
    pub fn new(id: impl Into<String>) -> Self {
        let id = id.into();
        let location = StorageLocation::Memory { id };
        let display_name = location.default_display_name();
        Self {
            location,
            display_name,
            state: Arc::new(RwLock::new(MemoryState::default())),
        }
    }

    /// Seeds a UTF-8 or binary file synchronously (creating missing parent directories).
    pub fn seed_file(&self, path: &VfsPath, bytes: impl Into<Vec<u8>>) -> StorageResult<()> {
        if path.is_root() {
            return Err(StorageError::IsADirectory(VfsPath::root()));
        }
        let mut guard = self
            .state
            .write()
            .map_err(|_| StorageError::Io("memory storage lock poisoned".to_owned()))?;
        if let Some(parent) = path.parent() {
            guard.create_dir_recursive(&parent)?;
        }
        let id = guard.allocate_id();
        guard.entries.insert(
            path.clone(),
            MemoryNode::File {
                id,
                bytes: bytes.into(),
                revision: 1,
                read_only: false,
            },
        );
        Ok(())
    }

    /// Seeds an empty directory synchronously (creating missing parent directories).
    pub fn seed_dir(&self, path: &VfsPath) -> StorageResult<()> {
        let mut guard = self
            .state
            .write()
            .map_err(|_| StorageError::Io("memory storage lock poisoned".to_owned()))?;
        guard.create_dir_recursive(path)
    }

    /// Marks an existing file as read-only or writable for testing.
    pub fn set_read_only(&self, path: &VfsPath, read_only: bool) -> StorageResult<()> {
        let mut guard = self
            .state
            .write()
            .map_err(|_| StorageError::Io("memory storage lock poisoned".to_owned()))?;
        match guard.entries.get_mut(path) {
            Some(MemoryNode::File {
                read_only: flag, ..
            }) => {
                *flag = read_only;
                Ok(())
            }
            Some(MemoryNode::Directory { .. }) => Err(StorageError::IsADirectory(path.clone())),
            None => Err(StorageError::NotFound(path.clone())),
        }
    }
}

impl DirectoryBackend for MemoryDirectoryBackend {
    fn location(&self) -> &StorageLocation {
        &self.location
    }

    fn display_name(&self) -> SharedString {
        self.display_name.clone()
    }

    fn capabilities(&self) -> StorageCapabilities {
        StorageCapabilities::memory()
    }

    fn list_dir(&self, path: &VfsPath) -> BoxFuture<'static, StorageResult<Vec<DirEntry>>> {
        let state = Arc::clone(&self.state);
        let directory = path.clone();
        Box::pin(async move {
            let guard = state
                .read()
                .map_err(|_| StorageError::Io("memory storage lock poisoned".to_owned()))?;
            if !directory.is_root() {
                match guard.entries.get(&directory) {
                    Some(MemoryNode::Directory { .. }) => {}
                    Some(MemoryNode::File { .. }) => {
                        return Err(StorageError::NotADirectory(directory));
                    }
                    None => return Err(StorageError::NotFound(directory)),
                }
            }

            let mut children = Vec::new();
            for (entry_path, node) in &guard.entries {
                if entry_path.parent().as_ref() != Some(&directory) {
                    continue;
                }
                let Some(name) = entry_path.file_name() else {
                    continue;
                };
                let (kind, entry_id) = match node {
                    MemoryNode::Directory { id } => {
                        (EntryKind::Directory, Some(EntryId(id.clone())))
                    }
                    MemoryNode::File { id, .. } => (EntryKind::File, Some(EntryId(id.clone()))),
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
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            let guard = state
                .read()
                .map_err(|_| StorageError::Io("memory storage lock poisoned".to_owned()))?;
            let mut walked = Vec::new();
            for (entry_path, node) in &guard.entries {
                if walked.len() >= options.max_entries {
                    break;
                }
                if should_skip_walk_path(entry_path, node, options) {
                    continue;
                }
                let (kind, size) = match node {
                    MemoryNode::Directory { .. } => (EntryKind::Directory, 0),
                    MemoryNode::File { bytes, .. } => (EntryKind::File, bytes.len() as u64),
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
        let state = Arc::clone(&self.state);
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
            let guard = state
                .read()
                .map_err(|_| StorageError::Io("memory storage lock poisoned".to_owned()))?;
            match guard.entries.get(&target) {
                Some(MemoryNode::Directory { id }) => Ok(EntryMetadata {
                    kind: EntryKind::Directory,
                    size: 0,
                    read_only: false,
                    revision: None,
                    entry_id: Some(EntryId(id.clone())),
                }),
                Some(MemoryNode::File {
                    id,
                    bytes,
                    revision,
                    read_only,
                }) => Ok(EntryMetadata {
                    kind: EntryKind::File,
                    size: bytes.len() as u64,
                    read_only: *read_only,
                    revision: Some(Revision(revision.to_string())),
                    entry_id: Some(EntryId(id.clone())),
                }),
                None => Err(StorageError::NotFound(target)),
            }
        })
    }

    fn read_file(&self, path: &VfsPath) -> BoxFuture<'static, StorageResult<ReadFileResult>> {
        let state = Arc::clone(&self.state);
        let target = path.clone();
        Box::pin(async move {
            if target.is_root() {
                return Err(StorageError::IsADirectory(target));
            }
            let guard = state
                .read()
                .map_err(|_| StorageError::Io("memory storage lock poisoned".to_owned()))?;
            match guard.entries.get(&target) {
                Some(MemoryNode::File {
                    id,
                    bytes,
                    revision,
                    read_only,
                }) => Ok(ReadFileResult {
                    bytes: bytes.clone(),
                    metadata: EntryMetadata {
                        kind: EntryKind::File,
                        size: bytes.len() as u64,
                        read_only: *read_only,
                        revision: Some(Revision(revision.to_string())),
                        entry_id: Some(EntryId(id.clone())),
                    },
                }),
                Some(MemoryNode::Directory { .. }) => Err(StorageError::IsADirectory(target)),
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
        let state = Arc::clone(&self.state);
        let target = path.clone();
        Box::pin(async move {
            if target.is_root() {
                return Err(StorageError::IsADirectory(target));
            }
            let mut guard = state
                .write()
                .map_err(|_| StorageError::Io("memory storage lock poisoned".to_owned()))?;
            guard.ensure_parent_dir_exists(&target)?;

            let existing = guard.entries.get(&target).cloned();
            let is_new = existing.is_none();
            match (&existing, condition) {
                (Some(MemoryNode::Directory { .. }), _) => {
                    return Err(StorageError::IsADirectory(target));
                }
                (
                    Some(MemoryNode::File {
                        read_only: true, ..
                    }),
                    _,
                ) => {
                    return Err(StorageError::ReadOnly(target));
                }
                (Some(_), WriteCondition::CreateNew) => {
                    return Err(StorageError::AlreadyExists(target));
                }
                (
                    Some(MemoryNode::File {
                        bytes: current_bytes,
                        revision,
                        ..
                    }),
                    WriteCondition::IfRevisionMatches(expected),
                ) => {
                    let current_rev = Revision(revision.to_string());
                    if current_rev != expected {
                        return Err(StorageError::Conflict {
                            path: target,
                            current_bytes: Some(current_bytes.clone()),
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
                    Some(MemoryNode::File {
                        bytes: current_bytes,
                        revision,
                        ..
                    }),
                    WriteCondition::IfContentMatches {
                        saved_bytes,
                        dismissed_external,
                    },
                ) => {
                    if *current_bytes == bytes {
                        return Ok(WriteResult {
                            revision: Some(Revision(revision.to_string())),
                            unchanged: true,
                        });
                    }
                    if *current_bytes != saved_bytes
                        && dismissed_external.as_deref() != Some(current_bytes.as_slice())
                    {
                        return Err(StorageError::Conflict {
                            path: target,
                            current_bytes: Some(current_bytes.clone()),
                            current_revision: Some(Revision(revision.to_string())),
                        });
                    }
                }
                _ => {}
            }

            let next_revision = match existing {
                Some(MemoryNode::File { id, revision, .. }) => {
                    let updated = revision + 1;
                    guard.entries.insert(
                        target.clone(),
                        MemoryNode::File {
                            id,
                            bytes,
                            revision: updated,
                            read_only: false,
                        },
                    );
                    updated
                }
                _ => {
                    let id = guard.allocate_id();
                    guard.entries.insert(
                        target.clone(),
                        MemoryNode::File {
                            id,
                            bytes,
                            revision: 1,
                            read_only: false,
                        },
                    );
                    1
                }
            };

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
        let state = Arc::clone(&self.state);
        let target = path.clone();
        Box::pin(async move {
            if target.is_root() {
                return Ok(());
            }
            let mut guard = state
                .write()
                .map_err(|_| StorageError::Io("memory storage lock poisoned".to_owned()))?;
            if recursive {
                guard.create_dir_recursive(&target)?;
            } else {
                guard.ensure_parent_dir_exists(&target)?;
                if guard.entries.contains_key(&target) {
                    return Err(StorageError::AlreadyExists(target));
                }
                let id = guard.allocate_id();
                guard
                    .entries
                    .insert(target.clone(), MemoryNode::Directory { id });
            }
            if let Some(parent) = target.parent() {
                guard.emit(DirectoryEvent::DirectoriesChanged(vec![parent]));
            }
            Ok(())
        })
    }

    fn rename(&self, from: &VfsPath, to: &VfsPath) -> BoxFuture<'static, StorageResult<()>> {
        let state = Arc::clone(&self.state);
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
            let mut guard = state
                .write()
                .map_err(|_| StorageError::Io("memory storage lock poisoned".to_owned()))?;
            if !guard.entries.contains_key(&source) {
                return Err(StorageError::NotFound(source));
            }
            guard.ensure_parent_dir_exists(&target)?;
            if guard.entries.contains_key(&target) {
                return Err(StorageError::AlreadyExists(target));
            }

            let moved_keys: Vec<VfsPath> = guard
                .entries
                .keys()
                .filter(|path| path.is_within(&source))
                .cloned()
                .collect();
            let mut moved_entries = Vec::with_capacity(moved_keys.len());
            for old_key in moved_keys {
                if let Some(node) = guard.entries.remove(&old_key)
                    && let Some(new_key) = old_key.remap_prefix(&source, &target)
                {
                    moved_entries.push((new_key, node));
                }
            }
            for (new_key, node) in moved_entries {
                guard.entries.insert(new_key, node);
            }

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
        let state = Arc::clone(&self.state);
        let source = from.clone();
        let target = to.clone();
        Box::pin(async move {
            if source.is_root() || target.is_root() {
                return Err(StorageError::IsADirectory(VfsPath::root()));
            }
            let mut guard = state
                .write()
                .map_err(|_| StorageError::Io("memory storage lock poisoned".to_owned()))?;
            let bytes = match guard.entries.get(&source) {
                Some(MemoryNode::File { bytes, .. }) => bytes.clone(),
                Some(MemoryNode::Directory { .. }) => {
                    return Err(StorageError::IsADirectory(source));
                }
                None => return Err(StorageError::NotFound(source)),
            };
            guard.ensure_parent_dir_exists(&target)?;
            if guard.entries.contains_key(&target) {
                return Err(StorageError::AlreadyExists(target));
            }
            let id = guard.allocate_id();
            guard.entries.insert(
                target.clone(),
                MemoryNode::File {
                    id,
                    bytes,
                    revision: 1,
                    read_only: false,
                },
            );
            if let Some(parent) = target.parent() {
                guard.emit(DirectoryEvent::DirectoriesChanged(vec![parent]));
            }
            Ok(())
        })
    }

    fn delete(&self, path: &VfsPath, _mode: DeleteMode) -> BoxFuture<'static, StorageResult<()>> {
        let state = Arc::clone(&self.state);
        let target = path.clone();
        Box::pin(async move {
            if target.is_root() {
                return Err(StorageError::InvalidPath(
                    "cannot delete directory root".to_owned(),
                ));
            }
            let mut guard = state
                .write()
                .map_err(|_| StorageError::Io("memory storage lock poisoned".to_owned()))?;
            if !guard.entries.contains_key(&target) {
                return Err(StorageError::NotFound(target));
            }
            guard
                .entries
                .retain(|entry_path, _| !entry_path.is_within(&target));
            if let Some(parent) = target.parent() {
                guard.emit(DirectoryEvent::DirectoriesChanged(vec![parent]));
            }
            Ok(())
        })
    }

    fn subscribe_events(&self) -> Option<Receiver<DirectoryEvent>> {
        let (sender, receiver) = async_channel::bounded(128);
        if let Ok(mut guard) = self.state.write() {
            guard.subscribers.push(sender);
            Some(receiver)
        } else {
            None
        }
    }

    fn usage(&self) -> BoxFuture<'static, StorageResult<Option<StorageUsage>>> {
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            let guard = state
                .read()
                .map_err(|_| StorageError::Io("memory storage lock poisoned".to_owned()))?;
            let mut file_count = 0usize;
            let mut folder_count = 0usize;
            let mut used_bytes = 0usize;
            for node in guard.entries.values() {
                match node {
                    MemoryNode::Directory { .. } => folder_count += 1,
                    MemoryNode::File { bytes, .. } => {
                        file_count += 1;
                        used_bytes += bytes.len();
                    }
                }
            }
            Ok(Some(StorageUsage {
                file_count,
                folder_count,
                used_bytes,
                quota_bytes: None,
            }))
        })
    }

    fn clear_all(&self) -> BoxFuture<'static, StorageResult<()>> {
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            let mut guard = state
                .write()
                .map_err(|_| StorageError::Io("memory storage lock poisoned".to_owned()))?;
            guard.entries.clear();
            guard.emit(DirectoryEvent::FullRefreshNeeded);
            Ok(())
        })
    }
}

fn should_skip_walk_path(path: &VfsPath, node: &MemoryNode, options: WalkOptions) -> bool {
    let mut segments = path.as_str().split('/').peekable();
    while let Some(segment) = segments.next() {
        let is_last = segments.peek().is_none();
        if options.skip_hidden && segment.starts_with('.') {
            return true;
        }
        let is_directory_segment = !is_last || matches!(node, MemoryNode::Directory { .. });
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
