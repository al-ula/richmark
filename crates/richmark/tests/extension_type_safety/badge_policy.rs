use super::*;

pub(super) fn verify_two_views_badge_policy_middleware_and_clipboard(cx: &mut App) {
    let mut source_doc = Document::new();
    let paragraph_id =
        source_doc.add_paragraph(InlineContent::plain("Before "), BlockStyle::default());
    let mut callout_child = InlineContent::plain("Inside callout");
    callout_child.push_object(
        InlineObject::custom::<TagPillSpec>(TagPillData {
            tag: "v2".to_owned(),
        }),
        InlineStyle::default(),
    );
    let child_block = BlockNode::new(
        source_doc.alloc_block_id(),
        BlockKind::paragraph(callout_child),
        BlockStyle::default(),
    );
    source_doc.add_container_block::<CalloutSpec>(
        CalloutData {
            title: "Note".to_owned(),
        },
        vec![child_block],
    );
    source_doc.add_leaf_block::<SameNameBlockSpec>(SameNameBlockData {
        caption: "Shared spelling".to_owned(),
    });
    source_doc.add_paragraph(InlineContent::plain("After"), BlockStyle::default());

    let mut dest_doc = Document::new();
    let dest_para = dest_doc.add_paragraph(InlineContent::empty(), BlockStyle::default());

    let rename_calls = Arc::new(AtomicUsize::new(0));
    let read_calls = Arc::new(AtomicUsize::new(0));
    let replace_slot: Rc<RefCell<Option<RenameBadge>>> = Rc::new(RefCell::new(None));
    type CommandEventLog =
        Rc<RefCell<Vec<(String, CommandEffectKind, CommandResolution, CommandOutcome)>>>;
    let events: CommandEventLog = Rc::new(RefCell::new(Vec::new()));
    let mutations = Arc::new(AtomicUsize::new(0));

    let rename_target: Rc<RefCell<Option<(BlockId, InlineObjectId, String)>>> =
        Rc::new(RefCell::new(None));
    let rename_target_for_host = Rc::clone(&rename_target);
    let rename_for_build = Arc::clone(&rename_calls);
    let read_for_build = Arc::clone(&read_calls);
    let replace_for_build = Rc::clone(&replace_slot);
    let view_one_slot: Rc<RefCell<Option<Entity<RichDocumentView>>>> = Rc::new(RefCell::new(None));
    let view_one_capture = Rc::clone(&view_one_slot);
    let (window_one, _host_one) = gpui_kit::open_window(
        fixed_window_options(640.0, 480.0),
        cx,
        move |_window, cx| {
            let view = cx.new(|cx| {
                let mut view = RichDocumentView::new(source_doc, cx);
                view.configure(
                    ViewConfigPatch::new()
                        .with_policy(ConfigChange::Set(InteractionPolicy::editable())),
                    cx,
                );
                view.register_inline_renderer(StatusBadgeRenderer, cx)
                    .expect("register StatusBadgeRenderer");
                view.register_inline_renderer(TagPillRenderer, cx)
                    .expect("register TagPillRenderer");
                view.register_block_renderer(CalloutRenderer, cx)
                    .expect("register CalloutRenderer");
                view.register_block_renderer(SameNameBlockRenderer, cx)
                    .expect("same spelling in block namespace must not collide with inline");

                assert!(matches!(
                    view.register_inline_renderer(StatusBadgeRenderer, cx),
                    Err(ExtensionRegistrationError::DuplicateKey {
                        namespace: ExtensionNamespace::Inline,
                        ..
                    })
                ));
                assert!(matches!(
                    view.register_block_renderer(ReservedBlockRenderer, cx),
                    Err(ExtensionRegistrationError::ReservedKey {
                        namespace: ExtensionNamespace::Block,
                        ..
                    })
                ));
                assert!(matches!(
                    view.register_inline_renderer(ReservedInlineRenderer, cx),
                    Err(ExtensionRegistrationError::ReservedKey {
                        namespace: ExtensionNamespace::Inline,
                        ..
                    })
                ));

                configure_badge_commands(&mut view, rename_for_build, read_for_build);
                view.add_middleware(TestCommandMiddleware {
                    replace_count_with_rename: replace_for_build,
                });
                view
            });
            *view_one_capture.borrow_mut() = Some(view.clone());
            cx.new(|_| ConsumerHost {
                view,
                target: rename_target_for_host,
            })
        },
    )
    .expect("open window one");
    let view_one = view_one_slot.borrow().clone().expect("view one entity");

    let events_for_sub = Rc::clone(&events);
    let mutations_for_sub = Arc::clone(&mutations);
    cx.subscribe(&view_one, move |_view, event, _cx| match event {
        RichDocumentEvent::CommandExecuted {
            command_id,
            effect,
            resolution,
            outcome,
            ..
        } => {
            events_for_sub.borrow_mut().push((
                (*command_id).to_owned(),
                *effect,
                *resolution,
                *outcome,
            ));
        }
        RichDocumentEvent::DocumentMutated { .. } => {
            mutations_for_sub.fetch_add(1, Ordering::SeqCst);
        }
        _ => {}
    })
    .detach();

    // Insert a StatusBadgeSpec inline object at the end of the first paragraph and render it.
    let badge_object_id = view_one.update(cx, |view, cx| {
        let end_offset = view
            .document()
            .find_block(paragraph_id)
            .and_then(|block| block.kind().inline_content())
            .map(|inline| inline.len())
            .unwrap_or(0);
        let pos = DocPos::top_level(paragraph_id, end_offset);
        view.dispatch_command(
            RichCommand::SetSelection(Some(Box::new(DocumentSelection::caret(
                pos,
                Affinity::Downstream,
            )))),
            cx,
        );
        let insert_outcome = view.dispatch_command(
            RichCommand::InsertInlineObject(InlineObject::custom::<StatusBadgeSpec>(
                StatusBadgeData {
                    label: "Draft".to_owned(),
                    tone: "info".to_owned(),
                },
            )),
            cx,
        );
        assert_eq!(insert_outcome, CommandOutcome::Executed);
        find_first_badge(view.document())
            .expect("inserted status badge")
            .1
    });

    draw_window(window_one, cx);

    // Consumer GPUI action renames the badge through the user dispatch path.
    *rename_target.borrow_mut() = Some((paragraph_id, badge_object_id, "Approved".to_owned()));
    window_one
        .update(cx, |_, window, cx| {
            let focus = view_one.read(cx).focus_handle.clone();
            window.focus(&focus, cx);
            window.draw(cx).clear(cx);
            focus.dispatch_action(&RenameFirstBadge, window, cx);
        })
        .expect("dispatch RenameFirstBadge action");

    let (renamed_label, renamed_id) = {
        let view = view_one.read(cx);
        let (_, id, data) = find_first_badge(view.document()).expect("renamed badge");
        (data.label, id)
    };
    assert_eq!(renamed_label, "Approved");
    assert_eq!(renamed_id, badge_object_id);
    assert_eq!(rename_calls.load(Ordering::SeqCst), 1);

    // Undo restores "Draft", redo reapplies "Approved".
    view_one.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_command(RichCommand::Undo, cx),
            CommandOutcome::Executed
        );
    });
    assert_eq!(
        find_first_badge(view_one.read(cx).document())
            .expect("undone badge")
            .2
            .label,
        "Draft"
    );

    view_one.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_command(RichCommand::Redo, cx),
            CommandOutcome::Executed
        );
    });
    assert_eq!(
        find_first_badge(view_one.read(cx).document())
            .expect("redone badge")
            .2
            .label,
        "Approved"
    );

    // Reservation without returning a transaction must be a NoOp without mutating or adding history.
    let mutations_before_reserve = mutations.load(Ordering::SeqCst);
    view_one.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_extension_command(ReserveOnlyEdit, cx),
            CommandOutcome::NoOp
        );
    });
    assert_eq!(mutations.load(Ordering::SeqCst), mutations_before_reserve);

    // Unregistered and mismatched-type extension commands report distinct outcomes.
    view_one.update(cx, |view, cx| {
        assert_eq!(
            view.dispatch_extension_command(UnregisteredBadgeCommand, cx),
            CommandOutcome::UnregisteredCommand
        );
        assert_eq!(
            view.dispatch_extension_command(WrongTypeRenameBadge, cx),
            CommandOutcome::MismatchedCommandType
        );
    });

    // Middleware cancels forbidden rename args using checked `args::<RenameBadge>()`.
    let calls_before_cancel = rename_calls.load(Ordering::SeqCst);
    view_one.update(cx, |view, cx| {
        let outcome = view.dispatch_extension_command(
            RenameBadge {
                block_id: paragraph_id,
                object_id: badge_object_id,
                new_label: "FORBIDDEN".to_owned(),
            },
            cx,
        );
        assert_eq!(outcome, CommandOutcome::Cancelled);
    });
    assert_eq!(rename_calls.load(Ordering::SeqCst), calls_before_cancel);

    // Read-only mode blocks edit commands BEFORE invoking the planner, even when a ReadOnly
    // command is replaced with an Edit command by middleware.
    view_one.update(cx, |view, cx| {
        view.configure(
            ViewConfigPatch::new().with_policy(ConfigChange::Set(InteractionPolicy::viewer())),
            cx,
        );
        let direct_outcome = view.dispatch_extension_command(
            RenameBadge {
                block_id: paragraph_id,
                object_id: badge_object_id,
                new_label: "Blocked".to_owned(),
            },
            cx,
        );
        assert_eq!(direct_outcome, CommandOutcome::RejectedReadOnly);
    });
    assert_eq!(rename_calls.load(Ordering::SeqCst), calls_before_cancel);

    *replace_slot.borrow_mut() = Some(RenameBadge {
        block_id: paragraph_id,
        object_id: badge_object_id,
        new_label: "ReplacedEdit".to_owned(),
    });
    view_one.update(cx, |view, cx| {
        let replaced_outcome = view.dispatch_extension_command(CountBadges, cx);
        assert_eq!(replaced_outcome, CommandOutcome::RejectedReadOnly);
    });
    assert_eq!(rename_calls.load(Ordering::SeqCst), calls_before_cancel);
    assert_eq!(read_calls.load(Ordering::SeqCst), 0);
    *replace_slot.borrow_mut() = None;

    // Verify completion event recorded the resolved replacement command identity and effect.
    {
        let recorded_events = events.borrow();
        let last_event = recorded_events.last().expect("CommandExecuted event");
        assert_eq!(last_event.0, RenameBadge::ID);
        assert_eq!(last_event.1, CommandEffectKind::Edit);
        assert_eq!(last_event.2, CommandResolution::RegisteredExtension);
        assert_eq!(last_event.3, CommandOutcome::RejectedReadOnly);
    }

    // Copy from View 1 and paste into View 2; HTML formatter has no markers, so the structured
    // clipboard fragment must preserve the badge, callout, tag pill, and same-name leaf block.
    let copied_item = view_one.update(cx, |view, cx| {
        view.configure(
            ViewConfigPatch::new().with_policy(ConfigChange::Set(InteractionPolicy::editable())),
            cx,
        );
        assert_eq!(
            view.dispatch_command(RichCommand::SelectAll, cx),
            CommandOutcome::Executed
        );
        assert_eq!(
            view.dispatch_command(RichCommand::CopySelection, cx),
            CommandOutcome::Executed
        );
        view.clipboard_item_for_selection()
            .expect("clipboard item for selection")
    });

    // Confirm the HTML presentation in metadata omits extension markers while carrying the badge label.
    let metadata_json: serde_json::Value = serde_json::from_str(
        copied_item
            .metadata()
            .expect("clipboard item carries metadata"),
    )
    .expect("valid metadata json");
    let html_meta = metadata_json
        .get("gpui_rich_html")
        .and_then(serde_json::Value::as_str)
        .expect("html metadata");
    assert!(
        !html_meta.contains("data-gpui-rich-custom-inline=\"acme.status_badge\""),
        "badge HTML formatter intentionally omits extension markers: {html_meta}"
    );
    assert!(html_meta.contains("<span>Approved</span>"));

    let (window_two, view_two) = gpui_kit::open_window(
        fixed_window_options(640.0, 480.0),
        cx,
        move |_window, cx| {
            cx.new(|cx| {
                let mut view = RichDocumentView::new(dest_doc, cx);
                view.configure(
                    ViewConfigPatch::new()
                        .with_policy(ConfigChange::Set(InteractionPolicy::editable())),
                    cx,
                );
                view.register_inline_renderer(StatusBadgeRenderer, cx)
                    .expect("register StatusBadgeRenderer on view two");
                view.register_inline_renderer(TagPillRenderer, cx)
                    .expect("register TagPillRenderer on view two");
                view.register_block_renderer(CalloutRenderer, cx)
                    .expect("register CalloutRenderer on view two");
                view.register_block_renderer(SameNameBlockRenderer, cx)
                    .expect("register SameNameBlockRenderer on view two");
                view
            })
        },
    )
    .expect("open window two");

    view_two.update(cx, |view, cx| {
        view.dispatch_command(
            RichCommand::SetSelection(Some(Box::new(DocumentSelection::caret(
                DocPos::top_level(dest_para, 0),
                Affinity::Downstream,
            )))),
            cx,
        );
        assert_eq!(
            view.paste_clipboard_item(&copied_item, false, cx),
            CommandOutcome::Executed
        );
    });
    draw_window(window_two, cx);

    let view_two_ref = view_two.read(cx);
    let (_, _, pasted_badge) = find_first_badge(view_two_ref.document())
        .expect("structured paste preserved status badge despite stripped HTML");
    assert_eq!(pasted_badge.label, "Approved");
    assert_eq!(pasted_badge.tone, "info");
    assert!(
        view_two_ref
            .document()
            .blocks()
            .iter()
            .any(|block| block.read_data::<CalloutSpec>().is_ok()),
        "structured paste preserved custom callout container"
    );
    assert!(
        view_two_ref
            .document()
            .blocks()
            .iter()
            .any(|block| block.read_data::<SameNameBlockSpec>().is_ok()),
        "structured paste preserved custom leaf block"
    );

    // Plain-text paste must ignore private structured metadata.
    let mut plain_doc = Document::new();
    let plain_para = plain_doc.add_paragraph(InlineContent::empty(), BlockStyle::default());
    let (window_three, view_three) = gpui_kit::open_window(
        fixed_window_options(640.0, 480.0),
        cx,
        move |_window, cx| {
            cx.new(|cx| {
                let mut view = RichDocumentView::new(plain_doc, cx);
                view.configure(
                    ViewConfigPatch::new()
                        .with_policy(ConfigChange::Set(InteractionPolicy::editable())),
                    cx,
                );
                view
            })
        },
    )
    .expect("open window three");

    view_three.update(cx, |view, cx| {
        view.dispatch_command(
            RichCommand::SetSelection(Some(Box::new(DocumentSelection::caret(
                DocPos::top_level(plain_para, 0),
                Affinity::Downstream,
            )))),
            cx,
        );
        assert_eq!(
            view.paste_clipboard_item(&copied_item, true, cx),
            CommandOutcome::Executed
        );
    });
    draw_window(window_three, cx);

    assert!(
        find_first_badge(view_three.read(cx).document()).is_none(),
        "plain-text paste must ignore private structured clipboard metadata"
    );

    // Disabled user commands must block user dispatch and CommandAllowed while allowing programmatic dispatch.
    view_three.update(cx, |view, cx| {
        let table_command = RichCommand::InsertTable {
            rows: 2,
            columns: 2,
            with_header: true,
        };
        assert!(view.query(gpui_rich::gpui::view::CommandAllowed(&table_command)));
        view.set_disabled_commands([table_command.command_id()], cx);
        assert!(!view.query(gpui_rich::gpui::view::CommandAllowed(&table_command)));
        assert_eq!(
            view.dispatch_command(table_command.clone(), cx),
            CommandOutcome::RejectedByPolicy
        );
        assert_eq!(
            view.dispatch_programmatic_command(table_command.clone(), cx),
            CommandOutcome::Executed
        );
        view.set_disabled_commands(std::iter::empty::<&str>(), cx);
        assert!(view.query(gpui_rich::gpui::view::CommandAllowed(&table_command)));
    });
}
