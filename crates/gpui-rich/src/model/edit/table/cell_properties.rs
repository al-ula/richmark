use super::*;

pub(super) fn text_length(blocks: &[BlockNode], id: BlockId) -> Option<usize> {
    blocks.iter().find_map(|block| {
        if block.id == id {
            return block.kind.inline_content().map(InlineContent::len);
        }
        match &block.kind {
            BlockKind::Container { children, .. } => text_length(children, id),
            BlockKind::Grid { table, .. } => table
                .rows
                .iter()
                .flat_map(|row| &row.cells)
                .find_map(|cell| text_length(&cell.blocks, id)),
            _ => None,
        }
    })
}

pub(super) fn clear_cells(
    document: &mut Document,
    table: &mut TableBlock,
    selection: &DocumentSelection,
) -> bool {
    let DocumentSelection::TableCells {
        anchor_cell,
        focus_cell,
        ..
    } = selection
    else {
        return false;
    };
    let rows = anchor_cell.0.min(focus_cell.0)..=anchor_cell.0.max(focus_cell.0);
    let cols = anchor_cell.1.min(focus_cell.1)..=anchor_cell.1.max(focus_cell.1);
    clear_cell_rect(document, table, rows, cols)
}

pub(super) fn clear_cell_rect(
    document: &mut Document,
    table: &mut TableBlock,
    rows: RangeInclusive<usize>,
    cols: RangeInclusive<usize>,
) -> bool {
    let (columns, placements, _) = table.resolve_grid();
    if *rows.end() >= table.rows.len() || *cols.end() >= columns {
        return false;
    }
    let mut changed = false;
    for placement in placements {
        if placement.row_index <= *rows.end()
            && placement.row_index + placement.rowspan > *rows.start()
            && placement.visual_col <= *cols.end()
            && placement.visual_col + placement.colspan > *cols.start()
            && let Some(cell) = table
                .rows
                .get_mut(placement.row_index)
                .and_then(|row| row.cells.get_mut(placement.cell_index))
        {
            if cell.blocks.len() == 1
                && cell.blocks[0].kind.is_paragraph()
                && cell.blocks[0]
                    .kind
                    .inline_content()
                    .is_some_and(InlineContent::is_empty)
            {
                continue;
            }
            replace_cell(document, cell, Vec::new());
            changed = true;
        }
    }
    changed
}

pub(super) fn toggle_header_rows(table: &mut TableBlock, range: Range<usize>) -> bool {
    let Some(slice) = table.rows.get_mut(range) else {
        return false;
    };
    if slice.is_empty() {
        return false;
    }
    let next_value = !slice.iter().all(|row| row.is_header);
    for row in slice {
        row.is_header = next_value;
    }
    true
}

pub(super) fn set_cell_background(
    table: &mut TableBlock,
    rows: RangeInclusive<usize>,
    cols: RangeInclusive<usize>,
    background: Option<RgbaColor>,
) -> bool {
    let (columns, placements, _) = table.resolve_grid();
    if *rows.end() >= table.rows.len() || *cols.end() >= columns {
        return false;
    }
    let mut changed = false;
    for placement in placements {
        if placement.row_index <= *rows.end()
            && placement.row_index + placement.rowspan > *rows.start()
            && placement.visual_col <= *cols.end()
            && placement.visual_col + placement.colspan > *cols.start()
            && let Some(cell) = table
                .rows
                .get_mut(placement.row_index)
                .and_then(|row| row.cells.get_mut(placement.cell_index))
            && cell.background != background
        {
            cell.background = background;
            changed = true;
        }
    }
    changed
}

pub(super) fn set_cell_valign(
    table: &mut TableBlock,
    rows: RangeInclusive<usize>,
    cols: RangeInclusive<usize>,
    valign: CellVAlign,
) -> bool {
    let (columns, placements, _) = table.resolve_grid();
    if *rows.end() >= table.rows.len() || *cols.end() >= columns {
        return false;
    }
    let mut changed = false;
    for placement in placements {
        if placement.row_index <= *rows.end()
            && placement.row_index + placement.rowspan > *rows.start()
            && placement.visual_col <= *cols.end()
            && placement.visual_col + placement.colspan > *cols.start()
            && let Some(cell) = table
                .rows
                .get_mut(placement.row_index)
                .and_then(|row| row.cells.get_mut(placement.cell_index))
            && cell.valign != valign
        {
            cell.valign = valign;
            changed = true;
        }
    }
    changed
}
