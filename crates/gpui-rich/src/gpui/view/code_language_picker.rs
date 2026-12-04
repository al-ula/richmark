//! Built-in searchable code block language picker overlay and host override contract.

use super::*;
use crate::gpui::completion::fuzzy_match_label;
use crate::gpui::overlay::{
    CODE_BLOCK_LANGUAGE_PICKER_OVERLAY_ID, OverlayAnchor, OverlayDismissPolicy, OverlayId,
    OverlayOffscreenBehavior, OverlayPlacement, OverlaySpec, OverlayZLayer,
};
use crate::model::extensions::syntax::{SupportedSyntaxLanguagesQuery, SyntaxLanguageInfo};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Render, ScrollDelta,
    ScrollEvent, StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window, div, px,
};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

const MAX_VISIBLE_ROWS: usize = 8;

const COMMON_LANGUAGES: &[(&str, &str, &[&str])] = &[
    ("rust", "Rust", &["rs"]),
    ("typescript", "TypeScript", &["ts", "tsx"]),
    ("javascript", "JavaScript", &["js", "jsx", "mjs", "cjs"]),
    ("python", "Python", &["py", "pyi"]),
    ("json", "JSON", &["jsonc"]),
    ("toml", "TOML", &[]),
    ("yaml", "YAML", &["yml"]),
    ("bash", "Bash / Shell", &["sh", "shell", "zsh"]),
    ("sql", "SQL", &[]),
    ("html", "HTML", &["htm"]),
    ("css", "CSS", &["scss"]),
    ("markdown", "Markdown", &["md", "mdx"]),
    ("go", "Go", &["golang"]),
    ("c", "C", &["h"]),
    ("cpp", "C++", &["c++", "cc", "cxx", "hpp"]),
    ("java", "Java", &[]),
];

/// Snapshot passed to a custom [`CodeBlockLanguagePickerRenderer`] overriding the default
/// code block language picker overlay UI.
pub struct CodeBlockLanguagePickerSnapshot<'render> {
    pub block_id: BlockId,
    pub current_language: Option<&'render str>,
    pub languages: &'render [SyntaxLanguageInfo],
    pub view: Entity<RichDocumentView>,
    pub theme: &'render RichTheme,
    pub zoom: f32,
}

impl CodeBlockLanguagePickerSnapshot<'_> {
    /// Applies `language` to the target code block and dismisses the picker overlay.
    pub fn select_language(&self, language: Option<String>, cx: &mut App) {
        let block_id = self.block_id;
        self.view.update(cx, |this, cx| {
            this.dispatch_command(
                RichCommand::SetCodeBlockLanguageFor { block_id, language },
                cx,
            );
            this.dismiss_code_block_language_picker(cx);
        });
    }

    /// Dismisses the active language picker overlay without modifying the document.
    pub fn dismiss(&self, cx: &mut App) {
        self.view.update(cx, |this, cx| {
            this.dismiss_code_block_language_picker(cx);
        });
    }
}

/// Optional host callback overriding the default code block language picker overlay UI.
pub type CodeBlockLanguagePickerRenderer =
    Rc<dyn Fn(&CodeBlockLanguagePickerSnapshot<'_>, &mut Window, &mut App) -> AnyElement>;

#[derive(Clone, Debug, PartialEq, Eq)]
struct PickerOption {
    value: Option<String>,
    label: String,
    badge: String,
    is_custom: bool,
}

pub(crate) fn merge_language_catalog(extra: Vec<SyntaxLanguageInfo>) -> Vec<SyntaxLanguageInfo> {
    let mut seen = HashSet::new();
    let mut catalog = Vec::with_capacity(COMMON_LANGUAGES.len() + extra.len());
    for &(id, name, aliases) in COMMON_LANGUAGES {
        seen.insert(id.to_owned());
        catalog.push(SyntaxLanguageInfo {
            id: id.to_owned(),
            name: name.to_owned(),
            aliases: aliases.iter().map(|alias| (*alias).to_owned()).collect(),
        });
    }
    let mut remaining: Vec<SyntaxLanguageInfo> = extra
        .into_iter()
        .filter(|entry| seen.insert(entry.id.to_ascii_lowercase()))
        .collect();
    remaining.sort_by(|left, right| {
        left.name
            .to_ascii_lowercase()
            .cmp(&right.name.to_ascii_lowercase())
    });
    catalog.extend(remaining);
    catalog
}

fn filter_language_options(languages: &[SyntaxLanguageInfo], query: &str) -> Vec<PickerOption> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        let mut options = Vec::with_capacity(languages.len() + 1);
        options.push(PickerOption {
            value: None,
            label: "Plain text".to_owned(),
            badge: String::new(),
            is_custom: false,
        });
        for language in languages {
            options.push(PickerOption {
                value: Some(language.id.clone()),
                label: language.name.clone(),
                badge: language.id.clone(),
                is_custom: false,
            });
        }
        return options;
    }

    let lowered_query = trimmed.to_ascii_lowercase();
    let mut scored: Vec<(i32, usize, PickerOption)> = Vec::new();
    let mut exact_seen = matches!(lowered_query.as_str(), "plain" | "plaintext" | "plain text");

    let plain_score = ["plain text", "plaintext", "plain", "text", "none"]
        .into_iter()
        .filter_map(|candidate| fuzzy_match_label(trimmed, candidate).map(|(score, _)| score))
        .max();
    if let Some(score) = plain_score {
        scored.push((
            score,
            0,
            PickerOption {
                value: None,
                label: "Plain text".to_owned(),
                badge: String::new(),
                is_custom: false,
            },
        ));
    }

    for (order, language) in languages.iter().enumerate() {
        if language.id.eq_ignore_ascii_case(trimmed) {
            exact_seen = true;
        }
        let id_score = fuzzy_match_label(trimmed, &language.id).map(|(score, _)| score + 8);
        let name_score = fuzzy_match_label(trimmed, &language.name).map(|(score, _)| score + 4);
        let alias_score = language
            .aliases
            .iter()
            .filter_map(|alias| fuzzy_match_label(trimmed, alias).map(|(score, _)| score))
            .max();
        let best_score = [id_score, name_score, alias_score]
            .into_iter()
            .flatten()
            .max();
        if let Some(score) = best_score {
            scored.push((
                score,
                order + 1,
                PickerOption {
                    value: Some(language.id.clone()),
                    label: language.name.clone(),
                    badge: language.id.clone(),
                    is_custom: false,
                },
            ));
        }
    }

    scored.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
    let mut options: Vec<PickerOption> = scored.into_iter().map(|(_, _, option)| option).collect();

    if !exact_seen {
        options.push(PickerOption {
            value: Some(trimmed.to_owned()),
            label: format!("Use \"{trimmed}\""),
            badge: "custom".to_owned(),
            is_custom: true,
        });
    }

    options
}

