use super::*;

pub(super) fn verify_payload_cache_unknown_fields_and_diagnostics(cx: &mut App) {
    DECODE_COUNTER.store(0, Ordering::SeqCst);

    // Construct a persisted JSON document containing:
    // 1. Valid raw payload with an extra unknown future field
    // 2. Corrupt payload for the same registered kind
    // 3. Wrong shape (Container instead of Leaf) for the same registered kind
    // 4. Unregistered custom leaf kind
    let mut template = Document::new();
    let valid_raw_id = template.add_leaf_block::<CountingLeafSpec>(CountingPayload {
        title: "placeholder".to_owned(),
    });
    let corrupt_registered_id = template.add_leaf_block::<CountingLeafSpec>(CountingPayload {
        title: "placeholder".to_owned(),
    });
    let wrong_shape_registered_id = template.add_container_block::<CalloutSpec>(
        CalloutData {
            title: "placeholder".to_owned(),
        },
        vec![],
    );
    let unregistered_id = template.add_leaf_block::<SameNameBlockSpec>(SameNameBlockData {
        caption: "placeholder".to_owned(),
    });

    let mut document_json: serde_json::Value = serde_json::from_str(
        JsonCodec
            .encode(&template)
            .expect("encode template")
            .as_str(),
    )
    .expect("parse template json");
    let blocks = document_json
        .pointer_mut("/document/blocks")
        .and_then(serde_json::Value::as_array_mut)
        .expect("blocks array");
    blocks[0]["kind"]["Leaf"]["data"] = json!({
        "title": "Cached",
        "unknown_future_field": 42
    });
    blocks[1]["kind"]["Leaf"]["data"] = json!({ "wrong_field": true });
    blocks[2]["kind"]["Container"]["kind"] = json!(CountingLeafSpec::KIND);
    blocks[2]["kind"]["Container"]["data"] = json!({ "title": "WrongShape" });
    blocks[3]["kind"]["Leaf"]["kind"] = json!("acme.unregistered_widget");
    blocks[3]["kind"]["Leaf"]["data"] = json!({ "anything": [1, 2, 3] });

    let document = JsonCodec
        .decode(&EncodedDocument::from_raw(document_json.to_string()))
        .expect("decode persisted JSON document");

    let view_slot: Rc<RefCell<Option<Entity<RichDocumentView>>>> = Rc::new(RefCell::new(None));
    let view_capture = Rc::clone(&view_slot);
    let window = cx
        .open_window(fixed_window_options(640.0, 480.0), move |_window, cx| {
            let view = cx.new(|cx| {
                let mut view = RichDocumentView::new(document, cx);
                view.register_block_renderer(CountingLeafRenderer, cx)
                    .expect("register CountingLeafRenderer");
                view
            });
            *view_capture.borrow_mut() = Some(view.clone());
            view
        })
        .expect("open diagnostics window");
    let view = view_slot.borrow().clone().expect("diagnostics view");

    draw_window(window.into(), cx);

    let view_ref = view.read(cx);
    let block = view_ref
        .document()
        .find_block(valid_raw_id)
        .expect("valid block");
    let BlockKind::Leaf { kind, data } = &block.kind() else {
        panic!("expected BlockKind::Leaf");
    };
    let clipboard_plain = view_ref
        .extensions()
        .plain_text_block(BlockShapeKind::Leaf, kind, data);
    assert_eq!(clipboard_plain.as_deref(), Some("Cached"));

    // Valid raw block decoded once across measure, render, and clipboard; corrupt raw block
    // attempted decode once and cached its error. Wrong-shape block never decoded.
    assert_eq!(DECODE_COUNTER.load(Ordering::SeqCst), 2);

    let exported = view_ref
        .query(gpui_rich::model::query::ExportDocument(&JsonCodec))
        .expect("export json");
    assert!(exported.as_str().contains("\"unknown_future_field\": 42"));

    let diagnostics = view_ref.query(gpui_rich::gpui::view::ExtensionDiagnostics);
    assert!(
        !diagnostics.iter().any(|diagnostic| matches!(
            diagnostic.target,
            ExtensionNodeTarget::Block { block_id } if block_id == unregistered_id
        )),
        "unregistered kind must not produce a diagnostic"
    );
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.target
            == ExtensionNodeTarget::Block {
                block_id: corrupt_registered_id,
            }
            && matches!(
                diagnostic.detail,
                ExtensionDiagnosticKind::InvalidPayload { .. }
            )
    }));
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.target
            == ExtensionNodeTarget::Block {
                block_id: wrong_shape_registered_id,
            }
            && matches!(
                diagnostic.detail,
                ExtensionDiagnosticKind::ShapeMismatch {
                    expected: BlockShapeKind::Leaf,
                    actual: BlockShapeKind::Container,
                }
            )
    }));
}

