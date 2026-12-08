use super::*;

pub(super) fn collect_leaf_paragraphs_in_y_range<'layout, B: GlyphBackend>(
    layout: &'layout BlockLayout<B>,
    origin_x: f32,
    origin_y: f32,
    min_y: f32,
    max_y: f32,
    out: &mut Vec<VisibleLeafParagraph<'layout, B>>,
) {
    if origin_y + layout.height < min_y || origin_y > max_y {
        return;
    }
    if let Some(paragraph) = layout.paragraph() {
        let content_origin = layout.content_origin();
        let para_y = origin_y + content_origin.y;
        if para_y + paragraph.height >= min_y && para_y <= max_y {
            out.push(VisibleLeafParagraph {
                block_id: layout.id,
                origin_x: origin_x + content_origin.x,
                origin_y: para_y,
                paragraph,
            });
        }
        return;
    }
    if let Some(children) = layout.children() {
        for child in children {
            let child_y = origin_y + child.y;
            if child_y + child.layout.height < min_y || child_y > max_y {
                continue;
            }
            collect_leaf_paragraphs_in_y_range(
                &child.layout,
                origin_x + child.x,
                child_y,
                min_y,
                max_y,
                out,
            );
        }
    } else if let Some(table) = layout.table_layout() {
        let content_origin = layout.content_origin();
        for cell in &table.cells {
            let cell_y = origin_y + content_origin.y + cell.rect.y;
            if cell_y + cell.rect.height < min_y || cell_y > max_y {
                continue;
            }
            for child in &cell.children {
                let child_y = cell_y + child.y;
                if child_y + child.layout.height < min_y || child_y > max_y {
                    continue;
                }
                collect_leaf_paragraphs_in_y_range(
                    &child.layout,
                    origin_x + content_origin.x + cell.rect.x + child.x,
                    child_y,
                    min_y,
                    max_y,
                    out,
                );
            }
        }
    }
}

pub(super) fn collect_leaf_paragraphs<'layout, B: GlyphBackend>(
    layout: &'layout BlockLayout<B>,
    origin_x: f32,
    origin_y: f32,
    out: &mut Vec<VisibleLeafParagraph<'layout, B>>,
) {
    if let Some(paragraph) = layout.paragraph() {
        let content_origin = layout.content_origin();
        out.push(VisibleLeafParagraph {
            block_id: layout.id,
            origin_x: origin_x + content_origin.x,
            origin_y: origin_y + content_origin.y,
            paragraph,
        });
        return;
    }
    if let Some(children) = layout.children() {
        for child in children {
            collect_leaf_paragraphs(&child.layout, origin_x + child.x, origin_y + child.y, out);
        }
    } else if let Some(table) = layout.table_layout() {
        let content_origin = layout.content_origin();
        for cell in &table.cells {
            for child in &cell.children {
                collect_leaf_paragraphs(
                    &child.layout,
                    origin_x + content_origin.x + cell.rect.x + child.x,
                    origin_y + content_origin.y + cell.rect.y + child.y,
                    out,
                );
            }
        }
    }
}

pub(super) fn find_leaf_paragraph<B: GlyphBackend>(
    layout: &BlockLayout<B>,
    id: BlockId,
    origin: Point,
) -> Option<(&ParagraphLayout<B>, Point)> {
    let content = layout.content_origin();
    if layout.id == id {
        return Some((
            layout.paragraph()?,
            Point::new(origin.x + content.x, origin.y + content.y),
        ));
    }
    if let Some(children) = layout.children() {
        return children.iter().find_map(|child| {
            find_leaf_paragraph(
                &child.layout,
                id,
                Point::new(origin.x + child.x, origin.y + child.y),
            )
        });
    }
    layout.table_layout()?.cells.iter().find_map(|cell| {
        cell.children.iter().find_map(|child| {
            find_leaf_paragraph(
                &child.layout,
                id,
                Point::new(
                    origin.x + content.x + cell.rect.x + child.x,
                    origin.y + content.y + cell.rect.y + child.y,
                ),
            )
        })
    })
}

