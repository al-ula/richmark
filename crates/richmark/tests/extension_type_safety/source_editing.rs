use super::*;

pub(super) fn verify_nested_source_mapping(cx: &mut App) {
    use gpui_rich::gpui::view::CaretBounds;
    use gpui_rich::model::command::{MoveDirection, MoveUnit};
    use gpui_rich::model::source::{
        SourceBlockInteraction, SourceBlockMapping, SourceBlockPresentation, SourceBuffer,
        SourceChangeSet, SourceLinePresentation, SourcePresentation, SourceRichPresentation,
        SourceTextMap,
    };

    struct NestedPresentation;

    impl SourcePresentation for NestedPresentation {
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
            let [first, second, third] = source.lines() else {
                return SourceRichPresentation::default();
            };
            let mut maps = Vec::new();
            let mut leaf = |range: &std::ops::Range<usize>| {
                let text = &source.text()[range.clone()];
                maps.push(SourceTextMap {
                    source: range.clone(),
                    substitutions: Vec::new(),
                    hidden: if text.starts_with('@') {
                        std::iter::once(0..1).collect()
                    } else {
                        Vec::new()
                    },
                });
                BlockNode::new(
                    BlockId(0),
                    BlockKind::paragraph(InlineContent::plain(text)),
                    BlockStyle::default(),
                )
            };
            let first_leaf = leaf(first);
            let inner = BlockNode::new(
                BlockId(0),
                BlockKind::blockquote(vec![leaf(second), leaf(third)]),
                BlockStyle::default(),
            );
            SourceRichPresentation {
                blocks: vec![SourceBlockPresentation {
                    lines: 0..3,
                    block: BlockNode::new(
                        BlockId(0),
                        BlockKind::blockquote(vec![first_leaf, inner]),
                        BlockStyle::default(),
                    ),
                    interaction: SourceBlockInteraction::Interactive,
                    mapping: SourceBlockMapping::TextLeaves(maps),
                }],
                ..Default::default()
            }
        }
    }

    let original = "@alpha\r\n@beta\r\n@gamma";
    let second = original.find("@beta").unwrap();
    let third = original.find("@gamma").unwrap();
    let (window, view) = gpui_kit::open_window(fixed_window_options(720.0, 720.0), cx, |_, cx| {
        cx.new(|cx| {
            let mut view = RichDocumentView::new_source(SourceBuffer::new(original.into()), cx);
            view.set_source_presentation(Some(Box::new(NestedPresentation)), cx);
            view
        })
    })
    .expect("open nested source window");

    let caret = |offset, cx: &mut App| {
        view.update(cx, |view, cx| view.select_source(offset, offset, cx));
        draw_window(window, cx);
        assert_eq!(view.read(cx).source_selection(), Some(offset..offset));
        view.read(cx).query(CaretBounds).unwrap().origin
    };
    let second_origin = caret(second, cx);
    assert_eq!(caret(second + 1, cx), second_origin);
    assert!(caret(third + 1, cx).y > second_origin.y);

    view.update(cx, |view, cx| {
        view.select_source(second + 2, second + 2, cx);
        assert_eq!(
            view.dispatch_command(
                RichCommand::MoveCaret {
                    direction: MoveDirection::Forward,
                    unit: MoveUnit::Paragraph,
                    extend_selection: true,
                },
                cx,
            ),
            CommandOutcome::Executed,
        );
        assert_eq!(view.source_selection(), Some(second + 2..third));
        assert_eq!(
            view.dispatch_command(RichCommand::InsertText("Z".into()), cx),
            CommandOutcome::Executed,
        );
        assert_eq!(view.source_buffer().unwrap().text(), "@alpha\r\n@bZ@gamma");
        assert_eq!(
            view.dispatch_command(RichCommand::Undo, cx),
            CommandOutcome::Executed
        );
        assert_eq!(view.source_selection(), Some(second + 2..third));
        view.reveal_source(true, cx);
        assert_eq!(view.source_selection(), Some(second + 2..third));
        view.reveal_source(false, cx);
        assert_eq!(view.source_selection(), Some(second + 2..third));
        assert_eq!(view.source_buffer().unwrap().text(), original);
    });
}

