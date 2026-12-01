use super::*;

fn clone_block_with_fresh_ids(document: &mut Document, block: &BlockNode) -> BlockNode {
    let id = document.alloc_block_id();
    let kind = match &block.kind {
        BlockKind::Container {
            kind,
            data,
            children,
            editable_slots,
        } => {
            let cloned_children = children
                .iter()
                .map(|child| clone_block_with_fresh_ids(document, child))
                .collect();
            let mut next = BlockKind::raw_container(kind.clone(), data.clone(), cloned_children);
            if let (
                BlockKind::Container {
                    editable_slots: dst,
                    ..
                },
                Some(slots),
            ) = (&mut next, editable_slots.as_ref())
            {
                *dst = Some(slots.clone());
            }
            next
        }
        BlockKind::Grid { kind, data, table } => {
            let cloned_table = TableBlock {
                columns: table.columns.clone(),
                column_kinds: table.column_kinds.clone(),
                border_style: table.border_style,
                rows: table
                    .rows
                    .iter()
                    .map(|row| TableRow {
                        is_header: row.is_header,
                        cells: row
                            .cells
                            .iter()
                            .map(|cell| clone_cell_with_fresh_ids(document, cell))
                            .collect(),
                    })
                    .collect(),
            };
            BlockKind::raw_grid(kind.clone(), data.clone(), cloned_table)
        }
        other => other.clone(),
    };
    BlockNode {
        id,
        version: 1,
        kind,
        style: block.style.clone(),
        width_mode: block.width_mode,
    }
}

fn clone_cell_with_fresh_ids(document: &mut Document, cell: &TableCell) -> TableCell {
    TableCell {
        id: document.alloc_block_id(),
        colspan: cell.colspan,
        rowspan: cell.rowspan,
        background: cell.background,
        padding_pt: cell.padding_pt,
        valign: cell.valign,
        blocks: cell
            .blocks
            .iter()
            .map(|block| clone_block_with_fresh_ids(document, block))
            .collect(),
    }
}

pub(super) fn duplicate_rows(
    document: &mut Document,
    table: &mut TableBlock,
    range: Range<usize>,
) -> bool {
    if range.is_empty() || range.end > table.rows.len() {
        return false;
    }
    let (_, placements, _) = table.resolve_grid();
    let crosses_boundary = placements.iter().any(|cell| {
        let cell_end = cell.row_index + cell.rowspan;
        (cell.row_index < range.start && cell_end > range.start)
            || (cell.row_index >= range.start && cell.row_index < range.end && cell_end > range.end)
    });
    if crosses_boundary {
        return false;
    }
    let Some(source_rows) = table.rows.get(range.clone()) else {
        return false;
    };
    let duplicated: Vec<TableRow> = source_rows
        .iter()
        .map(|row| TableRow {
            is_header: row.is_header,
            cells: row
                .cells
                .iter()
                .map(|cell| clone_cell_with_fresh_ids(document, cell))
                .collect(),
        })
        .collect();
    table.rows.splice(range.end..range.end, duplicated);
    true
}

pub(super) fn duplicate_columns(
    document: &mut Document,
    table: &mut TableBlock,
    range: Range<usize>,
) -> bool {
    let (width, placements, _) = table.resolve_grid();
    if range.is_empty() || range.end > width {
        return false;
    }
    let crosses_boundary = placements.iter().any(|cell| {
        let cell_end = cell.visual_col + cell.colspan;
        (cell.visual_col < range.start && cell_end > range.start)
            || (cell.visual_col >= range.start
                && cell.visual_col < range.end
                && cell_end > range.end)
    });
    if crosses_boundary {
        return false;
    }
    for row_index in 0..table.rows.len() {
        let insert_at = placements
            .iter()
            .filter(|cell| cell.row_index == row_index && cell.visual_col < range.end)
            .count();
        let source_indices: Vec<usize> = placements
            .iter()
            .filter(|cell| cell.row_index == row_index && range.contains(&cell.visual_col))
            .map(|cell| cell.cell_index)
            .collect();
        let duplicated_cells: Vec<TableCell> = source_indices
            .into_iter()
            .filter_map(|cell_index| {
                table
                    .rows
                    .get(row_index)
                    .and_then(|row| row.cells.get(cell_index))
            })
            .cloned()
            .collect::<Vec<_>>()
            .iter()
            .map(|cell| clone_cell_with_fresh_ids(document, cell))
            .collect();
        if let Some(row) = table.rows.get_mut(row_index) {
            let clamped = insert_at.min(row.cells.len());
            row.cells.splice(clamped..clamped, duplicated_cells);
        }
    }
    let count = range.len();
    table.columns.resize(width, ColumnSpec::Auto);
    let duplicated_specs = table
        .columns
        .get(range.clone())
        .map(ToOwned::to_owned)
        .unwrap_or_default();
    table.columns.splice(range.end..range.end, duplicated_specs);
    let mut next_kinds = std::collections::BTreeMap::new();
    for (column, kind) in std::mem::take(&mut table.column_kinds) {
        if column < range.start {
            next_kinds.insert(column, kind);
        } else if range.contains(&column) {
            next_kinds.insert(column, kind);
            next_kinds.insert(column + count, kind);
        } else {
            next_kinds.insert(column + count, kind);
        }
    }
    table.column_kinds = next_kinds;
    true
}

