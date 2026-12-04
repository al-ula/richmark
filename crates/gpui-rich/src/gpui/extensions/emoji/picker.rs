use super::*;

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
        match self.picker.category {
            None => (0..self.catalog.len()).collect(),
            Some(category) => self
                .catalog
                .iter()
                .enumerate()
                .filter_map(|(index, entry)| (entry.category == category).then_some(index))
                .collect(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct EmojiPickerState {
    pub(super) category: Option<EmojiCategory>,
    pub(super) selected_index: usize,
    pub(super) scroll_row: usize,
}

impl EmojiPickerState {
    pub(super) fn reset(&mut self) {
        self.category = None;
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

    OverlaySpec::new(
        OverlayId::new(EMOJI_PICKER_OVERLAY_ID),
        OverlayAnchor::Caret,
        move |context, window, cx| {
            build_emoji_picker_element(
                &render_state,
                picker_renderer.as_ref(),
                context.theme,
                context.view.clone(),
                window,
                cx,
            )
        },
    )
    .with_placement(OverlayPlacement::below_start())
    .with_z_layer(OverlayZLayer::Menu)
    .with_dismiss_policy(OverlayDismissPolicy::popover())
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

fn build_emoji_picker_element(
    state: &Rc<RefCell<EmojiRuntimeState>>,
    picker_renderer: Option<&EmojiPickerRenderer>,
    theme: &RichTheme,
    view: Entity<RichDocumentView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (active_category, selected_index, scroll_row, filtered_entries) = {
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
            runtime.picker.category,
            clamped_selected,
            runtime.picker.scroll_row,
            entries,
        )
    };

    if let Some(renderer) = picker_renderer {
        let snapshot = EmojiPickerSnapshot {
            active_category,
            selected_index,
            scroll_row,
            entries: &filtered_entries,
            view,
            theme,
            state: Rc::clone(state),
        };
        return renderer(&snapshot, window, cx);
    }

    let shadow = theme.ui.popover_shadow.clone();
    let item_hover_bg = theme.ui.item_hover_background;
    let selected_bg = theme.ui.item_selected_background;
    let selected_fg = theme.ui.item_selected_foreground;
    let pad_xs = theme.ui.spacing_xs;
    let pad_sm = theme.ui.spacing_sm;
    let text_xs = theme.ui.text_xs;

    // Category tabs
    let tab_options: [(Option<EmojiCategory>, &'static str); 10] = [
        (None, "All"),
        (Some(EmojiCategory::Smileys), "Smileys"),
        (Some(EmojiCategory::People), "People"),
        (Some(EmojiCategory::Nature), "Nature"),
        (Some(EmojiCategory::Food), "Food"),
        (Some(EmojiCategory::Travel), "Travel"),
        (Some(EmojiCategory::Activities), "Activity"),
        (Some(EmojiCategory::Objects), "Objects"),
        (Some(EmojiCategory::Symbols), "Symbols"),
        (Some(EmojiCategory::Flags), "Flags"),
    ];
    let total_tabs = tab_options.len();
    let mut tabs = gpui_kit::base::Tabs::new("rich-emoji-tabs")
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px((pad_xs * 0.75).max(2.0)));
    for (tab_index, (category, label)) in tab_options.into_iter().enumerate() {
        let is_active = active_category == category;
        let state_for_tab = Rc::clone(state);
        let view_for_tab = view.clone();
        let tab = gpui_kit::base::Tab::new(("rich-emoji-tab", tab_index))
            .selected(is_active)
            .set_position(tab_index + 1, total_tabs)
            .px(px((pad_xs * 1.5).max(4.0)))
            .py(px((pad_xs * 0.75).max(2.0)))
            .rounded(px(theme.ui.control_radius))
            .cursor_pointer()
            .text_size(px(text_xs))
            .font_weight(if is_active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            })
            .text_color(theme.canvas.muted_text)
            .styles(move |styles| {
                styles.selected(move |style| style.bg(selected_bg).text_color(selected_fg))
            })
            .hover(move |style| {
                if is_active {
                    style
                } else {
                    style.bg(item_hover_bg)
                }
            })
            .on_click(move |_, _window, cx| {
                state_for_tab.borrow_mut().picker.set_category(category);
                view_for_tab.update(cx, |_, cx| cx.notify());
            })
            .child(label);
        tabs = tabs.child(tab);
    }

    // 8-column emoji grid window
    let start_index = scroll_row * PICKER_COLUMNS;
    let end_index =
        (start_index + PICKER_COLUMNS * PICKER_VISIBLE_ROWS).min(filtered_entries.len());
    let total_rows = filtered_entries.len().div_ceil(PICKER_COLUMNS);
    let max_scroll_row = total_rows.saturating_sub(PICKER_VISIBLE_ROWS);
    let state_for_wheel = Rc::clone(state);
    let view_for_wheel = view.clone();
    let mut grid = div()
        .id("rich-emoji-grid")
        .flex()
        .flex_col()
        .gap(px((pad_xs * 0.5).max(2.0)))
        .on_scroll(move |event, _window, cx| {
            let delta_y = f32::from(event.delta.pixel_delta(px(24.0)).y);
            let step: isize = if delta_y < -0.5 {
                1
            } else if delta_y > 0.5 {
                -1
            } else {
                0
            };
            if step == 0 {
                return;
            }
            let changed = {
                let mut runtime = state_for_wheel.borrow_mut();
                let next_row = (runtime.picker.scroll_row as isize + step)
                    .clamp(0, max_scroll_row as isize) as usize;
                if next_row != runtime.picker.scroll_row {
                    runtime.picker.scroll_row = next_row;
                    true
                } else {
                    false
                }
            };
            if changed {
                view_for_wheel.update(cx, |_, cx| cx.notify());
            }
            cx.stop_propagation();
        });
    for row_start in (start_index..end_index).step_by(PICKER_COLUMNS) {
        let row_end = (row_start + PICKER_COLUMNS).min(end_index);
        let mut row = div().flex().items_center().gap(px((pad_xs * 0.5).max(2.0)));
        for (absolute_index, entry) in filtered_entries
            .iter()
            .enumerate()
            .take(row_end)
            .skip(row_start)
        {
            let is_selected = absolute_index == selected_index;
            let state_for_hover = Rc::clone(state);
            let view_for_hover = view.clone();
            let state_for_click = Rc::clone(state);
            let view_for_click = view.clone();
            let entry_for_click = entry.clone();

            row = row.child(
                gpui_kit::base::Button::new(("rich-emoji-cell", absolute_index))
                    .focusable(false)
                    .selected(is_selected)
                    .accessibility_label(entry.name.as_ref().to_owned())
                    .w(px(34.0))
                    .h(px(32.0))
                    .rounded(px(theme.ui.control_radius))
                    .cursor_pointer()
                    .styles(move |styles| styles.selected(move |style| style.bg(selected_bg)))
                    .hover(move |style| {
                        if is_selected {
                            style
                        } else {
                            style.bg(item_hover_bg)
                        }
                    })
                    .on_hover(move |hovered, _window, cx| {
                        if *hovered {
                            let changed = {
                                let mut runtime = state_for_hover.borrow_mut();
                                if runtime.picker.selected_index != absolute_index {
                                    runtime.picker.selected_index = absolute_index;
                                    true
                                } else {
                                    false
                                }
                            };
                            if changed {
                                view_for_hover.update(cx, |_, cx| cx.notify());
                            }
                        }
                    })
                    .on_click(move |_, _window, cx| {
                        let entry_copy = entry_for_click.clone();
                        let state_copy = Rc::clone(&state_for_click);
                        view_for_click.update(cx, |this, cx| {
                            this.remove_overlay(&OverlayId::new(EMOJI_PICKER_OVERLAY_ID), cx);
                            insert_emoji_via_command(&state_copy, &entry_copy, this, cx);
                        });
                    })
                    .child(render_emoji_element(
                        entry.glyph.as_ref(),
                        20.0,
                        &theme.ui.font_family,
                        window,
                    )),
            );
        }
        grid = grid.child(row);
    }

    let footer_content: AnyElement = if let Some(entry) = filtered_entries.get(selected_index) {
        div()
            .flex()
            .items_center()
            .gap(px((pad_xs * 1.5).max(4.0)))
            .child(render_emoji_element(
                entry.glyph.as_ref(),
                16.0,
                &theme.ui.font_family,
                window,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(text_xs))
                    .text_color(theme.canvas.muted_text)
                    .child(format!(":{}:  {}", entry.shortcode, entry.name)),
            )
            .into_any_element()
    } else {
        div()
            .text_size(px(text_xs))
            .text_color(theme.canvas.muted_text)
            .child("No emojis")
            .into_any_element()
    };

    div()
        .w(px(306.0))
        .p(px(pad_sm))
        .font_family(theme.ui.font_family.clone())
        .rounded(px(theme.ui.popover_radius))
        .bg(theme.ui.popover_background)
        .border_1()
        .border_color(theme.ui.popover_border)
        .shadow(shadow)
        .flex()
        .flex_col()
        .gap(px((pad_xs * 1.5).max(4.0)))
        .child(tabs)
        .child(
            div()
                .pt(px(2.0))
                .border_t_1()
                .border_color(theme.ui.separator)
                .child(grid),
        )
        .child(
            div()
                .pt(px(4.0))
                .px(px(2.0))
                .border_t_1()
                .border_color(theme.ui.separator)
                .child(footer_content),
        )
        .into_any_element()
}