pub(super) fn find_table_layout<B: GlyphBackend>(
    layout: &BlockLayout<B>,
    id: BlockId,
    origin: Point,
) -> Option<(&crate::layout::block::TableLayout<B>, Point)> {
    if let Some(children) = layout.children() {
        return children.iter().find_map(|child| {
            find_table_layout(
                &child.layout,
                id,
                Point::new(origin.x + child.x, origin.y + child.y),
            )
        });
    }
    let table = layout.table_layout()?;
    let content = layout.content_origin();
    let origin = Point::new(origin.x + content.x, origin.y + content.y);
    if layout.id == id {
        return Some((table, origin));
    }
    table.cells.iter().find_map(|cell| {
        cell.children.iter().find_map(|child| {
            find_table_layout(
                &child.layout,
                id,
                Point::new(
                    origin.x + cell.rect.x + child.x,
                    origin.y + cell.rect.y + child.y,
                ),
            )
        })
    })
}

pub(super) fn hit_test_layout_recursive<B: GlyphBackend>(
    layout: &BlockLayout<B>,
    local: Point,
    path_prefix: &mut smallvec::SmallVec<[PathSegment; 4]>,
) -> Option<CanvasHitResult> {
    if let Some(chrome_hit) = hit_test_block_chrome(layout, local, layout.id, false) {
        return Some(chrome_hit);
    }
    if let Some(hit) = layout.hit_test_local(local) {
        let mut path = path_prefix.clone();
        path.push(PathSegment::Block(layout.id));
        return Some(CanvasHitResult {
            pos: DocPos {
                path,
                offset: hit.offset,
            },
            affinity: hit.affinity,
            hit,
            toggled_heading: None,
            toggled_checklist: None,
            code_block_copy: None,
            code_block_delete: None,
            code_block_language: None,
        });
    }
    if let Some(children) = layout.children() {
        let child = if matches!(
            layout.kind,
            BlockLayoutKind::CustomContainer {
                side_by_side: true,
                ..
            }
        ) {
            nearest_slot(children, local.x)
        } else {
            nearest_child_for_y(children, local.y)
        };
        if let Some(child) = child {
            let child_local = Point::new(local.x - child.x, local.y - child.y);
            path_prefix.push(PathSegment::Block(layout.id));
            let result = hit_test_layout_recursive(&child.layout, child_local, path_prefix);
            path_prefix.pop();
            return result;
        }
        return None;
    }
    if let Some(table) = layout.table_layout() {
        let origin = layout.content_origin();
        let table_local = Point::new(local.x - origin.x, local.y - origin.y);
        let target_cell = table
            .cells
            .iter()
            .find(|cell| cell.rect.contains(table_local))
            .or_else(|| {
                table.cells.iter().min_by(|left, right| {
                    let left_dist = rect_distance_sq(left.rect, table_local);
                    let right_dist = rect_distance_sq(right.rect, table_local);
                    left_dist.total_cmp(&right_dist)
                })
            });
        if let Some(cell) = target_cell {
            let cell_local = Point::new(table_local.x - cell.rect.x, table_local.y - cell.rect.y);
            if let Some(child) = nearest_child_for_y(&cell.children, cell_local.y) {
                let child_local = Point::new(cell_local.x - child.x, cell_local.y - child.y);
                path_prefix.push(PathSegment::TableCell {
                    table_id: layout.id,
                    row: cell.row,
                    col: cell.cell_index,
                });
                let result = hit_test_layout_recursive(&child.layout, child_local, path_prefix);
                path_prefix.pop();
                return result;
            }
        }
    }
    None
}

pub(super) fn parallel_slot_children<B: GlyphBackend>(
    layout: &BlockLayout<B>,
    slot_id: BlockId,
    origin_x: f32,
) -> Option<(&[PlacedChildBlock<B>], f32)> {
    if let Some(children) = layout.children() {
        if matches!(
            layout.kind,
            BlockLayoutKind::CustomContainer {
                side_by_side: true,
                ..
            }
        ) && children.iter().any(|child| child.layout.id == slot_id)
        {
            return Some((children, origin_x));
        }
        return children
            .iter()
            .find_map(|child| parallel_slot_children(&child.layout, slot_id, origin_x + child.x));
    }
    let origin_x = origin_x + layout.content_origin().x;
    layout.table_layout()?.cells.iter().find_map(|cell| {
        cell.children.iter().find_map(|child| {
            parallel_slot_children(&child.layout, slot_id, origin_x + cell.rect.x + child.x)
        })
    })
}

