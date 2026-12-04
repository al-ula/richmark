use super::{HeadingAnchorCandidate, LINK_PICKER_OVERLAY_ID, commit_link};
use gpui_kit::base::Theme as BaseTheme;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Render, Styled as _, Subscription,
    Window, div, px,
};
use gpui_rich::gpui::{overlay::OverlayId, theme::RichTheme, view::RichDocumentView};

const MAX_VISIBLE_HEADINGS: usize = 6;

pub(super) struct LinkPickerView {
    view: Entity<RichDocumentView>,
    headings: Vec<HeadingAnchorCandidate>,
    url_input: Entity<InputState>,
    label_input: Entity<InputState>,
    /// `0` submits the URL input; `1..=filtered.len()` selects an in-document heading anchor.
    selected_index: usize,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl LinkPickerView {
    pub(super) fn new(
        view: Entity<RichDocumentView>,
        headings: Vec<HeadingAnchorCandidate>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let url_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://example.com or #heading"));
        let label_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Link text (optional)"));

        let url_focus = url_input.read(cx).focus_handle(cx);
        window.focus(&url_focus, cx);

        let url_sub = cx.subscribe_in(
            &url_input,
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
        let label_sub = cx.subscribe_in(&label_input, window, |this, _, event, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.confirm_selected(window, cx);
            }
        });

        Self {
            view,
            headings,
            url_input,
            label_input,
            selected_index: 0,
            focus_handle: cx.focus_handle(),
            _subscriptions: vec![url_sub, label_sub],
        }
    }

    fn filtered_headings(&self, cx: &App) -> Vec<HeadingAnchorCandidate> {
        let raw_query = self.url_input.read(cx).value();
        let trimmed = raw_query.trim();
        let query = trimmed.strip_prefix('#').unwrap_or(trimmed).to_lowercase();
        self.headings
            .iter()
            .filter(|heading| {
                query.is_empty()
                    || heading.title.to_lowercase().contains(&query)
                    || heading.slug.to_lowercase().contains(&query)
            })
            .take(MAX_VISIBLE_HEADINGS)
            .cloned()
            .collect()
    }

    pub(super) fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let total = 1 + self.filtered_headings(cx).len();
        if total <= 1 {
            self.selected_index = 0;
            return;
        }
        let current = self.selected_index.min(total - 1) as isize;
        self.selected_index = (current + delta).rem_euclid(total as isize) as usize;
        cx.notify();
    }

    fn switch_field(&self, window: &mut Window, cx: &mut Context<Self>) {
        let url_focus = self.url_input.read(cx).focus_handle(cx);
        let label_focus = self.label_input.read(cx).focus_handle(cx);
        if url_focus.is_focused(window) {
            window.focus(&label_focus, cx);
        } else {
            window.focus(&url_focus, cx);
        }
    }

    pub(super) fn confirm_selected(&self, window: &mut Window, cx: &mut Context<Self>) {
        let filtered = self.filtered_headings(cx);
        if self.selected_index > 0
            && let Some(heading) = filtered.get(self.selected_index - 1)
        {
            self.commit_heading(heading, window, cx);
            return;
        }
        let url = self.url_input.read(cx).value().to_string();
        if url.trim().is_empty() {
            return;
        }
        let label = self.label_input.read(cx).value().to_string();
        self.commit(&url, &label, window, cx);
    }

    fn commit_heading(
        &self,
        heading: &HeadingAnchorCandidate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let custom_label = self.label_input.read(cx).value().to_string();
        let label = if custom_label.trim().is_empty() {
            heading.title.clone()
        } else {
            custom_label
        };
        let href = format!("#{}", heading.slug);
        self.commit(&href, &label, window, cx);
    }

    fn commit(&self, url: &str, label: &str, window: &mut Window, cx: &mut Context<Self>) {
        let url_owned = url.to_owned();
        let label_owned = label.to_owned();
        let document_focus = self.view.read(cx).focus_handle(cx);
        self.view.update(cx, |document_view, document_context| {
            commit_link(document_view, &url_owned, &label_owned, document_context);
        });
        window.focus(&document_focus, cx);
    }

    fn dismiss(&self, window: &mut Window, cx: &mut Context<Self>) {
        let document_focus = self.view.read(cx).focus_handle(cx);
        self.view.update(cx, |document_view, document_context| {
            document_view.remove_overlay(&OverlayId::new(LINK_PICKER_OVERLAY_ID), document_context);
        });
        window.focus(&document_focus, cx);
    }
}

impl Focusable for LinkPickerView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for LinkPickerView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = RichTheme::from_gpui_theme(&BaseTheme::global(cx));
        let ui = &theme.ui;
        let muted = ui.control_foreground.opacity(0.68);
        let filtered = self.filtered_headings(cx);
        let selected = self.selected_index.min(filtered.len());
        let can_submit = selected > 0 || !self.url_input.read(cx).value().trim().is_empty();

        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .p(px(8.0))
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(muted)
                    .child("Insert Link"),
            )
            .child(
                div()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(Input::new(&self.url_input).small()),
            )
            .child(
                div()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(Input::new(&self.label_input).small()),
            );

        if !filtered.is_empty() {
            let mut heading_list = div().flex().flex_col().gap(px(2.0)).child(
                div()
                    .px(px(4.0))
                    .pt(px(2.0))
                    .text_size(px(10.5))
                    .text_color(muted)
                    .child("Headings"),
            );
            for (index, heading) in filtered.into_iter().enumerate() {
                let row_index = index + 1;
                let is_selected = selected == row_index;
                let picked = heading.clone();
                heading_list = heading_list.child(
                    div()
                        .id(("richmark-link-heading", row_index))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .px(px(6.0))
                        .py(px(5.0))
                        .rounded(px(ui.control_radius))
                        .cursor_pointer()
                        .bg(if is_selected {
                            ui.item_selected_background
                        } else {
                            gpui_kit::transparent_black()
                        })
                        .hover(|style| style.bg(ui.item_hover_background))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.commit_heading(&picked, window, cx);
                            }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .min_w(px(22.0))
                                .h(px(18.0))
                                .px(px(4.0))
                                .rounded(px(4.0))
                                .bg(ui.control_background)
                                .text_color(muted)
                                .text_size(px(10.5))
                                .child(format!("H{}", heading.level)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(12.0))
                                .text_color(if is_selected {
                                    ui.item_selected_foreground
                                } else {
                                    ui.control_foreground
                                })
                                .child(heading.title),
                        ),
                );
            }
            body = body
                .child(div().h(px(1.0)).bg(ui.separator))
                .child(heading_list);
        }

        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .pt(px(2.0))
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(muted)
                    .child("Tab switch · Enter insert"),
            )
            .child(
                Button::new("richmark-link-insert")
                    .primary()
                    .xsmall()
                    .disabled(!can_submit)
                    .label("Insert")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.confirm_selected(window, cx);
                    })),
            );

        div()
            .id("richmark-link-picker")
            .track_focus(&self.focus_handle)
            .w(px(300.0))
            .font_family(ui.font_family.clone())
            .bg(ui.popover_background)
            .border_1()
            .border_color(ui.popover_border)
            .rounded(px(ui.popover_radius))
            .shadow(ui.popover_shadow.clone())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => {
                        cx.stop_propagation();
                        this.dismiss(window, cx);
                    }
                    "tab" => {
                        cx.stop_propagation();
                        this.switch_field(window, cx);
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
            .child(body.child(footer))
    }
}
