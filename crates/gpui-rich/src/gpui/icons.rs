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

pub(crate) fn paint_align_left_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    paint_lines_icon(
        bounds,
        color,
        "align left",
        &[(0.14, 0.25, 0.86), (0.14, 0.50, 0.64), (0.14, 0.75, 0.76)],
        window,
    );
}

pub(crate) fn paint_align_center_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    paint_lines_icon(
        bounds,
        color,
        "align center",
        &[(0.14, 0.25, 0.86), (0.25, 0.50, 0.75), (0.19, 0.75, 0.81)],
        window,
    );
}

pub(crate) fn paint_align_right_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    paint_lines_icon(
        bounds,
        color,
        "align right",
        &[(0.14, 0.25, 0.86), (0.36, 0.50, 0.86), (0.24, 0.75, 0.86)],
        window,
    );
}

pub(crate) fn paint_col_insert_left_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let Some((origin_x, origin_y, side)) = square_icon_frame(bounds) else {
        return;
    };
    let pt = |x: f32, y: f32| point(px(origin_x + side * x), px(origin_y + side * y));
    let mut icon = PathBuilder::stroke(px((side * 0.12).clamp(1.2, 1.9)));
    // Column box on right
    icon.move_to(pt(0.54, 0.18));
    icon.line_to(pt(0.86, 0.18));
    icon.line_to(pt(0.86, 0.82));
    icon.line_to(pt(0.54, 0.82));
    icon.close();
    // Plus on left
    icon.move_to(pt(0.14, 0.50));
    icon.line_to(pt(0.42, 0.50));
    icon.move_to(pt(0.28, 0.36));
    icon.line_to(pt(0.28, 0.64));
    paint_icon_path(icon, color, "insert column left", window);
}

pub(crate) fn paint_col_insert_right_icon(
    bounds: Bounds<Pixels>,
    color: Hsla,
    window: &mut Window,
) {
    let Some((origin_x, origin_y, side)) = square_icon_frame(bounds) else {
        return;
    };
    let pt = |x: f32, y: f32| point(px(origin_x + side * x), px(origin_y + side * y));
    let mut icon = PathBuilder::stroke(px((side * 0.12).clamp(1.2, 1.9)));
    // Column box on left
    icon.move_to(pt(0.14, 0.18));
    icon.line_to(pt(0.46, 0.18));
    icon.line_to(pt(0.46, 0.82));
    icon.line_to(pt(0.14, 0.82));
    icon.close();
    // Plus on right
    icon.move_to(pt(0.58, 0.50));
    icon.line_to(pt(0.86, 0.50));
    icon.move_to(pt(0.72, 0.36));
    icon.line_to(pt(0.72, 0.64));
    paint_icon_path(icon, color, "insert column right", window);
}

pub(crate) fn paint_col_delete_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let Some((origin_x, origin_y, side)) = square_icon_frame(bounds) else {
        return;
    };
    let pt = |x: f32, y: f32| point(px(origin_x + side * x), px(origin_y + side * y));
    let mut icon = PathBuilder::stroke(px((side * 0.12).clamp(1.2, 1.9)));
    // Column box on left
    icon.move_to(pt(0.14, 0.18));
    icon.line_to(pt(0.46, 0.18));
    icon.line_to(pt(0.46, 0.82));
    icon.line_to(pt(0.14, 0.82));
    icon.close();
    // Cross on right
    icon.move_to(pt(0.60, 0.38));
    icon.line_to(pt(0.84, 0.62));
    icon.move_to(pt(0.84, 0.38));
    icon.line_to(pt(0.60, 0.62));
    paint_icon_path(icon, color, "delete column", window);
}

pub(crate) fn paint_row_insert_above_icon(
    bounds: Bounds<Pixels>,
    color: Hsla,
    window: &mut Window,
) {
    let Some((origin_x, origin_y, side)) = square_icon_frame(bounds) else {
        return;
    };
    let pt = |x: f32, y: f32| point(px(origin_x + side * x), px(origin_y + side * y));
    let mut icon = PathBuilder::stroke(px((side * 0.12).clamp(1.2, 1.9)));
    // Row box on bottom
    icon.move_to(pt(0.16, 0.56));
    icon.line_to(pt(0.84, 0.56));
    icon.line_to(pt(0.84, 0.84));
    icon.line_to(pt(0.16, 0.84));
    icon.close();
    // Plus above
    icon.move_to(pt(0.38, 0.30));
    icon.line_to(pt(0.62, 0.30));
    icon.move_to(pt(0.50, 0.18));
    icon.line_to(pt(0.50, 0.42));
    paint_icon_path(icon, color, "insert row above", window);
}

