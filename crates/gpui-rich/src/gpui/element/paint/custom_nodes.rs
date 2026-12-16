use super::*;

#[allow(clippy::too_many_arguments)]
pub(in super::super) fn collect_pending_custom_nodes(
    layout: &Arc<BlockLayout<GpuiGlyphBackend>>,
    block_x: f32,
    block_y: f32,
    extensions: &ExtensionRegistry,
    out_blocks: &mut Vec<PendingCustomBlock>,
    out_inlines: &mut Vec<PendingCustomInline>,
    out_images: &mut HashSet<ImageAssetId>,
    table_viewport: &mut TablePaintViewport<'_>,
) {
    match &layout.kind {
        BlockLayoutKind::CustomLeaf { kind, data, bounds } => {
            if let Some(renderer) = extensions.get_block(kind) {
                out_blocks.push(PendingCustomBlock {
                    block_id: layout.id,
                    shape: BlockShapeKind::Leaf,
                    kind: kind.clone(),
                    data: data.clone(),
                    canvas_rect: bounds.translate(block_x, block_y),
                    chrome: Insets::ZERO,
                    is_chrome: false,
                    renderer,
                });
            }
        }
        BlockLayoutKind::CustomText {
            kind,
            data,
            bounds,
            chrome,
            content_origin,
            paragraph,
        } => {
            if let Some(renderer) = extensions.get_block(kind) {
                out_blocks.push(PendingCustomBlock {
                    block_id: layout.id,
                    shape: BlockShapeKind::Text,
                    kind: kind.clone(),
                    data: data.clone(),
                    canvas_rect: bounds.translate(block_x, block_y),
                    chrome: *chrome,
                    is_chrome: true,
                    renderer,
                });
            }
            collect_custom_inlines_in_paragraph(
                layout.id,
                paragraph,
                block_x + content_origin.x,
                block_y + content_origin.y,
                table_viewport.min_y,
                table_viewport.max_y,
                extensions,
                out_inlines,
                out_images,
            );
        }
        BlockLayoutKind::CustomContainer {
            kind,
            data,
            bounds,
            chrome,
            children,
            ..
        } => {
            if let Some(renderer) = extensions.get_block(kind) {
                out_blocks.push(PendingCustomBlock {
                    block_id: layout.id,
                    shape: BlockShapeKind::Container,
                    kind: kind.clone(),
                    data: data.clone(),
                    canvas_rect: bounds.translate(block_x, block_y),
                    chrome: *chrome,
                    is_chrome: true,
                    renderer,
                });
            }
            for child in children {
                collect_pending_custom_nodes(
                    &child.layout,
                    block_x + child.x,
                    block_y + child.y,
                    extensions,
                    out_blocks,
                    out_inlines,
                    out_images,
                    table_viewport,
                );
            }
        }
        BlockLayoutKind::CustomGrid {
            kind,
            data,
            bounds,
            chrome,
            ..
        } => {
            if let Some(renderer) = extensions.get_block(kind) {
                out_blocks.push(PendingCustomBlock {
                    block_id: layout.id,
                    shape: BlockShapeKind::Grid,
                    kind: kind.clone(),
                    data: data.clone(),
                    canvas_rect: bounds.translate(block_x, block_y),
                    chrome: *chrome,
                    is_chrome: true,
                    renderer,
                });
            }
        }
        BlockLayoutKind::Paragraph(paragraph)
        | BlockLayoutKind::Heading { paragraph, .. }
        | BlockLayoutKind::ListItem { paragraph, .. } => {
            collect_custom_inlines_in_paragraph(
                layout.id,
                paragraph,
                block_x,
                block_y,
                table_viewport.min_y,
                table_viewport.max_y,
                extensions,
                out_inlines,
                out_images,
            );
        }
        BlockLayoutKind::CodeBlock {
            content_origin,
            paragraph,
            ..
        } => {
            collect_custom_inlines_in_paragraph(
                layout.id,
                paragraph,
                block_x + content_origin.x,
                block_y + content_origin.y,
                table_viewport.min_y,
                table_viewport.max_y,
                extensions,
                out_inlines,
                out_images,
            );
        }
        BlockLayoutKind::Blockquote { children, .. }
        | BlockLayoutKind::FootnoteBody { children, .. } => {
            for child in children {
                collect_pending_custom_nodes(
                    &child.layout,
                    block_x + child.x,
                    block_y + child.y,
                    extensions,
                    out_blocks,
                    out_inlines,
                    out_images,
                    table_viewport,
                );
            }
        }
        BlockLayoutKind::Table(_) | BlockLayoutKind::HorizontalRule { .. } => {}
    }
    if let Some(table) = layout.table_layout() {
        let content_origin = layout.content_origin();
        let origin_x = block_x + content_origin.x;
        let origin_y = block_y + content_origin.y;
        let cells = table_viewport.prepare(layout, table, origin_y);
        for &index in &cells {
            let cell = &table.cells[index];
            for child in &cell.children {
                collect_pending_custom_nodes(
                    &child.layout,
                    origin_x + cell.rect.x + child.x,
                    origin_y + cell.rect.y + child.y,
                    extensions,
                    out_blocks,
                    out_inlines,
                    out_images,
                    table_viewport,
                );
            }
        }
        table_viewport.cells.0.insert(layout.id, cells);
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_custom_inlines_in_paragraph(
    block_id: BlockId,
    paragraph: &ParagraphLayout<GpuiGlyphBackend>,
    origin_x: f32,
    origin_y: f32,
    min_y: f32,
    max_y: f32,
    extensions: &ExtensionRegistry,
    out_inlines: &mut Vec<PendingCustomInline>,
    out_images: &mut HashSet<ImageAssetId>,
) {
    if paragraph.lines.is_empty() || origin_y > max_y || origin_y + paragraph.height < min_y {
        return;
    }
    let start = paragraph
        .lines
        .partition_point(|line| origin_y + line.rect.y + line.rect.height < min_y);
    let end = paragraph
        .lines
        .partition_point(|line| origin_y + line.rect.y <= max_y);
    for line in &paragraph.lines[start..end] {
        for fragment in &line.fragments {
            if let LineFragment::InlineBox(inline_box) = fragment {
                match &inline_box.object {
                    InlineObject::Custom { kind, data } => {
                        if let Some(renderer) = extensions.get_inline(kind) {
                            let canvas_rect = line
                                .inline_box_rect(inline_box)
                                .translate(origin_x, origin_y);
                            out_inlines.push(PendingCustomInline {
                                block_id,
                                object_id: inline_box.object_id,
                                kind: kind.clone(),
                                data: data.clone(),
                                canvas_rect,
                                font_size_pt: inline_box.font_size_pt,
                                text_color: inline_box.text_color,
                                renderer,
                            });
                        }
                    }
                    InlineObject::Image { asset_id, .. } => {
                        out_images.insert(asset_id.clone());
                    }
                    _ => {}
                }
            }
        }
    }
}