pub(super) fn replace_cell(
    document: &mut Document,
    cell: &mut TableCell,
    mut blocks: Vec<BlockNode>,
) {
    let old_first = cell.blocks.first();
    if blocks.is_empty() {
        blocks.push(BlockNode::new(
            old_first.map_or_else(|| document.alloc_block_id(), |block| block.id),
            BlockKind::paragraph(InlineContent::empty()),
            old_first.map_or_else(BlockStyle::default, |block| block.style.clone()),
        ));
    }
    if let Some(old) = old_first
        && let Some(first) = blocks.first_mut()
        && first.kind.inline_content().is_some()
    {
        first.id = old.id;
        first.version = old.version;
        first.bump_version();
    }
    cell.blocks = blocks;
}

pub(super) fn tsv_table(text: &str) -> ClipboardTable {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    ClipboardTable {
        column_kinds: Default::default(),
        rows: normalized
            .strip_suffix('\n')
            .unwrap_or(&normalized)
            .split('\n')
            .map(|line| ClipboardTableRow {
                is_header: false,
                cells: line
                    .split('\t')
                    .map(|value| ClipboardTableCell {
                        rowspan: 1,
                        colspan: 1,
                        blocks: vec![ClipboardBlock::Paragraph {
                            content: InlineContent::plain(value),
                            align: TextAlign::Left,
                        }],
                    })
                    .collect(),
            })
            .collect(),
    }
}

pub(super) fn paste_cells(
    document: &mut Document,
    destination: &mut TableBlock,
    start: (usize, usize),
    source: &ClipboardTable,
) -> bool {
    let fragment = ClipboardFragment::from_blocks(vec![ClipboardBlock::Table(source.clone())]);
    let Some(BlockKind::Grid { table: source, .. }) = fragment
        .to_block_nodes(document)
        .pop()
        .map(|node| node.kind)
    else {
        return false;
    };
    let (width, source_cells, source_grid) = source.resolve_grid();
    let (destination_width, destination_cells, destination_grid) = destination.resolve_grid();
    if source_grid.is_empty()
        || source_grid.iter().flatten().any(Option::is_none)
        || start.0.saturating_add(source_grid.len()) > destination_grid.len()
        || start.1.saturating_add(width) > destination_width
    {
        return false;
    }
    let mut targets = Vec::with_capacity(source_cells.len());
    for cell in &source_cells {
        let row = start.0 + cell.row_index;
        let col = start.1 + cell.visual_col;
        let Some(target) =
            destination_grid[row][col].and_then(|index| destination_cells.get(index))
        else {
            return false;
        };
        if (
            target.row_index,
            target.visual_col,
            target.rowspan,
            target.colspan,
        ) != (row, col, cell.rowspan, cell.colspan)
        {
            return false;
        }
        targets.push((target.row_index, target.cell_index));
    }
    let mut source_rows = source.rows;
    for (cell, (row, col)) in source_cells.into_iter().zip(targets) {
        let blocks = std::mem::take(&mut source_rows[cell.row_index].cells[cell.cell_index].blocks);
        replace_cell(document, &mut destination.rows[row].cells[col], blocks);
    }
    true
}
