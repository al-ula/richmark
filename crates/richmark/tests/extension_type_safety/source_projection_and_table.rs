use super::*;

pub(super) fn verify_markdown_source_projection(cx: &mut App) {
    use gpui_kit::ClipboardItem;
    use gpui_rich::gpui::view::{CaretBounds, TableGeometry};
    use gpui_rich::model::extensions::mermaid::MermaidSpec;
    use gpui_rich::model::source::SourceBuffer;
    use gpui_rich::model::style::FontWeight;
    use richmark::markdown::codec::MarkdownSourcePresentation;

    let opened = "# Opened **title**\r\n\n```rust\r\nlet x = 1;\r\n```\n\n";
    let pasted =
        "| X | Y |\r\n| --- | --- |\n| α | β |\n\n```mermaid\nflowchart LR\nA --> B\n```\n";
    let (window, view) = gpui_kit::open_window(fixed_window_options(720.0, 720.0), cx, |_, cx| {
        cx.new(|cx| {
            let mut view = RichDocumentView::new_source(SourceBuffer::new(opened.into()), cx);
            view.set_source_presentation(Some(Box::new(MarkdownSourcePresentation::default())), cx);
            view.register_inline_renderer(StatusBadgeRenderer, cx)
                .expect("register renderer after Markdown presentation");
            view.select_source(0, 0, cx);
            view
        })
    })
    .expect("open source projection window");
    draw_window(window, cx);

    let projected_x = view
        .read(cx)
        .query(CaretBounds)
        .expect("projected caret")
        .origin
        .x;
    let heading = view.read(cx).document().blocks()[0].id();
    let code = view.read(cx).document().blocks()[2].id();
    let body = view.read(cx).document().blocks()[3].id();
    assert!(view.read(cx).query(BlockBounds(code)).is_some());
    assert!(view.read(cx).query(BlockBounds(body)).is_none());
    let code_content = view.read(cx).document().blocks()[2]
        .kind()
        .inline_content()
        .unwrap();
    assert_eq!(code_content.text, "let x = 1;");
    let title = view.read(cx).document().blocks()[0]
        .kind()
        .inline_content()
        .unwrap();
    assert!(title.spans.iter().any(|span| {
        span.style.weight == Some(FontWeight::BOLD) && &title.text[span.range.clone()] == "title"
    }));

    view.update(cx, |view, cx| {
        view.select_source(2, 2, cx);
    });
    draw_window(window, cx);
    assert_eq!(
        view.read(cx).query(CaretBounds).unwrap().origin.x,
        projected_x
    );
    view.update(cx, |view, cx| view.reveal_source(true, cx));
    draw_window(window, cx);
    assert!(view.read(cx).query(CaretBounds).unwrap().origin.x > projected_x);
    assert!(view.read(cx).query(BlockBounds(body)).is_some());

    view.update(cx, |view, cx| {
        view.select_source(opened.len(), opened.len(), cx);
        assert_eq!(
            view.paste_clipboard_item(&ClipboardItem::new_string(pasted.into()), false, cx),
            CommandOutcome::Executed
        );
        assert!(
            view.document()
                .blocks()
                .iter()
                .all(|block| block.kind().is_paragraph())
        );
        view.reveal_source(false, cx);
    });
    draw_window(window, cx);
    let table = view.read(cx).document().blocks()[6].id();
    let geometry = view
        .read(cx)
        .query(TableGeometry(table))
        .expect("rendered table");
    assert_eq!(geometry.row_spans.len(), 2);
    assert_eq!(geometry.column_spans.len(), 2);
    let mermaid = view.read(cx).document().blocks()[10]
        .read_data::<MermaidSpec>()
        .unwrap();
    assert_eq!(mermaid.source, "flowchart LR\nA --> B");
    assert_eq!(
        view.read(cx).source_buffer().unwrap().text(),
        format!("{opened}{pasted}")
    );

    window
        .update(cx, |_, window, cx| {
            window.dispatch_event(
                MouseDownEvent {
                    button: MouseButton::Left,
                    position: geometry.bounds.center(),
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
        })
        .expect("click table preview");
    assert!(
        view.read(cx).document().blocks()[6]
            .kind()
            .is_builtin_table()
    );
    assert!(
        view.read(cx)
            .source_selection()
            .is_some_and(|range| range.start >= opened.len())
    );
    assert_eq!(view.read(cx).document().blocks()[0].id(), heading);
    view.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_command(RichCommand::Undo, cx),
            CommandOutcome::Executed
        );
        assert_eq!(view.source_buffer().unwrap().text(), opened);

        let malformed = "|||||\r\n| --- | --- | --- |\r\n||||";
        view.set_source_buffer(SourceBuffer::new(String::new()), cx);
        view.select_source(0, 0, cx);
        assert_eq!(
            view.paste_clipboard_item(&ClipboardItem::new_string(malformed.into()), false, cx),
            CommandOutcome::Executed
        );
        let table = view.document().blocks()[0].kind().table_block().unwrap();
        assert_eq!(table.columns.len(), 4);
        assert_eq!(table.rows.len(), 2);
        assert_eq!(
            view.source_buffer().unwrap().text(),
            "|||||\r\n| --- | --- | --- | --- |\r\n|  |  |  |  |"
        );

        view.dispatch_command(RichCommand::Undo, cx);
        view.reveal_source(true, cx);
        view.paste_clipboard_item(&ClipboardItem::new_string(malformed.into()), false, cx);
        assert_eq!(view.source_buffer().unwrap().text(), malformed);
    });
}