pub(super) fn verify_large_table_decoration_culling(cx: &mut App) {
    let mut document = Document::new();
    let mut rows = Vec::new();
    let mut first_row_cell_block = None;
    let mut last_row_cell_block = None;

    for row_index in 0..80 {
        let cell_id = document.alloc_block_id();
        let cell_block_id = document.alloc_block_id();
        if row_index == 0 {
            first_row_cell_block = Some(cell_block_id);
        }
        if row_index == 79 {
            last_row_cell_block = Some(cell_block_id);
        }
        let cell_paragraph = BlockNode::new(
            cell_block_id,
            BlockKind::paragraph(InlineContent::plain(format!(
                "Table row {row_index} content"
            ))),
            BlockStyle::default(),
        );
        rows.push(TableRow {
            cells: vec![TableCell::simple(cell_id, vec![cell_paragraph])],
            is_header: row_index == 0,
        });
    }
    let table_id = document.alloc_block_id();
    document.push_block(BlockNode::new(
        table_id,
        BlockKind::table(TableBlock {
            columns: vec![ColumnSpec::Ratio(1.0)],
            column_kinds: std::collections::BTreeMap::new(),
            rows,
            border_style: TableBorderStyle::default(),
        }),
        BlockStyle::default(),
    ));

    let visited_blocks = Arc::new(Mutex::new(Vec::new()));
    let visited_for_provider = Arc::clone(&visited_blocks);

    let window = cx
        .open_window(fixed_window_options(640.0, 240.0), move |_window, cx| {
            cx.new(|cx| {
                RichDocumentView::new(document, cx).with_decoration_provider(RecordingDecorator {
                    visited_blocks: visited_for_provider,
                })
            })
        })
        .expect("open table window");

    draw_window(window.into(), cx);

    let visited = visited_blocks.lock().expect("visited lock");
    let first_id = first_row_cell_block.expect("first cell block id");
    let last_id = last_row_cell_block.expect("last cell block id");
    assert!(
        visited.contains(&first_id),
        "visible top table cell must be passed to decoration providers"
    );
    assert!(
        !visited.contains(&last_id),
        "off-screen bottom table cell must be culled before invoking decoration providers"
    );
}

