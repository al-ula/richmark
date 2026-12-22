use crate::document_tab::{
    DocumentStats, ExternalChangeDecision, compute_document_stats, decide_external_change,
    extract_outline_headings, next_active_index_after_close,
};

#[cfg(not(target_family = "wasm"))]
#[test]
fn slash_commands_commit_to_markdown_in_one_undo_step() {
    use crate::document_tab::configure_document_view;
    use crate::markdown::source::MarkdownSourcePresentation;
    use crate::pickers::media::{IMAGE_PICKER_OVERLAY_ID, LINK_PICKER_OVERLAY_ID};
    use gpui_kit::{App, AppContext as _, WindowOptions};
    use gpui_rich::gpui::overlay::OverlayId;
    use gpui_rich::gpui::view::RichDocumentView;
    use gpui_rich::gpui::view::{Enter, Indent, register_default_keybindings};
    use gpui_rich::model::command::{CommandOutcome, RichCommand};
    use gpui_rich::model::source::SourceBuffer;

    let (finished, result) = std::sync::mpsc::channel();
    gpui_kit::platform::headless().run(move |application: &mut App| {
            gpui_kit::init(application);
            register_default_keybindings(application);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let shared_doc_path = std::rc::Rc::new(std::cell::RefCell::new(None));
                let shared_book_index = crate::book::BookIndexHandle::new();
                let doc_path_for_view = std::rc::Rc::clone(&shared_doc_path);
                let book_index_for_view = shared_book_index.clone();
                let (window, editor) = gpui_kit::open_window(
                    WindowOptions::default(),
                    application,
                    |_, context| {
                        context.new(|context| {
                            let mut editor = RichDocumentView::new_source(
                                SourceBuffer::new(String::new()),
                                context,
                            );
                            editor.set_source_presentation(
                                Some(Box::new(MarkdownSourcePresentation::default())),
                                context,
                            );
                            configure_document_view(
                                &mut editor,
                                "markdown",
                                doc_path_for_view,
                                book_index_for_view,
                                context,
                            );
                            editor
                        })
                    },
                )
                .expect("open editor");
                for (query, suffix, replacement) in [
                    ("/h2", " café", "## "),
                    ("/code", "", "```\r\n\r\n```"),
                    ("/2x2", "tail", "|   |   |\r\n| --- | --- |\r\n|   |   |\r\n"),
                    (
                        "/mermaid",
                        " suffix",
                        "```mermaid\r\nflowchart LR\r\n    Start[Start] --> Done[Done]\r\n```\r\n",
                    ),
                    (
                        "/flowchart",
                        "",
                        "```flowchart\r\nstart=>start: Start\r\nend=>end: Done\r\nstart->end\r\n```\r\n",
                    ),
                    (
                        "/link https://rust-lang.org Rust Lang",
                        "",
                        "[Rust Lang](https://rust-lang.org)",
                    ),
                    (
                        "/image assets/diagram.png System Overview",
                        "",
                        "![System Overview](assets/diagram.png)",
                    ),
                    (
                        "/image assets/architecture-diagram.png",
                        " suffix",
                        "![architecture diagram](assets/architecture-diagram.png)",
                    ),
                ] {
                    let prefix = "Keep **this**.\r\n\r\n";
                    let original = format!("{prefix}{query}{suffix}");
                    let caret = prefix.len() + query.len();
                    window
                        .update(application, |_, window, application| {
                            let focus = editor.read(application).focus_handle.clone();
                            window.focus(&focus, application);
                            editor.update(application, |editor, context| {
                                editor.set_source_buffer(
                                    SourceBuffer::new(original.clone()),
                                    context,
                                );
                                editor.select_source(caret, caret, context);
                                assert!(editor.trigger_completion(context));
                            });
                            window.draw(application).clear(application);
                            focus.dispatch_action(&Enter, window, application);
                        })
                        .expect("accept completion");
                    editor.update(application, |editor, context| {
                        assert_eq!(
                            editor.source_buffer().expect("source").text(),
                            format!("{prefix}{replacement}{suffix}"),
                        );
                        if query == "/code" {
                            let body_start = prefix.len() + "```\r\n".len();
                            assert_eq!(editor.source_selection(), Some(body_start..body_start));
                        }
                        assert_eq!(
                            editor.dispatch_command(RichCommand::Undo, context),
                            CommandOutcome::Executed,
                        );
                        assert_eq!(editor.source_buffer().expect("source").text(), original);
                        assert_eq!(editor.source_selection(), Some(caret..caret));
                    });
                }

                for (query, overlay_id) in [
                    ("/link", LINK_PICKER_OVERLAY_ID),
                    ("/image", IMAGE_PICKER_OVERLAY_ID),
                ] {
                    let prefix = "# Overview\r\n\r\n";
                    let original = format!("{prefix}{query}");
                    let caret = original.len();
                    window
                        .update(application, |_, window, application| {
                            let focus = editor.read(application).focus_handle.clone();
                            window.focus(&focus, application);
                            editor.update(application, |editor, context| {
                                editor.set_source_buffer(SourceBuffer::new(original.clone()), context);
                                editor.select_source(caret, caret, context);
                                assert!(editor.trigger_completion(context));
                            });
                            window.draw(application).clear(application);
                            focus.dispatch_action(&Enter, window, application);
                            // Draw twice so the picker mounts, focuses its input, and processes
                            // the resulting document blur without dismissing the overlay.
                            window.draw(application).clear(application);
                            window.draw(application).clear(application);
                        })
                        .expect("open picker overlay");
                    editor.update(application, |editor, context| {
                        assert_eq!(editor.source_buffer().expect("source").text(), prefix);
                        assert!(editor.has_overlay(&OverlayId::new(overlay_id)));
                        editor.remove_overlay(&OverlayId::new(overlay_id), context);
                    });
                }

                // Same-document heading completion (`[[#`) must query headings from the
                // completion context document without re-entrantly reading RichDocumentView.
                let heading_source = "# Overview\n\n[[#".to_owned();
                let heading_caret = heading_source.len();
                window
                    .update(application, |_, window, application| {
                        let focus = editor.read(application).focus_handle.clone();
                        window.focus(&focus, application);
                        editor.update(application, |editor, context| {
                            editor.set_source_buffer(
                                SourceBuffer::new(heading_source.clone()),
                                context,
                            );
                            editor.select_source(heading_caret, heading_caret, context);
                            assert!(editor.trigger_completion(context));
                        });
                        window.draw(application).clear(application);
                        focus.dispatch_action(&Enter, window, application);
                    })
                    .expect("accept heading wikilink completion");
                editor.update(application, |editor, _context| {
                    assert_eq!(
                        editor.source_buffer().expect("source").text(),
                        "# Overview\n\n[[#Overview]]",
                    );
                });

                // Wikilink image completion (`![[`) beats `[[` at the same query start, supports
                // `Tab` into `|` modifier mode, and commits `![[path|width]]`.
                let book_storage = crate::storage::StorageLocation::Native {
                    path: std::path::PathBuf::from("/book"),
                };
                let intro_vfs =
                    crate::storage::VfsPath::parse("chapters/intro.md").expect("valid vfs path");
                let arch_vfs = crate::storage::VfsPath::parse("chapters/assets/arch.svg")
                    .expect("valid vfs path");
                *shared_doc_path.borrow_mut() = Some(crate::storage::DocumentLocation::Entry {
                    storage: book_storage.clone(),
                    path: intro_vfs.clone(),
                });
                shared_book_index.set(Some(std::sync::Arc::new(
                    crate::book::BookIndex::from_sources_with_images(
                        book_storage,
                        vec![(intro_vfs, "# Overview\n".to_owned())],
                        vec![arch_vfs],
                    ),
                )));
                window
                    .update(application, |_, window, application| {
                        let focus = editor.read(application).focus_handle.clone();
                        window.focus(&focus, application);
                        editor.update(application, |editor, context| {
                            editor.set_source_buffer(SourceBuffer::new("![[ar".to_owned()), context);
                            editor.select_source(5, 5, context);
                            assert!(editor.trigger_completion(context));
                        });
                        window.draw(application).clear(application);
                        focus.dispatch_action(&Indent, window, application);
                        window.draw(application).clear(application);
                        focus.dispatch_action(&Enter, window, application);
                    })
                    .expect("accept wikilink image completion with tab modifier");
                editor.update(application, |editor, _context| {
                    assert_eq!(
                        editor.source_buffer().expect("source").text(),
                        "![[chapters/assets/arch.svg|320]]",
                    );
                });
            }));
            finished.send(result).expect("report headless test result");
            application
                .spawn(async move |application| {
                    application.update(|application| application.quit());
                })
                .detach();
        });
    if let Err(failure) = result.recv().expect("headless test result") {
        std::panic::resume_unwind(failure);
    }
}