pub(super) fn verify_phase4_table_tab_smart_chip_and_policy_middleware(cx: &mut App) {
    struct Phase4Middleware {
        cancel_chips: Rc<RefCell<bool>>,
        observed: Rc<RefCell<Vec<(&'static str, bool)>>>,
    }

    impl CommandMiddleware for Phase4Middleware {
        fn before_command(
            &mut self,
            command: &ResolvedCommand<'_>,
            context: &MiddlewareContext<'_>,
        ) -> CommandDecision {
            self.observed
                .borrow_mut()
                .push((command.id(), context.policy().can_activate_smart_chips()));
            if matches!(command.command(), RichCommand::ActivateSmartChip { .. })
                && *self.cancel_chips.borrow()
            {
                return CommandDecision::Cancel;
            }
            CommandDecision::Continue
        }
    }

    let mut document = Document::new();
    let mut chip_inline = InlineContent::empty();
    let chip_object_id = chip_inline.push_object(
        InlineObject::SmartChip {
            kind: ChipKind::Person,
            label: "Ada".to_owned(),
            accent: None,
        },
        InlineStyle::default(),
    );
    let chip_block_id = document.add_paragraph(chip_inline, BlockStyle::default());
    let cell_0_para = document.alloc_block_id();
    let cell_1_para = document.alloc_block_id();
    let cell_0_id = document.alloc_block_id();
    let cell_1_id = document.alloc_block_id();
    let table_id = document.alloc_block_id();
    document.push_block(BlockNode::new(
        table_id,
        BlockKind::table(TableBlock {
            columns: vec![ColumnSpec::Auto, ColumnSpec::Auto],
            column_kinds: Default::default(),
            rows: vec![TableRow {
                is_header: false,
                cells: vec![
                    TableCell::simple(
                        cell_0_id,
                        vec![BlockNode::new(
                            cell_0_para,
                            BlockKind::paragraph(InlineContent::plain("A")),
                            BlockStyle::default(),
                        )],
                    ),
                    TableCell::simple(
                        cell_1_id,
                        vec![BlockNode::new(
                            cell_1_para,
                            BlockKind::paragraph(InlineContent::plain("B")),
                            BlockStyle::default(),
                        )],
                    ),
                ],
            }],
            border_style: TableBorderStyle::default(),
        }),
        BlockStyle::default(),
    ));
    for index in 0..30 {
        document.add_paragraph(
            InlineContent::plain(format!("Spacer line {index} for page scrolling.")),
            BlockStyle::default(),
        );
    }

    let cancel_chips = Rc::new(RefCell::new(false));
    let observed = Rc::new(RefCell::new(Vec::new()));
    let chip_events = Rc::new(RefCell::new(0usize));

    let view_slot: Rc<RefCell<Option<Entity<RichDocumentView>>>> = Rc::new(RefCell::new(None));
    let view_capture = Rc::clone(&view_slot);
    let cancel_for_build = Rc::clone(&cancel_chips);
    let observed_for_build = Rc::clone(&observed);
    let window = cx
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.0), px(0.0)),
                    size(px(800.0), px(300.0)),
                ))),
                ..Default::default()
            },
            move |_window, cx| {
                let view = cx.new(|cx| {
                    let mut view = RichDocumentView::new(document, cx);
                    view.add_middleware(Phase4Middleware {
                        cancel_chips: cancel_for_build,
                        observed: observed_for_build,
                    });
                    view
                });
                *view_capture.borrow_mut() = Some(view.clone());
                view
            },
        )
        .expect("open phase 4 window");
    let view = view_slot.borrow().clone().expect("phase 4 view");
    let chip_events_sub = Rc::clone(&chip_events);
    cx.subscribe(&view, move |_view, event, _cx| {
        if matches!(event, RichDocumentEvent::SmartChipActivated { .. }) {
            *chip_events_sub.borrow_mut() += 1;
        }
    })
    .detach();

    draw_window(window.into(), cx);

    // 1. Read-only Tab navigation inside a table never mutates document or history.
    view.update(cx, |view, cx| {
        let pos = view.document().doc_pos_for_block(cell_0_para, 0).unwrap();
        view.dispatch_command(
            RichCommand::SetSelection(Some(Box::new(DocumentSelection::caret(
                pos,
                Affinity::Downstream,
            )))),
            cx,
        );
    });
    window
        .update(cx, |view, window, cx| {
            window.focus(&view.focus_handle, cx);
            window.dispatch_action(Box::new(Indent), cx);
        })
        .expect("focus and tab in read-only table");
    view.read_with(cx, |view, _| {
        assert_eq!(
            view.query(gpui_rich::model::query::SelectionState)
                .selection
                .and_then(|sel| match sel {
                    DocumentSelection::Text { focus, .. } => focus.leaf_block_id(),
                    DocumentSelection::TableCells { .. } => None,
                }),
            Some(cell_1_para)
        );
    });
    // Tab at the final cell in read-only mode must not insert a row or touch history.
    window
        .update(cx, |_view, window, cx| {
            window.dispatch_action(Box::new(Indent), cx);
        })
        .expect("tab at boundary in read-only table");
    view.read_with(cx, |view, _| {
        let rows = view
            .document()
            .find_block(table_id)
            .unwrap()
            .kind()
            .table_block()
            .unwrap()
            .rows
            .len();
        assert_eq!(rows, 1);
        assert!(!view.query(ToolbarState).can_undo);
    });

    // 2. Editable mode: NavigateTableCell at last cell is still non-mutating NoOp,
    //    while Tab action resolves to a distinct undoable InsertTableRow command.
    view.update(cx, |view, cx| {
        view.configure(
            ViewConfigPatch::new().with_policy(ConfigChange::Set(InteractionPolicy::editable())),
            cx,
        );
        assert_eq!(
            view.dispatch_command(RichCommand::NavigateTableCell { forward: true }, cx),
            CommandOutcome::NoOp
        );
        assert!(!view.query(ToolbarState).can_undo);
    });
    observed.borrow_mut().clear();
    window
        .update(cx, |_view, window, cx| {
            window.dispatch_action(Box::new(Indent), cx);
        })
        .expect("tab at final cell in editable table");
    assert!(
        observed
            .borrow()
            .iter()
            .any(|(id, _)| *id == "rich.table.insert_row"),
        "editable Tab at last cell must dispatch InsertTableRow through middleware"
    );
    view.update(cx, |view, cx| {
        let rows = view
            .document()
            .find_block(table_id)
            .unwrap()
            .kind()
            .table_block()
            .unwrap()
            .rows
            .len();
        assert_eq!(rows, 2);
        assert!(view.query(ToolbarState).can_undo);
        assert_eq!(
            view.dispatch_command(RichCommand::Undo, cx),
            CommandOutcome::Executed
        );
        let rows_after_undo = view
            .document()
            .find_block(table_id)
            .unwrap()
            .kind()
            .table_block()
            .unwrap()
            .rows
            .len();
        assert_eq!(rows_after_undo, 1);
    });

    // 3. Static preview blocks smart-chip popovers and events; middleware can cancel activation.
    view.update(cx, |view, cx| {
        view.configure(
            ViewConfigPatch::new()
                .with_policy(ConfigChange::Set(InteractionPolicy::static_preview())),
            cx,
        );
        observed.borrow_mut().clear();
        assert_eq!(
            view.dispatch_command(
                RichCommand::ActivateSmartChip {
                    block_id: chip_block_id,
                    object_id: chip_object_id,
                },
                cx,
            ),
            CommandOutcome::RejectedByPolicy
        );
        assert_eq!(
            observed.borrow().last().copied(),
            Some(("rich.navigation.activate_smart_chip", false))
        );
        assert_eq!(*chip_events.borrow(), 0);

        view.configure(
            ViewConfigPatch::new().with_policy(ConfigChange::Set(InteractionPolicy::viewer())),
            cx,
        );
        *cancel_chips.borrow_mut() = true;
        assert_eq!(
            view.dispatch_command(
                RichCommand::ActivateSmartChip {
                    block_id: chip_block_id,
                    object_id: chip_object_id,
                },
                cx,
            ),
            CommandOutcome::Cancelled
        );
        assert_eq!(*chip_events.borrow(), 0);

        *cancel_chips.borrow_mut() = false;
        assert_eq!(
            view.dispatch_command(
                RichCommand::ActivateSmartChip {
                    block_id: chip_block_id,
                    object_id: chip_object_id,
                },
                cx,
            ),
            CommandOutcome::Executed
        );
    });
    assert_eq!(*chip_events.borrow(), 1);

    // 4. PageDown / PageUp GPUI actions scroll by viewport height via RichCommand::ScrollBy.
    draw_window(window.into(), cx);
    window
        .update(cx, |_view, window, cx| {
            window.dispatch_action(Box::new(PageDown), cx);
        })
        .expect("page down");
    let scrolled_y = view
        .read(cx)
        .query(gpui_rich::gpui::view::ViewState)
        .scroll_y;
    assert!(
        scrolled_y > 0.0,
        "PageDown must scroll down by viewport height"
    );
    window
        .update(cx, |_view, window, cx| {
            window.dispatch_action(Box::new(PageUp), cx);
        })
        .expect("page up");
    assert!(
        view.read(cx)
            .query(gpui_rich::gpui::view::ViewState)
            .scroll_y
            < scrolled_y,
        "PageUp must scroll back up"
    );
}
