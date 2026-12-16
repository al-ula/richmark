use super::*;

#[allow(clippy::too_many_arguments)]
pub(in super::super) fn paint_block_inline_backgrounds(
    layout: &BlockLayout<GpuiGlyphBackend>,
    block_x: f32,
    block_y: f32,
    zoom: f32,
    table_paint_cells: &TablePaintCells,
    theme: &RichTheme,
    to_window: &impl Fn(f32, f32) -> Point<Pixels>,
    window: &mut Window,
) {
    match &layout.kind {
        BlockLayoutKind::Paragraph(paragraph)
        | BlockLayoutKind::Heading { paragraph, .. }
        | BlockLayoutKind::ListItem { paragraph, .. } => {
            paint_paragraph_backgrounds(
                paragraph, block_x, block_y, zoom, theme, to_window, window,
            );
        }
        BlockLayoutKind::CodeBlock {
            content_origin,
            paragraph,
            ..
        }
        | BlockLayoutKind::CustomText {
            content_origin,
            paragraph,
            ..
        } => {
            paint_paragraph_backgrounds(
                paragraph,
                block_x + content_origin.x,
                block_y + content_origin.y,
                zoom,
                theme,
                to_window,
                window,
            );
        }
        BlockLayoutKind::Blockquote { children, .. }
        | BlockLayoutKind::FootnoteBody { children, .. }
        | BlockLayoutKind::CustomContainer { children, .. } => {
            for child in children {
                paint_block_inline_backgrounds(
                    &child.layout,
                    block_x + child.x,
                    block_y + child.y,
                    zoom,
                    table_paint_cells,
                    theme,
                    to_window,
                    window,
                );
            }
        }
        BlockLayoutKind::Table(table) | BlockLayoutKind::CustomGrid { table, .. } => {
            let origin = layout.content_origin();
            for cell in table_paint_cells.iter(layout.id, table) {
                for child in &cell.children {
                    paint_block_inline_backgrounds(
                        &child.layout,
                        block_x + origin.x + cell.rect.x + child.x,
                        block_y + origin.y + cell.rect.y + child.y,
                        zoom,
                        table_paint_cells,
                        theme,
                        to_window,
                        window,
                    );
                }
            }
        }
        BlockLayoutKind::HorizontalRule { .. } | BlockLayoutKind::CustomLeaf { .. } => {}
    }
}

fn visible_line_slice<'a>(
    lines: &'a [crate::layout::line::VisualLine<GpuiGlyphBackend>],
    origin_x: f32,
    origin_y: f32,
    to_window: &impl Fn(f32, f32) -> Point<Pixels>,
    window: &Window,
) -> &'a [crate::layout::line::VisualLine<GpuiGlyphBackend>] {
    if lines.len() <= 8 {
        return lines;
    }
    let mask_bounds = window.content_mask().bounds;
    let para_origin = to_window(origin_x, origin_y);
    let min_y = f32::from(mask_bounds.origin.y - para_origin.y) - 4.0;
    let max_y = min_y + f32::from(mask_bounds.size.height) + 8.0;
    let start = lines.partition_point(|line| line.rect.bottom() < min_y);
    let end = start + lines[start..].partition_point(|line| line.rect.y <= max_y);
    &lines[start..end]
}