pub(super) fn nearest_slot<B: GlyphBackend>(
    children: &[PlacedChildBlock<B>],
    x: f32,
) -> Option<&PlacedChildBlock<B>> {
    let distance =
        |child: &PlacedChildBlock<B>| (x - x.clamp(child.x, child.x + child.layout.width)).abs();
    children
        .iter()
        .min_by(|left, right| distance(left).total_cmp(&distance(right)))
}

fn nearest_child_for_y<B: GlyphBackend>(
    children: &[crate::layout::block::PlacedChildBlock<B>],
    local_y: f32,
) -> Option<&crate::layout::block::PlacedChildBlock<B>> {
    if children.is_empty() {
        return None;
    }
    for child in children {
        if local_y >= child.y && local_y <= child.y + child.layout.height {
            return Some(child);
        }
    }
    if local_y < children[0].y {
        children.first()
    } else {
        children.last()
    }
}

pub(super) fn hit_test_block_chrome<B: GlyphBackend>(
    layout: &BlockLayout<B>,
    local: Point,
    block_id: BlockId,
    top_level: bool,
) -> Option<CanvasHitResult> {
    let empty_hit = HitResult {
        offset: 0,
        affinity: Affinity::Downstream,
        inline_object: None,
        link: None,
    };
    match &layout.kind {
        BlockLayoutKind::Heading { chevron_rect, .. }
            if top_level && chevron_rect.contains(local) =>
        {
            Some(CanvasHitResult {
                pos: DocPos::top_level(block_id, 0),
                affinity: Affinity::Downstream,
                hit: empty_hit,
                toggled_heading: Some(block_id),
                toggled_checklist: None,
                code_block_copy: None,
                code_block_delete: None,
                code_block_language: None,
            })
        }
        crate::layout::block::BlockLayoutKind::ListItem {
            checkbox_rect: Some(rect),
            ..
        } => {
            // Expand the checkbox hit target slightly so small checkboxes click comfortably.
            let expanded = Rect::new(
                rect.x - 3.0,
                rect.y - 3.0,
                rect.width + 6.0,
                rect.height + 6.0,
            );
            if expanded.contains(local) {
                Some(CanvasHitResult {
                    pos: DocPos::top_level(block_id, 0),
                    affinity: Affinity::Downstream,
                    hit: empty_hit,
                    toggled_heading: None,
                    toggled_checklist: Some(block_id),
                    code_block_copy: None,
                    code_block_delete: None,
                    code_block_language: None,
                })
            } else {
                None
            }
        }
        crate::layout::block::BlockLayoutKind::CodeBlock {
            copy_button_rect, ..
        } if copy_button_rect.contains(local) => Some(CanvasHitResult {
            pos: DocPos::top_level(block_id, 0),
            affinity: Affinity::Downstream,
            hit: empty_hit,
            toggled_heading: None,
            toggled_checklist: None,
            code_block_copy: Some(block_id),
            code_block_delete: None,
            code_block_language: None,
        }),
        crate::layout::block::BlockLayoutKind::CodeBlock {
            delete_button_rect, ..
        } if top_level && delete_button_rect.contains(local) => Some(CanvasHitResult {
            pos: DocPos::top_level(block_id, 0),
            affinity: Affinity::Downstream,
            hit: empty_hit,
            toggled_heading: None,
            toggled_checklist: None,
            code_block_copy: None,
            code_block_delete: Some(block_id),
            code_block_language: None,
        }),
        crate::layout::block::BlockLayoutKind::CodeBlock { language_rect, .. }
            if language_rect.width > 0.0
                && language_rect.height > 0.0
                && language_rect.contains(local) =>
        {
            Some(CanvasHitResult {
                pos: DocPos::top_level(block_id, 0),
                affinity: Affinity::Downstream,
                hit: empty_hit,
                toggled_heading: None,
                toggled_checklist: None,
                code_block_copy: None,
                code_block_delete: None,
                code_block_language: Some(block_id),
            })
        }
        _ => None,
    }
}

