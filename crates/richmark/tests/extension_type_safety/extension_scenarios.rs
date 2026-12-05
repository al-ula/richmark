use super::canvas_and_input::verify_custom_code_block_completion;
use super::source_projection_and_table::verify_phase4_table_tab_smart_chip_and_policy_middleware;
use super::*;

fn verify_markdown_typing_and_checklist_scroll(cx: &mut App) {
    use gpui_rich::gpui::view::ViewState;
    use gpui_rich::model::block::block_kinds;
    use gpui_rich::model::source::SourceBuffer;
    use gpui_rich::model::style::StyleId;
    use richmark::markdown::codec::MarkdownSourcePresentation;

    let (window, editor) =
        gpui_kit::open_window(fixed_window_options(600.0, 360.0), cx, |_, cx| {
            cx.new(|cx| {
                let mut view = RichDocumentView::new_source(SourceBuffer::new(String::new()), cx);
                view.set_source_presentation(
                    Some(Box::new(
                        MarkdownSourcePresentation::default().with_paragraph_mode(true),
                    )),
                    cx,
                );
                view
            })
        })
        .expect("open Markdown editor");
    editor.update(cx, |view, cx| {
        let kind = |view: &RichDocumentView| {
            view.document().blocks()[0]
                .kind()
                .semantic_kind()
                .to_owned()
        };
        for (marker, expected) in [
            (">", block_kinds::BLOCKQUOTE),
            ("-", block_kinds::LIST_ITEM),
            ("1.", block_kinds::LIST_ITEM),
        ] {
            view.set_source_buffer(SourceBuffer::new(marker.into()), cx);
            view.select_source(marker.len(), marker.len(), cx);
            assert_eq!(kind(view), block_kinds::PARAGRAPH);
            assert_eq!(
                view.dispatch_command(RichCommand::InsertText(" ".into()), cx),
                CommandOutcome::Executed
            );
            assert_eq!(kind(view), expected);
        }
        view.set_source_buffer(SourceBuffer::new("##".into()), cx);
        view.select_source(2, 2, cx);
        assert_eq!(
            view.document().blocks()[0].style().named_style,
            Some(StyleId::NORMAL)
        );
        view.dispatch_command(RichCommand::InsertText(" ".into()), cx);
        assert_eq!(
            view.document().blocks()[0].style().named_style,
            Some(StyleId::heading(2))
        );

        let quoted = "> alpha\r\n> beta\r\n> > nested";
        view.set_source_buffer(SourceBuffer::new(quoted.into()), cx);
        let offset = quoted.find("beta").unwrap() + 2;
        view.select_source(offset, offset, cx);
        assert_eq!(kind(view), block_kinds::BLOCKQUOTE);
        assert_eq!(view.source_selection(), Some(offset..offset));
        view.dispatch_command(RichCommand::InsertText("!".into()), cx);
        assert_eq!(
            view.source_buffer().unwrap().text(),
            "> alpha\r\n> be!ta\r\n> > nested"
        );
        assert_eq!(kind(view), block_kinds::BLOCKQUOTE);
        view.dispatch_command(RichCommand::SplitBlock, cx);
        assert_eq!(
            view.source_buffer().unwrap().text(),
            "> alpha\r\n> be!\r\n> \r\n> ta\r\n> > nested"
        );
        assert_eq!(kind(view), block_kinds::BLOCKQUOTE);
    });

    let text = format!(
        "{}- [ ] task\n\n{}",
        "Paragraph\n\n".repeat(24),
        "More\n\n".repeat(24)
    );
    let task_offset = text.find("- [ ]").unwrap();
    let task_id = editor.update(cx, |view, cx| {
        view.set_source_buffer(SourceBuffer::new(text.clone()), cx);
        view.select_source(0, 0, cx);
        let line = view
            .source_buffer()
            .unwrap()
            .line_position(task_offset)
            .unwrap()
            .0;
        view.document().blocks()[line].id()
    });
    draw_window(window, cx);
    editor.update(cx, |view, cx| {
        view.dispatch_command(
            RichCommand::ScrollBy {
                delta_x: 0.0,
                delta_y: -800.0,
            },
            cx,
        );
    });
    draw_window(window, cx);
    let before = editor.read(cx).query(ViewState).scroll_y;
    assert!(before > 300.0);
    editor.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_command(RichCommand::ToggleChecklistItem(task_id), cx),
            CommandOutcome::Executed
        );
        assert_eq!(view.source_selection(), Some(0..0));
        assert_eq!(
            view.source_buffer().unwrap().text(),
            text.replace("[ ]", "[x]")
        );
    });
    draw_window(window, cx);
    assert!((editor.read(cx).query(ViewState).scroll_y - before).abs() < 1.0);
}