pub(super) fn verify_mermaid_extension_commands_and_policy(cx: &mut App) {
    use gpui_rich::gpui::extensions::mermaid::MermaidExtension;
    use gpui_rich::model::extensions::mermaid::{
        InsertMermaidDiagram, MermaidBackend, MermaidBlockStatusQuery, MermaidRenderError,
        MermaidSpec, MermaidSvg, MermaidThemePalette, MermaidViewMode, SetMermaidCaption,
        SetMermaidViewMode, ToggleMermaidViewMode, UpdateMermaidSource,
    };

    struct StubMermaidBackend;

    impl MermaidBackend for StubMermaidBackend {
        fn render_svg(
            &self,
            source: &str,
            _palette: &MermaidThemePalette,
        ) -> Result<MermaidSvg, MermaidRenderError> {
            if source.trim().is_empty() {
                return Err(MermaidRenderError::new("empty"));
            }
            Ok(MermaidSvg::from_svg_with_fallback(
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100"><rect width="200" height="100" fill="#4f46e5"/></svg>"##,
                200.0,
                100.0,
            ))
        }
    }

    let mut document = Document::new();
    document.add_paragraph(InlineContent::plain("Intro"), BlockStyle::default());

    let view_slot: Rc<RefCell<Option<Entity<RichDocumentView>>>> = Rc::new(RefCell::new(None));
    let view_capture = Rc::clone(&view_slot);
    let (window, _) = gpui_kit::open_window(
        fixed_window_options(640.0, 480.0),
        cx,
        move |_window, cx| {
            let view = cx.new(|cx| {
                let mut view = RichDocumentView::new(document, cx);
                view.configure(
                    ViewConfigPatch::new()
                        .with_policy(ConfigChange::Set(InteractionPolicy::editable())),
                    cx,
                );
                view.install_mermaid_with(MermaidExtension::with_backend(StubMermaidBackend), cx)
                    .expect("install mermaid extension");
                view
            });
            *view_capture.borrow_mut() = Some(view.clone());
            view
        },
    )
    .expect("open mermaid test window");
    let view = view_slot.borrow().clone().expect("mermaid view");

    // Insert a diagram block via typed Edit command.
    let block_id = view.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_extension_command(
                InsertMermaidDiagram::new("flowchart LR\nA-->B").with_caption("Initial"),
                cx,
            ),
            CommandOutcome::Executed
        );
        assert_eq!(view.document().blocks().len(), 2);
        view.document().blocks()[1].id()
    });

    draw_window(window, cx);

    // Toggle view mode is ReadOnly and must not mutate document or add undo history.
    let snapshot_before_toggle = JsonCodec
        .encode(view.read(cx).document())
        .expect("json before toggle")
        .into_string();
    let history_can_undo_before = view.read(cx).query(ToolbarState).can_undo;
    view.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_extension_command(ToggleMermaidViewMode { block_id }, cx),
            CommandOutcome::Executed
        );
        let status = view
            .query(gpui_rich::gpui::view::ExtensionRequest(
                &MermaidBlockStatusQuery { block_id },
            ))
            .expect("mermaid status query")
            .expect("status present");
        assert_eq!(status.mode, MermaidViewMode::Source);
    });
    assert_eq!(
        JsonCodec
            .encode(view.read(cx).document())
            .expect("json after toggle")
            .into_string(),
        snapshot_before_toggle
    );
    assert_eq!(
        view.read(cx).query(ToolbarState).can_undo,
        history_can_undo_before
    );

    draw_window(window, cx);

    // Split view mode is ReadOnly, renders cleanly side-by-side, and toggles back to Diagram.
    view.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_extension_command(
                SetMermaidViewMode {
                    block_id,
                    mode: MermaidViewMode::Split,
                },
                cx,
            ),
            CommandOutcome::Executed
        );
        let status = view
            .query(gpui_rich::gpui::view::ExtensionRequest(
                &MermaidBlockStatusQuery { block_id },
            ))
            .expect("mermaid status query in split mode")
            .expect("status present");
        assert_eq!(status.mode, MermaidViewMode::Split);
    });
    draw_window(window, cx);
    assert_eq!(
        JsonCodec
            .encode(view.read(cx).document())
            .expect("json after split mode")
            .into_string(),
        snapshot_before_toggle
    );
    assert_eq!(
        view.read(cx).query(ToolbarState).can_undo,
        history_can_undo_before
    );

    // Update source & caption, then verify Undo restores the previous source cleanly.
    view.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_extension_command(
                UpdateMermaidSource {
                    block_id,
                    source: "flowchart TD\nX-->Y".to_owned(),
                },
                cx,
            ),
            CommandOutcome::Executed
        );
        assert_eq!(
            view.dispatch_extension_command(
                SetMermaidCaption {
                    block_id,
                    caption: Some("Updated".to_owned()),
                },
                cx,
            ),
            CommandOutcome::Executed
        );
        let updated = view
            .document()
            .find_block(block_id)
            .expect("updated block")
            .kind()
            .read_data::<MermaidSpec>()
            .expect("mermaid data");
        assert_eq!(updated.source, "flowchart TD\nX-->Y");
        assert_eq!(updated.caption.as_deref(), Some("Updated"));

        assert_eq!(
            view.dispatch_command(RichCommand::Undo, cx),
            CommandOutcome::Executed
        );
        assert_eq!(
            view.dispatch_command(RichCommand::Undo, cx),
            CommandOutcome::Executed
        );
        let restored = view
            .document()
            .find_block(block_id)
            .expect("restored block")
            .kind()
            .read_data::<MermaidSpec>()
            .expect("restored mermaid data");
        assert_eq!(restored.source, "flowchart LR\nA-->B");
        assert_eq!(restored.caption.as_deref(), Some("Initial"));
    });

    // Viewer policy blocks UpdateMermaidSource while permitting SetMermaidViewMode.
    view.update(cx, |view, cx| {
        view.configure(
            ViewConfigPatch::new().with_policy(ConfigChange::Set(InteractionPolicy::viewer())),
            cx,
        );
        assert_eq!(
            view.dispatch_extension_command(
                UpdateMermaidSource {
                    block_id,
                    source: "flowchart TD\nBlocked".to_owned(),
                },
                cx,
            ),
            CommandOutcome::RejectedReadOnly
        );
        assert_eq!(
            view.dispatch_extension_command(
                SetMermaidViewMode {
                    block_id,
                    mode: MermaidViewMode::Diagram,
                },
                cx,
            ),
            CommandOutcome::Executed
        );
    });
}

pub(super) fn verify_source_preserving_editing(cx: &mut App) {
    use gpui_rich::model::command::{MoveDirection, MoveUnit};
    use gpui_rich::model::source::SourceBuffer;

    let original = "# Heading  \r\nname = \"é\"\n";
    let view = cx.new(|cx| RichDocumentView::new_source(SourceBuffer::new(original.into()), cx));
    view.update(cx, |view, cx| {
        assert_eq!(view.source_buffer().unwrap().text(), original);
        view.select_source(2, 2, cx);
        let delete = RichCommand::Delete {
            direction: MoveDirection::Backward,
            unit: MoveUnit::Grapheme,
        };
        assert_eq!(view.dispatch_command(delete, cx), CommandOutcome::Executed);
        assert_eq!(
            view.source_buffer().unwrap().text(),
            "#Heading  \r\nname = \"é\"\n"
        );
        view.reveal_source(true, cx);
        assert_eq!(
            view.dispatch_command(RichCommand::Undo, cx),
            CommandOutcome::Executed
        );
        assert_eq!(view.source_buffer().unwrap().text(), original);
        assert_eq!(view.source_syntax_revealed(), Some(true));

        let first_break = original.find('\r').unwrap();
        view.select_source(first_break, first_break + 2, cx);
        assert_eq!(
            view.query(gpui_rich::model::query::SelectedPlainText)
                .as_deref(),
            Some("\r\n")
        );
        assert_eq!(
            view.dispatch_command(RichCommand::PasteText("\r\nnew\r".into()), cx),
            CommandOutcome::Executed
        );
        assert_eq!(
            view.source_buffer().unwrap().text(),
            "# Heading  \r\nnew\rname = \"é\"\n"
        );
    });
}
