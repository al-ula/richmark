use super::*;

pub(super) fn verify_canvas_reorder_and_native_drop(cx: &mut App) {
    let mut document = Document::new();
    let first = document.add_paragraph(InlineContent::plain("One"), BlockStyle::default());
    let second = document.add_paragraph(InlineContent::plain("Two"), BlockStyle::default());
    let (handle, view) = gpui_kit::open_window(fixed_window_options(420.0, 260.0), cx, |_, cx| {
        cx.new(|cx| {
            RichDocumentView::new_with_config(
                document,
                gpui_rich::gpui::view::ViewConfig::default()
                    .with_policy(InteractionPolicy::editable())
                    .with_emit_hover_events(true),
                cx,
            )
        })
    })
    .expect("open canvas");
    let events = Rc::new(RefCell::new(Vec::new()));
    let captured = events.clone();
    cx.subscribe(&view, move |_, event, _| {
        captured.borrow_mut().push(event.clone());
    })
    .detach();
    draw_window(handle, cx);
    let first_bounds = view
        .read(cx)
        .query(BlockBounds(first))
        .expect("first bounds");
    let second_bounds = view
        .read(cx)
        .query(BlockBounds(second))
        .expect("second bounds");
    let start = point(first_bounds.origin.x + px(5.0), first_bounds.center().y);
    let drop = point(
        second_bounds.origin.x + px(5.0),
        second_bounds.bottom() - px(1.0),
    );
    handle
        .update(cx, |_, window, cx| {
            for _ in 0..2 {
                window.dispatch_event(
                    MouseMoveEvent {
                        position: start,
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
            }
            assert_eq!(
                view.read(cx).query(CurrentHoverTarget),
                Some(HoverTarget::Block(first))
            );
            window.dispatch_event(
                MouseDownEvent {
                    button: MouseButton::Right,
                    position: start,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );

            assert!(view.update(cx, |view, cx| {
                view.start_canvas_drag(CanvasDragSource::Block(first), start, window, cx)
            }));
            window.dispatch_event(
                MouseMoveEvent {
                    position: drop,
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                MouseUpEvent {
                    button: MouseButton::Left,
                    position: drop,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                }
                .to_platform_input(),
                cx,
            );
        })
        .expect("dispatch canvas input");
    let view_state = view.read(cx);
    assert_eq!(view_state.document().blocks()[0].id(), second);
    assert!(
        view_state
            .query(gpui_rich::model::query::SelectionState)
            .selection
            .is_none(),
        "reorder must not start text selection"
    );
    view.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_command(RichCommand::Undo, cx),
            CommandOutcome::Executed
        );
    });
    draw_window(handle, cx);
    let first_bounds = view
        .read(cx)
        .query(BlockBounds(first))
        .expect("first bounds after undo");
    let file_position = point(first_bounds.origin.x + px(5.0), first_bounds.center().y);

    let path = std::path::PathBuf::from("/not-required-to-exist/gpui-rich-phase-5.txt");
    handle
        .update(cx, |_, window, cx| {
            window.dispatch_event(
                FileDropEvent::Entered {
                    position: file_position,
                    paths: ExternalPaths(std::iter::once(path.clone()).collect()),
                }
                .to_platform_input(),
                cx,
            );
            window.draw(cx).clear(cx);
            window.dispatch_event(
                FileDropEvent::Submit {
                    position: file_position,
                }
                .to_platform_input(),
                cx,
            );
        })
        .expect("dispatch platform file drop");
    view.update(cx, |view, cx| {
        view.dispatch_command(RichCommand::SetZoom(1.25), cx);
    });
    draw_window(handle, cx);
    draw_window(handle, cx);
    let events = events.borrow();
    assert_eq!(
        events
            .iter()
            .take_while(|event| !matches!(event, RichDocumentEvent::ContextMenuRequested { .. }))
            .filter(|event| {
                matches!(event, RichDocumentEvent::HoverChanged {
                    target: Some(HoverTarget::Block(id))
                } if *id == first)
            })
            .count(),
        1,
        "repeat moves must not emit a second event at the same target"
    );
    assert!(events.iter().any(|event| matches!(
        event,
        RichDocumentEvent::ContextMenuRequested { position, target: Some(_) } if *position == start
    )));
    assert!(
        events.iter().any(|event| matches!(
            event,
            RichDocumentEvent::FilesDropped { paths, pos }
                if paths == std::slice::from_ref(&path) && pos.leaf_block_id() == Some(first)
        )),
        "expected the native drop at the first block; observed {events:?}"
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(
                event,
                RichDocumentEvent::ViewportChanged { zoom, .. } if *zoom == 1.25
            ))
            .count(),
        1
    );
    let view_state = view.read(cx);
    assert_eq!(view_state.document().blocks()[0].id(), first);
    assert!(
        !view_state.query(ToolbarState).can_undo,
        "file drop must not edit the document"
    );
}

