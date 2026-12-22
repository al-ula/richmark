//! Local OS filesystem [`DirectoryBackend`] backed by `std::fs`, permission-preserving atomic
//! writes, system trash, and `notify` directory watching.

use super::{
    BoxFuture, DeleteMode, DirEntry, DirectoryBackend, DirectoryEvent, EntryKind, EntryMetadata,
    MountError, ReadFileResult, Revision, StorageCapabilities, StorageError, StorageLocation,
    StorageResult, VfsPath, WalkEntry, WalkOptions, WriteCondition, WriteResult,
    normalize_native_path, sort_dir_entries,
};
use crate::app::files::io::{is_path_read_only, write_bytes};
use async_channel::{Receiver, Sender};
use gpui_kit::SharedString;
use notify::event::ModifyKind;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher as _};
use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

type IoJob = Box<dyn FnOnce() + Send + 'static>;

fn io_pool_sender() -> &'static Sender<IoJob> {
    static POOL: OnceLock<Sender<IoJob>> = OnceLock::new();
    POOL.get_or_init(|| {
        let (sender, receiver) = async_channel::unbounded::<IoJob>();
        for worker_index in 0..4 {
            let worker_receiver = receiver.clone();
            if let Err(error) = std::thread::Builder::new()
                .name(format!("richmark-fs-{worker_index}"))
                .spawn(move || {
                    while let Ok(job) = worker_receiver.recv_blocking() {
                        job();
                    }
                })
            {
                eprintln!("richmark: failed to spawn filesystem worker {worker_index}: {error}");
            }
        }
        sender
    })
}

fn spawn_io<T: Send + 'static>(
    work: impl FnOnce() -> StorageResult<T> + Send + 'static,
) -> BoxFuture<'static, StorageResult<T>> {
    let (sender, receiver) = async_channel::bounded(1);
    let send_result = io_pool_sender().try_send(Box::new(move || {
        let output = work();
        if let Err(error) = sender.send_blocking(output) {
            eprintln!("richmark: filesystem worker result dropped: {error}");
        }
    }));
    if let Err(error) = send_result {
        return Box::pin(async move {
            Err(StorageError::Io(format!(
                "filesystem worker queue unavailable: {error}"
            )))
        });
    }
    Box::pin(async move {
        receiver
            .recv()
            .await
            .unwrap_or_else(|_| Err(StorageError::Io("filesystem worker cancelled".to_owned())))
    })
}

struct NativeWatcherState {
    watcher: RecommendedWatcher,
    watched_dirs: HashSet<PathBuf>,
    event_receiver: Option<Receiver<DirectoryEvent>>,
}

/// Native desktop [`DirectoryBackend`] rooted at a canonical OS directory path.
pub struct NativeDirectoryBackend {
    root: PathBuf,
    location: StorageLocation,
    display_name: SharedString,
    watcher: Arc<Mutex<Option<NativeWatcherState>>>,
}

impl NativeDirectoryBackend {
    /// Opens `root` as a native directory backend, canonicalizing and validating that it is a
    /// readable directory.
    pub fn open(root: PathBuf) -> Result<Self, MountError> {
        let canonical_root = std::fs::canonicalize(&root).map_err(|error| match error.kind() {
            ErrorKind::NotFound => MountError::NotFound(root.display().to_string()),
            ErrorKind::PermissionDenied => MountError::PermissionDenied(root.display().to_string()),
            _ => MountError::Io(format!("{}: {error}", root.display())),
        })?;

        if !canonical_root.is_dir() {
            return Err(MountError::NotADirectory(
                canonical_root.display().to_string(),
            ));
        }

        // Verify the directory can be listed before accepting the mount.
        std::fs::read_dir(&canonical_root).map_err(|error| match error.kind() {
            ErrorKind::PermissionDenied => {
                MountError::PermissionDenied(canonical_root.display().to_string())
            }
            _ => MountError::Io(format!("{}: {error}", canonical_root.display())),
        })?;

        let location = StorageLocation::Native {
            path: canonical_root.clone(),
        };
        let display_name = location.default_display_name();

        let watcher_state = match create_native_watcher(canonical_root.clone()) {
            Ok((mut state, receiver)) => {
                sync_watcher_dirs(&mut state, &canonical_root, &[VfsPath::root()]);
                state.event_receiver = Some(receiver);
                Some(state)
            }
            Err(error) => {
                eprintln!(
                    "richmark: failed to start native directory watcher for {}: {error}",
                    canonical_root.display()
                );
                None
            }
        };

        Ok(Self {
            root: canonical_root,
            location,
            display_name,
            watcher: Arc::new(Mutex::new(watcher_state)),
        })
    }