#[test]
fn external_change_decision_handles_auto_reload_and_conflicts() {
    // Clean tab auto-reloads on external modification, ignores unchanged disk snapshot.
    assert_eq!(
        decide_external_change("v1", "v1", "v1", None, None),
        ExternalChangeDecision::NoOp
    );
    assert_eq!(
        decide_external_change("v1", "v1", "v2", None, None),
        ExternalChangeDecision::AutoReload
    );

    // Dirty tab shows conflict on diverging disk content, suppresses duplicates and dismissed content.
    assert_eq!(
        decide_external_change("v1", "local", "v2", None, None),
        ExternalChangeDecision::ShowConflict
    );
    assert_eq!(
        decide_external_change("v1", "local", "v2", Some("v2"), None),
        ExternalChangeDecision::NoOp
    );
    assert_eq!(
        decide_external_change("v1", "local", "v2", None, Some("v2")),
        ExternalChangeDecision::NoOp
    );
    // Newer disk change after dismissal re-triggers the conflict ribbon.
    assert_eq!(
        decide_external_change("v1", "local", "v3", None, Some("v2")),
        ExternalChangeDecision::ShowConflict
    );
    // Disk matching local edits clears dirty and conflict state.
    assert_eq!(
        decide_external_change("v1", "local", "local", Some("v2"), None),
        ExternalChangeDecision::SyncClean
    );
    // Disk reverting to original saved snapshot clears pending conflict.
    assert_eq!(
        decide_external_change("v1", "local", "v1", Some("v2"), None),
        ExternalChangeDecision::ClearConflict
    );
}

