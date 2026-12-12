use super::*;
use gpui_kit::PathBuilder;

pub(super) fn paint_text_fragment(
    fragment: &TextFragment<GpuiGlyphBackend>,
    origin_x: f32,
    line_baseline_y: f32,
    theme: &RichTheme,
    extra_decorations: &[InlineDecoration],
    to_window: &impl Fn(f32, f32) -> Point<Pixels>,
    window: &mut Window,
) {
    let baseline_y = line_baseline_y - fragment.baseline_shift_px;
    let font_size = px(fragment.font_size_px);
    let fragment_foregrounds: smallvec::SmallVec<[&InlineDecoration; 16]> = extra_decorations
        .iter()
        .filter(|decoration| {
            decoration.foreground.is_some()
                && decoration.range().start < fragment.doc_range.end
                && decoration.range().end > fragment.doc_range.start
        })
        .collect();

    for run in &fragment.runs {
        let base_color = theme.resolve_text_color(run.color);
        for glyph in &run.glyphs {
            let color = if !fragment_foregrounds.is_empty() {
                foreground_override_for_byte(&fragment_foregrounds, glyph.byte_index)
                    .map(|override_color| theme.resolve_text_color(override_color))
                    .unwrap_or(base_color)
            } else {
                base_color
            };
            let glyph_origin = to_window(origin_x + fragment.x + glyph.x, baseline_y + glyph.y);
            let paint_result = if glyph.is_emoji {
                let target_px = (fragment.font_size_px * window.scale_factor() * 1.15)
                    .round()
                    .max(12.0) as u32;
                if let Some(image) = crate::gpui::color_glyphs::rasterize_colrv1_glyph_id(
                    glyph.glyph_id.0,
                    target_px,
                ) {
                    let emoji_px = (fragment.font_size_px * 1.15).max(10.0);
                    let top_offset = fragment.ascent.max(fragment.font_size_px * 0.85);
                    let emoji_bounds = Bounds::new(
                        point(glyph_origin.x, glyph_origin.y - px(top_offset)),
                        size(px(emoji_px), px(emoji_px)),
                    );
                    window.paint_image(
                        emoji_bounds,
                        emoji_bounds,
                        Corners::all(px(0.0)),
                        image,
                        0,
                        false,
                    )
                } else {
                    window.paint_emoji(glyph_origin, run.font, glyph.glyph_id, font_size)
                }
            } else {
                window.paint_glyph(glyph_origin, run.font, glyph.glyph_id, font_size, color)
            };
            if let Err(error) = paint_result {
                eprintln!("rich-gpui: failed to paint glyph: {error}");
            }
        }
    }

    let default_run_color = fragment
        .runs
        .first()
        .map(|run| theme.resolve_text_color(run.color))
        .unwrap_or(theme.canvas.text);
    let run_color_for_range = |range: &std::ops::Range<usize>| {
        fragment
            .runs
            .iter()
            .find(|run| {
                run.glyphs
                    .iter()
                    .any(|glyph| range.contains(&glyph.byte_index))
            })
            .map(|run| theme.resolve_text_color(run.color))
            .unwrap_or(default_run_color)
    };
    let thickness = px((fragment.font_size_px * 0.065).clamp(1.0, 2.5));

    for decoration in &fragment.decorations {
        let raw_a = fragment.x + fragment.local_x_for_byte(decoration.doc_range.start);
        let raw_b = fragment.x + fragment.local_x_for_byte(decoration.doc_range.end);
        let start_x = raw_a.min(raw_b);
        let end_x = raw_a.max(raw_b);
        let width = (end_x - start_x).max(0.0);
        if width <= 0.0 {
            continue;
        }
        let decoration_color =
            foreground_override_for_byte(&fragment_foregrounds, decoration.doc_range.start)
                .map(|override_color| theme.resolve_text_color(override_color))
                .unwrap_or_else(|| run_color_for_range(&decoration.doc_range));

        if let Some(underline) = decoration.underline {
            let (color, wavy) = match underline {
                UnderlineKind::Solid => (decoration_color, false),
                UnderlineKind::Wavy(wavy_color) => (theme.resolve_text_color(wavy_color), true),
            };
            let underline_y = baseline_y + (fragment.descent * 0.35).max(1.5);
            window.paint_underline(
                to_window(origin_x + start_x, underline_y),
                px(width),
                &UnderlineStyle {
                    thickness,
                    color: Some(color),
                    wavy,
                },
            );
        }

        if decoration.strikethrough {
            let strike_y = baseline_y - fragment.ascent * 0.34;
            window.paint_strikethrough(
                to_window(origin_x + start_x, strike_y),
                px(width),
                &StrikethroughStyle {
                    thickness,
                    color: Some(decoration_color),
                },
            );
        }
    }

    // Ephemeral Layer 4 underlines and strikethroughs from DecorationProviders (e.g. spellcheck).
    for decoration in extra_decorations {
        if decoration.underline.is_none() && !decoration.strikethrough {
            continue;
        }
        let range = decoration.range();
        let overlap_start = range.start.max(fragment.doc_range.start);
        let overlap_end = range.end.min(fragment.doc_range.end);
        if overlap_start >= overlap_end {
            continue;
        }
        let raw_a = fragment.x + fragment.local_x_for_byte(overlap_start);
        let raw_b = fragment.x + fragment.local_x_for_byte(overlap_end);
        let start_x = raw_a.min(raw_b);
        let end_x = raw_a.max(raw_b);
        let width = (end_x - start_x).max(0.0);
        if width <= 0.0 {
            continue;
        }

        if let Some(underline) = decoration.underline {
            let (color, wavy) = match underline {
                UnderlineKind::Solid => (
                    decoration
                        .foreground
                        .map(|fg| theme.resolve_text_color(fg))
                        .unwrap_or(default_run_color),
                    false,
                ),
                UnderlineKind::Wavy(wavy_color) => (theme.resolve_text_color(wavy_color), true),
            };
            let underline_y = baseline_y + (fragment.descent * 0.35).max(1.5);
            window.paint_underline(
                to_window(origin_x + start_x, underline_y),
                px(width),
                &UnderlineStyle {
                    thickness,
                    color: Some(color),
                    wavy,
                },
            );
        }

        if decoration.strikethrough {
            let strike_y = baseline_y - fragment.ascent * 0.34;
            window.paint_strikethrough(
                to_window(origin_x + start_x, strike_y),
                px(width),
                &StrikethroughStyle {
                    thickness,
                    color: Some(default_run_color),
                },
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_inline_box(
    inline_box: &InlineBoxFragment,
    canvas_rect: Rect,
    zoom: f32,
    theme: &RichTheme,
    image_assets: &HashMap<ImageAssetId, LoadedAsset>,
    to_window: &impl Fn(f32, f32) -> Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let top_left = to_window(canvas_rect.x, canvas_rect.y);
    let bounds = Bounds::new(
        top_left,
        size(px(canvas_rect.width), px(canvas_rect.height)),
    );

    match &inline_box.object {
        InlineObject::SmartChip {
            kind,
            label,
            accent,
        } => {
            let chip_colors = theme.blocks.smart_chips.for_kind(*kind);
            let resolved_border = accent.map(rgba_to_hsla).unwrap_or(chip_colors.border);
            window.paint_quad(quad(
                bounds,
                Corners::all(px(canvas_rect.height * 0.5)),
                chip_colors.background,
                Edges::all(px(1.0)),
                resolved_border,
                BorderStyle::Solid,
            ));
            let text_origin = to_window(
                canvas_rect.x + pt_to_px(8.0, zoom),
                canvas_rect.y + pt_to_px(2.5, zoom),
            );
            paint_small_label(
                label,
                text_origin,
                pt_to_px(10.0, zoom),
                chip_colors.text,
                &theme.ui.font_family,
                window,
                cx,
            );
        }
        InlineObject::Image { asset_id, .. } => {
            let radius = Corners::all(px(pt_to_px(theme.blocks.image_radius, zoom)));
            match image_assets.get(asset_id) {
                Some(LoadedAsset::Ready(render_image)) => {
                    if let Err(error) = window.paint_image(
                        bounds,
                        bounds,
                        radius,
                        Arc::clone(render_image),
                        0,
                        false,
                    ) {
                        eprintln!("rich-gpui: failed to paint inline image '{asset_id}': {error}");
                    }
                }
                Some(LoadedAsset::Loading) => {
                    window.paint_quad(quad(
                        bounds,
                        radius,
                        theme.blocks.image_placeholder_background,
                        Edges::all(px(1.0)),
                        theme.blocks.image_placeholder_border,
                        BorderStyle::Solid,
                    ));
                    let text_origin = to_window(
                        canvas_rect.x + pt_to_px(8.0, zoom),
                        canvas_rect.y + (canvas_rect.height * 0.5 - pt_to_px(6.0, zoom)).max(4.0),
                    );
                    paint_small_label(
                        "Loading image...",
                        text_origin,
                        pt_to_px(9.5, zoom),
                        theme.canvas.muted_text,
                        &theme.ui.font_family,
                        window,
                        cx,
                    );
                }
                Some(LoadedAsset::Failed(_)) | None => {
                    paint_missing_image_placeholder(bounds, zoom, theme, window);
                }
            }
        }
        InlineObject::FootnoteRef { index } => {
            let label = format!("[{index}]");
            paint_small_label(
                &label,
                top_left,
                pt_to_px(8.5, zoom),
                theme.canvas.link,
                &theme.ui.font_family,
                window,
                cx,
            );
        }
        InlineObject::Custom { kind, .. } => {
            window.paint_quad(quad(
                bounds,
                Corners::all(px(pt_to_px(theme.ui.control_radius, zoom))),
                theme.ui.card_background,
                Edges::all(px(1.0)),
                theme.ui.card_border,
                BorderStyle::Solid,
            ));
            let text_origin = to_window(
                canvas_rect.x + pt_to_px(6.0, zoom),
                canvas_rect.y + pt_to_px(2.5, zoom),
            );
            paint_small_label(
                kind,
                text_origin,
                pt_to_px(9.5, zoom),
                theme.canvas.muted_text,
                &theme.ui.font_family,
                window,
                cx,
            );
        }
    }
}

fn paint_missing_image_placeholder(
    bounds: Bounds<Pixels>,
    zoom: f32,
    theme: &RichTheme,
    window: &mut Window,
) {
    let width: f32 = bounds.size.width.into();
    let height: f32 = bounds.size.height.into();
    if width > height * 1.5 {
        let radius = Corners::all(px(pt_to_px(theme.blocks.image_radius.max(6.0), zoom)));
        window.paint_quad(quad(
            bounds,
            radius,
            theme.blocks.image_placeholder_background,
            Edges::all(px(1.0)),
            theme.blocks.image_placeholder_border,
            BorderStyle::Solid,
        ));
        let icon_side = (height * 0.48).clamp(14.0, 32.0);
        let origin_x = f32::from(bounds.origin.x) + (width - icon_side) * 0.5;
        let origin_y = f32::from(bounds.origin.y) + (height - icon_side) * 0.5;
        let icon_bounds = Bounds::new(
            point(px(origin_x), px(origin_y)),
            size(px(icon_side), px(icon_side)),
        );
        paint_missing_image_symbol(icon_bounds, theme, window);
    } else {
        paint_missing_image_symbol(bounds, theme, window);
    }
}

fn paint_missing_image_symbol(bounds: Bounds<Pixels>, theme: &RichTheme, window: &mut Window) {
    let width: f32 = bounds.size.width.into();
    let height: f32 = bounds.size.height.into();
    let side = width.min(height);
    if side <= 0.0 {
        return;
    }

    let origin_x: f32 = f32::from(bounds.origin.x) + (width - side) * 0.5;
    let origin_y: f32 = f32::from(bounds.origin.y) + (height - side) * 0.5;
    let glyph_color = theme.canvas.muted_text;

    if side < 4.0 {
        let frame = Bounds::new(point(px(origin_x), px(origin_y)), size(px(side), px(side)));
        window.paint_quad(quad(
            frame,
            Corners::all(px((side * 0.14).max(0.5))),
            glyph_color,
            Edges::all(px(0.0)),
            gpui_kit::transparent_black(),
            BorderStyle::Solid,
        ));
        return;
    }

    let scaled_point = |normalized_x: f32, normalized_y: f32| {
        point(
            px(origin_x + side * normalized_x),
            px(origin_y + side * normalized_y),
        )
    };

    let radius = 0.14_f32;
    let mut icon = PathBuilder::fill();

    // Upper-left half (positive winding in screen coordinates), split along the `/` diagonal.
    icon.move_to(scaled_point(radius, 0.0));
    icon.line_to(scaled_point(1.0 - radius, 0.0));
    icon.line_to(scaled_point(0.91, 0.01));
    icon.line_to(scaled_point(0.01, 0.91));
    icon.line_to(scaled_point(0.0, 1.0 - radius));
    icon.line_to(scaled_point(0.0, radius));
    icon.curve_to(scaled_point(radius, 0.0), scaled_point(0.0, 0.0));
    icon.close();

    // Circular sun cutout (opposite winding creates a transparent hole).
    let sun_center_x = 0.26_f32;
    let sun_center_y = 0.27_f32;
    let sun_radius = 0.11_f32;
    let segments = 16;
    for index in 0..segments {
        let angle = -std::f32::consts::TAU * (index as f32) / (segments as f32);
        let vertex = scaled_point(
            sun_center_x + sun_radius * angle.cos(),
            sun_center_y + sun_radius * angle.sin(),
        );
        if index == 0 {
            icon.move_to(vertex);
        } else {
            icon.line_to(vertex);
        }
    }
    icon.close();

    // Lower-right half (positive winding in screen coordinates), split along the `/` diagonal.
    icon.move_to(scaled_point(0.99, 0.09));
    icon.line_to(scaled_point(1.0, radius));
    icon.line_to(scaled_point(1.0, 1.0 - radius));
    icon.curve_to(scaled_point(1.0 - radius, 1.0), scaled_point(1.0, 1.0));
    icon.line_to(scaled_point(radius, 1.0));
    icon.line_to(scaled_point(0.09, 0.99));
    icon.close();

    // Triangular mountain cutout (opposite winding creates a transparent hole).
    icon.move_to(scaled_point(0.38, 0.85));
    icon.line_to(scaled_point(0.86, 0.85));
    icon.line_to(scaled_point(0.74, 0.49));
    icon.close();

    match icon.build() {
        Ok(path) => window.paint_path(path, glyph_color),
        Err(error) => eprintln!("rich-gpui: failed to build missing image icon path: {error}"),
    }
}
