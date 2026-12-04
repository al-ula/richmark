use super::super::*;
use super::{MAX_VISIBLE_ROWS, PickerOption, filter_language_options};
use crate::model::extensions::syntax::SyntaxLanguageInfo;
use gpui_kit::{
    App, Context, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Render, ScrollDelta, ScrollEvent,
    StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window, div, px,
};

pub(super) struct CodeBlockLanguagePickerView {
    block_id: BlockId,
    current_language: Option<String>,
    languages: Vec<SyntaxLanguageInfo>,
    query: String,
    selected_index: usize,
    scroll_offset: usize,
    focus_handle: FocusHandle,
    parent_view: WeakEntity<RichDocumentView>,
    theme: RichTheme,
    zoom: f32,
    _blur_subscription: Subscription,
}

impl CodeBlockLanguagePickerView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        block_id: BlockId,
        current_language: Option<String>,
        languages: Vec<SyntaxLanguageInfo>,
        theme: &RichTheme,
        zoom: f32,
        parent_view: WeakEntity<RichDocumentView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        let blur_subscription = cx.on_blur(&focus_handle, window, |this, _window, cx| {
            if let Some(parent) = this.parent_view.upgrade() {
                parent.update(cx, |view, cx| {
                    view.dismiss_code_block_language_picker(cx);
                });
            }
        });
        let options = filter_language_options(&languages, "");
        let selected_index = current_language
            .as_deref()
            .and_then(|current| {
                options.iter().position(|option| {
                    option
                        .value
                        .as_deref()
                        .is_some_and(|value| value.eq_ignore_ascii_case(current))
                })
            })
            .unwrap_or(0);
        let mut picker = Self {
            block_id,
            current_language,
            languages,
            query: String::new(),
            selected_index,
            scroll_offset: 0,
            focus_handle,
            parent_view,
            theme: theme.clone(),
            zoom,
            _blur_subscription: blur_subscription,
        };
        picker.ensure_selected_visible(options.len());
        picker
    }

    pub(super) fn sync(&mut self, current_language: Option<&str>, theme: &RichTheme, zoom: f32) {
        if self.current_language.as_deref() != current_language {
            self.current_language = current_language.map(str::to_owned);
        }
        if self.theme != *theme {
            self.theme = theme.clone();
        }
        if (self.zoom - zoom).abs() > 0.001 {
            self.zoom = zoom;
        }
    }

    fn filtered_options(&self) -> Vec<PickerOption> {
        filter_language_options(&self.languages, &self.query)
    }

    fn ensure_selected_visible(&mut self, total: usize) {
        if total <= MAX_VISIBLE_ROWS {
            self.scroll_offset = 0;
            return;
        }
        if self.selected_index < self.scroll_offset {
            self.scroll_offset = self.selected_index;
        } else if self.selected_index >= self.scroll_offset + MAX_VISIBLE_ROWS {
            self.scroll_offset = self.selected_index + 1 - MAX_VISIBLE_ROWS;
        }
        self.scroll_offset = self.scroll_offset.min(total - MAX_VISIBLE_ROWS);
    }

    fn move_selection(&mut self, delta: isize, total: usize) {
        if total == 0 {
            self.selected_index = 0;
            self.scroll_offset = 0;
            return;
        }
        let next = if delta < 0 {
            let step = (-delta) as usize;
            if self.selected_index >= step {
                self.selected_index - step
            } else {
                total - 1
            }
        } else {
            let step = delta as usize;
            if self.selected_index + step < total {
                self.selected_index + step
            } else {
                0
            }
        };
        self.selected_index = next;
        self.ensure_selected_visible(total);
    }

    fn apply_language(&mut self, language: Option<String>, window: &mut Window, cx: &mut App) {
        let block_id = self.block_id;
        if let Some(parent) = self.parent_view.upgrade() {
            parent.update(cx, |view, cx| {
                view.dispatch_command(
                    RichCommand::SetCodeBlockLanguageFor { block_id, language },
                    cx,
                );
                view.dismiss_code_block_language_picker(cx);
                window.focus(&view.focus_handle, cx);
            });
        }
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(parent) = self.parent_view.upgrade() {
            parent.update(cx, |view, cx| {
                view.dismiss_code_block_language_picker(cx);
                window.focus(&view.focus_handle, cx);
            });
        }
    }

    fn delete_backward(&mut self, clear_all: bool, cx: &mut Context<Self>) {
        if clear_all {
            self.query.clear();
        } else {
            self.query.pop();
        }
        self.selected_index = 0;
        self.scroll_offset = 0;
        cx.notify();
    }

    fn delete_word_backward(&mut self, cx: &mut Context<Self>) {
        let trimmed_len = self.query.trim_end().len();
        self.query.truncate(trimmed_len);
        while let Some(character) = self.query.chars().last() {
            if character.is_whitespace() {
                break;
            }
            self.query.pop();
        }
        self.selected_index = 0;
        self.scroll_offset = 0;
        cx.notify();
    }

    fn confirm_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = self.filtered_options();
        if let Some(option) = options.get(self.selected_index) {
            self.apply_language(option.value.clone(), window, cx);
        } else {
            self.dismiss(window, cx);
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let options = self.filtered_options();
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;

        match key {
            "escape" => {
                self.dismiss(window, cx);
                cx.stop_propagation();
            }
            "enter" | "tab" => {
                self.confirm_selected(window, cx);
                cx.stop_propagation();
            }
            "up" => {
                self.move_selection(-1, options.len());
                cx.notify();
                cx.stop_propagation();
            }
            "down" => {
                self.move_selection(1, options.len());
                cx.notify();
                cx.stop_propagation();
            }
            "pageup" => {
                self.move_selection(-(MAX_VISIBLE_ROWS as isize), options.len());
                cx.notify();
                cx.stop_propagation();
            }
            "pagedown" => {
                self.move_selection(MAX_VISIBLE_ROWS as isize, options.len());
                cx.notify();
                cx.stop_propagation();
            }
            "backspace" => {
                self.delete_backward(modifiers.secondary(cx) || modifiers.control, cx);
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
                    self.query.push_str(text);
                    self.selected_index = 0;
                    self.scroll_offset = 0;
                    cx.notify();
                    cx.stop_propagation();
                }
            }
        }
    }

    fn handle_scroll(&mut self, event: &ScrollEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let total = self.filtered_options().len();
        if total <= MAX_VISIBLE_ROWS {
            cx.stop_propagation();
            return;
        }
        let delta_y: f32 = match event.delta {
            ScrollDelta::Pixels(pixels) => f32::from(pixels.y) / 24.0,
            ScrollDelta::Lines(lines) => lines.y,
        };
        let max_scroll = total - MAX_VISIBLE_ROWS;
        if delta_y < -0.1 {
            let step = (-delta_y).ceil() as usize;
            self.scroll_offset = (self.scroll_offset + step).min(max_scroll);
            cx.notify();
        } else if delta_y > 0.1 {
            let step = delta_y.ceil() as usize;
            self.scroll_offset = self.scroll_offset.saturating_sub(step);
            cx.notify();
        }
        cx.stop_propagation();
    }
}

