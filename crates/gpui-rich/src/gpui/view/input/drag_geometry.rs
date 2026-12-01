use super::*;

pub(in super::super) fn is_external_uri(href: &str) -> bool {
    href.starts_with("http://") || href.starts_with("https://") || href.starts_with("mailto:")
}

pub(in super::super) fn table_cell_of(pos: &DocPos) -> Option<(BlockId, usize, usize)> {
    pos.path.iter().find_map(|segment| match *segment {
        PathSegment::TableCell { table_id, row, col } => Some((table_id, row, col)),
        PathSegment::Block(_) => None,
    })
}

/// Returns the 4 corner resize handle rectangles (centered on each corner) for an inline image.
pub(crate) fn image_resize_handle_rects(image_rect: Rect) -> [(ImageResizeCorner, Rect); 4] {
    let handle_size = 9.0;
    let half = handle_size * 0.5;
    [
        (
            ImageResizeCorner::TopLeft,
            Rect::new(
                image_rect.x - half,
                image_rect.y - half,
                handle_size,
                handle_size,
            ),
        ),
        (
            ImageResizeCorner::TopRight,
            Rect::new(
                image_rect.right() - half,
                image_rect.y - half,
                handle_size,
                handle_size,
            ),
        ),
        (
            ImageResizeCorner::BottomLeft,
            Rect::new(
                image_rect.x - half,
                image_rect.bottom() - half,
                handle_size,
                handle_size,
            ),
        ),
        (
            ImageResizeCorner::BottomRight,
            Rect::new(
                image_rect.right() - half,
                image_rect.bottom() - half,
                handle_size,
                handle_size,
            ),
        ),
    ]
}

pub(super) fn hit_test_image_resize_handle(
    image_rect: Rect,
    point: Point,
) -> Option<ImageResizeCorner> {
    for (corner, rect) in image_resize_handle_rects(image_rect) {
        let hit_rect = Rect::new(
            rect.x - 3.0,
            rect.y - 3.0,
            rect.width + 6.0,
            rect.height + 6.0,
        );
        if hit_rect.contains(point) {
            return Some(corner);
        }
    }
    None
}

/// Promotes drags across distinct cells of the same table into rectangular `TableCells` selection
/// (using visual grid coordinates so spanned cells align cleanly), while keeping single-cell drags
/// and cross-block prose drags as `Text` selections.
pub(super) fn selection_from_drag_positions(
    document: &Document,
    anchor: DocPos,
    focus: DocPos,
    affinity: Affinity,
) -> DocumentSelection {
    if let (
        Some((anchor_table, anchor_row, anchor_cell_idx)),
        Some((focus_table, focus_row, focus_cell_idx)),
    ) = (table_cell_of(&anchor), table_cell_of(&focus))
        && anchor_table == focus_table
        && (anchor_row, anchor_cell_idx) != (focus_row, focus_cell_idx)
    {
        let (anchor_visual, focus_visual) = match document
            .find_block(anchor_table)
            .and_then(|block| block.kind.table_block())
        {
            Some(table) => {
                let a_col = table
                    .placement_for_stored_cell(anchor_row, anchor_cell_idx)
                    .map(|p| p.visual_col)
                    .unwrap_or(anchor_cell_idx);
                let f_col = table
                    .placement_for_stored_cell(focus_row, focus_cell_idx)
                    .map(|p| p.visual_col)
                    .unwrap_or(focus_cell_idx);
                ((anchor_row, a_col), (focus_row, f_col))
            }
            None => ((anchor_row, anchor_cell_idx), (focus_row, focus_cell_idx)),
        };
        return DocumentSelection::TableCells {
            table_id: anchor_table,
            anchor_cell: anchor_visual,
            focus_cell: focus_visual,
        };
    }

    DocumentSelection::Text {
        anchor,
        focus,
        affinity,
        goal_x: None,
        stored_marks: None,
    }
}

pub(in super::super) fn extract_clipboard_html(item: &ClipboardItem) -> Option<String> {
    let raw_metadata = item.metadata()?;
    let parsed: serde_json::Value = serde_json::from_str(raw_metadata).ok()?;
    parsed
        .get(CLIPBOARD_HTML_METADATA_KEY)
        .and_then(|value| value.as_str())
        .map(ToOwned::to_owned)
}

pub(in super::super) fn extract_clipboard_fragment(
    item: &ClipboardItem,
) -> Option<ClipboardFragment> {
    let raw_metadata = item.metadata()?;
    let parsed: serde_json::Value = serde_json::from_str(raw_metadata).ok()?;
    let encoded = parsed
        .get(CLIPBOARD_FRAGMENT_METADATA_KEY)
        .and_then(|value| value.as_str())?;
    ClipboardFragment::from_versioned_json(encoded).ok()
}

pub(in super::super) fn last_text_pos_in_nodes(nodes: &[BlockNode]) -> Option<(BlockId, usize)> {
    for node in nodes.iter().rev() {
        if let Some(inline) = node.kind.inline_content() {
            return Some((node.id, inline.len()));
        }
        match &node.kind {
            BlockKind::Container { children, .. } => {
                if let Some(found) = last_text_pos_in_nodes(children) {
                    return Some(found);
                }
            }
            BlockKind::Grid { table, .. } => {
                for row in table.rows.iter().rev() {
                    for cell in row.cells.iter().rev() {
                        if let Some(found) = last_text_pos_in_nodes(&cell.blocks) {
                            return Some(found);
                        }
                    }
                }
            }
            BlockKind::Text { .. } | BlockKind::Leaf { .. } => {}
        }
    }
    None
}