fn paint_paragraph_backgrounds(
    paragraph: &ParagraphLayout<GpuiGlyphBackend>,
    origin_x: f32,
    origin_y: f32,
    zoom: f32,
    theme: &RichTheme,
    to_window: &impl Fn(f32, f32) -> Point<Pixels>,
    window: &mut Window,
) {
    for line in visible_line_slice(&paragraph.lines, origin_x, origin_y, to_window, window) {
        for fragment in &line.fragments {
            if let LineFragment::Text(text_fragment) = fragment {
                let fragment_baseline = line.baseline_y - text_fragment.baseline_shift_px;
                let top = fragment_baseline - text_fragment.ascent - 1.0;
                let height = text_fragment.ascent + text_fragment.descent + 2.0;

                for decoration in &text_fragment.decorations {
                    if let Some(background) = decoration.background {
                        let raw_a = text_fragment.x
                            + text_fragment.local_x_for_byte(decoration.doc_range.start);
                        let raw_b = text_fragment.x
                            + text_fragment.local_x_for_byte(decoration.doc_range.end);
                        let start_x = raw_a.min(raw_b);
                        let end_x = raw_a.max(raw_b);
                        let width = (end_x - start_x).max(0.0);
                        if width > 0.0 {
                            let radius = if decoration.inline_code {
                                pt_to_px(theme.blocks.inline_code_radius, zoom)
                            } else {
                                0.0
                            };
                            let pad_x = if decoration.inline_code { 2.0 } else { 0.0 };
                            let top_left = to_window(origin_x + start_x - pad_x, origin_y + top);
                            window.paint_quad(quad(
                                Bounds::new(top_left, size(px(width + 2.0 * pad_x), px(height))),
                                Corners::all(px(radius)),
                                theme.resolve_inline_background(background, decoration.inline_code),
                                Edges::all(px(0.0)),
                                gpui_kit::transparent_black(),
                                BorderStyle::Solid,
                            ));
                        }
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(in super::super) fn paint_block_foreground(
    layout: &BlockLayout<GpuiGlyphBackend>,
    block_x: f32,
    block_y: f32,
    zoom: f32,
    debug_overlay: bool,
    theme: &RichTheme,
    block_inline_decorations: &HashMap<BlockId, Vec<InlineDecoration>>,
    image_assets: &HashMap<ImageAssetId, LoadedAsset>,
    handled_custom_blocks: &HashSet<BlockId>,
    handled_custom_inlines: &HashSet<(BlockId, InlineObjectId)>,
    table_paint_cells: &TablePaintCells,
    to_window: &impl Fn(f32, f32) -> Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let extra_decorations = block_inline_decorations
        .get(&layout.id)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    if let BlockLayoutKind::CodeBlock {
        line_number_gutter_px,
        line_numbers,
        content_origin,
        paragraph,
        ..
    } = &layout.kind
        && !line_numbers.is_empty()
    {
        let font_size = pt_to_px(9.0, zoom);
        let origin = to_window(
            block_x + content_origin.x - line_number_gutter_px,
            block_y + content_origin.y,
        );
        let gutter = Bounds::new(
            origin,
            size(px(*line_number_gutter_px), px(paragraph.height)),
        );
        let bounds = window.content_mask().bounds.intersect(&gutter);
        if bounds.size.width > px(0.0) && bounds.size.height > px(0.0) {
            let min_y = f32::from(bounds.origin.y - origin.y);
            let max_y = min_y + f32::from(bounds.size.height);
            let start = line_numbers.partition_point(|&(index, _)| {
                paragraph
                    .lines
                    .get(index)
                    .is_some_and(|line| line.rect.bottom() < min_y)
            });
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                let line_height = font_size * 1.25;
                let right_gap = pt_to_px(8.0, zoom);
                for &(index, number) in &line_numbers[start..] {
                    let Some(line) = paragraph.lines.get(index) else {
                        break;
                    };
                    if line.rect.y > max_y {
                        break;
                    }
                    let text = number.to_string();
                    let shaped = shape_small_label(
                        &text,
                        font_size,
                        theme.canvas.muted_text,
                        &theme.ui.font_family,
                        window,
                    );
                    let number_x =
                        (*line_number_gutter_px - right_gap - f32::from(shaped.width)).max(0.0);
                    let number_y = line.rect.y + ((line.rect.height - line_height) * 0.5).max(0.0);
                    if let Err(error) = shaped.paint(
                        origin + point(px(number_x), px(number_y)),
                        px(line_height),
                        gpui_kit::TextAlign::Left,
                        None,
                        window,
                        cx,
                    ) {
                        eprintln!("rich-gpui: failed to paint label: {error}");
                    }
                }
            });
        }
    }

    match &layout.kind {
        BlockLayoutKind::Paragraph(paragraph)
        | BlockLayoutKind::Heading { paragraph, .. }
        | BlockLayoutKind::ListItem { paragraph, .. } => {
            paint_paragraph_foreground(
                layout.id,
                paragraph,
                block_x,
                block_y,
                zoom,
                debug_overlay,
                theme,
                extra_decorations,
                image_assets,
                handled_custom_inlines,
                to_window,
                window,
                cx,
            );
        }
        BlockLayoutKind::CodeBlock {
            content_origin,
            paragraph,
            ..
        }
        | BlockLayoutKind::CustomText {
            content_origin,
            paragraph,
            ..
        } => {
            paint_paragraph_foreground(
                layout.id,
                paragraph,
                block_x + content_origin.x,
                block_y + content_origin.y,
                zoom,
                debug_overlay,
                theme,
                extra_decorations,
                image_assets,
                handled_custom_inlines,
                to_window,
                window,
                cx,
            );
        }
        BlockLayoutKind::Blockquote { children, .. }
        | BlockLayoutKind::FootnoteBody { children, .. }
        | BlockLayoutKind::CustomContainer { children, .. } => {
            for child in children {
                paint_block_foreground(
                    &child.layout,
                    block_x + child.x,
                    block_y + child.y,
                    zoom,
                    debug_overlay,
                    theme,
                    block_inline_decorations,
                    image_assets,
                    handled_custom_blocks,
                    handled_custom_inlines,
                    table_paint_cells,
                    to_window,
                    window,
                    cx,
                );
            }
        }
        BlockLayoutKind::Table(table) | BlockLayoutKind::CustomGrid { table, .. } => {
            let origin = layout.content_origin();
            for cell in table_paint_cells.iter(layout.id, table) {
                for child in &cell.children {
                    paint_block_foreground(
                        &child.layout,
                        block_x + origin.x + cell.rect.x + child.x,
                        block_y + origin.y + cell.rect.y + child.y,
                        zoom,
                        debug_overlay,
                        theme,
                        block_inline_decorations,
                        image_assets,
                        handled_custom_blocks,
                        handled_custom_inlines,
                        table_paint_cells,
                        to_window,
                        window,
                        cx,
                    );
                }
            }
        }
        BlockLayoutKind::HorizontalRule { .. } => {}
        BlockLayoutKind::CustomLeaf { kind, bounds, .. } => {
            if !handled_custom_blocks.contains(&layout.id) {
                let origin = to_window(block_x + bounds.x, block_y + bounds.y);
                let node_bounds = Bounds::new(origin, size(px(bounds.width), px(bounds.height)));
                window.paint_quad(quad(
                    node_bounds,
                    Corners::all(px(pt_to_px(theme.ui.card_radius, zoom))),
                    theme.ui.card_background,
                    Edges::all(px(1.0)),
                    theme.ui.card_border,
                    BorderStyle::Solid,
                ));
                let label = format!("Custom block: {kind}");
                let label_origin = to_window(
                    block_x + bounds.x + pt_to_px(10.0, zoom),
                    block_y + bounds.y + (bounds.height * 0.5 - pt_to_px(6.0, zoom)).max(4.0),
                );
                paint_small_label(
                    &label,
                    label_origin,
                    pt_to_px(10.0, zoom),
                    theme.canvas.muted_text,
                    &theme.ui.font_family,
                    window,
                    cx,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_paragraph_foreground(
    block_id: BlockId,
    paragraph: &ParagraphLayout<GpuiGlyphBackend>,
    origin_x: f32,
    origin_y: f32,
    zoom: f32,
    debug_overlay: bool,
    theme: &RichTheme,
    extra_decorations: &[InlineDecoration],
    image_assets: &HashMap<ImageAssetId, LoadedAsset>,
    handled_custom_inlines: &HashSet<(BlockId, InlineObjectId)>,
    to_window: &impl Fn(f32, f32) -> Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let visible_lines = visible_line_slice(&paragraph.lines, origin_x, origin_y, to_window, window);
    let mut deco_start = 0usize;
    for line in visible_lines {
        let line_decos = if extra_decorations.is_empty() {
            &[][..]
        } else {
            let deco_end = extra_decorations
                .partition_point(|decoration| decoration.range().start < line.doc_range.end);
            while deco_start < deco_end
                && extra_decorations[deco_start].range().end <= line.doc_range.start
            {
                deco_start += 1;
            }
            &extra_decorations[deco_start..deco_end]
        };
        if debug_overlay {
            let line_origin = to_window(origin_x + line.rect.x, origin_y + line.rect.y);
            window.paint_quad(outline(
                Bounds::new(line_origin, size(px(line.rect.width), px(line.rect.height))),
                theme.debug.line_outline,
                BorderStyle::Solid,
            ));
            let base_origin = to_window(origin_x + line.rect.x, origin_y + line.baseline_y);
            window.paint_quad(fill(
                Bounds::new(base_origin, size(px(line.rect.width), px(1.0))),
                theme.debug.baseline,
            ));
        }

        for fragment in &line.fragments {
            match fragment {
                LineFragment::Text(text_fragment) => {
                    paint_text_fragment(
                        text_fragment,
                        origin_x,
                        origin_y + line.baseline_y,
                        theme,
                        line_decos,
                        to_window,
                        window,
                    );
                }
                LineFragment::InlineBox(inline_box) => {
                    if matches!(inline_box.object, InlineObject::Custom { .. })
                        && handled_custom_inlines.contains(&(block_id, inline_box.object_id))
                    {
                        continue;
                    }
                    let box_rect = line.inline_box_rect(inline_box);
                    paint_inline_box(
                        inline_box,
                        box_rect.translate(origin_x, origin_y),
                        zoom,
                        theme,
                        image_assets,
                        to_window,
                        window,
                        cx,
                    );
                }
                LineFragment::Tab(_) => {}
            }
        }
    }
}

pub(super) fn foreground_override_for_byte(
    extra_decorations: &[&InlineDecoration],
    byte_index: usize,
) -> Option<RgbaColor> {
    let mut best: Option<(i32, RgbaColor)> = None;
    for decoration in extra_decorations {
        if let Some(color) = decoration.foreground
            && decoration.range().contains(&byte_index)
            && best.is_none_or(|(priority, _)| decoration.priority >= priority)
        {
            best = Some((decoration.priority, color));
        }
    }
    best.map(|(_, color)| color)
}