pub(crate) fn paint_row_insert_below_icon(
    bounds: Bounds<Pixels>,
    color: Hsla,
    window: &mut Window,
) {
    let Some((origin_x, origin_y, side)) = square_icon_frame(bounds) else {
        return;
    };
    let pt = |x: f32, y: f32| point(px(origin_x + side * x), px(origin_y + side * y));
    let mut icon = PathBuilder::stroke(px((side * 0.12).clamp(1.2, 1.9)));
    // Row box on top
    icon.move_to(pt(0.16, 0.16));
    icon.line_to(pt(0.84, 0.16));
    icon.line_to(pt(0.84, 0.44));
    icon.line_to(pt(0.16, 0.44));
    icon.close();
    // Plus below
    icon.move_to(pt(0.38, 0.70));
    icon.line_to(pt(0.62, 0.70));
    icon.move_to(pt(0.50, 0.58));
    icon.line_to(pt(0.50, 0.82));
    paint_icon_path(icon, color, "insert row below", window);
}

pub(crate) fn paint_trash_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let Some((origin_x, origin_y, side)) = square_icon_frame(bounds) else {
        return;
    };
    let pt = |x: f32, y: f32| point(px(origin_x + side * x), px(origin_y + side * y));
    let mut icon = PathBuilder::stroke(px((side * 0.12).clamp(1.2, 1.9)));
    icon.move_to(pt(0.18, 0.28));
    icon.line_to(pt(0.82, 0.28));
    icon.move_to(pt(0.36, 0.28));
    icon.line_to(pt(0.36, 0.16));
    icon.line_to(pt(0.64, 0.16));
    icon.line_to(pt(0.64, 0.28));
    icon.move_to(pt(0.26, 0.28));
    icon.line_to(pt(0.30, 0.84));
    icon.line_to(pt(0.70, 0.84));
    icon.line_to(pt(0.74, 0.28));
    paint_icon_path(icon, color, "trash", window);
}

pub(crate) fn paint_dots_vertical_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let Some((origin_x, origin_y, side)) = square_icon_frame(bounds) else {
        return;
    };
    let radius = (side * 0.09).clamp(1.1, 1.8);
    let cx = origin_x + side * 0.5;
    for normalized_y in [0.24_f32, 0.50, 0.76] {
        let cy = origin_y + side * normalized_y;
        let dot_bounds = Bounds::new(
            point(px(cx - radius), px(cy - radius)),
            gpui_kit::size(px(radius * 2.0), px(radius * 2.0)),
        );
        window.paint_quad(gpui_kit::fill(dot_bounds, color).corner_radii(px(radius)));
    }
}

pub(crate) fn paint_edit_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let Some((origin_x, origin_y, side)) = square_icon_frame(bounds) else {
        return;
    };
    let pt = |x: f32, y: f32| point(px(origin_x + side * x), px(origin_y + side * y));
    let mut icon = PathBuilder::stroke(px((side * 0.12).clamp(1.2, 1.9)));
    icon.move_to(pt(0.68, 0.16));
    icon.line_to(pt(0.84, 0.32));
    icon.line_to(pt(0.34, 0.82));
    icon.line_to(pt(0.16, 0.84));
    icon.line_to(pt(0.18, 0.66));
    icon.close();
    paint_icon_path(icon, color, "edit", window);
}

pub(crate) fn paint_external_link_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let Some((origin_x, origin_y, side)) = square_icon_frame(bounds) else {
        return;
    };
    let pt = |x: f32, y: f32| point(px(origin_x + side * x), px(origin_y + side * y));
    let mut icon = PathBuilder::stroke(px((side * 0.12).clamp(1.2, 1.9)));
    icon.move_to(pt(0.56, 0.18));
    icon.line_to(pt(0.82, 0.18));
    icon.line_to(pt(0.82, 0.44));
    icon.move_to(pt(0.46, 0.54));
    icon.line_to(pt(0.82, 0.18));
    icon.move_to(pt(0.74, 0.56));
    icon.line_to(pt(0.74, 0.82));
    icon.line_to(pt(0.18, 0.82));
    icon.line_to(pt(0.18, 0.26));
    icon.line_to(pt(0.44, 0.26));
    paint_icon_path(icon, color, "external link", window);
}

