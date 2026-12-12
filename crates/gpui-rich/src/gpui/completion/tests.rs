use super::*;

#[test]
fn prefix_trigger_respects_whitespace_boundary_and_rejects_urls() {
    let found = match_prefix_trigger(
        "hello /head",
        11,
        "/",
        PrefixBoundary::LineStartOrWhitespace,
        false,
        None,
    );
    assert_eq!(
        found,
        Some(DetectedTrigger {
            trigger: CompletionTriggerKind::Prefix(SharedStr::from("/")),
            trigger_start: 6,
            query_start: 7,
            caret_offset: 11,
            allow_spaces: false,
        })
    );

    let url = match_prefix_trigger(
        "https://example.com/path",
        24,
        "/",
        PrefixBoundary::LineStartOrWhitespace,
        false,
        None,
    );
    assert!(url.is_none());

    let email = match_prefix_trigger(
        "alice@acme.dev",
        14,
        "@",
        PrefixBoundary::LineStartOrWhitespace,
        false,
        None,
    );
    assert!(email.is_none());

    let closed = match_prefix_trigger(
        "See [[intro]] and text",
        22,
        "[[",
        PrefixBoundary::Any,
        true,
        Some("]]"),
    );
    assert!(closed.is_none());

    let open_after_closed = match_prefix_trigger(
        "See [[intro]] and [[next",
        24,
        "[[",
        PrefixBoundary::Any,
        true,
        Some("]]"),
    );
    assert_eq!(
        open_after_closed,
        Some(DetectedTrigger {
            trigger: CompletionTriggerKind::Prefix(SharedStr::from("[[")),
            trigger_start: 18,
            query_start: 20,
            caret_offset: 24,
            allow_spaces: true,
        })
    );
}

#[test]
fn word_prefix_trigger_requires_min_chars() {
    assert!(match_word_prefix_trigger("items.re", 8, 3).is_none());
    let matched = match_word_prefix_trigger("items.ret", 9, 3);
    assert_eq!(
        matched,
        Some(DetectedTrigger {
            trigger: CompletionTriggerKind::WordPrefix,
            trigger_start: 6,
            query_start: 6,
            caret_offset: 9,
            allow_spaces: false,
        })
    );
}

#[test]
fn async_update_drops_stale_revisions_and_preserves_selected_item_by_id() {
    let mut session = ActiveCompletionSession {
        session_id: CompletionSessionId(4),
        query_revision: 3,
        block_id: BlockId(1),
        trigger: CompletionTriggerKind::Prefix(SharedStr::from("@")),
        trigger_start: 0,
        query_start: 1,
        caret_offset: 3,
        header_title: "People".to_owned(),
        accept_keys: CompletionAcceptKeys::TabOrEnter,
        user_navigated: false,
        slices: vec![ProviderSlice {
            provider_id: "acme.mentions",
            priority: 0,
            pending: true,
            items: vec![
                CompletionItem::new(
                    "alex",
                    "Alex Rivera",
                    CompletionAccept::replace_text("Alex"),
                )
                .with_match(40, vec![0, 1]),
            ],
        }],
        merged_items: Vec::new(),
        selected_index: 0,
        scroll_offset: 0,
        visible_rows: DEFAULT_VISIBLE_ROWS,
        menu_width: CompletionMenuConfig::default().width,
    };
    session.rebuild_merged_preserving_selection(None);
    assert_eq!(
        session.selected_item().map(|e| e.item.id.as_ref()),
        Some("alex")
    );

    // Stale revision is ignored.
    assert!(!session.apply_async_update(
        CompletionSessionId(4),
        2,
        "acme.mentions",
        Vec::new(),
        true,
    ));
    assert!(session.is_loading());

    // Current revision merges higher-scoring "alice" above "alex" while keeping "alex" selected.
    assert!(session.apply_async_update(
        CompletionSessionId(4),
        3,
        "acme.mentions",
        vec![
                CompletionItem::new("alice", "Alice Chen", CompletionAccept::replace_text("Alice"))
                    .with_match(80, vec![0, 1]),
                CompletionItem::new("alex", "Alex Rivera", CompletionAccept::replace_text("Alex"))
                    .with_match(40, vec![0, 1]),
            ],
        true,
    ));
    assert!(!session.is_loading());
    assert_eq!(session.merged_items[0].item.id.as_ref(), "alice");
    assert_eq!(session.selected_index, 1);
    assert_eq!(
        session.selected_item().map(|e| e.item.id.as_ref()),
        Some("alex")
    );
}

#[test]
fn accept_keys_policy_respects_user_navigation() {
    assert!(should_accept_on_key(
        OverlayKeyAction::Tab,
        CompletionAcceptKeys::TabOnly,
        false
    ));
    assert!(!should_accept_on_key(
        OverlayKeyAction::Enter,
        CompletionAcceptKeys::TabOnly,
        true
    ));
    assert!(should_accept_on_key(
        OverlayKeyAction::Enter,
        CompletionAcceptKeys::TabOrEnter,
        false
    ));
    assert!(!should_accept_on_key(
        OverlayKeyAction::Enter,
        CompletionAcceptKeys::TabOrSelectedEnter,
        false
    ));
    assert!(should_accept_on_key(
        OverlayKeyAction::Enter,
        CompletionAcceptKeys::TabOrSelectedEnter,
        true
    ));
}

#[test]
fn fuzzy_matcher_scores_prefix_above_subsequence() {
    let prefix = fuzzy_match_label("he", "Heading 1");
    let subseq = fuzzy_match_label("he", "The Table");
    assert!(prefix.is_some());
    assert!(subseq.is_some());
    assert!(prefix.map(|(score, _)| score) > subseq.map(|(score, _)| score));
}

#[test]
fn completion_keywords_match_without_highlighting_unrelated_label_indices() {
    let item = CompletionItem::new(
        "diagram",
        "Mermaid Diagram",
        CompletionAccept::replace_text(""),
    )
    .with_keywords(["flowchart"]);
    let matched = fuzzy_match_completion_item("flow", &item);
    assert!(matched.is_some_and(|(score, indices)| score > 0 && indices.is_empty()));
}
