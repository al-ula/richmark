use super::{IMAGE_PICKER_OVERLAY_ID, commit_image};
use gpui_kit::base::Theme as BaseTheme;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Render,
    Styled as _, Subscription, Window, div, px,
};
use gpui_rich::gpui::{overlay::OverlayId, theme::RichTheme, view::RichDocumentView};

pub(super) struct ImagePickerView {
    view: Entity<RichDocumentView>,
    source_input: Entity<InputState>,
    alt_input: Entity<InputState>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl ImagePickerView {
    pub(super) fn new(
        view: Entity<RichDocumentView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let source_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Image URL or path"));
        let alt_input = cx.new(|cx| InputState::new(window, cx).placeholder("Alt text (optional)"));

        let source_focus = source_input.read(cx).focus_handle(cx);
        window.focus(&source_focus, cx);

        let source_sub =
            cx.subscribe_in(
                &source_input,
                window,
                |this, _, event, window, cx| match event {
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { .. } => this.confirm(window, cx),
                    _ => {}
                },
            );
        let alt_sub = cx.subscribe_in(
            &alt_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.confirm(window, cx),
                _ => {}
            },
        );

        Self {
            view,
            source_input,
            alt_input,
            focus_handle: cx.focus_handle(),
            _subscriptions: vec![source_sub, alt_sub],
        }
    }

    fn switch_field(&self, window: &mut Window, cx: &mut Context<Self>) {
        let source_focus = self.source_input.read(cx).focus_handle(cx);
        let alt_focus = self.alt_input.read(cx).focus_handle(cx);
        if source_focus.is_focused(window) {
            window.focus(&alt_focus, cx);
        } else {
            window.focus(&source_focus, cx);
        }
    }

    pub(super) fn confirm(&self, window: &mut Window, cx: &mut Context<Self>) {
        let source = self.source_input.read(cx).value().to_string();
        if source.trim().is_empty() {
            return;
        }
        let alt = self.alt_input.read(cx).value().to_string();
        let document_focus = self.view.read(cx).focus_handle(cx);
        self.view.update(cx, |document_view, document_context| {
            commit_image(document_view, &source, &alt, document_context);
        });
        window.focus(&document_focus, cx);
    }

    fn dismiss(&self, window: &mut Window, cx: &mut Context<Self>) {
        let document_focus = self.view.read(cx).focus_handle(cx);
        self.view.update(cx, |document_view, document_context| {
            document_view
                .remove_overlay(&OverlayId::new(IMAGE_PICKER_OVERLAY_ID), document_context);
        });
        window.focus(&document_focus, cx);
    }
}

impl Focusable for ImagePickerView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ImagePickerView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = RichTheme::from_gpui_theme(&BaseTheme::global(cx));
        let ui = &theme.ui;
        let source_value = self.source_input.read(cx).value();
        let can_submit = !source_value.trim().is_empty();

        let body = div()
            .flex()
            .flex_col()
            .gap(px(ui.spacing_xs))
            .p(px(ui.spacing_sm))
            .child(
                div()
                    .text_size(px(ui.text_sm))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ui.control_foreground)
                    .child("Insert Image"),
            )
            .child(
                div()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(Input::new(&self.source_input).small()),
            )
            .child(
                div()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(Input::new(&self.alt_input).small()),
            );

        let footer = div().flex().items_center().justify_end().pt(px(2.0)).child(
            Button::new("richmark-image-insert")
                .primary()
                .xsmall()
                .disabled(!can_submit)
                .label("Insert")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.confirm(window, cx);
                })),
        );

        div()
            .id("richmark-image-picker")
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
                    _ => {}
                }
            }))
            .child(body.child(footer))
    }
}