struct CodeBlockLanguagePickerView {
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
    fn new(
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

    fn sync(&mut self, current_language: Option<&str>, theme: &RichTheme, zoom: f32) {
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

impl RichDocumentView {
    /// Opens or toggles the anchored code block language picker for `block_id`.
    pub(super) fn toggle_code_block_language_picker(
        &mut self,
        block_id: BlockId,
        cx: &mut Context<Self>,
    ) {
        let overlay_id = OverlayId::new(CODE_BLOCK_LANGUAGE_PICKER_OVERLAY_ID);
        if self.active_code_language_picker_block == Some(block_id)
            && self.overlays.contains(&overlay_id)
        {
            self.dismiss_code_block_language_picker(cx);
            return;
        }
        let supported = self
            .query(ExtensionRequest(&SupportedSyntaxLanguagesQuery))
            .unwrap_or_default();
        let languages = Rc::new(merge_language_catalog(supported));
        let picker_entity: Rc<RefCell<Option<Entity<CodeBlockLanguagePickerView>>>> =
            Rc::new(RefCell::new(None));
        let parent_weak = cx.entity().downgrade();

        let spec = OverlaySpec::new(
            overlay_id,
            OverlayAnchor::CodeBlockLanguage { block_id },
            move |context, window, cx| {
                let (current_language, custom_renderer) = {
                    let view = context.view.read(cx);
                    let language = view
                        .document
                        .find_block(block_id)
                        .and_then(|block| block.kind.code_block_data())
                        .and_then(|data| data.language.clone());
                    (language, view.code_block_language_picker_renderer.clone())
                };
                if let Some(renderer) = custom_renderer {
                    let snapshot = CodeBlockLanguagePickerSnapshot {
                        block_id,
                        current_language: current_language.as_deref(),
                        languages: languages.as_slice(),
                        view: context.view.clone(),
                        theme: context.theme,
                        zoom: context.zoom,
                    };
                    return renderer(&snapshot, window, cx);
                }

                let mut slot = picker_entity.borrow_mut();
                let entity = match slot.as_ref() {
                    Some(existing) => {
                        existing.update(cx, |picker, _| {
                            picker.sync(current_language.as_deref(), context.theme, context.zoom);
                        });
                        existing.clone()
                    }
                    None => {
                        let created = cx.new(|cx| {
                            CodeBlockLanguagePickerView::new(
                                block_id,
                                current_language.clone(),
                                (*languages).clone(),
                                context.theme,
                                context.zoom,
                                parent_weak.clone(),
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
        .with_z_layer(OverlayZLayer::Menu)
        .with_placement(
            OverlayPlacement::below_start()
                .with_gap_px(4.0)
                .with_offscreen(OverlayOffscreenBehavior::Dismiss),
        )
        // Focusing the picker's search input blurs `RichDocumentView`, so blur dismissal is
        // handled by the picker's own focus subscription instead of the document's `on_blur`.
        .with_dismiss_policy(OverlayDismissPolicy {
            on_outside_click: true,
            on_blur: false,
            on_scroll: false,
            on_selection_change: true,
            on_document_edit: true,
            hover_bridge: false,
        });

        self.active_code_language_picker_block = Some(block_id);
        self.set_overlay(spec, cx);
    }

    /// Dismisses the active code block language picker overlay, if open.
    pub fn dismiss_code_block_language_picker(&mut self, cx: &mut Context<Self>) {
        self.active_code_language_picker_block = None;
        self.remove_overlay(&OverlayId::new(CODE_BLOCK_LANGUAGE_PICKER_OVERLAY_ID), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_language_options_matches_aliases_and_offers_custom_fallback() {
        let catalog = merge_language_catalog(vec![SyntaxLanguageInfo {
            id: "zig".to_owned(),
            name: "Zig".to_owned(),
            aliases: vec!["zig".to_owned()],
        }]);

        let empty = filter_language_options(&catalog, "");
        assert_eq!(empty.first().and_then(|o| o.value.as_deref()), None);
        assert_eq!(empty.get(1).and_then(|o| o.value.as_deref()), Some("rust"));

        let by_alias = filter_language_options(&catalog, "py");
        assert_eq!(
            by_alias.first().and_then(|o| o.value.as_deref()),
            Some("python")
        );

        let custom = filter_language_options(&catalog, "mycustomlang");
        assert_eq!(custom.len(), 1);
        assert!(custom[0].is_custom);
        assert_eq!(custom[0].value.as_deref(), Some("mycustomlang"));
    }
}
