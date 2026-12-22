use super::{DirectoryEntryKind, OpenDirectory};
use crate::storage::{DirectoryBackend, MemoryDirectoryBackend, VfsPath};
use std::future::Future;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

fn block_on<F: Future>(future: F) -> F::Output {
    let mut context = Context::from_waker(Waker::noop());
    let mut future = std::pin::pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => return output,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

#[test]
fn open_directory_lists_sorts_expands_and_collapses_using_vfs_backend() {
    let memory = Arc::new(MemoryDirectoryBackend::new("tree-test"));
    memory.seed_dir(&VfsPath::parse("guides").unwrap()).unwrap();
    memory.seed_dir(&VfsPath::parse(".git").unwrap()).unwrap();
    memory
        .seed_file(&VfsPath::parse("README.md").unwrap(), "# Readme")
        .unwrap();
    memory
        .seed_file(&VfsPath::parse(".gitignore").unwrap(), "target/\n")
        .unwrap();
    memory
        .seed_file(&VfsPath::parse("notes.txt").unwrap(), "hello")
        .unwrap();
    memory
        .seed_file(&VfsPath::parse("guides/intro.md").unwrap(), "# Intro")
        .unwrap();

    let backend: Arc<dyn DirectoryBackend> = memory;
    let root_entries = block_on(backend.list_dir(&VfsPath::root())).unwrap();
    let mut dir = OpenDirectory::from_root_entries(Arc::clone(&backend), root_entries);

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

    // Lazy expand subdirectory.
    let guides_path = VfsPath::parse("guides").unwrap();
    let guides_entries = block_on(backend.list_dir(&guides_path)).unwrap();
    assert!(dir.apply_directory_children(guides_path.clone(), guides_entries, true));
    assert!(
        dir.visible_rows()
            .iter()
            .any(|row| row.name.as_ref() == "intro.md" && row.depth == 1)
    );

    // Collapse hides child rows.
    assert!(dir.collapse_directory(&guides_path));
    assert!(
        !dir.visible_rows()
            .iter()
            .any(|row| row.name.as_ref() == "intro.md")
    );
}

#[test]
fn expand_all_and_collapse_all_operate_within_scope() {
    let memory = Arc::new(MemoryDirectoryBackend::new("scope-test"));
    memory
        .seed_file(&VfsPath::parse("a/b/leaf.md").unwrap(), "leaf")
        .unwrap();
    memory
        .seed_file(&VfsPath::parse("c/d/other.md").unwrap(), "other")
        .unwrap();

    let backend: Arc<dyn DirectoryBackend> = memory;
    let root_entries = block_on(backend.list_dir(&VfsPath::root())).unwrap();
    let mut dir = OpenDirectory::from_root_entries(Arc::clone(&backend), root_entries);

    let a_path = VfsPath::parse("a").unwrap();
    let batches = block_on(OpenDirectory::fetch_expand_all(
        Arc::clone(&backend),
        a_path.clone(),
    ));
    assert!(dir.apply_expanded_batch(batches));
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
}