pub(crate) fn paint_link_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let Some((origin_x, origin_y, side)) = square_icon_frame(bounds) else {
        return;
    };
    let pt = |x: f32, y: f32| point(px(origin_x + side * x), px(origin_y + side * y));
    let mut icon = PathBuilder::stroke(px((side * 0.12).clamp(1.2, 1.9)));
    icon.move_to(pt(0.42, 0.58));
    icon.line_to(pt(0.58, 0.42));
    icon.move_to(pt(0.34, 0.46));
    icon.line_to(pt(0.20, 0.60));
    icon.line_to(pt(0.40, 0.80));
    icon.line_to(pt(0.54, 0.66));
    icon.move_to(pt(0.46, 0.34));
    icon.line_to(pt(0.60, 0.20));
    icon.line_to(pt(0.80, 0.40));
    icon.line_to(pt(0.66, 0.54));
    paint_icon_path(icon, color, "link", window);
}

pub(crate) fn paint_unlink_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let Some((origin_x, origin_y, side)) = square_icon_frame(bounds) else {
        return;
    };
    let pt = |x: f32, y: f32| point(px(origin_x + side * x), px(origin_y + side * y));
    let mut icon = PathBuilder::stroke(px((side * 0.12).clamp(1.2, 1.9)));
    icon.move_to(pt(0.34, 0.46));
    icon.line_to(pt(0.20, 0.60));
    icon.line_to(pt(0.40, 0.80));
    icon.line_to(pt(0.54, 0.66));
    icon.move_to(pt(0.46, 0.34));
    icon.line_to(pt(0.60, 0.20));
    icon.line_to(pt(0.80, 0.40));
    icon.line_to(pt(0.66, 0.54));
    icon.move_to(pt(0.20, 0.20));
    icon.line_to(pt(0.80, 0.80));
    paint_icon_path(icon, color, "unlink", window);
}

pub(crate) fn paint_clear_format_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let Some((origin_x, origin_y, side)) = square_icon_frame(bounds) else {
        return;
    };
    let pt = |x: f32, y: f32| point(px(origin_x + side * x), px(origin_y + side * y));
    let mut icon = PathBuilder::stroke(px((side * 0.12).clamp(1.2, 1.9)));
    icon.move_to(pt(0.22, 0.22));
    icon.line_to(pt(0.78, 0.22));
    icon.move_to(pt(0.50, 0.22));
    icon.line_to(pt(0.38, 0.80));
    icon.move_to(pt(0.60, 0.60));
    icon.line_to(pt(0.82, 0.82));
    icon.move_to(pt(0.82, 0.60));
    icon.line_to(pt(0.60, 0.82));
    paint_icon_path(icon, color, "clear format", window);
}

pub(crate) fn paint_arrow_down_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let Some((origin_x, origin_y, side)) = square_icon_frame(bounds) else {
        return;
    };
    let pt = |x: f32, y: f32| point(px(origin_x + side * x), px(origin_y + side * y));
    let mut icon = PathBuilder::stroke(px((side * 0.13).clamp(1.2, 2.0)));
    icon.move_to(pt(0.50, 0.20));
    icon.line_to(pt(0.50, 0.78));
    icon.move_to(pt(0.26, 0.54));
    icon.line_to(pt(0.50, 0.78));
    icon.line_to(pt(0.74, 0.54));
    paint_icon_path(icon, color, "arrow down", window);
}

pub(crate) fn paint_return_up_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let Some((origin_x, origin_y, side)) = square_icon_frame(bounds) else {
        return;
    };
    let pt = |x: f32, y: f32| point(px(origin_x + side * x), px(origin_y + side * y));
    let mut icon = PathBuilder::stroke(px((side * 0.13).clamp(1.2, 2.0)));
    icon.move_to(pt(0.78, 0.78));
    icon.line_to(pt(0.78, 0.42));
    icon.line_to(pt(0.24, 0.42));
    icon.move_to(pt(0.42, 0.24));
    icon.line_to(pt(0.24, 0.42));
    icon.line_to(pt(0.42, 0.60));
    paint_icon_path(icon, color, "return up", window);
}

fn paint_lines_icon(
    bounds: Bounds<Pixels>,
    color: Hsla,
    name: &str,
    lines: &[(f32, f32, f32)],
    window: &mut Window,
) {
    let Some((origin_x, origin_y, side)) = square_icon_frame(bounds) else {
        return;
    };
    let pt = |x: f32, y: f32| point(px(origin_x + side * x), px(origin_y + side * y));
    let mut icon = PathBuilder::stroke(px((side * 0.13).clamp(1.2, 2.0)));
    for &(x0, y, x1) in lines {
        icon.move_to(pt(x0, y));
        icon.line_to(pt(x1, y));
    }
    paint_icon_path(icon, color, name, window);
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
