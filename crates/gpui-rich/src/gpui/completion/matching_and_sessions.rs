use super::*;

/// Merged completion entry tagged with its originating provider identifier.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedCompletionItem {
    pub provider_id: &'static str,
    pub provider_priority: i32,
    pub item: CompletionItem,
}

/// Read-only snapshot passed to a custom completion menu renderer.
pub struct CompletionMenuSnapshot<'menu> {
    pub session_id: CompletionSessionId,
    pub query_revision: u64,
    pub header_title: &'menu str,
    pub loading: bool,
    pub accept_keys: CompletionAcceptKeys,
    pub user_navigated: bool,
    pub items: &'menu [ResolvedCompletionItem],
    pub selected_index: usize,
    pub scroll_offset: usize,
    pub visible_rows: usize,
}

/// Optional host callback overriding the default `RichTheme` completion menu UI.
pub type CompletionMenuRenderer = Rc<
    dyn Fn(
        &CompletionMenuSnapshot<'_>,
        &OverlayRenderContext<'_>,
        &mut Window,
        &mut App,
    ) -> AnyElement,
>;

/// Case-insensitive subsequence/prefix matcher returning `(score, matched_char_indices)`.
///
/// Empty `query` matches with score `0` and empty indices. Exact prefix matches receive the
/// highest boost, followed by word-boundary hits and contiguous runs.
pub fn fuzzy_match_label(query: &str, label: &str) -> Option<(i32, Vec<usize>)> {
    if query.is_empty() {
        return Some((0, Vec::new()));
    }
    let query_chars: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    if query_chars.is_empty() {
        return Some((0, Vec::new()));
    }
    let label_chars: Vec<char> = label.chars().collect();
    let label_lower: Vec<char> = label_chars
        .iter()
        .map(|character| character.to_lowercase().next().unwrap_or(*character))
        .collect();

    let mut matched = Vec::with_capacity(query_chars.len());
    let mut query_pos = 0usize;
    let mut score = 0i32;
    let mut previous_match: Option<usize> = None;

    for (label_index, &lower_char) in label_lower.iter().enumerate() {
        if query_pos < query_chars.len() && lower_char == query_chars[query_pos] {
            matched.push(label_index);
            score += 10;
            if label_index == query_pos {
                score += 24;
            }
            if label_index == 0
                || label_chars
                    .get(label_index.saturating_sub(1))
                    .is_some_and(|prev| !prev.is_alphanumeric())
            {
                score += 16;
            }
            if previous_match.is_some_and(|prev| prev + 1 == label_index) {
                score += 12;
            }
            previous_match = Some(label_index);
            query_pos += 1;
        }
    }

    if query_pos != query_chars.len() {
        return None;
    }

    let length_penalty = (label_chars.len().saturating_sub(query_chars.len())).min(40) as i32;
    Some((score - length_penalty, matched))
}

/// Matches a completion item against its label and aliases, returning the strongest match.
pub fn fuzzy_match_completion_item(
    query: &str,
    item: &CompletionItem,
) -> Option<(i32, Vec<usize>)> {
    let mut best = fuzzy_match_label(query, &item.label);
    for keyword in &item.keywords {
        if let Some((score, _)) = fuzzy_match_label(query, keyword)
            && best
                .as_ref()
                .is_none_or(|(best_score, _)| score > *best_score)
        {
            best = Some((score, Vec::new()));
        }
    }
    best
}