impl Focusable for CodeBlockLanguagePickerView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for CodeBlockLanguagePickerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let options = self.filtered_options();
        if self.selected_index >= options.len() {
            self.selected_index = 0;
        }
        self.ensure_selected_visible(options.len());
        let theme = &self.theme;

        let viewport_width = f32::from(window.viewport_size().width);
        let max_width = (viewport_width - 16.0).clamp(1.0, 320.0);
        let min_width = 200.0_f32.min(max_width);
        let width_px = pt_to_px(210.0, self.zoom).clamp(min_width, max_width);
        let pad_xs = theme.ui.spacing_xs;
        let pad_sm = theme.ui.spacing_sm;
        let text_xs = theme.ui.text_xs;
        let text_sm = theme.ui.text_sm;
        let hover_bg = theme.ui.item_hover_background;
        let selected_bg = theme.ui.item_selected_background;
        let selected_fg = theme.ui.item_selected_foreground;
        let muted = theme.canvas.muted_text;
        let control_fg = theme.ui.control_foreground;
        let input_border = theme.ui.input_focus_border;

        let visible_end = (self.scroll_offset + MAX_VISIBLE_ROWS).min(options.len());
        let visible_slice = options.get(self.scroll_offset..visible_end).unwrap_or(&[]);

        let mut list = div()
            .id(("code-language-picker-list", self.block_id.0))
            .flex()
            .flex_col()
            .gap(px(1.0))
            .on_scroll(cx.listener(Self::handle_scroll));

        for (offset, option) in visible_slice.iter().enumerate() {
            let index = self.scroll_offset + offset;
            let is_selected = index == self.selected_index;
            let is_active = match (&self.current_language, &option.value) {
                (None, None) => true,
                (Some(current), Some(candidate)) => {
                    !option.is_custom && current.eq_ignore_ascii_case(candidate)
                }
                _ => false,
            };
            let value = option.value.clone();
            let row_fg = if is_selected { selected_fg } else { control_fg };
            let badge_fg = if is_selected { selected_fg } else { muted };
            let mut row = div()
                .id(("code-language-option", index))
                .px(px(pad_sm))
                .py(px((pad_xs * 1.25).max(3.0)))
                .rounded(px(theme.ui.control_radius))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(pad_sm))
                .text_size(px(text_sm))
                .text_color(row_fg)
                .cursor_pointer()
                .hover(move |style| style.bg(if is_selected { selected_bg } else { hover_bg }))
                .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                    if *hovered && this.selected_index != index {
                        this.selected_index = index;
                        cx.notify();
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        this.apply_language(value.clone(), window, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .items_center()
                        .gap(px(pad_xs))
                        .min_w_0()
                        .child(
                            div()
                                .w(px(12.0))
                                .flex_shrink_0()
                                .text_size(px(text_xs))
                                .text_color(if is_active {
                                    row_fg
                                } else {
                                    gpui_kit::transparent_black()
                                })
                                .child(if is_active { "✓" } else { "" }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .font_weight(if is_active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .child(option.label.clone()),
                        ),
                )
                .child(
                    div()
                        .font_family(theme.ui.mono_font_family.clone())
                        .text_size(px((text_xs - 0.5).max(9.0)))
                        .text_color(badge_fg)
                        .child(option.badge.clone()),
                );
            if is_selected {
                row = row.bg(selected_bg);
            }
            list = list.child(row);
        }

        let query_is_empty = self.query.is_empty();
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
            .border_color(input_border)
            .text_size(px(text_sm))
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .text_color(if query_is_empty { muted } else { control_fg })
                    .child(if query_is_empty {
                        "Search languages…".to_owned()
                    } else {
                        format!("{}|", self.query)
                    }),
            )
            .when(!query_is_empty, |container| {
                container.child(
                    div()
                        .id(("code-language-clear", self.block_id.0))
                        .px(px(3.0))
                        .rounded(px(theme.ui.control_radius))
                        .text_size(px(text_xs))
                        .text_color(muted)
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover_bg).text_color(control_fg))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.query.clear();
                                this.selected_index = 0;
                                this.scroll_offset = 0;
                                cx.notify();
                                cx.stop_propagation();
                            }),
                        )
                        .child("×"),
                )
            });

        div()
            .id(("code-language-picker-popover", self.block_id.0))
            .track_focus(&self.focus_handle)
            .w(px(width_px))
            .p(px(pad_sm))
            .font_family(theme.ui.font_family.clone())
            .rounded(px(theme.ui.popover_radius))
            .bg(theme.ui.popover_background)
            .border_1()
            .border_color(theme.ui.popover_border)
            .shadow(theme.ui.popover_shadow.clone())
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
            .on_action(cx.listener(|this, _: &MoveUp, _window, cx| {
                let total = this.filtered_options().len();
                this.move_selection(-1, total);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &MoveDown, _window, cx| {
                let total = this.filtered_options().len();
                this.move_selection(1, total);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &PageUp, _window, cx| {
                let total = this.filtered_options().len();
                this.move_selection(-(MAX_VISIBLE_ROWS as isize), total);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &PageDown, _window, cx| {
                let total = this.filtered_options().len();
                this.move_selection(MAX_VISIBLE_ROWS as isize, total);
                cx.notify();
            }))
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(search_box)
            .child(list)
    }
}