#[test]
fn outline_extracts_headings_and_skips_fenced_code() {
    let source = "# Intro\nText\n```md\n# Not a heading\n```\n## Section Two ##\n### **Bold** `code` [link](https://example.com) snake_case C#";
    let headings = extract_outline_headings(source);
    assert_eq!(headings.len(), 3);
    assert_eq!(headings[0].level, 1);
    assert_eq!(headings[0].text.as_ref(), "Intro");
    assert_eq!(headings[0].line_offset, 0);
    assert_eq!(headings[0].content_offset, 2);
    assert_eq!(
        source.get(headings[0].content_offset..headings[0].content_offset + 5),
        Some("Intro")
    );
    assert_eq!(headings[1].level, 2);
    assert_eq!(headings[1].text.as_ref(), "Section Two");
    assert_eq!(
        source.get(headings[1].line_offset..headings[1].line_offset + 14),
        Some("## Section Two")
    );
    assert_eq!(
        source.get(headings[1].content_offset..headings[1].content_offset + 11),
        Some("Section Two")
    );
    assert_eq!(headings[2].level, 3);
    assert_eq!(headings[2].text.as_ref(), "Bold code link snake_case C#");
    assert_eq!(
        source.get(headings[2].content_offset..headings[2].content_offset + 8),
        Some("**Bold**")
    );
}

#[test]
fn stats_handle_empty_and_multiline_utf8() {
    assert_eq!(compute_document_stats("", 0), DocumentStats::default());

    let source = "# Héllo\nworld 🌍!";
    // Cursor right after "world " (byte offset past "# Héllo\nworld ").
    let cursor = "# Héllo\nworld ".len();
    assert_eq!(
        compute_document_stats(source, cursor),
        DocumentStats {
            line: 2,
            column: 7,
            words: 4,
            characters: 16,
        }
    );

    // Out-of-bounds and mid-codepoint offsets clamp safely.
    assert_eq!(compute_document_stats(source, 999).line, 2);
    let mid_emoji = source.len() - 2;
    assert_eq!(compute_document_stats(source, mid_emoji).line, 2);
}

