use super::{ExistingFootnote, FOOTNOTE_PICKER_OVERLAY_ID, commit_footnote, next_footnote_id};
use gpui_kit::assets::IconName;
use gpui_kit::base::Theme as BaseTheme;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::separator::Separator;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Render, Styled as _, Subscription,
    Window, div, px,
};
use gpui_rich::gpui::{overlay::OverlayId, theme::RichTheme, view::RichDocumentView};

pub(super) struct FootnotePickerView {
    view: Entity<RichDocumentView>,
    existing: Vec<ExistingFootnote>,
    next_id: String,
    search_input: Entity<InputState>,
    id_input: Entity<InputState>,
    /// `0` selects the "+ New footnote" row; `1..=filtered.len()` selects an existing footnote.
    selected_index: usize,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl FootnotePickerView {
    pub(super) fn new(
        view: Entity<RichDocumentView>,
        existing: Vec<ExistingFootnote>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let next_id = next_footnote_id(&existing);
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search footnotes…"));
        let placeholder_id = format!("ID ({next_id})");
        let id_input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder_id));

        let search_focus = search_input.read(cx).focus_handle(cx);
        window.focus(&search_focus, cx);

        let search_sub =
            cx.subscribe_in(
                &search_input,
                window,
                |this, _, event, window, cx| match event {
                    InputEvent::Change => {
                        this.selected_index = 0;
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        this.confirm_selected(window, cx);
                    }
                    _ => {}
                },
            );
        let id_sub = cx.subscribe_in(&id_input, window, |this, _, event, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.confirm_new(window, cx);
            }
        });

        Self {
            view,
            existing,
            next_id,
            search_input,
            id_input,
            selected_index: 0,
            focus_handle: cx.focus_handle(),
            _subscriptions: vec![search_sub, id_sub],
        }
    }

    fn filtered_footnotes(&self, cx: &App) -> Vec<ExistingFootnote> {
        let query = self.search_input.read(cx).value().trim().to_lowercase();
        self.existing
            .iter()
            .filter(|item| {
                query.is_empty()
                    || item.id.to_lowercase().contains(&query)
                    || item.preview.to_lowercase().contains(&query)
            })
            .cloned()
            .collect()
    }

    pub(super) fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let total = 1 + self.filtered_footnotes(cx).len();
        if total == 0 {
            return;
        }
        let current = self.selected_index.min(total - 1) as isize;
        self.selected_index = (current + delta).rem_euclid(total as isize) as usize;
        cx.notify();
    }

    fn confirm_new(&self, window: &mut Window, cx: &mut Context<Self>) {
        let custom_id = self.id_input.read(cx).value().to_string();
        let target_id = if custom_id.trim().is_empty() {
            self.next_id.clone()
        } else {
            custom_id
        };
        self.commit(&target_id, window, cx);
    }

    pub(super) fn confirm_selected(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_index == 0 {
            self.confirm_new(window, cx);
            return;
        }
        let filtered = self.filtered_footnotes(cx);
        if let Some(picked) = filtered.get(self.selected_index - 1) {
            self.commit(&picked.id, window, cx);
        } else {
            self.confirm_new(window, cx);
        }
    }

    fn commit(&self, raw_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let id = raw_id.to_owned();
        let document_focus = self.view.read(cx).focus_handle(cx);
        self.view.update(cx, |document_view, document_context| {
            commit_footnote(document_view, &id, document_context);
        });
        window.focus(&document_focus, cx);
    }

    fn dismiss(&self, window: &mut Window, cx: &mut Context<Self>) {
        let document_focus = self.view.read(cx).focus_handle(cx);
        self.view.update(cx, |document_view, document_context| {
            document_view.remove_overlay(
                &OverlayId::new(FOOTNOTE_PICKER_OVERLAY_ID),
                document_context,
            );
        });
        window.focus(&document_focus, cx);
    }
}