#[test]
fn gpui_extension_type_safety_end_to_end() {
    let app = gpui_kit::platform::headless();

    let failure: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let failure_for_run = Arc::clone(&failure);

    app.run(move |cx: &mut App| {
        gpui_kit::init(cx);
        register_default_keybindings(cx);

        let sync_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            verify_two_views_badge_policy_middleware_and_clipboard(cx);
            verify_payload_cache_unknown_fields_and_diagnostics(cx);
            verify_large_table_decoration_culling(cx);
            verify_mermaid_extension_commands_and_policy(cx);
            verify_source_preserving_editing(cx);
            verify_markdown_source_projection(cx);
            verify_markdown_code_fence_completion(cx);
            verify_custom_code_block_completion(cx);
            verify_markdown_paragraph_editing(cx);
            verify_markdown_typing_and_checklist_scroll(cx);
            verify_nested_source_mapping(cx);
            verify_phase4_table_tab_smart_chip_and_policy_middleware(cx);
            verify_canvas_reorder_and_native_drop(cx);
            verify_reversible_input_rules(cx);
            verify_range_commits_are_atomic(cx);
        }));
        if let Err(payload) = sync_result {
            let message = payload
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                .unwrap_or_else(|| "panic in synchronous GPUI test".to_owned());
            if let Ok(mut slot) = failure_for_run.lock() {
                *slot = Some(message);
            }
            cx.spawn(async move |cx| {
                cx.update(|cx| cx.quit());
            })
            .detach();
            return;
        }

        let missing_id = ImageAssetId::new("missing.png").unwrap();
        let broken_id = ImageAssetId::new("asset://test/broken.png").unwrap();
        let bundled_id = ImageAssetId::new(concat!(
            "DATA:image/png;BASE64,",
            "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAAD0lEQVR4nGO4ppLC0fAEAAlLAsu5bKHnAAAAAElFTkSuQmCC"
        ))
        .unwrap();
        let invalid_bundle = ImageAssetId::new("data:image/png;base64,not!base64").unwrap();
        let provider = MemoryAssetProvider::new();
        provider.insert_encoded(
            broken_id.clone(),
            gpui_kit::ImageFormat::Png,
            b"not a valid png payload".to_vec(),
        );

        let mut image_doc = Document::new();
        let mut inline = InlineContent::empty();
        for asset_id in [&missing_id, &broken_id, &bundled_id, &invalid_bundle] {
            inline.push_object(
                InlineObject::Image {
                    asset_id: asset_id.clone(),
                    width_pt: 40.0,
                    height_pt: 40.0,
                    alt: "image".to_owned(),
                    valign: InlineVAlign::Baseline,
                },
                InlineStyle::default(),
            );
        }
        image_doc.add_paragraph(inline, BlockStyle::default());
        let initial_snapshot = JsonCodec
            .encode(&image_doc)
            .expect("initial json")
            .into_string();

        let image_view_slot: Rc<RefCell<Option<Entity<RichDocumentView>>>> =
            Rc::new(RefCell::new(None));
        let image_view_capture = Rc::clone(&image_view_slot);
        let image_window = cx
            .open_window(fixed_window_options(640.0, 240.0), move |_window, cx| {
                let view = cx.new(|cx| RichDocumentView::new(image_doc, cx));
                *image_view_capture.borrow_mut() = Some(view.clone());
                view
            })
            .expect("open image window");
        let image_view = image_view_slot.borrow().clone().expect("image view");
        draw_window(image_window.into(), cx);

        let failure_for_async = Arc::clone(&failure_for_run);
        cx.spawn(async move |cx| {
            for _ in 0..40 {
                let ready = cx.update(|cx| {
                    let view = image_view.read(cx);
                    matches!(view.asset_state(&bundled_id), Some(LoadedAsset::Ready(_)))
                });
                if ready {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
            }
            let ready_without_provider = cx.update(|cx| {
                let view = image_view.read(cx);
                let ready = matches!(view.asset_state(&bundled_id), Some(LoadedAsset::Ready(_)))
                    && view.asset_state(&missing_id).is_none();
                image_view.update(cx, |view, cx| {
                    view.set_asset_provider(Some(Arc::new(provider)), cx);
                });
                draw_window(image_window.into(), cx);
                ready
            });

            // Wait up to 2 seconds for background decode tasks to settle.
            for _ in 0..40 {
                let settled = cx.update(|cx| {
                    let view = image_view.read(cx);
                    matches!(view.asset_state(&missing_id), Some(LoadedAsset::Failed(_)))
                        && matches!(view.asset_state(&broken_id), Some(LoadedAsset::Failed(_)))
                        && matches!(view.asset_state(&bundled_id), Some(LoadedAsset::Ready(_)))
                        && matches!(view.asset_state(&invalid_bundle), Some(LoadedAsset::Failed(_)))
                });
                if settled {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
            }

            let async_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                assert!(ready_without_provider, "bundled image must load without a provider");
                cx.update(|cx| {
                    let view = image_view.read(cx);
                    match view.asset_state(&missing_id) {
                        Some(LoadedAsset::Failed(ImageAssetError::NotFound {
                            asset_id, ..
                        })) => {
                            assert_eq!(asset_id, &missing_id);
                        }
                        other => {
                            panic!("expected NotFound failure for missing asset, got {other:?}")
                        }
                    }
                    match view.asset_state(&broken_id) {
                        Some(LoadedAsset::Failed(
                            error @ ImageAssetError::Decode { asset_id, .. },
                        )) => {
                            assert_eq!(asset_id, &broken_id);
                            assert!(error.source().is_some(), "decode failure must retain cause");
                        }
                        other => {
                            panic!("expected Decode failure for broken asset, got {other:?}")
                        }
                    }
                    assert!(
                        matches!(view.asset_state(&bundled_id), Some(LoadedAsset::Ready(_))),
                        "bundled image must not be requested from the host provider"
                    );
                    assert!(matches!(
                        view.asset_state(&invalid_bundle),
                        Some(LoadedAsset::Failed(error @ ImageAssetError::Decode { .. }))
                            if error.source().is_some()
                    ));
                    draw_window(image_window.into(), cx);
                    let view = image_view.read(cx);
                    assert!(
                        !view.query(ToolbarState).can_undo,
                        "asset loading must not add history"
                    );
                    let after_snapshot = JsonCodec
                        .encode(view.document())
                        .expect("after json")
                        .into_string();
                    assert_eq!(
                        after_snapshot, initial_snapshot,
                        "asset loading must not mutate document"
                    );
                });
            }));

            if let Err(payload) = async_result {
                let message = payload
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                    .unwrap_or_else(|| "panic in async GPUI test".to_owned());
                if let Ok(mut slot) = failure_for_async.lock() {
                    *slot = Some(message);
                }
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });

    if let Some(message) = failure.lock().expect("failure lock").take() {
        panic!("GPUI integration test failed: {message}");
    }
}
