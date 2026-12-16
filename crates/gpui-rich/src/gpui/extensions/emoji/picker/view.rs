use super::super::*;
use super::{EmojiRuntimeState, insert_emoji_via_command};
use crate::gpui::view::{
    Backspace, BackspaceWord, ClearSelection, Delete, Enter, Indent, MoveDown, MoveLeft, MoveRight,
    MoveUp, Outdent, PageDown, PageUp,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Render, ScrollEvent, StatefulInteractiveElement,
    Styled, Subscription, WeakEntity, Window, div, px,
};

pub(super) struct EmojiPickerView {
    state: Rc<RefCell<EmojiRuntimeState>>,
    focus_handle: FocusHandle,
    parent_view: WeakEntity<RichDocumentView>,
    theme: RichTheme,
    _blur_subscription: Subscription,
}

impl EmojiPickerView {
    pub(super) fn new(
        state: Rc<RefCell<EmojiRuntimeState>>,
        theme: &RichTheme,
        parent_view: WeakEntity<RichDocumentView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        let blur_subscription = cx.on_blur(&focus_handle, window, |this, _window, cx| {
            if let Some(parent) = this.parent_view.upgrade() {
                parent.update(cx, |view, cx| {
                    view.remove_overlay(&OverlayId::new(EMOJI_PICKER_OVERLAY_ID), cx);
                });
            }
        });
        Self {
            state,
            focus_handle,
            parent_view,
            theme: theme.clone(),
            _blur_subscription: blur_subscription,
        }
    }

    pub(super) fn sync(&mut self, theme: &RichTheme) {
        if self.theme != *theme {
            self.theme = theme.clone();
        }
    }

    fn select_category(&mut self, category: Option<EmojiCategory>, cx: &mut Context<Self>) {
        self.state.borrow_mut().picker.set_category(category);
        cx.notify();
    }

    fn clear_query(&mut self, cx: &mut Context<Self>) {
        self.state.borrow_mut().picker.delete_backward(true);
        cx.notify();
    }

    fn delete_backward(&mut self, clear_all: bool, cx: &mut Context<Self>) {
        self.state.borrow_mut().picker.delete_backward(clear_all);
        cx.notify();
    }

    fn delete_word_backward(&mut self, cx: &mut Context<Self>) {
        self.state.borrow_mut().picker.delete_word_backward();
        cx.notify();
    }

    fn move_grid(&mut self, delta: isize, cx: &mut Context<Self>) {
        let total = self.state.borrow().filtered_picker_indices().len();
        self.state.borrow_mut().picker.move_grid(delta, total);
        cx.notify();
    }

    fn pick_entry(&mut self, entry: &EmojiEntry, window: &mut Window, cx: &mut App) {
        let state = Rc::clone(&self.state);
        if let Some(parent) = self.parent_view.upgrade() {
            parent.update(cx, |view, cx| {
                view.remove_overlay(&OverlayId::new(EMOJI_PICKER_OVERLAY_ID), cx);
                insert_emoji_via_command(&state, entry, view, cx);
                window.focus(&view.focus_handle, cx);
            });
        }
    }

    fn confirm_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected_entry = {
            let runtime = self.state.borrow();
            let filtered = runtime.filtered_picker_indices();
            let clamped = runtime
                .picker
                .selected_index
                .min(filtered.len().saturating_sub(1));
            filtered
                .get(clamped)
                .and_then(|&catalog_index| runtime.catalog.get(catalog_index))
                .cloned()
        };
        if let Some(entry) = selected_entry {
            self.pick_entry(&entry, window, cx);
        } else {
            self.dismiss(window, cx);
        }
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(parent) = self.parent_view.upgrade() {
            parent.update(cx, |view, cx| {
                view.remove_overlay(&OverlayId::new(EMOJI_PICKER_OVERLAY_ID), cx);
                window.focus(&view.focus_handle, cx);
            });
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;

        match key {
            "escape" => {
                self.dismiss(window, cx);
                cx.stop_propagation();
            }
            "enter" => {
                self.confirm_selected(window, cx);
                cx.stop_propagation();
            }
            "tab" => {
                if modifiers.shift {
                    self.move_grid(-1, cx);
                } else {
                    self.confirm_selected(window, cx);
                }
                cx.stop_propagation();
            }
            "left" => {
                self.move_grid(-1, cx);
                cx.stop_propagation();
            }
            "right" => {
                self.move_grid(1, cx);
                cx.stop_propagation();
            }
            "up" => {
                self.move_grid(-(PICKER_COLUMNS as isize), cx);
                cx.stop_propagation();
            }
            "down" => {
                self.move_grid(PICKER_COLUMNS as isize, cx);
                cx.stop_propagation();
            }
            "pageup" => {
                self.move_grid(-((PICKER_COLUMNS * PICKER_VISIBLE_ROWS) as isize), cx);
                cx.stop_propagation();
            }
            "pagedown" => {
                self.move_grid((PICKER_COLUMNS * PICKER_VISIBLE_ROWS) as isize, cx);
                cx.stop_propagation();
            }
            "backspace" => {
                if modifiers.alt {
                    self.delete_word_backward(cx);
                } else {
                    self.delete_backward(modifiers.secondary(cx) || modifiers.control, cx);
                }
                cx.stop_propagation();
            }
            "delete" => {
                self.delete_backward(true, cx);
                cx.stop_propagation();
            }
            _ => {
                if !modifiers.control
                    && !modifiers.platform
                    && !modifiers.function
                    && let Some(text) = &event.keystroke.key_char
                    && !text.is_empty()
                    && !text.chars().all(char::is_control)
                {
                    self.state.borrow_mut().picker.push_query(text);
                    cx.notify();
                    cx.stop_propagation();
                }
            }
        }
    }

