//! Shared minimal popover chrome and autocomplete list helpers for Richmark media pickers.

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::Sizable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Div, ElementId, FocusHandle, FontWeight, Hsla, InteractiveElement as _,
    IntoElement as _, KeyDownEvent, MouseButton, ParentElement as _, SharedString, Styled as _,
    Window, div, px,
};
use gpui_rich::gpui::theme::UiTheme;

/// Consistent width for form-based media insert popovers.
pub(super) const PICKER_WIDTH_PX: f32 = 308.0;

/// Prefix visual rendered at the leading edge of an autocomplete row.
pub(super) enum AutocompletePrefix {
    Icon(IconName),
    Text(SharedString),
}

/// Renders the shared minimal popover container used by the Image and Link pickers.
pub(super) fn render_picker_shell(
    id: impl Into<ElementId>,
    focus_handle: &FocusHandle,
    title: &'static str,
    ui: &UiTheme,
    body_children: Vec<AnyElement>,
    footer_action: AnyElement,
    on_key_down: impl Fn(&KeyDownEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> AnyElement {
    let mut content = div()
        .flex()
        .flex_col()
        .gap(px(ui.spacing_sm))
        .p(px(10.0))
        .child(
            div()
                .px(px(2.0))
                .text_size(px(ui.text_sm))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ui.control_foreground)
                .child(title),
        );

    let mut form_group = div().flex().flex_col().gap(px(6.0));
    for child in body_children {
        form_group = form_group.child(child);
    }
    content = content.child(form_group).child(
        div()
            .flex()
            .items_center()
            .justify_end()
            .pt(px(2.0))
            .child(footer_action),
    );

    div()
        .id(id)
        .track_focus(focus_handle)
        .w(px(PICKER_WIDTH_PX))
        .max_w_full()
        .font_family(ui.font_family.clone())
        .bg(ui.popover_background)
        .border_1()
        .border_color(ui.popover_border)
        .rounded(px(ui.popover_radius))
        .shadow(ui.popover_shadow.clone())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_key_down(on_key_down)
        .child(content)
        .into_any_element()
}

/// Renders the compact bordered container for on-demand autocomplete suggestions.
pub(super) fn render_autocomplete_list(rows: Vec<AnyElement>, ui: &UiTheme) -> Div {
    let mut list = div()
        .flex()
        .flex_col()
        .gap(px(1.0))
        .p(px(3.0))
        .rounded(px(ui.control_radius))
        .bg(ui.card_background)
        .border_1()
        .border_color(ui.card_border);
    for row in rows {
        list = list.child(row);
    }
    list
}

/// Renders a single selectable row inside an on-demand autocomplete list.
pub(super) fn render_autocomplete_row(
    id: impl Into<ElementId>,
    prefix: AutocompletePrefix,
    label: impl Into<SharedString>,
    is_selected: bool,
    ui: &UiTheme,
    muted: Hsla,
    on_select: impl Fn(&gpui_kit::MouseDownEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> AnyElement {
    let prefix_color = if is_selected {
        ui.item_selected_foreground
    } else {
        muted
    };
    let prefix_element: AnyElement = match prefix {
        AutocompletePrefix::Icon(icon_name) => div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(18.0))
            .flex_shrink_0()
            .text_color(prefix_color)
            .child(Icon::new(icon_name).xsmall())
            .into_any_element(),
        AutocompletePrefix::Text(text) => div()
            .flex()
            .items_center()
            .justify_center()
            .min_w(px(20.0))
            .flex_shrink_0()
            .text_size(px(ui.text_xs))
            .font_weight(FontWeight::MEDIUM)
            .text_color(prefix_color)
            .child(text)
            .into_any_element(),
    };

    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(7.0))
        .px(px(6.0))
        .py(px(4.0))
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
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            cx.stop_propagation();
            on_select(event, window, cx);
        })
        .child(prefix_element)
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
                .child(label.into()),
        )
        .into_any_element()
}
