use crate::gpui::icons::{
    BLOCK_ICON_BUTTON_SIZE_PT, block_icon_size, icon_canvas, paint_magnifying_glass,
};
use crate::gpui::theme::RichTheme;
use crate::layout::geometry::pt_to_px;
use gpui_kit::{
    AnyElement, App, InteractiveElement, IntoElement, MouseButton, ParentElement, Styled, Window,
    div, px,
};

/// Builds the compact autohide top-right magnifying-glass button shown on hovered images.
pub(crate) fn build_zoom_trigger_button(
    id: (&'static str, u64),
    zoom: f32,
    theme: &RichTheme,
    on_open: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let hover_bg = theme.ui.control_hover_background;
    let hover_fg = theme.canvas.text;
    let button_size = pt_to_px(BLOCK_ICON_BUTTON_SIZE_PT, zoom);
    let icon_size = block_icon_size(button_size);
    div()
        .id(id)
        .w(px(button_size))
        .h(px(button_size))
        .rounded(px(pt_to_px(theme.ui.control_radius, zoom)))
        .border_1()
        .border_color(theme.ui.popover_border)
        .bg(theme.ui.popover_background.alpha(0.94))
        .shadow(theme.ui.popover_shadow.clone())
        .flex()
        .items_center()
        .justify_center()
        .text_color(theme.ui.control_foreground)
        .cursor_pointer()
        .hover(move |style| style.bg(hover_bg).text_color(hover_fg))
        .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
            on_open(window, cx);
            cx.stop_propagation();
        })
        .child(icon_canvas(icon_size, paint_magnifying_glass))
        .into_any_element()
}
