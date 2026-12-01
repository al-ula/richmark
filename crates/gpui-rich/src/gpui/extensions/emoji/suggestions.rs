use super::*;

pub(super) struct EmojiSlashCompletionProvider {
    pub(super) triggers: [CompletionTrigger; 1],
}

impl EmojiSlashCompletionProvider {
    pub(super) fn new() -> Self {
        Self {
            triggers: [CompletionTrigger::prefix("/")],
        }
    }
}

impl CompletionProvider for EmojiSlashCompletionProvider {
    fn id(&self) -> &'static str {
        "gpui_rich.emoji.slash"
    }

    fn triggers(&self) -> &[CompletionTrigger] {
        &self.triggers
    }

    fn block_scope(&self) -> CompletionBlockScope {
        CompletionBlockScope::ProseOnly
    }

    fn header_title(&self) -> Option<&str> {
        Some("Slash Commands")
    }

    fn query(
        &self,
        context: &CompletionQueryContext<'_>,
        _view: WeakEntity<RichDocumentView>,
        _cx: &mut App,
    ) -> CompletionQueryResult {
        let label = "Emoji Picker";
        let matched = fuzzy_match_label(context.query, label).or_else(|| {
            fuzzy_match_label(context.query, "smiley").map(|(score, _)| (score - 8, Vec::new()))
        });
        let Some((score, indices)) = matched else {
            return CompletionQueryResult::Ready(Vec::new());
        };
        let item = CompletionItem::new(
            "emoji-picker",
            label,
            CompletionAccept::command(RichCommand::extension(OpenEmojiPicker)),
        )
        .with_icon("😀")
        .with_keywords(["smiley"])
        .with_subtitle("Browse and insert any Unicode UTF-8 emoji")
        .with_badge("emoji")
        .with_category("Insert")
        .with_match(score, indices)
        .with_detail(
            CompletionDetail::new(
                "Emoji Picker",
                "Opens a categorized Unicode emoji grid at the caret. You can also type :emojiname directly.",
            )
            .with_preview("1,800+ Unicode emojis · ↑↓←→ navigate · Tab insert"),
        );
        CompletionQueryResult::Ready(vec![item])
    }
}

pub(super) struct EmojiColonCompletionProvider {
    pub(super) triggers: [CompletionTrigger; 1],
    pub(super) state: Rc<RefCell<EmojiRuntimeState>>,
}

impl EmojiColonCompletionProvider {
    pub(super) fn new(state: Rc<RefCell<EmojiRuntimeState>>) -> Self {
        Self {
            triggers: [CompletionTrigger::prefix(":")],
            state,
        }
    }
}

/// Scores an [`EmojiEntry`] against a `:emojiname` query across shortcode, aliases, and display name.
pub(super) fn match_emoji_entry(
    query: &str,
    entry: &EmojiEntry,
    recent_boost: i32,
) -> Option<(i32, Vec<usize>)> {
    if query.is_empty() {
        return Some((recent_boost, Vec::new()));
    }

    let mut best: Option<(i32, Vec<usize>)> = None;

    if let Some((score, indices)) = fuzzy_match_label(query, entry.shortcode.as_ref()) {
        // Shift by 1 for the leading `:` in `:<shortcode>:`.
        let shifted = indices.into_iter().map(|idx| idx + 1).collect();
        best = Some((score + 20 + recent_boost, shifted));
    }

    for alias in &entry.aliases {
        if let Some((score, _)) = fuzzy_match_label(query, alias.as_ref()) {
            let candidate = score + 14 + recent_boost;
            if best
                .as_ref()
                .is_none_or(|(best_score, _)| candidate > *best_score)
            {
                best = Some((candidate, Vec::new()));
            }
        }
    }

    if let Some((score, _)) = fuzzy_match_label(query, entry.name.as_ref()) {
        let candidate = score + recent_boost;
        if best
            .as_ref()
            .is_none_or(|(best_score, _)| candidate > *best_score)
        {
            best = Some((candidate, Vec::new()));
        }
    }

    best
}

impl CompletionProvider for EmojiColonCompletionProvider {
    fn id(&self) -> &'static str {
        "gpui_rich.emoji.colon"
    }

    fn triggers(&self) -> &[CompletionTrigger] {
        &self.triggers
    }

    fn block_scope(&self) -> CompletionBlockScope {
        CompletionBlockScope::ProseOnly
    }

    fn header_title(&self) -> Option<&str> {
        Some("Emoji")
    }

    fn query(
        &self,
        context: &CompletionQueryContext<'_>,
        _view: WeakEntity<RichDocumentView>,
        _cx: &mut App,
    ) -> CompletionQueryResult {
        let runtime = self.state.borrow();
        let mut items = Vec::new();
        for (index, entry) in runtime.catalog.iter().enumerate() {
            let recent_boost = runtime.recent_boost(entry.shortcode.as_ref());
            if let Some((mut score, match_indices)) =
                match_emoji_entry(context.query, entry, recent_boost)
            {
                if context.query.is_empty() {
                    score += (runtime.catalog.len().saturating_sub(index)) as i32;
                }
                let label = format!(":{}:", entry.shortcode);
                items.push(
                    CompletionItem::new(
                        entry.shortcode.clone(),
                        label,
                        CompletionAccept::replace_text(entry.glyph.to_string()),
                    )
                    .with_icon(entry.glyph.clone())
                    .with_keywords(
                        entry
                            .aliases
                            .iter()
                            .map(|alias| alias.to_string())
                            .chain(std::iter::once(entry.name.to_string())),
                    )
                    .with_subtitle(entry.name.to_string())
                    .with_badge(entry.category.label())
                    .with_match(score, match_indices),
                );
            }
        }
        items.sort_by(|left, right| {
            right
                .score
                .cmp(&left.score)
                .then_with(|| left.label.cmp(&right.label))
        });
        items.truncate(24);
        CompletionQueryResult::Ready(items)
    }

    fn on_accept(&self, context: &CompletionAcceptContext<'_>) {
        self.state
            .borrow_mut()
            .record_recent(context.item.id.as_ref());
    }
}