pub(super) fn verify_markdown_paragraph_editing(cx: &mut App) {
    use gpui_rich::gpui::view::CaretBounds;
    use gpui_rich::model::command::{MoveDirection, MoveUnit};
    use gpui_rich::model::source::SourceBuffer;
    use gpui_rich::model::style::FontWeight;
    use richmark::markdown::codec::MarkdownSourcePresentation;

    let original = "**first\r\n  second**  \r\nthird\\\nfourth\r\n\r\nnext";
    let (window, view) = gpui_kit::open_window(fixed_window_options(720.0, 720.0), cx, |_, cx| {
        cx.new(|cx| {
            let mut view = RichDocumentView::new_source(SourceBuffer::new(original.into()), cx);
            view.set_source_presentation(
                Some(Box::new(
                    MarkdownSourcePresentation::default().with_paragraph_mode(true),
                )),
                cx,
            );
            view
        })
    })
    .expect("open Markdown paragraph window");

    let first = original.find("first").unwrap();
    let second = original.find("second").unwrap();
    let third = original.find("third").unwrap();
    let fourth = original.find("fourth").unwrap();
    let caret_y = |offset, cx: &mut App| {
        view.update(cx, |view, cx| view.select_source(offset, offset, cx));
        draw_window(window, cx);
        assert_eq!(view.read(cx).source_selection(), Some(offset..offset));
        view.read(cx).query(CaretBounds).unwrap().origin.y
    };
    let first_y = caret_y(first, cx);
    assert_eq!(caret_y(second, cx), first_y);
    let third_y = caret_y(third, cx);
    assert!(third_y > first_y);
    assert!(caret_y(fourth, cx) > third_y);
    let blank = view.read(cx).document().blocks()[4].id();
    assert!(view.read(cx).query(BlockBounds(blank)).is_none());
    let document = view.read(cx).document();
    assert!(
        view.read(cx)
            .query(BlockBounds(document.blocks()[1].id()))
            .is_none()
    );
    let inline = document.blocks()[0].kind().inline_content().unwrap();
    assert!(inline.spans.iter().any(|span| {
        span.style.weight == Some(FontWeight::BOLD)
            && &inline.text[span.range.clone()] == "first second"
    }));

    view.update(cx, |view, cx| {
        let source_text = |view: &RichDocumentView| view.source_buffer().unwrap().text().to_owned();
        let undo = |view: &mut RichDocumentView, cx: &mut Context<RichDocumentView>| {
            assert_eq!(
                view.dispatch_command(RichCommand::Undo, cx),
                CommandOutcome::Executed
            );
            assert_eq!(source_text(view), original);
        };
        view.select_source(first, first, cx);
        assert_eq!(
            view.dispatch_command(
                RichCommand::MoveCaret {
                    direction: MoveDirection::Forward,
                    unit: MoveUnit::Paragraph,
                    extend_selection: false,
                },
                cx,
            ),
            CommandOutcome::Executed,
        );
        let separator = original.find("\r\n\r\n").unwrap() + 2;
        let next = separator + 2;
        assert_eq!(view.source_selection(), Some(next..next));

        let seam = original.find("\r\n  ").unwrap();
        for offset in [seam, second] {
            view.select_source(offset, offset, cx);
            assert_eq!(
                view.dispatch_command(RichCommand::SplitBlock, cx),
                CommandOutcome::Executed
            );
            assert_eq!(
                source_text(view),
                original.replacen("\r\n  ", "\r\n\r\n  ", 1)
            );
            assert_eq!(
                view.source_selection().unwrap().start,
                if offset == seam { seam + 4 } else { second + 2 }
            );
            undo(view, cx);
        }

        view.select_source(next, next, cx);
        assert_eq!(
            view.dispatch_command(
                RichCommand::Delete {
                    direction: MoveDirection::Backward,
                    unit: MoveUnit::Grapheme,
                },
                cx
            ),
            CommandOutcome::Executed,
        );
        assert_eq!(source_text(view), original.replacen("\r\n\r\n", "", 1));
        undo(view, cx);

        view.select_source(second, second, cx);
        assert_eq!(
            view.dispatch_command(
                RichCommand::Delete {
                    direction: MoveDirection::Backward,
                    unit: MoveUnit::Grapheme,
                },
                cx
            ),
            CommandOutcome::Executed,
        );
        assert_eq!(source_text(view), original.replacen("\r\n  ", "", 1));
        undo(view, cx);
        assert_eq!(view.source_selection(), Some(second..second));

        let split = third + 2;
        for (command, inserted) in [
            (RichCommand::SplitBlock, "\n\n"),
            (RichCommand::InsertSoftBreak, "\n"),
        ] {
            view.select_source(split, split, cx);
            assert_eq!(view.dispatch_command(command, cx), CommandOutcome::Executed);
            assert_eq!(
                source_text(view),
                format!("{}{inserted}{}", &original[..split], &original[split..])
            );
            let caret = split + inserted.len();
            assert_eq!(view.source_selection(), Some(caret..caret));
            undo(view, cx);
        }

        view.select_source(second, second, cx);
        view.reveal_source(true, cx);
        assert_eq!(view.source_selection(), Some(second..second));
        assert_eq!(source_text(view), original);
        assert_eq!(
            view.dispatch_command(RichCommand::SplitBlock, cx),
            CommandOutcome::Executed
        );
        assert_eq!(
            source_text(view),
            format!("{}\r\n{}", &original[..second], &original[second..])
        );
        undo(view, cx);
        view.reveal_source(false, cx);
        assert_eq!(view.source_selection(), Some(second..second));
        assert_eq!(source_text(view), original);
    });

    let spaced = "Alpha  \r\n    Beta\\\r\nGamma\r\nDelta\r\n\r\n\r\nEpsilon";
    view.update(cx, |view, cx| {
        view.set_source_buffer(SourceBuffer::new(spaced.into()), cx);
    });
    let alpha = caret_y(0, cx);
    let beta = caret_y(spaced.find("Beta").unwrap(), cx);
    let gamma = caret_y(spaced.find("Gamma").unwrap(), cx);
    assert!(alpha < beta && beta < gamma);
    assert_eq!(caret_y(spaced.find("Delta").unwrap(), cx), gamma);
    for line in [4, 5] {
        let blank = view.read(cx).document().blocks()[line].id();
        assert!(view.read(cx).query(BlockBounds(blank)).is_none());
    }
    view.update(cx, |view, cx| {
        view.set_source_presentation(
            Some(Box::new(
                MarkdownSourcePresentation::default()
                    .with_paragraph_mode(true)
                    .with_visible_soft_breaks(true),
            )),
            cx,
        );
    });
    let gamma = caret_y(spaced.find("Gamma").unwrap(), cx);
    assert!(caret_y(spaced.find("Delta").unwrap(), cx) > gamma);

    let boundary = "Alpha  \r\n\r\n\r\nBeta";
    view.update(cx, |view, cx| {
        view.set_source_buffer(SourceBuffer::new(boundary.into()), cx);
    });
    draw_window(window, cx);
    for line in [1, 2] {
        let blank = view.read(cx).document().blocks()[line].id();
        assert!(view.read(cx).query(BlockBounds(blank)).is_none());
    }
    assert_eq!(view.read(cx).source_buffer().unwrap().text(), boundary);

    for original in ["Alpha\r\nBeta", "Alpha  \r\nBeta", "Alpha\\\r\nBeta"] {
        let caret = original.find("Beta").unwrap();
        view.update(cx, |view, cx| {
            view.set_source_buffer(SourceBuffer::new(original.into()), cx);
            view.select_source(caret, caret, cx);
            assert_eq!(
                view.dispatch_command(RichCommand::SplitBlock, cx),
                CommandOutcome::Executed
            );
            assert_eq!(view.source_buffer().unwrap().text(), "Alpha\r\n\r\nBeta");
            assert_eq!(view.source_selection(), Some(9..9));
        });
    }

    for visible in [false, true] {
        view.update(cx, |view, cx| {
            view.set_source_buffer(SourceBuffer::new("Alpha Beta".into()), cx);
            view.set_source_presentation(
                Some(Box::new(
                    MarkdownSourcePresentation::default()
                        .with_paragraph_mode(true)
                        .with_visible_soft_breaks(visible),
                )),
                cx,
            );
            view.select_source(6, 6, cx);
            assert_eq!(
                view.dispatch_command(RichCommand::InsertSoftBreak, cx),
                CommandOutcome::Executed
            );
            assert_eq!(view.source_buffer().unwrap().text(), "Alpha \nBeta");
            assert_eq!(view.source_selection(), Some(7..7));
            assert_eq!(
                view.dispatch_command(RichCommand::InsertSoftBreak, cx),
                CommandOutcome::NoOp
            );
        });
        let alpha_y = caret_y(0, cx);
        let beta_y = caret_y(7, cx);
        assert_eq!(beta_y > alpha_y, visible);
    }

    for marker in ["  ", "   ", "\\", "\\\\"] {
        let hard = marker != "\\\\";
        let original = format!("Alpha{marker}Beta");
        let caret = "Alpha".len() + marker.len();
        view.update(cx, |view, cx| {
            view.set_source_buffer(SourceBuffer::new(original.clone()), cx);
            view.set_source_presentation(
                Some(Box::new(
                    MarkdownSourcePresentation::default().with_paragraph_mode(true),
                )),
                cx,
            );
            view.select_source(caret, caret, cx);
            assert_eq!(
                view.dispatch_command(RichCommand::InsertSoftBreak, cx),
                CommandOutcome::Executed
            );
            assert_eq!(
                view.source_buffer().unwrap().text(),
                format!("Alpha{marker}\nBeta")
            );
        });
        let alpha_y = caret_y(0, cx);
        assert_eq!(caret_y(caret + 1, cx) > alpha_y, hard);
    }

    view.update(cx, |view, cx| {
        view.set_source_buffer(SourceBuffer::new("Alpha".into()), cx);
        view.select_source(5, 5, cx);
        assert_eq!(
            view.dispatch_command(RichCommand::SplitBlock, cx),
            CommandOutcome::Executed
        );
        assert_eq!(view.source_buffer().unwrap().text(), "Alpha\n\n");
    });
    draw_window(window, cx);
    let document = view.read(cx).document();
    assert!(
        view.read(cx)
            .query(BlockBounds(document.blocks()[1].id()))
            .is_none()
    );
    assert!(
        view.read(cx)
            .query(BlockBounds(document.blocks()[2].id()))
            .is_some()
    );
}