/// Derives an inline ghost-text completion suffix when `completion` starts with `query`
/// (case-insensitively) and has remaining trailing characters.
pub fn inline_preview_suffix(query: &str, completion: &str) -> Option<String> {
    if query.is_empty() || completion.len() <= query.len() {
        return None;
    }
    let prefix = completion.get(..query.len())?;
    if !prefix.eq_ignore_ascii_case(query) {
        return None;
    }
    completion
        .get(query.len()..)
        .filter(|suffix| !suffix.is_empty())
        .map(str::to_owned)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DetectedTrigger {
    pub trigger: CompletionTriggerKind,
    pub trigger_start: usize,
    pub query_start: usize,
    pub caret_offset: usize,
    pub allow_spaces: bool,
}

fn is_word_char(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

fn boundary_satisfied(text: &str, byte_offset: usize, boundary: PrefixBoundary) -> bool {
    match boundary {
        PrefixBoundary::Any => true,
        PrefixBoundary::BlockStartOnly => byte_offset == 0,
        PrefixBoundary::LineStartOrWhitespace => {
            if byte_offset == 0 {
                return true;
            }
            text.get(..byte_offset)
                .and_then(|before| before.chars().next_back())
                .is_some_and(|character| character.is_whitespace() || character == '\n')
        }
    }
}

/// Scans `text` before `caret_offset` for a matching prefix trigger.
pub(crate) fn match_prefix_trigger(
    text: &str,
    caret_offset: usize,
    prefix: &str,
    boundary: PrefixBoundary,
    allow_spaces: bool,
    closed_by: Option<&str>,
) -> Option<DetectedTrigger> {
    if prefix.is_empty() || caret_offset > text.len() || !text.is_char_boundary(caret_offset) {
        return None;
    }
    let before_caret = text.get(..caret_offset)?;
    let search_start = before_caret.rfind('\n').map_or(0, |index| index + 1);
    let line_slice = before_caret.get(search_start..)?;

    let mut candidate_pos = line_slice.len();
    while let Some(found) = line_slice.get(..candidate_pos)?.rfind(prefix) {
        let absolute_trigger_start = search_start + found;
        let query_start = absolute_trigger_start + prefix.len();
        let query = text.get(query_start..caret_offset)?;
        if closed_by.is_some_and(|delimiter| !delimiter.is_empty() && query.contains(delimiter)) {
            break;
        }
        let spaces_valid = if allow_spaces {
            !query.contains('\n') && !query.contains("  ") && query.chars().count() <= 256
        } else {
            !query.chars().any(char::is_whitespace)
        };
        if spaces_valid
            && !query.contains('\u{FFFC}')
            && boundary_satisfied(text, absolute_trigger_start, boundary)
        {
            return Some(DetectedTrigger {
                trigger: CompletionTriggerKind::Prefix(SharedStr::from(prefix)),
                trigger_start: absolute_trigger_start,
                query_start,
                caret_offset,
                allow_spaces,
            });
        }
        if found == 0 {
            break;
        }
        candidate_pos = found;
    }
    None
}

/// Scans `text` before `caret_offset` for a contiguous word prefix of at least `min_chars`.
pub(crate) fn match_word_prefix_trigger(
    text: &str,
    caret_offset: usize,
    min_chars: usize,
) -> Option<DetectedTrigger> {
    if min_chars == 0 || caret_offset > text.len() || !text.is_char_boundary(caret_offset) {
        return None;
    }
    let before_caret = text.get(..caret_offset)?;
    let mut start = caret_offset;
    let mut count = 0usize;
    for (byte_index, character) in before_caret.char_indices().rev() {
        if is_word_char(character) {
            start = byte_index;
            count += 1;
        } else {
            break;
        }
    }
    if count < min_chars {
        return None;
    }
    Some(DetectedTrigger {
        trigger: CompletionTriggerKind::WordPrefix,
        trigger_start: start,
        query_start: start,
        caret_offset,
        allow_spaces: false,
    })
}

/// Scans `text` before `caret_offset` for a manual completion anchor (current word prefix or caret).
pub(crate) fn match_manual_trigger(text: &str, caret_offset: usize) -> Option<DetectedTrigger> {
    if caret_offset > text.len() || !text.is_char_boundary(caret_offset) {
        return None;
    }
    let before_caret = text.get(..caret_offset)?;
    let mut start = caret_offset;
    for (byte_index, character) in before_caret.char_indices().rev() {
        if is_word_char(character) {
            start = byte_index;
        } else {
            break;
        }
    }
    Some(DetectedTrigger {
        trigger: CompletionTriggerKind::Manual,
        trigger_start: start,
        query_start: start,
        caret_offset,
        allow_spaces: false,
    })
}

pub(crate) struct RegisteredCompletionProvider {
    pub handle: CompletionProviderId,
    pub provider: Rc<dyn CompletionProvider>,
}

#[derive(Clone, Debug)]
pub(crate) struct ProviderSlice {
    pub provider_id: &'static str,
    pub priority: i32,
    pub pending: bool,
    pub items: Vec<CompletionItem>,
}

#[derive(Clone, Debug)]
pub(crate) struct ActiveCompletionSession {
    pub session_id: CompletionSessionId,
    pub query_revision: u64,
    pub block_id: BlockId,
    pub trigger: CompletionTriggerKind,
    pub trigger_start: usize,
    pub query_start: usize,
    pub caret_offset: usize,
    pub header_title: String,
    pub accept_keys: CompletionAcceptKeys,
    pub user_navigated: bool,
    pub slices: Vec<ProviderSlice>,
    pub merged_items: Vec<ResolvedCompletionItem>,
    pub selected_index: usize,
    pub scroll_offset: usize,
    pub visible_rows: usize,
    pub menu_width: f32,
}

impl ActiveCompletionSession {
    pub(crate) fn is_loading(&self) -> bool {
        self.slices.iter().any(|slice| slice.pending)
    }

    pub(crate) fn replace_range(&self) -> Range<usize> {
        self.trigger_start..self.caret_offset
    }

    pub(crate) fn selected_item(&self) -> Option<&ResolvedCompletionItem> {
        self.merged_items.get(self.selected_index)
    }

    pub(crate) fn rebuild_merged_preserving_selection(
        &mut self,
        preserve_selection_key: Option<(&'static str, SharedStr)>,
    ) {
        let mut combined = Vec::new();
        for slice in &self.slices {
            for item in &slice.items {
                combined.push(ResolvedCompletionItem {
                    provider_id: slice.provider_id,
                    provider_priority: slice.priority,
                    item: item.clone(),
                });
            }
        }
        combined.sort_by(|left, right| {
            right
                .item
                .score
                .cmp(&left.item.score)
                .then_with(|| right.provider_priority.cmp(&left.provider_priority))
                .then_with(|| left.item.label.cmp(&right.item.label))
        });
        self.merged_items = combined;

        if self.merged_items.is_empty() {
            self.selected_index = 0;
            self.scroll_offset = 0;
            return;
        }

        if let Some((provider_id, item_id)) = preserve_selection_key
            && let Some(found_index) = self
                .merged_items
                .iter()
                .position(|entry| entry.provider_id == provider_id && entry.item.id == item_id)
        {
            self.selected_index = found_index;
            self.ensure_selected_in_window();
            return;
        }

        self.selected_index = self.selected_index.min(self.merged_items.len() - 1);
        self.ensure_selected_in_window();
    }

    pub(crate) fn move_selection(&mut self, delta: isize) {
        let len = self.merged_items.len();
        if len == 0 {
            return;
        }
        let next = if delta < 0 {
            let step = (-delta) as usize % len;
            (self.selected_index + len - step) % len
        } else {
            (self.selected_index + delta as usize) % len
        };
        self.selected_index = next;
        self.user_navigated = true;
        self.ensure_selected_in_window();
    }

    pub(crate) fn list_child_index_for_selected(&self) -> usize {
        let mut child_index = 0usize;
        let mut previous_category: Option<&str> = None;
        for (index, entry) in self.merged_items.iter().enumerate() {
            let category = entry.item.category.as_deref();
            if category != previous_category {
                if category.is_some() {
                    child_index += 1;
                }
                previous_category = category;
            }
            if index == self.selected_index {
                return child_index;
            }
            child_index += 1;
        }
        0
    }

    pub(crate) fn ensure_selected_in_window(&mut self) {
        let len = self.merged_items.len();
        if len <= self.visible_rows {
            self.scroll_offset = 0;
            return;
        }
        if self.selected_index < self.scroll_offset {
            self.scroll_offset = self.selected_index;
        } else if self.selected_index >= self.scroll_offset + self.visible_rows {
            self.scroll_offset = self.selected_index + 1 - self.visible_rows;
        }
        let max_scroll = len.saturating_sub(self.visible_rows);
        self.scroll_offset = self.scroll_offset.min(max_scroll);
    }

    /// Applies an async item update for `provider_id` when `(session_id, query_revision)` matches.
    pub(crate) fn apply_async_update(
        &mut self,
        session_id: CompletionSessionId,
        query_revision: u64,
        provider_id: &str,
        items: Vec<CompletionItem>,
        is_complete: bool,
    ) -> bool {
        if self.session_id != session_id || self.query_revision != query_revision {
            return false;
        }
        let previous_key = self
            .selected_item()
            .map(|entry| (entry.provider_id, entry.item.id.clone()));

        let Some(slice) = self
            .slices
            .iter_mut()
            .find(|slice| slice.provider_id == provider_id)
        else {
            return false;
        };
        slice.items = items;
        if is_complete {
            slice.pending = false;
        }
        self.rebuild_merged_preserving_selection(previous_key);
        true
    }
}

/// Coordinator holding registered completion providers, active session state, and optional menu renderer.
#[derive(Default)]
pub(crate) struct CompletionManager {
    pub providers: Vec<RegisteredCompletionProvider>,
    pub slash_registry: Rc<std::cell::RefCell<crate::gpui::slash::SlashRegistryState>>,
    pub active_session: Option<ActiveCompletionSession>,
    pub custom_renderer: Option<CompletionMenuRenderer>,
    pub menu_config: CompletionMenuConfig,
    pub scroll_handle: ScrollHandle,
    pub suppress_retrigger: bool,
    pub(super) next_provider_id: u64,
    pub(super) next_session_id: u64,
}

impl CompletionManager {
    pub(crate) fn register_provider(
        &mut self,
        provider: Rc<dyn CompletionProvider>,
    ) -> Result<CompletionProviderId, ExtensionRegistrationError> {
        let key = provider.id();
        if key.trim().is_empty() {
            return Err(ExtensionRegistrationError::EmptyKey {
                namespace: ExtensionNamespace::Completion,
            });
        }
        if self
            .providers
            .iter()
            .any(|registered| registered.provider.id() == key)
        {
            return Err(ExtensionRegistrationError::DuplicateKey {
                namespace: ExtensionNamespace::Completion,
                key,
            });
        }
        self.next_provider_id = self.next_provider_id.saturating_add(1);
        let handle = CompletionProviderId(self.next_provider_id);
        self.providers
            .push(RegisteredCompletionProvider { handle, provider });
        Ok(handle)
    }

    pub(crate) fn unregister_provider(&mut self, handle: CompletionProviderId) -> bool {
        let before = self.providers.len();
        self.providers
            .retain(|registered| registered.handle != handle);
        self.providers.len() != before
    }

    pub(crate) fn unregister_provider_by_key(&mut self, key: &str) -> bool {
        let before = self.providers.len();
        self.providers
            .retain(|registered| registered.provider.id() != key);
        self.providers.len() != before
    }

    pub(crate) fn allocate_session_id(&mut self) -> CompletionSessionId {
        self.next_session_id = self.next_session_id.saturating_add(1);
        CompletionSessionId(self.next_session_id)
    }
}
