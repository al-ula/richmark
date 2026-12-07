use gpui_kit::{Bounds, Hsla, IntoElement, PathBuilder, Pixels, Styled, Window, canvas, point, px};

pub(crate) const BLOCK_ICON_BUTTON_SIZE_PT: f32 = 16.0;

pub(crate) type IconPainter = fn(Bounds<Pixels>, Hsla, &mut Window);

pub(crate) fn block_icon_size(button_size_px: f32) -> f32 {
    (button_size_px * 0.62).max(9.0)
}

pub(crate) fn icon_canvas(size_px: f32, painter: IconPainter) -> impl IntoElement {
    canvas(
        |_bounds, _window, _cx| (),
        move |bounds, (), window, _cx| {
            painter(bounds, window.text_style().color, window);
        },
    )
    .w(px(size_px))
    .h(px(size_px))
}

pub(crate) fn paint_magnifying_glass(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let Some((origin_x, origin_y, side)) = square_icon_frame(bounds) else {
        return;
    };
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
    paint_icon_path(icon, color, "magnifying glass", window);
}

pub(crate) fn paint_copy_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let Some((origin_x, origin_y, side)) = square_icon_frame(bounds) else {
        return;
    };
    let scaled_point = |normalized_x: f32, normalized_y: f32| {
        point(
            px(origin_x + side * normalized_x),
            px(origin_y + side * normalized_y),
        )
    };
    let mut icon = PathBuilder::stroke(px((side * 0.12).clamp(1.2, 2.0)));
    // Front rectangle
    icon.move_to(scaled_point(0.36, 0.36));
    icon.line_to(scaled_point(0.84, 0.36));
    icon.line_to(scaled_point(0.84, 0.84));
    icon.line_to(scaled_point(0.36, 0.84));
    icon.close();
    // Back offset rectangle
    icon.move_to(scaled_point(0.36, 0.64));
    icon.line_to(scaled_point(0.16, 0.64));
    icon.line_to(scaled_point(0.16, 0.16));
    icon.line_to(scaled_point(0.64, 0.16));
    icon.line_to(scaled_point(0.64, 0.36));
    paint_icon_path(icon, color, "copy", window);
}

pub(crate) fn paint_check_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let Some((origin_x, origin_y, side)) = square_icon_frame(bounds) else {
        return;
    };
    let scaled_point = |normalized_x: f32, normalized_y: f32| {
        point(
            px(origin_x + side * normalized_x),
            px(origin_y + side * normalized_y),
        )
    };
    let mut icon = PathBuilder::stroke(px((side * 0.14).clamp(1.3, 2.2)));
    icon.move_to(scaled_point(0.18, 0.54));
    icon.line_to(scaled_point(0.40, 0.76));
    icon.line_to(scaled_point(0.84, 0.26));
    paint_icon_path(icon, color, "check", window);
}

fn square_icon_frame(bounds: Bounds<Pixels>) -> Option<(f32, f32, f32)> {
    let width: f32 = bounds.size.width.into();
    let height: f32 = bounds.size.height.into();
    let side = width.min(height);
    if side < 4.0 {
        return None;
    }
    let origin_x = f32::from(bounds.origin.x) + (width - side) * 0.5;
    let origin_y = f32::from(bounds.origin.y) + (height - side) * 0.5;
    Some((origin_x, origin_y, side))
}

fn paint_icon_path(icon: PathBuilder, color: Hsla, name: &str, window: &mut Window) {
    match icon.build() {
        Ok(path) => window.paint_path(path, color),
        Err(error) => eprintln!("rich-gpui: failed to build {name} icon path: {error}"),
    }
}
