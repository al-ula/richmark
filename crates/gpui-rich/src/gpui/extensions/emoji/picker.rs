mod view;

use super::suggestions::match_emoji_entry;
use super::*;
use gpui_kit::AppContext as _;
use view::EmojiPickerView;

pub(super) struct EmojiRuntimeState {
    pub(super) catalog: Vec<EmojiEntry>,
    pub(super) recent_shortcodes: Vec<SharedStr>,
    pub(super) picker: EmojiPickerState,
}

impl EmojiRuntimeState {
    pub(super) fn record_recent(&mut self, shortcode: &str) {
        self.recent_shortcodes
            .retain(|existing| existing.as_ref() != shortcode);
        self.recent_shortcodes
            .insert(0, SharedStr::from(shortcode.to_owned()));
        self.recent_shortcodes.truncate(MAX_RECENT_EMOJIS);
    }

    pub(super) fn recent_boost(&self, shortcode: &str) -> i32 {
        self.recent_shortcodes
            .iter()
            .position(|entry| entry.as_ref() == shortcode)
            .map_or(0, |index| (MAX_RECENT_EMOJIS - index) as i32 * 4)
    }

    pub(super) fn filtered_picker_indices(&self) -> Vec<usize> {
        let query = self.picker.query.trim();
        if query.is_empty() {
            return match self.picker.category {
                None => (0..self.catalog.len()).collect(),
                Some(category) => self
                    .catalog
                    .iter()
                    .enumerate()
                    .filter_map(|(index, entry)| (entry.category == category).then_some(index))
                    .collect(),
            };
        }

        let mut scored: Vec<(i32, usize)> = Vec::new();
        for (index, entry) in self.catalog.iter().enumerate() {
            if let Some(category) = self.picker.category
                && entry.category != category
            {
                continue;
            }
            let recent_boost = self.recent_boost(entry.shortcode.as_ref());
            if entry.glyph.as_ref() == query {
                scored.push((10_000 + recent_boost, index));
            } else if let Some((score, _)) = match_emoji_entry(query, entry, recent_boost) {
                scored.push((score, index));
            }
        }
        scored.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
        scored.into_iter().map(|(_, index)| index).collect()
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct EmojiPickerState {
    pub(super) query: String,
    pub(super) category: Option<EmojiCategory>,
    pub(super) selected_index: usize,
    pub(super) scroll_row: usize,
}

impl EmojiPickerState {
    pub(super) fn reset(&mut self) {
        self.query.clear();
        self.category = None;
        self.selected_index = 0;
        self.scroll_row = 0;
    }

    pub(super) fn set_query(&mut self, query: String) {
        if self.query != query {
            self.query = query;
            self.selected_index = 0;
            self.scroll_row = 0;
        }
    }

    pub(super) fn push_query(&mut self, text: &str) {
        self.query.push_str(text);
        self.selected_index = 0;
        self.scroll_row = 0;
    }

    pub(super) fn delete_backward(&mut self, clear_all: bool) {
        if clear_all {
            self.query.clear();
        } else {
            self.query.pop();
        }
        self.selected_index = 0;
        self.scroll_row = 0;
    }

    pub(super) fn delete_word_backward(&mut self) {
        let trimmed_len = self.query.trim_end().len();
        self.query.truncate(trimmed_len);
        while let Some(character) = self.query.chars().last() {
            if character.is_whitespace() {
                break;
            }
            self.query.pop();
        }
        self.selected_index = 0;
        self.scroll_row = 0;
    }

    pub(super) fn set_category(&mut self, category: Option<EmojiCategory>) {
        if self.category != category {
            self.category = category;
            self.selected_index = 0;
            self.scroll_row = 0;
        }
    }

    pub(super) fn move_grid(&mut self, delta: isize, total_items: usize) {
        if total_items == 0 {
            self.selected_index = 0;
            self.scroll_row = 0;
            return;
        }
        let next = if delta < 0 {
            let step = (-delta) as usize;
            if self.selected_index >= step {
                self.selected_index - step
            } else {
                total_items - 1
            }
        } else {
            let step = delta as usize;
            if self.selected_index + step < total_items {
                self.selected_index + step
            } else {
                0
            }
        };
        self.selected_index = next;
        self.ensure_selected_row_visible(total_items);
    }

    pub(super) fn ensure_selected_row_visible(&mut self, total_items: usize) {
        let total_rows = total_items.div_ceil(PICKER_COLUMNS);
        if total_rows <= PICKER_VISIBLE_ROWS {
            self.scroll_row = 0;
            return;
        }
        let selected_row = self.selected_index / PICKER_COLUMNS;
        if selected_row < self.scroll_row {
            self.scroll_row = selected_row;
        } else if selected_row >= self.scroll_row + PICKER_VISIBLE_ROWS {
            self.scroll_row = selected_row + 1 - PICKER_VISIBLE_ROWS;
        }
        let max_scroll = total_rows.saturating_sub(PICKER_VISIBLE_ROWS);
        self.scroll_row = self.scroll_row.min(max_scroll);
    }
}

pub(super) fn build_emoji_picker_overlay_spec(
    state: Rc<RefCell<EmojiRuntimeState>>,
    picker_renderer: Option<EmojiPickerRenderer>,
) -> OverlaySpec {
    let render_state = Rc::clone(&state);
    let key_state = Rc::clone(&state);
    let has_custom_renderer = picker_renderer.is_some();
    let picker_entity: Rc<RefCell<Option<Entity<EmojiPickerView>>>> = Rc::new(RefCell::new(None));

    // Focusing the built-in picker's search input blurs `RichDocumentView`, so blur dismissal is
    // handled by `EmojiPickerView`'s own focus subscription instead of the document's `on_blur`.
    let dismiss_policy = if has_custom_renderer {
        OverlayDismissPolicy::popover()
    } else {
        OverlayDismissPolicy {
            on_outside_click: true,
            on_blur: false,
            on_scroll: false,
            on_selection_change: true,
            on_document_edit: true,
            hover_bridge: false,
        }
    };

    OverlaySpec::new(
        OverlayId::new(EMOJI_PICKER_OVERLAY_ID),
        OverlayAnchor::Caret,
        move |context, window, cx| {
            if let Some(renderer) = picker_renderer.as_ref() {
                return render_custom_emoji_picker(
                    &render_state,
                    renderer,
                    context.theme,
                    context.view.clone(),
                    window,
                    cx,
                );
            }

            let mut slot = picker_entity.borrow_mut();
            let entity = match slot.as_ref() {
                Some(existing) => {
                    existing.update(cx, |picker, _| {
                        picker.sync(context.theme);
                    });
                    existing.clone()
                }
                None => {
                    let parent_weak = context.view.downgrade();
                    let created = cx.new(|cx| {
                        EmojiPickerView::new(
                            Rc::clone(&render_state),
                            context.theme,
                            parent_weak,
                            window,
                            cx,
                        )
                    });
                    *slot = Some(created.clone());
                    created
                }
            };
            entity.into_any_element()
        },
    )
    .with_placement(OverlayPlacement::below_start())
    .with_z_layer(OverlayZLayer::Menu)
    .with_dismiss_policy(dismiss_policy)
    .with_key_handler(move |action, view, _window, cx| {
        let filtered = key_state.borrow().filtered_picker_indices();
        let total = filtered.len();
        match action {
            OverlayKeyAction::Left | OverlayKeyAction::ShiftTab => {
                key_state.borrow_mut().picker.move_grid(-1, total);
                cx.notify();
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Right => {
                key_state.borrow_mut().picker.move_grid(1, total);
                cx.notify();
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Up => {
                key_state
                    .borrow_mut()
                    .picker
                    .move_grid(-(PICKER_COLUMNS as isize), total);
                cx.notify();
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Down => {
                key_state
                    .borrow_mut()
                    .picker
                    .move_grid(PICKER_COLUMNS as isize, total);
                cx.notify();
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::PageUp => {
                key_state
                    .borrow_mut()
                    .picker
                    .move_grid(-((PICKER_COLUMNS * PICKER_VISIBLE_ROWS) as isize), total);
                cx.notify();
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::PageDown => {
                key_state
                    .borrow_mut()
                    .picker
                    .move_grid((PICKER_COLUMNS * PICKER_VISIBLE_ROWS) as isize, total);
                cx.notify();
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Escape => {
                view.remove_overlay(&OverlayId::new(EMOJI_PICKER_OVERLAY_ID), cx);
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::ZoomIn | OverlayKeyAction::ZoomOut | OverlayKeyAction::ZoomReset => {
                OverlayKeyResult::PassThrough
            }
            OverlayKeyAction::Tab | OverlayKeyAction::Enter => {
                let selected_entry = {
                    let runtime = key_state.borrow();
                    let clamped_idx = runtime.picker.selected_index.min(total.saturating_sub(1));
                    filtered
                        .get(clamped_idx)
                        .and_then(|&catalog_idx| runtime.catalog.get(catalog_idx))
                        .cloned()
                };
                view.remove_overlay(&OverlayId::new(EMOJI_PICKER_OVERLAY_ID), cx);
                if let Some(entry) = selected_entry {
                    insert_emoji_via_command(&key_state, &entry, view, cx);
                }
                OverlayKeyResult::Handled
            }
        }
    })
}

pub(super) fn insert_emoji_via_command(
    state: &Rc<RefCell<EmojiRuntimeState>>,
    entry: &EmojiEntry,
    view: &mut RichDocumentView,
    cx: &mut Context<RichDocumentView>,
) {
    let outcome = view.dispatch_command(RichCommand::InsertText(entry.glyph.to_string()), cx);
    if outcome == crate::model::command::CommandOutcome::Executed {
        state.borrow_mut().record_recent(entry.shortcode.as_ref());
    }
}

fn render_custom_emoji_picker(
    state: &Rc<RefCell<EmojiRuntimeState>>,
    renderer: &EmojiPickerRenderer,
    theme: &RichTheme,
    view: Entity<RichDocumentView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (query, active_category, selected_index, scroll_row, filtered_entries) = {
        let runtime = state.borrow();
        let indices = runtime.filtered_picker_indices();
        let entries: Vec<EmojiEntry> = indices
            .into_iter()
            .filter_map(|index| runtime.catalog.get(index).cloned())
            .collect();
        let clamped_selected = runtime
            .picker
            .selected_index
            .min(entries.len().saturating_sub(1));
        (
            runtime.picker.query.clone(),
            runtime.picker.category,
            clamped_selected,
            runtime.picker.scroll_row,
            entries,
        )
    };

    let snapshot = EmojiPickerSnapshot {
        query: &query,
        active_category,
        selected_index,
        scroll_row,
        entries: &filtered_entries,
        view,
        theme,
        state: Rc::clone(state),
    };
    renderer(&snapshot, window, cx)
}