    /// Returns the canonical OS root path.
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn resolve_os_path(&self, path: &VfsPath) -> PathBuf {
        resolve_path_in_root(&self.root, path)
    }
}

impl DirectoryBackend for NativeDirectoryBackend {
    fn location(&self) -> &StorageLocation {
        &self.location
    }

    fn display_name(&self) -> SharedString {
        self.display_name.clone()
    }

    fn capabilities(&self) -> StorageCapabilities {
        StorageCapabilities::native()
    }

    fn native_path(&self, path: &VfsPath) -> Option<PathBuf> {
        Some(self.resolve_os_path(path))
    }

    fn list_dir(&self, path: &VfsPath) -> BoxFuture<'static, StorageResult<Vec<DirEntry>>> {
        let root = self.root.clone();
        let dir_path = path.clone();
        spawn_io(move || read_dir_entries(&root, &dir_path))
    }

    fn walk_entries(
        &self,
        options: WalkOptions,
    ) -> BoxFuture<'static, StorageResult<Vec<WalkEntry>>> {
        let root = self.root.clone();
        spawn_io(move || walk_native_entries(&root, options))
    }

    fn stat(&self, path: &VfsPath) -> BoxFuture<'static, StorageResult<EntryMetadata>> {
        let root = self.root.clone();
        let target = path.clone();
        spawn_io(move || {
            let os_path = resolve_path_in_root(&root, &target);
            let metadata =
                std::fs::metadata(&os_path).map_err(|error| map_io_error(&target, error))?;
            if metadata.is_dir() {
                Ok(EntryMetadata {
                    kind: EntryKind::Directory,
                    size: 0,
                    read_only: false,
                    revision: None,
                    entry_id: None,
                })
            } else {
                Ok(EntryMetadata {
                    kind: EntryKind::File,
                    size: metadata.len(),
                    read_only: is_path_read_only(&os_path),
                    revision: None,
                    entry_id: None,
                })
            }
        })
    }

    fn read_file(&self, path: &VfsPath) -> BoxFuture<'static, StorageResult<ReadFileResult>> {
        let root = self.root.clone();
        let target = path.clone();
        spawn_io(move || {
            if target.is_root() {
                return Err(StorageError::IsADirectory(target));
            }
            let os_path = resolve_path_in_root(&root, &target);
            let metadata =
                std::fs::metadata(&os_path).map_err(|error| map_io_error(&target, error))?;
            if metadata.is_dir() {
                return Err(StorageError::IsADirectory(target));
            }
            let bytes = std::fs::read(&os_path).map_err(|error| map_io_error(&target, error))?;
            let revision = Some(content_revision(&bytes));
            let read_only = is_path_read_only(&os_path);
            let size = bytes.len() as u64;
            Ok(ReadFileResult {
                bytes,
                metadata: EntryMetadata {
                    kind: EntryKind::File,
                    size,
                    read_only,
                    revision,
                    entry_id: None,
                },
            })
        })
    }

    fn write_file(
        &self,
        path: &VfsPath,
        bytes: Vec<u8>,
        condition: WriteCondition,
    ) -> BoxFuture<'static, StorageResult<WriteResult>> {
        let root = self.root.clone();
        let target = path.clone();
        spawn_io(move || {
            if target.is_root() {
                return Err(StorageError::IsADirectory(target));
            }
            let os_path = resolve_path_in_root(&root, &target);
            match condition {
                WriteCondition::CreateNew => {
                    let mut file = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&os_path)
                        .map_err(|error| map_io_error(&target, error))?;
                    file.write_all(&bytes)
                        .map_err(|error| map_io_error(&target, error))?;
                    file.sync_all()
                        .map_err(|error| map_io_error(&target, error))?;
                    Ok(WriteResult {
                        revision: Some(content_revision(&bytes)),
                        unchanged: false,
                    })
                }
                WriteCondition::IfRevisionMatches(expected_revision) => {
                    match std::fs::read(&os_path) {
                        Ok(current_bytes) => {
                            let current_rev = content_revision(&current_bytes);
                            if current_rev != expected_revision {
                                return Err(StorageError::Conflict {
                                    path: target,
                                    current_bytes: Some(current_bytes),
                                    current_revision: Some(current_rev),
                                });
                            }
                        }
                        Err(error) if error.kind() == ErrorKind::NotFound => {
                            return Err(StorageError::Conflict {
                                path: target,
                                current_bytes: None,
                                current_revision: None,
                            });
                        }
                        Err(error) => return Err(map_io_error(&target, error)),
                    }
                    write_bytes(&os_path, &bytes).map_err(|error| map_io_error(&target, error))?;
                    Ok(WriteResult {
                        revision: Some(content_revision(&bytes)),
                        unchanged: false,
                    })
                }
                WriteCondition::IfContentMatches {
                    saved_bytes,
                    dismissed_external,
                } => {
                    match std::fs::read(&os_path) {
                        Ok(disk_bytes) if disk_bytes == bytes => {
                            return Ok(WriteResult {
                                revision: Some(content_revision(&disk_bytes)),
                                unchanged: true,
                            });
                        }
                        Ok(disk_bytes)
                            if disk_bytes != saved_bytes
                                && dismissed_external.as_deref() != Some(disk_bytes.as_slice()) =>
                        {
                            let rev = content_revision(&disk_bytes);
                            return Err(StorageError::Conflict {
                                path: target,
                                current_bytes: Some(disk_bytes),
                                current_revision: Some(rev),
                            });
                        }
                        Ok(_) => {}
                        Err(error) if error.kind() == ErrorKind::NotFound => {}
                        Err(error) => return Err(map_io_error(&target, error)),
                    }
                    write_bytes(&os_path, &bytes).map_err(|error| map_io_error(&target, error))?;
                    Ok(WriteResult {
                        revision: Some(content_revision(&bytes)),
                        unchanged: false,
                    })
                }
                WriteCondition::Unconditional => {
                    write_bytes(&os_path, &bytes).map_err(|error| map_io_error(&target, error))?;
                    Ok(WriteResult {
                        revision: Some(content_revision(&bytes)),
                        unchanged: false,
                    })
                }
            }
        })
    }

    fn create_dir(&self, path: &VfsPath, recursive: bool) -> BoxFuture<'static, StorageResult<()>> {
        let root = self.root.clone();
        let target = path.clone();
        spawn_io(move || {
            if target.is_root() {
                return Ok(());
            }
            let os_path = resolve_path_in_root(&root, &target);
            let result = if recursive {
                std::fs::create_dir_all(&os_path)
            } else {
                std::fs::create_dir(&os_path)
            };
            result.map_err(|error| map_io_error(&target, error))
        })
    }

    fn rename(&self, from: &VfsPath, to: &VfsPath) -> BoxFuture<'static, StorageResult<()>> {
        let root = self.root.clone();
        let source = from.clone();
        let target = to.clone();
        spawn_io(move || {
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
            let source_os = resolve_path_in_root(&root, &source);
            let target_os = resolve_path_in_root(&root, &target);
            if !source_os.exists() {
                return Err(StorageError::NotFound(source));
            }
            let source_norm = normalize_native_path(&source_os);
            if target_os.exists() && normalize_native_path(&target_os) != source_norm {
                return Err(StorageError::AlreadyExists(target));
            }
            std::fs::rename(&source_os, &target_os).map_err(|error| map_io_error(&source, error))
        })
    }

    fn copy_file(&self, from: &VfsPath, to: &VfsPath) -> BoxFuture<'static, StorageResult<()>> {
        let root = self.root.clone();
        let source = from.clone();
        let target = to.clone();
        spawn_io(move || {
            if source.is_root() || target.is_root() {
                return Err(StorageError::IsADirectory(VfsPath::root()));
            }
            let source_os = resolve_path_in_root(&root, &source);
            let target_os = resolve_path_in_root(&root, &target);
            let metadata =
                std::fs::metadata(&source_os).map_err(|error| map_io_error(&source, error))?;
            if metadata.is_dir() {
                return Err(StorageError::IsADirectory(source));
            }
            if target_os.exists() {
                return Err(StorageError::AlreadyExists(target));
            }
            std::fs::copy(&source_os, &target_os)
                .map(|_| ())
                .map_err(|error| map_io_error(&target, error))
        })
    }

    fn delete(&self, path: &VfsPath, mode: DeleteMode) -> BoxFuture<'static, StorageResult<()>> {
        let root = self.root.clone();
        let target = path.clone();
        spawn_io(move || {
            if target.is_root() {
                return Err(StorageError::InvalidPath(
                    "cannot delete directory root".to_owned(),
                ));
            }
            let os_path = resolve_path_in_root(&root, &target);
            if !os_path.exists() && os_path.symlink_metadata().is_err() {
                return Err(StorageError::NotFound(target));
            }
            match mode {
                DeleteMode::Trash => trash::delete(&os_path)
                    .map_err(|error| StorageError::Io(format!("trash failed: {error}"))),
                DeleteMode::Permanent => if os_path.is_dir() {
                    std::fs::remove_dir_all(&os_path)
                } else {
                    std::fs::remove_file(&os_path)
                }
                .map_err(|error| map_io_error(&target, error)),
            }
        })
    }

    fn sync_watched_dirs(&self, dirs: &[VfsPath]) -> BoxFuture<'static, StorageResult<()>> {
        let watcher = Arc::clone(&self.watcher);
        let root = self.root.clone();
        let desired = dirs.to_vec();
        spawn_io(move || {
            if let Ok(mut guard) = watcher.lock()
                && let Some(state) = guard.as_mut()
            {
                sync_watcher_dirs(state, &root, &desired);
            }
            Ok(())
        })
    }

    fn subscribe_events(&self) -> Option<Receiver<DirectoryEvent>> {
        let mut guard = self.watcher.lock().ok()?;
        guard.as_mut()?.event_receiver.take()
    }
}