    fn handle_scroll(&mut self, event: &ScrollEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let total = self.state.borrow().filtered_picker_indices().len();
        let total_rows = total.div_ceil(PICKER_COLUMNS);
        let max_scroll_row = total_rows.saturating_sub(PICKER_VISIBLE_ROWS);
        let delta_y = f32::from(event.delta.pixel_delta(px(24.0)).y);
        let step: isize = if delta_y < -0.5 {
            1
        } else if delta_y > 0.5 {
            -1
        } else {
            0
        };
        if step != 0 {
            let changed = {
                let mut runtime = self.state.borrow_mut();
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
                cx.notify();
            }
        }
        cx.stop_propagation();
    }
}

impl Focusable for EmojiPickerView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for EmojiPickerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (
            query,
            active_category,
            selected_index,
            total_filtered,
            window_start_index,
            visible_entries,
            selected_entry,
        ) = {
            let runtime = self.state.borrow();
            let indices = runtime.filtered_picker_indices();
            let total = indices.len();
            let clamped_selected = runtime.picker.selected_index.min(total.saturating_sub(1));
            let start_index = runtime.picker.scroll_row * PICKER_COLUMNS;
            let end_index = (start_index + PICKER_COLUMNS * PICKER_VISIBLE_ROWS).min(total);
            let visible: Vec<EmojiEntry> = indices
                .get(start_index..end_index)
                .unwrap_or(&[])
                .iter()
                .filter_map(|&index| runtime.catalog.get(index).cloned())
                .collect();
            let selected = indices
                .get(clamped_selected)
                .and_then(|&index| runtime.catalog.get(index).cloned());
            (
                runtime.picker.query.clone(),
                runtime.picker.category,
                clamped_selected,
                total,
                start_index,
                visible,
                selected,
            )
        };

        let theme = &self.theme;
        let viewport_width = f32::from(window.viewport_size().width);
        let width_px = (viewport_width - 16.0).clamp(1.0, 306.0);
        let shadow = theme.ui.popover_shadow.clone();
        let item_hover_bg = theme.ui.item_hover_background;
        let selected_bg = theme.ui.item_selected_background;
        let selected_fg = theme.ui.item_selected_foreground;
        let muted = theme.canvas.muted_text;
        let control_fg = theme.ui.control_foreground;
        let pad_xs = theme.ui.spacing_xs;
        let pad_sm = theme.ui.spacing_sm;
        let text_xs = theme.ui.text_xs;
        let text_sm = theme.ui.text_sm;

        // Search input
        let query_is_empty = query.is_empty();
        let search_box = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(pad_xs))
            .px(px(pad_sm))
            .py(px((pad_xs * 1.25).max(4.0)))
            .rounded(px(theme.ui.control_radius))
            .bg(theme.ui.input_background)
            .border_1()
            .border_color(theme.ui.input_focus_border)
            .text_size(px(text_sm))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_color(if query_is_empty { muted } else { control_fg })
                    .child(if query_is_empty {
                        "Search emojis…".to_owned()
                    } else {
                        format!("{query}|")
                    }),
            )
            .when(!query_is_empty, |container| {
                container.child(
                    div()
                        .id("rich-emoji-search-clear")
                        .px(px(3.0))
                        .rounded(px(theme.ui.control_radius))
                        .text_size(px(text_xs))
                        .text_color(control_fg)
                        .cursor_pointer()
                        .hover(move |style| style.bg(item_hover_bg))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.clear_query(cx);
                                cx.stop_propagation();
                            }),
                        )
                        .child("×"),
                )
            });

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
                .text_color(control_fg)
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
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _window, cx| {
                        this.select_category(category, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(label);
            tabs = tabs.child(tab);
        }

        // 8-column emoji grid window
        let start_index = window_start_index;
        let end_index = start_index + visible_entries.len();
        let mut grid = div()
            .id("rich-emoji-grid")
            .flex()
            .flex_col()
            .gap(px((pad_xs * 0.5).max(2.0)))
            .on_scroll(cx.listener(Self::handle_scroll));
        for row_start in (start_index..end_index).step_by(PICKER_COLUMNS) {
            let row_end = (row_start + PICKER_COLUMNS).min(end_index);
            let mut row = div().flex().items_center().gap(px((pad_xs * 0.5).max(2.0)));
            for absolute_index in row_start..row_end {
                let entry = &visible_entries[absolute_index - start_index];
                let is_selected = absolute_index == selected_index;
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
                        .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                            if *hovered {
                                let changed = {
                                    let mut runtime = this.state.borrow_mut();
                                    if runtime.picker.selected_index != absolute_index {
                                        runtime.picker.selected_index = absolute_index;
                                        true
                                    } else {
                                        false
                                    }
                                };
                                if changed {
                                    cx.notify();
                                }
                            }
                        }))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.pick_entry(&entry_for_click, window, cx);
                        }))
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

        let footer_content: AnyElement = if let Some(entry) = selected_entry.as_ref() {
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
                        .text_color(muted)
                        .child(format!(":{}:  {}", entry.shortcode, entry.name)),
                )
                .into_any_element()
        } else {
            div()
                .text_size(px(text_xs))
                .text_color(muted)
                .child(if query_is_empty {
                    "No emojis"
                } else {
                    "No matching emojis"
                })
                .into_any_element()
        };

        div()
            .id("rich-emoji-picker-popover")
            .track_focus(&self.focus_handle)
            .w(px(width_px))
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
            .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
            })
            // Intercept `RichDocument` keybinding actions so they operate on the picker
            // instead of bubbling to the underlying document view.
            .on_action(cx.listener(|this, _: &Backspace, _window, cx| {
                this.delete_backward(false, cx);
            }))
            .on_action(cx.listener(|this, _: &BackspaceWord, _window, cx| {
                this.delete_word_backward(cx);
            }))
            .on_action(cx.listener(|this, _: &Delete, _window, cx| {
                this.delete_backward(true, cx);
            }))
            .on_action(cx.listener(|this, _: &ClearSelection, window, cx| {
                this.dismiss(window, cx);
            }))
            .on_action(cx.listener(|this, _: &Enter, window, cx| {
                this.confirm_selected(window, cx);
            }))
            .on_action(cx.listener(|this, _: &Indent, window, cx| {
                this.confirm_selected(window, cx);
            }))
            .on_action(cx.listener(|this, _: &Outdent, _window, cx| {
                this.move_grid(-1, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveLeft, _window, cx| {
                this.move_grid(-1, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveRight, _window, cx| {
                this.move_grid(1, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveUp, _window, cx| {
                this.move_grid(-(PICKER_COLUMNS as isize), cx);
            }))
            .on_action(cx.listener(|this, _: &MoveDown, _window, cx| {
                this.move_grid(PICKER_COLUMNS as isize, cx);
            }))
            .on_action(cx.listener(|this, _: &PageUp, _window, cx| {
                this.move_grid(-((PICKER_COLUMNS * PICKER_VISIBLE_ROWS) as isize), cx);
            }))
            .on_action(cx.listener(|this, _: &PageDown, _window, cx| {
                this.move_grid((PICKER_COLUMNS * PICKER_VISIBLE_ROWS) as isize, cx);
            }))
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(search_box)
            .child(tabs)
            .when(total_filtered > 0, |popover| {
                popover.child(
                    div()
                        .pt(px(2.0))
                        .border_t_1()
                        .border_color(theme.ui.separator)
                        .child(grid),
                )
            })
            .child(
                div()
                    .pt(px(4.0))
                    .px(px(2.0))
                    .border_t_1()
                    .border_color(theme.ui.separator)
                    .child(footer_content),
            )
    }
}
