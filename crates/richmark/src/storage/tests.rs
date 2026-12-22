//! Shared conformance tests for [`DirectoryBackend`] implementations, [`VfsPath`],
//! and [`DocumentLocation`].

use super::{
    DeleteMode, DirectoryBackend, DocumentLocation, EntryKind, MemoryDirectoryBackend,
    StorageError, StorageLocation, StorageRegistry, VfsPath, WalkOptions, WriteCondition,
    validate_entry_name,
};
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

/// Polls a future to completion using a busy-yield loop (for async backends backed by local
/// threads or immediate futures in unit tests).
pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
    let mut context = Context::from_waker(Waker::noop());
    let mut future = std::pin::pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => return output,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

/// Exercises the full [`DirectoryBackend`] contract against any backend instance.
pub(crate) fn assert_backend_conformance(backend: &dyn DirectoryBackend, delete_mode: DeleteMode) {
    let notes_dir = VfsPath::parse("notes").expect("valid dir path");
    let nested_dir = VfsPath::parse("notes/sub").expect("valid nested dir path");
    let intro_file = VfsPath::parse("notes/intro.md").expect("valid file path");
    let nested_file = VfsPath::parse("notes/sub/deep.md").expect("valid nested file path");
    let root_file = VfsPath::parse("readme.md").expect("valid root file path");
    let binary_file = VfsPath::parse("notes/pixel.png").expect("valid binary path");

    block_on(backend.create_dir(&notes_dir, false)).expect("create notes dir");
    assert!(matches!(
        block_on(backend.create_dir(&notes_dir, false)),
        Err(StorageError::AlreadyExists(_))
    ));
    block_on(backend.create_dir(&nested_dir, true)).expect("create nested dir");

    let write_intro = block_on(backend.write_file(
        &intro_file,
        b"# Intro\n".to_vec(),
        WriteCondition::CreateNew,
    ))
    .expect("create intro.md");
    assert!(!write_intro.unchanged);
    assert!(matches!(
        block_on(backend.write_file(&intro_file, b"dup".to_vec(), WriteCondition::CreateNew)),
        Err(StorageError::AlreadyExists(_))
    ));

    block_on(backend.write_file(
        &nested_file,
        b"deep note".to_vec(),
        WriteCondition::Unconditional,
    ))
    .expect("write deep.md");
    block_on(backend.write_file(
        &root_file,
        b"root readme".to_vec(),
        WriteCondition::Unconditional,
    ))
    .expect("write readme.md");

    let png_bytes = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0xFF];
    block_on(backend.write_file(
        &binary_file,
        png_bytes.clone(),
        WriteCondition::Unconditional,
    ))
    .expect("write binary image");
    let read_binary = block_on(backend.read_file(&binary_file)).expect("read binary image");
    assert_eq!(read_binary.bytes, png_bytes);

    // Root listing sorts directories before files.
    let root_entries = block_on(backend.list_dir(&VfsPath::root())).expect("list root");
    assert_eq!(root_entries.len(), 2);
    assert_eq!(root_entries[0].kind, EntryKind::Directory);
    assert_eq!(root_entries[0].path, notes_dir);
    assert_eq!(root_entries[1].kind, EntryKind::File);
    assert_eq!(root_entries[1].path, root_file);

    // Content-based conflict detection.
    let conflict = block_on(backend.write_file(
        &intro_file,
        b"# Local Edit\n".to_vec(),
        WriteCondition::IfContentMatches {
            saved_bytes: b"# Stale Baseline\n".to_vec(),
            dismissed_external: None,
        },
    ));
    assert!(matches!(conflict, Err(StorageError::Conflict { .. })));

    let unchanged = block_on(backend.write_file(
        &intro_file,
        b"# Intro\n".to_vec(),
        WriteCondition::IfContentMatches {
            saved_bytes: b"# Intro\n".to_vec(),
            dismissed_external: None,
        },
    ))
    .expect("unchanged save");
    assert!(unchanged.unchanged);

    // Revision-based conflict check when backend emits revisions.
    let read_intro = block_on(backend.read_file(&intro_file)).expect("read intro");
    if let Some(revision) = read_intro.metadata.revision {
        let updated = block_on(backend.write_file(
            &intro_file,
            b"# Intro v2\n".to_vec(),
            WriteCondition::IfRevisionMatches(revision.clone()),
        ))
        .expect("revision-matched write");
        assert!(!updated.unchanged);

        let stale = block_on(backend.write_file(
            &intro_file,
            b"# Intro v3\n".to_vec(),
            WriteCondition::IfRevisionMatches(revision),
        ));
        assert!(matches!(stale, Err(StorageError::Conflict { .. })));
    }

    // Copy file.
    let copied_file = VfsPath::parse("notes/intro copy.md").expect("valid copy path");
    block_on(backend.copy_file(&intro_file, &copied_file)).expect("copy file");
    let copied = block_on(backend.read_file(&copied_file)).expect("read copied file");
    assert_eq!(
        copied.bytes,
        block_on(backend.read_file(&intro_file)).unwrap().bytes
    );

    // Cross-folder move of a single file.
    let moved_copy = VfsPath::parse("notes/sub/intro copy.md").expect("valid move path");
    block_on(backend.rename(&copied_file, &moved_copy)).expect("move copied file");
    assert!(matches!(
        block_on(backend.stat(&copied_file)),
        Err(StorageError::NotFound(_))
    ));
    assert_eq!(
        block_on(backend.stat(&moved_copy))
            .expect("stat moved file")
            .kind,
        EntryKind::File
    );

    // Folder rename preserves nested children and rejects moving inside itself.
    let self_move = VfsPath::parse("notes/sub/nested").expect("valid self move target");
    assert!(matches!(
        block_on(backend.rename(&notes_dir, &self_move)),
        Err(StorageError::InvalidPath(_))
    ));
    let chapters_dir = VfsPath::parse("chapters").expect("valid renamed dir");
    block_on(backend.rename(&notes_dir, &chapters_dir)).expect("rename notes -> chapters");
    let moved_deep = VfsPath::parse("chapters/sub/deep.md").expect("valid moved deep path");
    assert_eq!(
        block_on(backend.read_file(&moved_deep))
            .expect("read moved deep file")
            .bytes,
        b"deep note"
    );

    // Walk skips hidden and excluded directories.
    let skipped_dir = VfsPath::parse("node_modules").expect("valid skipped dir");
    let skipped_file = VfsPath::parse("node_modules/pkg.md").expect("valid skipped file");
    let hidden_file = VfsPath::parse(".secret.md").expect("valid hidden file");
    block_on(backend.create_dir(&skipped_dir, false)).expect("create skipped dir");
    block_on(backend.write_file(
        &skipped_file,
        b"ignored".to_vec(),
        WriteCondition::Unconditional,
    ))
    .expect("write skipped file");
    block_on(backend.write_file(
        &hidden_file,
        b"hidden".to_vec(),
        WriteCondition::Unconditional,
    ))
    .expect("write hidden file");

    let walked = block_on(backend.walk_entries(WalkOptions {
        skip_hidden: true,
        skip_dir_names: &["node_modules", "target"],
        max_entries: 100,
    }))
    .expect("walk entries");
    assert!(walked.iter().any(|entry| entry.path == moved_deep));
    assert!(walked.iter().any(|entry| entry.path == root_file));
    assert!(!walked.iter().any(|entry| entry.path == skipped_file));
    assert!(!walked.iter().any(|entry| entry.path == hidden_file));

    // Delete file and directory recursively.
    block_on(backend.delete(&root_file, delete_mode)).expect("delete root file");
    assert!(matches!(
        block_on(backend.stat(&root_file)),
        Err(StorageError::NotFound(_))
    ));
    block_on(backend.delete(&chapters_dir, delete_mode)).expect("delete chapters dir");
    assert!(matches!(
        block_on(backend.stat(&moved_deep)),
        Err(StorageError::NotFound(_))
    ));
}