fn resolve_path_in_root(root: &Path, path: &VfsPath) -> PathBuf {
    if path.is_root() {
        root.to_path_buf()
    } else {
        root.join(path.to_native_relative())
    }
}

fn read_dir_entries(root: &Path, dir_path: &VfsPath) -> StorageResult<Vec<DirEntry>> {
    let os_dir = resolve_path_in_root(root, dir_path);
    let read_dir = std::fs::read_dir(&os_dir).map_err(|error| map_io_error(dir_path, error))?;

    let mut entries = Vec::new();
    for entry_result in read_dir {
        let entry = match entry_result {
            Ok(entry) => entry,
            Err(error) => {
                eprintln!(
                    "richmark: failed to read entry in {}: {error}",
                    os_dir.display()
                );
                continue;
            }
        };
        let os_path = entry.path();
        let name_string = entry.file_name().to_string_lossy().into_owned();
        let Ok(entry_vfs) = dir_path.join_segment(&name_string) else {
            continue;
        };
        let is_hidden = name_string.starts_with('.');
        let is_directory = match entry.file_type() {
            Ok(file_type) if file_type.is_symlink() => os_path.is_dir(),
            Ok(file_type) => file_type.is_dir(),
            Err(_) => os_path.is_dir(),
        };
        let kind = if is_directory {
            EntryKind::Directory
        } else {
            EntryKind::File
        };
        entries.push(DirEntry {
            path: entry_vfs,
            name: SharedString::from(name_string),
            kind,
            is_hidden,
            entry_id: None,
        });
    }

    sort_dir_entries(&mut entries);
    Ok(entries)
}