impl Focusable for FootnotePickerView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for FootnotePickerView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let base_theme = BaseTheme::global(cx);
        let theme = RichTheme::from_gpui_theme(&base_theme);
        let ui = &theme.ui;
        let muted = base_theme.tokens.colors.muted_foreground;
        let filtered = self.filtered_footnotes(cx);
        let selected = self.selected_index.min(filtered.len());

        let new_row = div()
            .id("richmark-footnote-new-row")
            .flex()
            .items_center()
            .gap(px(ui.spacing_sm))
            .px(px(ui.spacing_sm))
            .py(px(5.0))
            .rounded(px(ui.control_radius))
            .bg(if selected == 0 {
                ui.item_selected_background
            } else {
                gpui_kit::transparent_black()
            })
            .when(selected != 0, |row| {
                row.hover(|style| style.bg(ui.item_hover_background))
            })
            .child(
                div()
                    .id("richmark-footnote-new-button")
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(ui.spacing_sm))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.confirm_new(window, cx);
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(18.0))
                            .h(px(18.0))
                            .rounded(px(ui.control_radius))
                            .bg(ui.primary_background)
                            .text_color(ui.primary_foreground)
                            .child(Icon::new(IconName::Plus).xsmall()),
                    )
                    .child(
                        div()
                            .text_size(px(ui.text_sm))
                            .text_color(if selected == 0 {
                                ui.item_selected_foreground
                            } else {
                                ui.control_foreground
                            })
                            .child("New footnote"),
                    ),
            )
            .child(
                div()
                    .w(px(68.0))
                    .flex_shrink_0()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(Input::new(&self.id_input).xsmall()),
            );

        let mut list = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .p(px(4.0))
            .child(new_row);

        if !filtered.is_empty() {
            let mut existing_rows = div().flex().flex_col().gap(px(2.0));
            for (index, item) in filtered.into_iter().enumerate() {
                let row_index = index + 1;
                let is_selected = selected == row_index;
                let pick_id = item.id.clone();
                let preview = if item.preview.is_empty() {
                    format!("[^{}]", item.id)
                } else {
                    item.preview
                };
                existing_rows = existing_rows.child(
                    div()
                        .id(("richmark-footnote-item", row_index))
                        .flex()
                        .items_center()
                        .gap(px(ui.spacing_sm))
                        .px(px(ui.spacing_sm))
                        .py(px(6.0))
                        .rounded(px(ui.control_radius))
                        .cursor_pointer()
                        .bg(if is_selected {
                            ui.item_selected_background
                        } else {
                            gpui_kit::transparent_black()
                        })
                        .when(!is_selected, |row| {
                            row.hover(|style| style.bg(ui.item_hover_background))
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.commit(&pick_id, window, cx);
                            }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .min_w(px(18.0))
                                .h(px(18.0))
                                .px(px(4.0))
                                .rounded(px(ui.control_radius))
                                .bg(ui.control_background)
                                .text_color(muted)
                                .text_size(px(ui.text_xs))
                                .child(item.number.to_string()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(ui.text_sm))
                                .text_color(if is_selected {
                                    ui.item_selected_foreground
                                } else {
                                    ui.control_foreground
                                })
                                .child(preview),
                        ),
                );
            }
            list = list.child(Separator::horizontal()).child(
                div()
                    .id("richmark-footnote-scroll-list")
                    .max_h(px(240.0))
                    .overflow_y_scrollbar()
                    .child(existing_rows),
            );
        }

        div()
            .id("richmark-footnote-picker")
            .track_focus(&self.focus_handle)
            .w(px(272.0))
            .font_family(ui.font_family.clone())
            .bg(ui.popover_background)
            .border_1()
            .border_color(ui.popover_border)
            .rounded(px(ui.popover_radius))
            .shadow(ui.popover_shadow.clone())
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => {
                        cx.stop_propagation();
                        this.dismiss(window, cx);
                    }
                    "up" => {
                        cx.stop_propagation();
                        this.move_selection(-1, cx);
                    }
                    "down" => {
                        cx.stop_propagation();
                        this.move_selection(1, cx);
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .px(px(6.0))
                    .py(px(4.0))
                    .border_b_1()
                    .border_color(ui.separator)
                    .child(Input::new(&self.search_input).appearance(false).small()),
            )
            .child(list)
    }
}