pub(super) fn verify_reversible_input_rules(cx: &mut App) {
    use gpui_rich::gpui::view::{InputRule, InputRuleContext, InputRuleFeature, InputRuleMatch};
    use gpui_rich::model::command::{MoveDirection, MoveUnit};

    struct ArrowRule;

    impl InputRule for ArrowRule {
        fn feature(&self) -> InputRuleFeature {
            InputRuleFeature::Text
        }

        fn plan(&self, context: &InputRuleContext<'_>) -> Option<InputRuleMatch> {
            if context.typed() != ">" || !context.prefix().ends_with('-') {
                return None;
            }
            let start = context.caret().offset - 1;
            let block_id = context.block().id();
            Some(
                Transaction::new(vec![
                    Step::DeleteRange {
                        block_id,
                        range: start..context.caret().offset,
                    },
                    Step::InsertText {
                        block_id,
                        offset: start,
                        text: "→".into(),
                        style: None,
                    },
                ])
                .with_selections(None, Some(context.caret_at(start + "→".len())))
                .into(),
            )
        }
    }

    let backspace = RichCommand::Delete {
        direction: MoveDirection::Backward,
        unit: MoveUnit::Grapheme,
    };
    for (prefix, typed, converted, literal, bold) in [
        ("**é*", "*", "é", "**é**", true),
        ("é-", ">", "é→", "é->", false),
    ] {
        let mut document = Document::new();
        let id = document.add_paragraph(InlineContent::plain(prefix), BlockStyle::default());
        let position = document.doc_pos_for_block(id, prefix.len()).unwrap();
        let mut policy = InteractionPolicy::editable();
        policy.editing.input_rules = true;
        policy.editing.formatting.lists = false;
        let view = cx.new(|cx| {
            let mut view = RichDocumentView::new_with_config(
                document,
                gpui_rich::gpui::view::ViewConfig::default().with_policy(policy),
                cx,
            );
            view.dispatch_command(
                RichCommand::SetSelection(Some(Box::new(DocumentSelection::caret(
                    position,
                    Affinity::Downstream,
                )))),
                cx,
            );
            richmark::markdown::input::register_markdown_input_rules(&mut view);
            view.register_input_rule(ArrowRule);
            view
        });
        view.update(cx, |view, cx| {
            let inline = |document: &Document| {
                document
                    .find_block(id)
                    .unwrap()
                    .kind()
                    .inline_content()
                    .unwrap()
                    .clone()
            };
            assert_eq!(
                view.dispatch_command(RichCommand::InsertText(typed.into()), cx),
                CommandOutcome::Executed
            );
            let formatted = inline(view.document());
            assert_eq!(formatted.text, converted);
            if bold {
                assert_eq!(
                    formatted.style_at_caret("é".len()).weight,
                    Some(gpui_rich::model::style::FontWeight::BOLD)
                );
            }
            assert_eq!(
                view.dispatch_command(backspace.clone(), cx),
                CommandOutcome::Executed
            );
            let restored = inline(view.document());
            assert_eq!(restored.text, literal);
            assert_eq!(restored.style_at_caret(literal.len()).weight, None);
            assert_eq!(
                view.query(gpui_rich::model::query::SelectionState)
                    .selection,
                view.document()
                    .doc_pos_for_block(id, literal.len())
                    .map(|pos| DocumentSelection::caret(pos, Affinity::Downstream))
            );
            assert_eq!(
                view.dispatch_command(backspace.clone(), cx),
                CommandOutcome::Executed
            );
            assert_eq!(inline(view.document()).text, prefix);
        });
    }
}

