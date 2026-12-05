use crate::gpui::theme::RichTheme;
use crate::layout::geometry::pt_to_px;
use gpui_kit::{
    AnyElement, App, Bounds, Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement,
    PathBuilder, Pixels, Styled, Window, canvas, div, point, px,
};

/// Builds the compact autohide bottom-right magnifying-glass button shown on hovered diagrams and
/// images.
pub(crate) fn build_zoom_trigger_button(
    id: (&'static str, u64),
    zoom: f32,
    theme: &RichTheme,
    on_open: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let hover_bg = theme.ui.control_hover_background;
    let hover_fg = theme.canvas.text;
    let button_size = pt_to_px(20.0, zoom).max(24.0);
    let icon_size = (button_size * 0.56).max(12.0);
    div()
        .id(id)
        .w(px(button_size))
        .h(px(button_size))
        .rounded(px(pt_to_px(theme.ui.control_radius, zoom).max(4.0)))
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
        .child(
            canvas(
                |_bounds, _window, _cx| (),
                move |bounds, (), window, _cx| {
                    paint_magnifying_glass(bounds, window.text_style().color, window);
                },
            )
            .w(px(icon_size))
            .h(px(icon_size)),
        )
        .into_any_element()
}

fn paint_magnifying_glass(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let width: f32 = bounds.size.width.into();
    let height: f32 = bounds.size.height.into();
    let side = width.min(height);
    if side < 4.0 {
        return;
    }
    let origin_x = f32::from(bounds.origin.x) + (width - side) * 0.5;
    let origin_y = f32::from(bounds.origin.y) + (height - side) * 0.5;
    let scaled_point = |normalized_x: f32, normalized_y: f32| {
        point(
            px(origin_x + side * normalized_x),
            px(origin_y + side * normalized_y),
        )
    };
    let mut icon = PathBuilder::stroke(px((side * 0.13).clamp(1.3, 2.2)));
    let segments = 24;
    for index in 0..segments {
        let angle = std::f32::consts::TAU * (index as f32) / (segments as f32);
        let vertex = scaled_point(0.42 + 0.29 * angle.cos(), 0.42 + 0.29 * angle.sin());
        if index == 0 {
            icon.move_to(vertex);
        } else {
            icon.line_to(vertex);
        }
    }
    icon.close();
    icon.move_to(scaled_point(0.625, 0.625));
    icon.line_to(scaled_point(0.86, 0.86));
    match icon.build() {
        Ok(path) => window.paint_path(path, color),
        Err(error) => eprintln!("rich-gpui: failed to build magnifying glass path: {error}"),
    }
}
