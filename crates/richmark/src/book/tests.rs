use super::*;

fn sample_book() -> (PathBuf, BookIndex) {
    let root = PathBuf::from("/book");
    let index = BookIndex::from_sources(
        root.clone(),
        vec![
            (
                root.join("intro.md"),
                "# Intro\n\nSee [[chapters/setup#Install]] and [[guide]].\n".to_owned(),
            ),
            (
                root.join("chapters/setup.md"),
                "# Setup\n\n## Install\n\nBack to [[intro|Home]].\n".to_owned(),
            ),
            (
                root.join("chapters/index.md"),
                "# Chapters\n\nSee [[setup]].\n".to_owned(),
            ),
            (
                root.join("guides/guide.md"),
                "# Guide\n\nDetails here.\n".to_owned(),
            ),
            (
                root.join("appendix/README.md"),
                "# Appendix\n\nExtra info.\n".to_owned(),
            ),
        ],
    );
    (root, index)
}

#[test]
fn resolves_root_first_folder_index_and_unique_stem_fallback() {
    let (root, index) = sample_book();

    assert_eq!(
        index.resolve_wikilink("chapters/setup#Install", Some(&root.join("intro.md"))),
        WikilinkResolution::ResolvedNote {
            path: root.join("chapters/setup.md"),
            relative_path: "chapters/setup.md".to_owned(),
            canonical_target: "chapters/setup".to_owned(),
            heading: Some("Install".to_owned()),
        }
    );

    // Folder index fallback (`chapters/index.md` and `appendix/README.md`).
    assert_eq!(
        index.resolve_wikilink("chapters", Some(&root.join("intro.md"))),
        WikilinkResolution::ResolvedNote {
            path: root.join("chapters/index.md"),
            relative_path: "chapters/index.md".to_owned(),
            canonical_target: "chapters/index".to_owned(),
            heading: None,
        }
    );
    assert_eq!(
        index.resolve_wikilink("appendix", Some(&root.join("intro.md"))),
        WikilinkResolution::ResolvedNote {
            path: root.join("appendix/README.md"),
            relative_path: "appendix/README.md".to_owned(),
            canonical_target: "appendix/README".to_owned(),
            heading: None,
        }
    );

    // Bare stem fallback across book.
    assert_eq!(
        index.resolve_wikilink("guide", Some(&root.join("intro.md"))),
        WikilinkResolution::ResolvedNote {
            path: root.join("guides/guide.md"),
            relative_path: "guides/guide.md".to_owned(),
            canonical_target: "guides/guide".to_owned(),
            heading: None,
        }
    );

    // Same-document heading link.
    assert_eq!(
        index.resolve_wikilink("#Install", Some(&root.join("chapters/setup.md"))),
        WikilinkResolution::SameDocumentHeading {
            heading: "Install".to_owned(),
        }
    );

    // Missing note plans creation inside book root; traversal outside root is rejected.
    assert_eq!(
        index.plan_create_path("chapters/draft", None),
        Some(PlannedNoteCreation {
            absolute_path: root.join("chapters/draft.md"),
            relative_path: "chapters/draft.md".to_owned(),
            canonical_target: "chapters/draft".to_owned(),
        })
    );
    assert_eq!(
        index.plan_create_path("../escape", Some(&root.join("intro.md"))),
        None
    );

    assert!(index.contains_path(&root.join("intro.md")));
    assert!(!index.contains_path(&root));
    assert!(!index.contains_path(Path::new("/book-other/intro.md")));
    assert!(!index.contains_path(Path::new("/elsewhere/intro.md")));
}

#[test]
fn maintains_backlink_graph_and_rewrites_on_file_and_folder_rename() {
    let (root, index) = sample_book();
    let setup_path = root.join("chapters/setup.md");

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

    // Single file rename preserves heading and alias, normalizes to book-root-relative target.
    let file_mappings = compute_rename_mappings(
        &index,
        &setup_path,
        &root.join("chapters/getting-started.md"),
    );
    let intro_source = "See [[chapters/setup#Install|Start]] and [[setup]].\n";
    let (_, updated, count) = plan_wikilink_rewrites_in_source(
        intro_source,
        &root.join("intro.md"),
        &index,
        &file_mappings,
    )
    .expect("expected rewrites");
    assert_eq!(count, 2);
    assert_eq!(
        updated,
        "See [[chapters/getting-started#Install|Start]] and [[chapters/getting-started]].\n"
    );

    // Folder rename updates all nested notes.
    let folder_mappings =
        compute_rename_mappings(&index, &root.join("chapters"), &root.join("sections"));
    let (_, updated_folder, count_folder) = plan_wikilink_rewrites_in_source(
        "Read [[chapters/setup#Install]] and [[chapters]].\n",
        &root.join("intro.md"),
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
    let root = PathBuf::from("/book");
    let index = BookIndex::from_sources_with_images(
        root.clone(),
        vec![(root.join("chapters/intro.md"), "# Intro\n".to_owned())],
        vec![
            root.join("chapters/assets/flow.svg"),
            root.join("assets/logo.png"),
        ],
    );
    let active = root.join("chapters/intro.md");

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
        &root.join("chapters/assets/flow.svg"),
        &root.join("chapters/assets/pipeline.svg"),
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
        path: Some(PathBuf::from("/book/a.md")),
        tab_id: Some(1),
        source_offset: 10,
    };
    let loc_b = NavigationLocation {
        path: Some(PathBuf::from("/book/b.md")),
        tab_id: Some(2),
        source_offset: 20,
    };
    let loc_c = NavigationLocation {
        path: Some(PathBuf::from("/book/c.md")),
        tab_id: Some(3),
        source_offset: 30,
    };

    history.record_jump(loc_a.clone());
    history.record_jump(loc_b.clone());
    assert!(history.can_go_back());
    assert!(!history.can_go_forward());

    assert_eq!(history.go_back(loc_c.clone()), Some(loc_b.clone()));
    assert!(history.can_go_forward());
    assert_eq!(history.go_forward(loc_b), Some(loc_c));
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn scans_directory_recursively_skipping_hidden_and_build_dirs() {
    let temp = tempfile::tempdir().expect("temp dir");
    std::fs::create_dir_all(temp.path().join("chapters")).expect("chapters dir");
    std::fs::create_dir_all(temp.path().join(".git")).expect(".git dir");
    std::fs::create_dir_all(temp.path().join("node_modules/pkg")).expect("node_modules dir");
    std::fs::write(temp.path().join("index.md"), "# Book\n\n[[chapters/ch1]]\n")
        .expect("write index");
    std::fs::write(
        temp.path().join("chapters/ch1.md"),
        "# Chapter [[index|One]]\n\n## Getting Started\n",
    )
    .expect("write ch1");
    std::fs::write(temp.path().join(".git/ignored.md"), "# Ignored\n").expect("write .git");
    std::fs::write(
        temp.path().join("node_modules/pkg/readme.md"),
        "# Ignored\n",
    )
    .expect("write node_modules");

    let index = BookIndex::scan_directory(temp.path()).expect("scan book");
    let paths: Vec<&str> = index
        .notes()
        .iter()
        .map(|note| note.relative_path.as_str())
        .collect();
    assert_eq!(paths, vec!["chapters/ch1.md", "index.md"]);

    let ch1 = index
        .note_by_path(&index.root().join("chapters/ch1.md"))
        .expect("ch1 note");
    assert_eq!(ch1.headings, vec!["Chapter One", "Getting Started"]);
    assert_eq!(index.backlinks(&ch1.absolute_path).len(), 1);
}
