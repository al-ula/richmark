use super::*;
use crate::storage::{MemoryDirectoryBackend, StorageLocation, VfsPath};
use std::future::Future;
use std::path::PathBuf;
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

fn vfs(raw: &str) -> VfsPath {
    VfsPath::parse(raw).expect("valid vfs path")
}

fn sample_book() -> (StorageLocation, BookIndex) {
    let storage = StorageLocation::Native {
        path: PathBuf::from("/book"),
    };
    let index = BookIndex::from_sources(
        storage.clone(),
        vec![
            (
                vfs("intro.md"),
                "# Intro\n\nSee [[chapters/setup#Install]] and [[guide]].\n".to_owned(),
            ),
            (
                vfs("chapters/setup.md"),
                "# Setup\n\n## Install\n\nBack to [[intro|Home]].\n".to_owned(),
            ),
            (
                vfs("chapters/index.md"),
                "# Chapters\n\nSee [[setup]].\n".to_owned(),
            ),
            (
                vfs("guides/guide.md"),
                "# Guide\n\nDetails here.\n".to_owned(),
            ),
            (
                vfs("appendix/README.md"),
                "# Appendix\n\nExtra info.\n".to_owned(),
            ),
        ],
    );
    (storage, index)
}

#[test]
fn resolves_root_first_folder_index_and_unique_stem_fallback() {
    let (storage, index) = sample_book();

    assert_eq!(
        index.resolve_wikilink("chapters/setup#Install", Some(&vfs("intro.md"))),
        WikilinkResolution::ResolvedNote {
            path: vfs("chapters/setup.md"),
            relative_path: "chapters/setup.md".to_owned(),
            canonical_target: "chapters/setup".to_owned(),
            heading: Some("Install".to_owned()),
        }
    );

    assert_eq!(
        index.resolve_wikilink("chapters", Some(&vfs("intro.md"))),
        WikilinkResolution::ResolvedNote {
            path: vfs("chapters/index.md"),
            relative_path: "chapters/index.md".to_owned(),
            canonical_target: "chapters/index".to_owned(),
            heading: None,
        }
    );
    assert_eq!(
        index.resolve_wikilink("appendix", Some(&vfs("intro.md"))),
        WikilinkResolution::ResolvedNote {
            path: vfs("appendix/README.md"),
            relative_path: "appendix/README.md".to_owned(),
            canonical_target: "appendix/README".to_owned(),
            heading: None,
        }
    );

    assert_eq!(
        index.resolve_wikilink("guide", Some(&vfs("intro.md"))),
        WikilinkResolution::ResolvedNote {
            path: vfs("guides/guide.md"),
            relative_path: "guides/guide.md".to_owned(),
            canonical_target: "guides/guide".to_owned(),
            heading: None,
        }
    );

    assert_eq!(
        index.resolve_wikilink("#Install", Some(&vfs("chapters/setup.md"))),
        WikilinkResolution::SameDocumentHeading {
            heading: "Install".to_owned(),
        }
    );

    assert_eq!(
        index.plan_create_path("chapters/draft", None),
        Some(PlannedNoteCreation {
            path: vfs("chapters/draft.md"),
            relative_path: "chapters/draft.md".to_owned(),
            canonical_target: "chapters/draft".to_owned(),
        })
    );
    assert_eq!(
        index.plan_create_path("../escape", Some(&vfs("intro.md"))),
        None
    );

    assert!(index.contains_location(&DocumentLocation::entry(storage.clone(), vfs("intro.md"))));
    assert!(!index.contains_location(&DocumentLocation::entry(storage, VfsPath::root())));
    assert!(
        !index.contains_location(&DocumentLocation::standalone_native(PathBuf::from(
            "/book-other/intro.md"
        )))
    );
    assert!(
        !index.contains_location(&DocumentLocation::standalone_native(PathBuf::from(
            "/elsewhere/intro.md"
        )))
    );
}

#[test]
fn maintains_backlink_graph_and_rewrites_on_file_and_folder_rename() {
    let (_, index) = sample_book();
    let setup_path = vfs("chapters/setup.md");

    let backlinks = index.backlinks(&setup_path);
    assert_eq!(backlinks.len(), 2);
    assert!(
        backlinks
            .iter()
            .any(|entry| entry.source_relative_path == "intro.md")
    );
    assert!(
        backlinks
            .iter()
            .any(|entry| entry.source_relative_path == "chapters/index.md")
    );

    let file_mappings =
        compute_rename_mappings(&index, &setup_path, &vfs("chapters/getting-started.md"));
    let intro_source = "See [[chapters/setup#Install|Start]] and [[setup]].\n";
    let (_, updated, count) =
        plan_wikilink_rewrites_in_source(intro_source, &vfs("intro.md"), &index, &file_mappings)
            .expect("expected rewrites");
    assert_eq!(count, 2);
    assert_eq!(
        updated,
        "See [[chapters/getting-started#Install|Start]] and [[chapters/getting-started]].\n"
    );

    let folder_mappings = compute_rename_mappings(&index, &vfs("chapters"), &vfs("sections"));
    let (_, updated_folder, count_folder) = plan_wikilink_rewrites_in_source(
        "Read [[chapters/setup#Install]] and [[chapters]].\n",
        &vfs("intro.md"),
        &index,
        &folder_mappings,
    )
    .expect("expected folder rewrites");
    assert_eq!(count_folder, 2);
    assert_eq!(
        updated_folder,
        "Read [[sections/setup#Install]] and [[sections/index]].\n"
    );
}