pub(super) fn table_selection_rects<B: GlyphBackend>(
    table: &crate::layout::block::TableLayout<B>,
    origin: Point,
    row_bounds: (usize, usize),
    col_bounds: (usize, usize),
) -> Vec<Rect> {
    let (mut top, mut bottom) = row_bounds;
    let (mut left, mut right) = col_bounds;
    loop {
        let previous = (top, bottom, left, right);
        for cell in &table.cells {
            let last_row = cell.row + usize::from(cell.rowspan.max(1)) - 1;
            let last_col = cell.col + usize::from(cell.colspan.max(1)) - 1;
            if last_row >= top && cell.row <= bottom && last_col >= left && cell.col <= right {
                top = top.min(cell.row);
                bottom = bottom.max(last_row);
                left = left.min(cell.col);
                right = right.max(last_col);
            }
        }
        if previous == (top, bottom, left, right) {
            break;
        }
    }
    table
        .cells
        .iter()
        .filter(|cell| (top..=bottom).contains(&cell.row) && (left..=right).contains(&cell.col))
        .map(|cell| cell.rect.translate(origin.x, origin.y))
        .collect()
}

fn rect_distance_sq(rect: Rect, point: Point) -> f32 {
    let clamped_x = point.x.clamp(rect.x, rect.right());
    let clamped_y = point.y.clamp(rect.y, rect.bottom());
    let dx = point.x - clamped_x;
    let dy = point.y - clamped_y;
    dx * dx + dy * dy
}

pub(super) fn block_contains_id(block: &BlockNode, target: BlockId) -> bool {
    if block.id == target {
        return true;
    }
    match &block.kind {
        BlockKind::Container { children, .. } => children
            .iter()
            .any(|child| block_contains_id(child, target)),
        BlockKind::Grid { table, .. } => table.rows.iter().any(|row| {
            row.cells.iter().any(|cell| {
                cell.id == target
                    || cell
                        .blocks
                        .iter()
                        .any(|child| block_contains_id(child, target))
            })
        }),
        BlockKind::Text { .. } | BlockKind::Leaf { .. } => false,
    }
}

pub(super) fn estimate_block_metrics(
    block: &BlockNode,
    sheet: &crate::model::style::StyleSheet,
    chrome_metrics: crate::layout::block::BlockChromeMetrics,
    max_width: f32,
    zoom: f32,
) -> BlockMetrics {
    let mut space_before = pt_to_px(block.style.resolved_space_before(sheet), zoom);
    let mut space_after = pt_to_px(block.style.resolved_space_after(sheet), zoom);
    let base_line = pt_to_px(16.0, zoom);

    let est_height = match &block.kind {
        BlockKind::Text { content, .. } => {
            if let Some(heading) = block.kind.heading_data() {
                let scale = match heading.level {
                    1 => 2.0,
                    2 => 1.6,
                    3 => 1.35,
                    _ => 1.15,
                };
                let chars_per_line = (max_width / pt_to_px(6.5 * scale, zoom)).max(8.0);
                let lines = ((content.len().max(1) as f32) / chars_per_line)
                    .ceil()
                    .max(1.0);
                lines * base_line * scale
            } else if block.kind.code_block_data().is_some() {
                let lines = content.text.lines().count().max(1) as f32;
                lines * pt_to_px(15.0, zoom) + pt_to_px(24.0, zoom)
            } else {
                let chars_per_line = (max_width / pt_to_px(6.5, zoom)).max(12.0);
                let lines = ((content.len().max(1) as f32) / chars_per_line)
                    .ceil()
                    .max(1.0);
                lines * base_line
            }
        }
        BlockKind::Container { children, .. } => (children.len().max(1) as f32) * base_line * 1.4,
        BlockKind::Grid { table, .. } => {
            space_before = space_before.max(pt_to_px(
                chrome_metrics.table_space_before_pt.max(0.0),
                zoom,
            ));
            space_after =
                space_after.max(pt_to_px(chrome_metrics.table_space_after_pt.max(0.0), zoom));
            (table.rows.len().max(1) as f32) * pt_to_px(30.0, zoom)
        }
        BlockKind::Leaf { .. } => {
            if block.kind.is_horizontal_rule() {
                pt_to_px(12.0, zoom)
            } else {
                pt_to_px(44.0, zoom)
            }
        }
    };

    BlockMetrics {
        content_height: est_height,
        space_before,
        space_after,
        measured: false,
    }
}