pub(super) fn verify_range_commits_are_atomic(cx: &mut App) {
    use gpui_rich::gpui::completion::{
        CompletionAccept, CompletionItem, CompletionProvider, CompletionQueryContext,
        CompletionQueryResult, CompletionTrigger,
    };
    use gpui_rich::gpui::view::{Enter, ToolbarState, ViewConfig, ViewState};
    use gpui_rich::model::query::SelectionState;
    use std::cell::Cell;

    struct HeadingCompletion([CompletionTrigger; 1]);
    impl CompletionProvider for HeadingCompletion {
        fn id(&self) -> &'static str {
            "acme.test.heading"
        }

        fn triggers(&self) -> &[CompletionTrigger] {
            &self.0
        }

        fn query(
            &self,
            _: &CompletionQueryContext<'_>,
            _: gpui_kit::WeakEntity<RichDocumentView>,
            _: &mut App,
        ) -> CompletionQueryResult {
            CompletionQueryResult::Ready(vec![CompletionItem::new(
                "heading",
                "Heading",
                CompletionAccept::command(RichCommand::SetHeading(Some(1))),
            )])
        }
    }

    struct CancelRangeCommit(Rc<Cell<bool>>);
    impl CommandMiddleware for CancelRangeCommit {
        fn before_command(
            &mut self,
            command: &ResolvedCommand<'_>,
            _: &MiddlewareContext<'_>,
        ) -> CommandDecision {
            if self.0.get()
                && matches!(
                    command.command(),
                    RichCommand::SetHeading(_) | RichCommand::ReplaceText { .. }
                )
            {
                CommandDecision::Cancel
            } else {
                CommandDecision::Continue
            }
        }
    }

    let mut document = Document::new();
    let block = document.add_paragraph(InlineContent::plain("/head rest"), BlockStyle::default());
    let cancel = Rc::new(Cell::new(true));
    let cancel_for_middleware = cancel.clone();
    let (handle, view) =
        gpui_kit::open_window(fixed_window_options(420.0, 260.0), cx, move |_, cx| {
            cx.new(|cx| {
                let mut view = RichDocumentView::new_with_config(
                    document,
                    ViewConfig::default().with_policy(InteractionPolicy::editable()),
                    cx,
                );
                view.add_middleware(CancelRangeCommit(cancel_for_middleware));
                view.register_completion_provider(HeadingCompletion([CompletionTrigger::prefix(
                    "/",
                )]))
                .expect("register heading completion");
                view
            })
        })
        .expect("open completion view");
    let selection = DocumentSelection::caret(DocPos::top_level(block, 5), Affinity::Downstream);
    view.update(cx, |view, cx| {
        view.dispatch_command(
            RichCommand::SetSelection(Some(Box::new(selection.clone()))),
            cx,
        );
    });
    let revision = view.read(cx).query(ViewState).document_revision;
    let accept = |cx: &mut App| {
        handle
            .update(cx, |_, window, cx| {
                let focus = view.read(cx).focus_handle.clone();
                window.focus(&focus, cx);
                view.update(cx, |view, cx| assert!(view.trigger_completion(cx)));
                window.draw(cx).clear(cx);
                focus.dispatch_action(&Enter, window, cx);
            })
            .expect("accept heading completion");
    };
    let inline = |view: &RichDocumentView| {
        view.document()
            .find_block(block)
            .and_then(|block| block.kind().inline_content())
            .expect("text block")
            .text
            .clone()
    };

    accept(cx);
    assert_eq!(inline(view.read(cx)), "/head rest");
    assert_eq!(
        view.read(cx).query(SelectionState).selection,
        Some(selection.clone())
    );
    assert_eq!(view.read(cx).query(ViewState).document_revision, revision);
    assert!(!view.read(cx).query(ToolbarState).can_undo);

    cancel.set(false);
    accept(cx);
    assert_eq!(inline(view.read(cx)), " rest");
    assert_eq!(
        view.read(cx)
            .document()
            .find_block(block)
            .and_then(|block| block.kind().heading_data())
            .map(|heading| heading.level),
        Some(1),
    );
    assert_eq!(
        view.read(cx).query(ViewState).document_revision,
        revision + 1
    );
    assert_eq!(view.read(cx).query(ToolbarState).undo_len, 1);
    view.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_command(RichCommand::Undo, cx),
            CommandOutcome::Executed
        );
        assert_eq!(
            view.query(SelectionState).selection,
            Some(selection.clone())
        );
    });
    assert_eq!(inline(view.read(cx)), "/head rest");

    cancel.set(true);
    let replace_from_ime = |cx: &mut App| {
        handle
            .update(cx, |_, window, cx| {
                view.update(cx, |view, cx| {
                    gpui_kit::EntityInputHandler::replace_text_in_range(
                        view,
                        Some(5..10),
                        " ending",
                        window,
                        cx,
                    );
                });
            })
            .expect("replace text through IME");
    };
    replace_from_ime(cx);
    assert_eq!(inline(view.read(cx)), "/head rest");
    assert_eq!(
        view.read(cx).query(SelectionState).selection,
        Some(selection)
    );
    assert!(!view.read(cx).query(ToolbarState).can_undo);
    cancel.set(false);
    replace_from_ime(cx);
    assert_eq!(inline(view.read(cx)), "/head ending");
    assert_eq!(view.read(cx).query(ToolbarState).undo_len, 1);
}

