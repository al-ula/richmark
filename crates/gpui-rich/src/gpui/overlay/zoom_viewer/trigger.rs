use crate::gpui::icons::{
    BLOCK_ICON_BUTTON_SIZE_PT, IconPainter, block_icon_size, icon_canvas, paint_magnifying_glass,
};
use crate::gpui::theme::RichTheme;
use crate::layout::geometry::pt_to_px;
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement, Styled,
    Window, div, px,
};

/// Builds the compact autohide top-right magnifying-glass button shown on hovered images.
pub(crate) fn build_zoom_trigger_button(
    id: (&'static str, u64),
    zoom: f32,
    theme: &RichTheme,
    on_open: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let hover_colors = (
        theme.ui.control_hover_background,
        theme.ui.popover_border,
        theme.canvas.text,
    );
    build_media_trigger_button(
        id,
        paint_magnifying_glass,
        hover_colors,
        zoom,
        theme,
        on_open,
    )
}

/// Builds a compact autohide icon button floated over hovered media.
pub(crate) fn build_media_trigger_button(
    id: (&'static str, u64),
    painter: IconPainter,
    hover_colors: (Hsla, Hsla, Hsla),
    zoom: f32,
    theme: &RichTheme,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let (hover_bg, hover_border, hover_fg) = hover_colors;
    let button_size = pt_to_px(BLOCK_ICON_BUTTON_SIZE_PT, zoom);
    let icon_size = block_icon_size(button_size);
    let radius = px(pt_to_px(theme.ui.control_radius, zoom));
    // Keep an opaque backdrop under translucent hover fills (such as danger_background) over photos.
    div()
        .w(px(button_size))
        .h(px(button_size))
        .rounded(radius)
        .bg(theme.ui.popover_background.alpha(0.94))
        .shadow(theme.ui.popover_shadow.clone())
        .child(
            div()
                .id(id)
                .size_full()
                .rounded(radius)
                .border_1()
                .border_color(theme.ui.popover_border)
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme.ui.control_foreground)
                .cursor_pointer()
                .hover(move |style| {
                    style
                        .bg(hover_bg)
                        .border_color(hover_border)
                        .text_color(hover_fg)
                })
                .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                    on_click(window, cx);
                    cx.stop_propagation();
                })
                .child(icon_canvas(icon_size, painter)),
        )
        .into_any_element()
}