#[test]
fn active_tab_index_stays_valid_after_close() {
    // Closing before active shifts left.
    assert_eq!(next_active_index_after_close(3, 2, 0), 1);
    // Closing active last tab clamps to new last tab.
    assert_eq!(next_active_index_after_close(3, 2, 2), 1);
    // Closing active middle tab keeps same slot (next neighbor).
    assert_eq!(next_active_index_after_close(3, 1, 1), 1);
    // Closing after active leaves active unchanged.
    assert_eq!(next_active_index_after_close(3, 0, 2), 0);
    // Closing final tab resets to 0.
    assert_eq!(next_active_index_after_close(1, 0, 0), 0);
}

#[test]
fn heading_anchors_resolve_slugs_duplicates_and_reference_links() {
    use super::{heading_slug, resolve_heading_anchor_offset};
    let source = "# Intro [Ref][r] <https://example.com>\n\n## Section Two\n\n## Section Two\n\n```md\n[^note]: fenced\n```\n\n[^1]: First note\n[^Note]: Named note\n";
    let headings = extract_outline_headings(source);
    assert_eq!(headings[0].text.as_ref(), "Intro Ref https://example.com");
    assert_eq!(heading_slug("Section Two"), "section-two");

    let first = resolve_heading_anchor_offset(source, "#section-two").expect("first heading");
    let second =
        resolve_heading_anchor_offset(source, "#section-two-1").expect("duplicate heading");
    assert_ne!(first, second);
    assert_eq!(source.get(first..first + 11), Some("Section Two"));
    assert_eq!(source.get(second..second + 11), Some("Section Two"));
    assert!(resolve_heading_anchor_offset(source, "#missing").is_none());

    let fn_one = resolve_heading_anchor_offset(source, "#fn-1").expect("numeric footnote");
    assert_eq!(source.get(fn_one..fn_one + 10), Some("First note"));
    let fn_named = resolve_heading_anchor_offset(source, "#fn-note").expect("named footnote");
    assert_eq!(source.get(fn_named..fn_named + 10), Some("Named note"));
}

#[test]
fn file_kind_classifies_markdown_plain_text_and_binary() {
    use crate::document_tab::{
        decode_text_bytes, should_open_in_source_mode, source_language_for_file,
    };
    use std::path::Path;

    assert_eq!(
        decode_text_bytes(b"# Hello\n".to_vec()),
        Some("# Hello\n".to_owned())
    );
    assert_eq!(decode_text_bytes(b"PNG\x00\x01\x02".to_vec()), None);
    assert_eq!(decode_text_bytes(vec![0xff, 0xfe, 0x00]), None);

    assert!(!should_open_in_source_mode(
        Some(Path::new("/tmp/README.md")),
        "README.md"
    ));
    assert!(!should_open_in_source_mode(
        Some(Path::new("/tmp/notes.MARKDOWN")),
        "notes.MARKDOWN"
    ));
    assert!(should_open_in_source_mode(
        Some(Path::new("/tmp/main.rs")),
        "main.rs"
    ));
    assert!(should_open_in_source_mode(
        Some(Path::new("/tmp/Makefile")),
        "Makefile"
    ));

    // Virtual / untitled documents without a path default to Markdown unless named like a non-Markdown file.
    assert!(!should_open_in_source_mode(None, "Untitled"));
    assert!(!should_open_in_source_mode(None, "Draft.md"));
    assert!(should_open_in_source_mode(None, "Cargo.toml"));
    assert!(should_open_in_source_mode(None, ".gitignore"));
    assert!(should_open_in_source_mode(None, "Makefile"));

    assert_eq!(
        source_language_for_file(Some(Path::new("README.md")), "README.md"),
        "markdown"
    );
    assert_eq!(
        source_language_for_file(Some(Path::new("src/main.rs")), "main.rs"),
        "rs"
    );
    assert_eq!(
        source_language_for_file(Some(Path::new("Makefile")), "Makefile"),
        "Makefile"
    );
    assert_eq!(
        source_language_for_file(Some(Path::new("LICENSE")), "LICENSE"),
        "text"
    );
    assert_eq!(source_language_for_file(None, "Untitled"), "markdown");
}