pub(super) fn verify_markdown_code_fence_completion(cx: &mut App) {
    use gpui_rich::model::source::SourceBuffer;
    use richmark::markdown::codec::MarkdownSourcePresentation;

    let editor = cx.new(|cx| {
        let mut view = RichDocumentView::new_source(SourceBuffer::new("``".into()), cx);
        view.set_source_presentation(Some(Box::new(MarkdownSourcePresentation::default())), cx);
        view
    });
    editor.update(cx, |view, cx| {
        view.select_source(2, 2, cx);
        view.dispatch_command(RichCommand::InsertText("`".into()), cx);
        assert_eq!(view.source_buffer().unwrap().text(), "```");
        assert_eq!(view.source_selection(), Some(3..3));
        assert_eq!(
            view.dispatch_command(RichCommand::SplitBlock, cx),
            CommandOutcome::Executed
        );
        assert_eq!(view.source_buffer().unwrap().text(), "```\n\n```");
        assert_eq!(view.source_selection(), Some(4..4));
        view.dispatch_command(RichCommand::Undo, cx);
        assert_eq!(view.source_buffer().unwrap().text(), "```");
        assert_eq!(view.source_selection(), Some(3..3));
        view.dispatch_command(RichCommand::Redo, cx);
        view.dispatch_command(RichCommand::InsertText("code".into()), cx);
        assert_eq!(view.source_buffer().unwrap().text(), "```\ncode\n```");

        let opening = "Intro\r\n\r\n  ~~~~rust";
        view.set_source_buffer(SourceBuffer::new(opening.into()), cx);
        view.select_source(opening.len(), opening.len(), cx);
        view.dispatch_command(RichCommand::SplitBlock, cx);
        assert_eq!(
            view.source_buffer().unwrap().text(),
            "Intro\r\n\r\n  ~~~~rust\r\n\r\n  ~~~~"
        );
        let body_start = opening.len() + 2;
        assert_eq!(view.source_selection(), Some(body_start..body_start));
        view.dispatch_command(RichCommand::SplitBlock, cx);
        assert_eq!(
            view.source_buffer().unwrap().text(),
            "Intro\r\n\r\n  ~~~~rust\r\n\r\n\r\n  ~~~~"
        );

        view.set_source_buffer(SourceBuffer::new("```".into()), cx);
        view.reveal_source(true, cx);
        view.select_source(3, 3, cx);
        view.dispatch_command(RichCommand::SplitBlock, cx);
        assert_eq!(view.source_buffer().unwrap().text(), "```\n");
    });
}

pub(super) fn verify_custom_code_block_completion(cx: &mut App) {
    use gpui_rich::model::source::{
        SourceBlockInteraction, SourceBlockMapping, SourceBlockPresentation, SourceBuffer,
        SourceChangeSet, SourceEdit, SourceLinePresentation, SourcePresentation,
        SourceRichPresentation,
    };

    struct BlockSyntax(bool);

    impl SourcePresentation for BlockSyntax {
        fn project(
            &mut self,
            _: &SourceBuffer,
            _: Option<&SourceChangeSet>,
        ) -> Vec<SourceLinePresentation> {
            Vec::new()
        }

        fn project_rich(
            &mut self,
            source: &SourceBuffer,
            _: Option<&SourceChangeSet>,
        ) -> SourceRichPresentation {
            let first = source.lines()[0].clone();
            SourceRichPresentation {
                blocks: vec![SourceBlockPresentation {
                    lines: 0..1,
                    block: BlockNode::new(
                        BlockId(0),
                        BlockKind::code_block(None, InlineContent::empty()),
                        BlockStyle::default(),
                    ),
                    interaction: SourceBlockInteraction::Interactive,
                    mapping: SourceBlockMapping::CodeBlock {
                        language: first.end..first.end,
                        body_lines: Vec::new(),
                        closing_line: None,
                    },
                }],
                ..Default::default()
            }
        }

        fn complete_code_block(
            &self,
            source: &SourceBuffer,
            line: usize,
        ) -> Option<(SourceEdit, usize)> {
            let end = source.lines().get(line)?.end;
            self.0.then(|| {
                (
                    SourceEdit {
                        range: end..end,
                        text: "\n\n[end]".into(),
                    },
                    end + 1,
                )
            })
        }
    }

    for (enabled, expected) in [(false, "[begin]\n"), (true, "[begin]\n\n[end]")] {
        let editor = cx.new(|cx| {
            let mut view = RichDocumentView::new_source(SourceBuffer::new("[begin]".into()), cx);
            view.set_source_presentation(Some(Box::new(BlockSyntax(enabled))), cx);
            view
        });
        editor.update(cx, |view, cx| {
            view.select_source(7, 7, cx);
            assert_eq!(
                view.dispatch_command(RichCommand::SplitBlock, cx),
                CommandOutcome::Executed
            );
            assert_eq!(view.source_buffer().unwrap().text(), expected);
        });
    }
}