#[test]
fn resolves_and_rewrites_wikilink_images() {
    let index = BookIndex::from_sources_with_images(
        StorageLocation::WebStorage,
        vec![(vfs("chapters/intro.md"), "# Intro\n".to_owned())],
        vec![vfs("chapters/assets/flow.svg"), vfs("assets/logo.png")],
    );
    let active = vfs("chapters/intro.md");

    assert_eq!(
        index
            .resolve_wikilink_image("flow.svg", Some(&active))
            .map(|entry| entry.relative_path.as_str()),
        Some("chapters/assets/flow.svg")
    );
    assert_eq!(
        index
            .resolve_wikilink_image("assets/logo.png", Some(&active))
            .map(|entry| entry.relative_path.as_str()),
        Some("assets/logo.png")
    );
    assert_eq!(
        index
            .resolve_wikilink_image("./assets/flow.svg", Some(&active))
            .map(|entry| entry.relative_path.as_str()),
        Some("chapters/assets/flow.svg")
    );

    let mappings = compute_rename_mappings(
        &index,
        &vfs("chapters/assets/flow.svg"),
        &vfs("chapters/assets/pipeline.svg"),
    );
    let (_, updated, count) = plan_wikilink_rewrites_in_source(
        "Diagram ![[flow.svg|480]] and ![[chapters/assets/flow.svg|Alt|320]].\n",
        &active,
        &index,
        &mappings,
    )
    .expect("expected image embed rewrites");
    assert_eq!(count, 2);
    assert_eq!(
        updated,
        "Diagram ![[chapters/assets/pipeline.svg|480]] and ![[chapters/assets/pipeline.svg|Alt|320]].\n"
    );
}

#[test]
fn navigation_history_tracks_back_and_forward_jumps() {
    let mut history = NavigationHistory::new(4);
    let loc_a = NavigationLocation {
        location: Some(DocumentLocation::entry(
            StorageLocation::WebStorage,
            vfs("a.md"),
        )),
        tab_id: Some(1),
        source_offset: 10,
    };
    let loc_b = NavigationLocation {
        location: Some(DocumentLocation::entry(
            StorageLocation::WebStorage,
            vfs("b.md"),
        )),
        tab_id: Some(2),
        source_offset: 20,
    };
    let loc_c = NavigationLocation {
        location: Some(DocumentLocation::entry(
            StorageLocation::WebStorage,
            vfs("c.md"),
        )),
        tab_id: Some(3),
        source_offset: 30,
    };

    history.record_jump(loc_a);
    history.record_jump(loc_b.clone());
    assert!(history.can_go_back());
    assert!(!history.can_go_forward());

    assert_eq!(history.go_back(loc_c.clone()), Some(loc_b.clone()));
    assert!(history.can_go_forward());
    assert_eq!(history.go_forward(loc_b), Some(loc_c));
}

#[test]
fn scans_backend_recursively_skipping_hidden_and_build_dirs() {
    let memory = Arc::new(MemoryDirectoryBackend::new("scan-book"));
    memory
        .seed_file(&vfs("index.md"), "# Book\n\n[[chapters/ch1]]\n")
        .unwrap();
    memory
        .seed_file(
            &vfs("chapters/ch1.md"),
            "# Chapter [[index|One]]\n\n## Getting Started\n",
        )
        .unwrap();
    memory
        .seed_file(&vfs(".git/ignored.md"), "# Ignored\n")
        .unwrap();
    memory
        .seed_file(&vfs("node_modules/pkg/readme.md"), "# Ignored\n")
        .unwrap();

    let index = block_on(BookIndex::scan_backend(memory)).expect("scan book");
    let paths: Vec<&str> = index
        .notes()
        .iter()
        .map(|note| note.relative_path.as_str())
        .collect();
    assert_eq!(paths, vec!["chapters/ch1.md", "index.md"]);

    let ch1 = index
        .note_by_path(&vfs("chapters/ch1.md"))
        .expect("ch1 note");
    assert_eq!(ch1.headings, vec!["Chapter One", "Getting Started"]);
    assert_eq!(index.backlinks(&ch1.path).len(), 1);
}