fn walk_native_entries(root: &Path, options: WalkOptions) -> StorageResult<Vec<WalkEntry>> {
    let mut entries = Vec::new();
    let mut stack = vec![(VfsPath::root(), root.to_path_buf())];

    while let Some((dir_vfs, dir_os)) = stack.pop() {
        if entries.len() >= options.max_entries {
            break;
        }
        let read_dir = match std::fs::read_dir(&dir_os) {
            Ok(iter) => iter,
            Err(error) => {
                eprintln!(
                    "richmark: failed to scan directory {}: {error}",
                    dir_os.display()
                );
                continue;
            }
        };

        let mut subdirs = Vec::new();
        for entry_result in read_dir {
            if entries.len() >= options.max_entries {
                break;
            }
            let Ok(entry) = entry_result else {
                continue;
            };
            let file_name = entry.file_name();
            let name = file_name.to_string_lossy();
            if options.skip_hidden && name.starts_with('.') {
                continue;
            }
            let Ok(entry_vfs) = dir_vfs.join_segment(&name) else {
                continue;
            };
            let os_path = entry.path();
            let is_dir = entry
                .file_type()
                .map(|kind| kind.is_dir() && !kind.is_symlink())
                .unwrap_or(false);
            if is_dir {
                if !options
                    .skip_dir_names
                    .iter()
                    .any(|skipped| name.eq_ignore_ascii_case(skipped))
                {
                    entries.push(WalkEntry {
                        path: entry_vfs.clone(),
                        kind: EntryKind::Directory,
                        size: 0,
                    });
                    subdirs.push((entry_vfs, os_path));
                }
            } else {
                let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
                entries.push(WalkEntry {
                    path: entry_vfs,
                    kind: EntryKind::File,
                    size,
                });
            }
        }
        stack.extend(subdirs);
    }

    Ok(entries)
}

fn content_revision(bytes: &[u8]) -> Revision {
    // Deterministic FNV-1a 64-bit hash paired with length avoids filesystem mtime granularity bugs.
    let mut hash: u64 = 0xcbf29ce484222325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    Revision(format!("{:016x}-{}", hash, bytes.len()))
}