#[test]
fn memory_backend_passes_conformance_suite() {
    let backend = MemoryDirectoryBackend::new("test-memory");
    assert_backend_conformance(&backend, DeleteMode::Permanent);
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn native_backend_passes_conformance_suite() {
    let temp = tempfile::tempdir().expect("create temp dir");
    let backend =
        super::NativeDirectoryBackend::open(temp.path().to_path_buf()).expect("open native dir");
    assert_backend_conformance(&backend, DeleteMode::Permanent);
}

#[derive(Clone, Default)]
struct MockKeyValueStorage {
    inner: Arc<std::sync::Mutex<MockKvState>>,
}

#[derive(Default)]
struct MockKvState {
    map: std::collections::BTreeMap<String, String>,
    quota_bytes: Option<usize>,
}

impl MockKeyValueStorage {
    fn with_quota(quota_bytes: usize) -> Self {
        Self {
            inner: Arc::new(std::sync::Mutex::new(MockKvState {
                map: std::collections::BTreeMap::new(),
                quota_bytes: Some(quota_bytes),
            })),
        }
    }
}

impl super::web_storage::KeyValueStorage for MockKeyValueStorage {
    fn get_item(&self, key: &str) -> Result<Option<String>, super::web_storage::KeyValueError> {
        Ok(self.inner.lock().unwrap().map.get(key).cloned())
    }

    fn set_item(&self, key: &str, value: &str) -> Result<(), super::web_storage::KeyValueError> {
        let mut guard = self.inner.lock().unwrap();
        if let Some(limit) = guard.quota_bytes {
            let current: usize = guard
                .map
                .iter()
                .filter(|(existing, _)| existing.as_str() != key)
                .map(|(k, v)| k.len() + v.len())
                .sum();
            if current + key.len() + value.len() > limit {
                return Err(super::web_storage::KeyValueError::QuotaExceeded);
            }
        }
        guard.map.insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    fn remove_item(&self, key: &str) -> Result<(), super::web_storage::KeyValueError> {
        self.inner.lock().unwrap().map.remove(key);
        Ok(())
    }

    fn keys(&self) -> Result<Vec<String>, super::web_storage::KeyValueError> {
        Ok(self.inner.lock().unwrap().map.keys().cloned().collect())
    }
}

#[test]
fn web_storage_backend_passes_conformance_quota_and_cross_tab_sync() {
    use super::DirectoryEvent;
    use super::web_storage::{VFS_BLOB_PREFIX, WebStorageBackend};

    let kv = MockKeyValueStorage::default();
    let backend = WebStorageBackend::new(kv.clone(), Some(5 * 1024 * 1024)).expect("init vfs");
    assert_backend_conformance(&backend, DeleteMode::Permanent);

    // O(1) folder rename keeps blob keys untouched.
    let dir = VfsPath::parse("drafts").unwrap();
    let file = VfsPath::parse("drafts/post.md").unwrap();
    block_on(backend.create_dir(&dir, false)).unwrap();
    block_on(backend.write_file(&file, b"hello".to_vec(), WriteCondition::CreateNew)).unwrap();
    let blobs_before: Vec<String> = super::web_storage::KeyValueStorage::keys(&kv)
        .unwrap()
        .into_iter()
        .filter(|key| key.starts_with(VFS_BLOB_PREFIX))
        .collect();
    let renamed_dir = VfsPath::parse("published").unwrap();
    block_on(backend.rename(&dir, &renamed_dir)).unwrap();
    let blobs_after: Vec<String> = super::web_storage::KeyValueStorage::keys(&kv)
        .unwrap()
        .into_iter()
        .filter(|key| key.starts_with(VFS_BLOB_PREFIX))
        .collect();
    assert_eq!(blobs_before, blobs_after);

    // Cross-tab watcher detects updates from another tab sharing the same backing store.
    let tab_two = WebStorageBackend::new(kv.clone(), Some(5 * 1024 * 1024)).expect("init tab 2");
    let events = tab_two.subscribe_events().expect("subscribe");
    let moved_file = VfsPath::parse("published/post.md").unwrap();
    block_on(backend.write_file(
        &moved_file,
        b"updated from tab 1".to_vec(),
        WriteCondition::Unconditional,
    ))
    .unwrap();
    tab_two.notify_external_storage_change();
    let first_event = events.try_recv().expect("files changed event");
    assert_eq!(
        first_event,
        DirectoryEvent::FilesChanged(vec![moved_file.clone()])
    );
    let second_event = events.try_recv().expect("full refresh event");
    assert_eq!(second_event, DirectoryEvent::FullRefreshNeeded);

    // QuotaExceeded rolls back without corrupting previously saved data.
    let small_kv = MockKeyValueStorage::with_quota(400);
    let limited = WebStorageBackend::new(small_kv, Some(400)).expect("init limited");
    let note = VfsPath::parse("small.md").unwrap();
    block_on(limited.write_file(&note, b"ok".to_vec(), WriteCondition::CreateNew)).unwrap();
    let overflow =
        block_on(limited.write_file(&note, vec![b'x'; 500], WriteCondition::Unconditional));
    assert!(matches!(overflow, Err(StorageError::QuotaExceeded)));
    assert_eq!(block_on(limited.read_file(&note)).unwrap().bytes, b"ok");

    // Clear all removes all entries cleanly.
    block_on(limited.clear_all()).unwrap();
    assert!(
        block_on(limited.list_dir(&VfsPath::root()))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn registry_mounts_and_reuses_memory_workspaces() {
    let registry = StorageRegistry::new();
    let backend = Arc::new(MemoryDirectoryBackend::new("scratch"));
    let note_path = VfsPath::parse("hello.md").expect("valid path");
    backend
        .seed_file(&note_path, b"hi".to_vec())
        .expect("seed file");
    registry.register_memory(backend);

    let mounted = block_on(registry.open(StorageLocation::Memory {
        id: "scratch".to_owned(),
    }))
    .expect("mount memory workspace");
    let loaded = block_on(mounted.read_file(&note_path)).expect("read seeded file");
    assert_eq!(loaded.bytes, b"hi");
}

#[test]
fn bound_registry_only_resolves_the_supplied_root() {
    let backend: Arc<dyn DirectoryBackend> = Arc::new(MemoryDirectoryBackend::new("book"));
    let registry = StorageRegistry::bound(Arc::clone(&backend));

    let mounted = block_on(registry.open(backend.location().clone())).expect("bound mount");
    assert!(Arc::ptr_eq(&backend, &mounted));
    assert!(block_on(registry.open(StorageLocation::WebStorage)).is_err());
    assert!(
        block_on(registry.open(StorageLocation::Memory {
            id: "other".to_owned()
        }))
        .is_err()
    );
}

#[test]
fn vfs_path_validation_prefix_and_relative_resolution() {
    assert!(VfsPath::parse("").expect("root").is_root());
    assert!(VfsPath::parse("/abs").is_err());
    assert!(VfsPath::parse("a/").is_err());
    assert!(VfsPath::parse("a//b").is_err());
    assert!(VfsPath::parse("a/../b").is_err());
    assert!(VfsPath::parse("a\\b").is_err());
    assert_eq!(
        VfsPath::parse_user_input("  /chapters/intro.md/  ")
            .expect("user input")
            .as_str(),
        "chapters/intro.md"
    );

    let notes = VfsPath::parse("notes").unwrap();
    let notes2 = VfsPath::parse("notes2/a.md").unwrap();
    let child = VfsPath::parse("notes/sub/a.md").unwrap();
    assert!(!notes2.is_within(&notes));
    assert!(child.is_strict_descendant_of(&notes));
    assert_eq!(
        child
            .remap_prefix(&notes, &VfsPath::parse("archive").unwrap())
            .unwrap()
            .as_str(),
        "archive/sub/a.md"
    );

    assert_eq!(
        child
            .resolve_relative_link("../../assets/diagram.png")
            .unwrap()
            .as_str(),
        "assets/diagram.png"
    );
    assert!(child.resolve_relative_link("../../../escape.png").is_none());

    assert!(validate_entry_name("").is_err());
    assert!(validate_entry_name("..").is_err());
    assert!(validate_entry_name("a/b").is_err());
    assert_eq!(validate_entry_name("  intro.md  "), Ok("intro.md"));
}

#[test]
fn document_location_relative_and_remap_semantics() {
    let storage = StorageLocation::Native {
        path: PathBuf::from("/workspace/book"),
    };
    let standalone = DocumentLocation::standalone_native(PathBuf::from("/workspace/book/a/b.md"));
    let rel = standalone
        .relative_to(&storage)
        .expect("standalone inside native root");
    assert_eq!(rel.as_str(), "a/b.md");

    let entry = DocumentLocation::entry(storage.clone(), rel);
    assert!(entry.same_document(&standalone));

    let remapped = standalone
        .remap_renamed(
            &storage,
            &VfsPath::parse("a").unwrap(),
            &VfsPath::parse("chapters").unwrap(),
        )
        .expect("remap standalone");
    assert_eq!(
        remapped,
        DocumentLocation::standalone_native(PathBuf::from("/workspace/book/chapters/b.md"))
    );

    let web_entry = DocumentLocation::entry(
        StorageLocation::WebStorage,
        VfsPath::parse("notes/day1.md").unwrap(),
    );
    assert!(web_entry.native_path().is_none());
    assert_eq!(
        web_entry
            .relative_to(&StorageLocation::WebStorage)
            .unwrap()
            .as_str(),
        "notes/day1.md"
    );
}