fn map_io_error(path: &VfsPath, error: std::io::Error) -> StorageError {
    match error.kind() {
        ErrorKind::NotFound => StorageError::NotFound(path.clone()),
        ErrorKind::AlreadyExists => StorageError::AlreadyExists(path.clone()),
        ErrorKind::PermissionDenied => {
            StorageError::PermissionDenied(format!("{}: {error}", path.display_or_root()))
        }
        ErrorKind::NotADirectory => StorageError::NotADirectory(path.clone()),
        ErrorKind::IsADirectory => StorageError::IsADirectory(path.clone()),
        _ => StorageError::Io(format!("{}: {error}", path.display_or_root())),
    }
}

fn create_native_watcher(
    root: PathBuf,
) -> notify::Result<(NativeWatcherState, Receiver<DirectoryEvent>)> {
    let (sender, receiver) = async_channel::bounded(256);
    let watcher_root = root.clone();
    let watcher = notify::recommended_watcher(move |event_result: notify::Result<Event>| {
        let Ok(event) = event_result else {
            if let Err(error) = event_result {
                eprintln!("richmark: native directory watcher error: {error}");
            }
            return;
        };
        if event.paths.is_empty() {
            return;
        }

        let is_structural = matches!(
            event.kind,
            EventKind::Create(_)
                | EventKind::Remove(_)
                | EventKind::Modify(ModifyKind::Name(_))
                | EventKind::Any
                | EventKind::Other
        );
        let is_content = matches!(
            event.kind,
            EventKind::Modify(_) | EventKind::Create(_) | EventKind::Any | EventKind::Other
        );

        let mut changed_dirs = Vec::new();
        let mut changed_files = Vec::new();
        for raw_path in &event.paths {
            let normalized = normalize_native_path(raw_path);
            let Ok(relative) = normalized.strip_prefix(&watcher_root) else {
                continue;
            };
            let Ok(vfs_path) = VfsPath::from_relative_os_path(relative) else {
                continue;
            };
            if is_structural {
                if vfs_path.is_root() {
                    changed_dirs.push(VfsPath::root());
                } else {
                    if let Some(parent) = vfs_path.parent()
                        && !changed_dirs.contains(&parent)
                    {
                        changed_dirs.push(parent);
                    }
                    if normalized.is_dir() && !changed_dirs.contains(&vfs_path) {
                        changed_dirs.push(vfs_path.clone());
                    }
                }
            }
            if is_content && !vfs_path.is_root() && !changed_files.contains(&vfs_path) {
                changed_files.push(vfs_path);
            }
        }

        if !changed_dirs.is_empty()
            && let Err(async_channel::TrySendError::Full(_)) =
                sender.try_send(DirectoryEvent::DirectoriesChanged(changed_dirs))
        {
            eprintln!("richmark: directory watcher event channel full; dropping dir update");
        }
        if !changed_files.is_empty()
            && let Err(async_channel::TrySendError::Full(_)) =
                sender.try_send(DirectoryEvent::FilesChanged(changed_files))
        {
            eprintln!("richmark: directory watcher event channel full; dropping file update");
        }
    })?;

    Ok((
        NativeWatcherState {
            watcher,
            watched_dirs: HashSet::new(),
            event_receiver: None,
        },
        receiver,
    ))
}

fn sync_watcher_dirs(state: &mut NativeWatcherState, root: &Path, desired_vfs: &[VfsPath]) {
    let desired_set: HashSet<PathBuf> = desired_vfs
        .iter()
        .map(|vfs| resolve_path_in_root(root, vfs))
        .collect();

    let to_remove: Vec<PathBuf> = state
        .watched_dirs
        .difference(&desired_set)
        .cloned()
        .collect();
    for dir in to_remove {
        state.watched_dirs.remove(&dir);
        if let Err(error) = state.watcher.unwatch(&dir) {
            eprintln!(
                "richmark: failed to unwatch directory {}: {error}",
                dir.display()
            );
        }
    }

    let to_add: Vec<PathBuf> = desired_set
        .difference(&state.watched_dirs)
        .cloned()
        .collect();
    for dir in to_add {
        match state.watcher.watch(&dir, RecursiveMode::NonRecursive) {
            Ok(()) => {
                state.watched_dirs.insert(dir);
            }
            Err(error) => {
                eprintln!(
                    "richmark: failed to watch directory {}: {error}",
                    dir.display()
                );
            }
        }
    }
}
