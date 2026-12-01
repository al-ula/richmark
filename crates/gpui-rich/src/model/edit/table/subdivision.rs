use super::*;

pub(super) fn subdivide(
    document: &mut Document,
    table: &mut TableBlock,
    origins: (usize, usize),
    rows: usize,
    columns: usize,
) -> bool {
    if rows == 0 || columns == 0 || rows > 64 || columns > 64 || (rows, columns) == (1, 1) {
        return false;
    }
    let (width, placements, grid) = table.resolve_grid();
    let Some(target) = grid
        .get(origins.0)
        .and_then(|line| line.get(origins.1))
        .and_then(|slot| *slot)
        .and_then(|index| placements.get(index))
        .copied()
    else {
        return false;
    };
    let row_break = target.row_index + target.rowspan;
    let column_break = target.visual_col + target.colspan;
    let extra_rows = rows.saturating_sub(target.rowspan);
    let extra_columns = columns.saturating_sub(target.colspan);
    let map_row = |index| index + if index >= row_break { extra_rows } else { 0 };
    let map_column = |index| {
        index
            + if index >= column_break {
                extra_columns
            } else {
                0
            }
    };
    let mut entries: Vec<Vec<(usize, TableCell)>> = (0..table.rows.len() + extra_rows)
        .map(|_| Vec::new())
        .collect();
    let mut headers = vec![false; entries.len()];
    for (index, row) in table.rows.iter().enumerate() {
        headers[map_row(index)..map_row(index + 1)].fill(row.is_header);
    }
    if placements.iter().any(|cell| {
        map_row(cell.row_index + cell.rowspan) - map_row(cell.row_index) > u16::MAX as usize
            || map_column(cell.visual_col + cell.colspan) - map_column(cell.visual_col)
                > u16::MAX as usize
    }) {
        return false;
    }
    let mut originals: Vec<_> = std::mem::take(&mut table.rows)
        .into_iter()
        .map(|row| row.cells.into_iter().map(Some).collect::<Vec<_>>())
        .collect();
    for placement in placements {
        let Some(mut cell) = originals[placement.row_index][placement.cell_index].take() else {
            continue;
        };
        let row = map_row(placement.row_index);
        let column = map_column(placement.visual_col);
        let row_span = map_row(placement.row_index + placement.rowspan) - row;
        let column_span = map_column(placement.visual_col + placement.colspan) - column;
        if placement != target {
            cell.rowspan = row_span as u16;
            cell.colspan = column_span as u16;
            entries[row].push((column, cell));
            continue;
        }
        let padding_pt = cell.padding_pt;
        let background = cell.background;
        let valign = cell.valign;
        cell.rowspan = (row_span / rows) as u16;
        cell.colspan = (column_span / columns) as u16;
        entries[row].push((column, cell));
        for r in 0..rows {
            for c in 0..columns {
                if r == 0 && c == 0 {
                    continue;
                }
                let block = BlockNode::new(
                    document.alloc_block_id(),
                    BlockKind::paragraph(InlineContent::empty()),
                    BlockStyle::default(),
                );
                entries[row + r * row_span / rows].push((
                    column + c * column_span / columns,
                    TableCell {
                        id: document.alloc_block_id(),
                        rowspan: (((r + 1) * row_span / rows) - (r * row_span / rows)) as u16,
                        colspan: (((c + 1) * column_span / columns) - (c * column_span / columns))
                            as u16,
                        padding_pt,
                        background,
                        valign,
                        blocks: vec![block],
                    },
                ));
            }
        }
    }
    table.rows = entries
        .into_iter()
        .zip(headers)
        .map(|(mut entries, is_header)| {
            entries.sort_unstable_by_key(|entry| entry.0);
            TableRow {
                is_header,
                cells: entries.into_iter().map(|(_, cell)| cell).collect(),
            }
        })
        .collect();
    if extra_columns > 0 {
        table.columns.resize(width, ColumnSpec::Auto);
        let fraction = (extra_columns + 1) as f32;
        let shared = match table.columns[column_break - 1] {
            ColumnSpec::FixedPt(width) => ColumnSpec::FixedPt(width / fraction),
            ColumnSpec::Ratio(weight) => ColumnSpec::Ratio(weight / fraction),
            ColumnSpec::Auto => ColumnSpec::Auto,
        };
        table.columns.splice(
            column_break - 1..column_break,
            std::iter::repeat_n(shared, extra_columns + 1),
        );
        let split_kind = table.column_kinds.get(&(column_break - 1)).copied();
        table.column_kinds = std::mem::take(&mut table.column_kinds)
            .into_iter()
            .map(|(column, kind)| {
                (
                    column
                        + if column >= column_break {
                            extra_columns
                        } else {
                            0
                        },
                    kind,
                )
            })
            .collect();
        if let Some(kind) = split_kind {
            table
                .column_kinds
                .extend((column_break..column_break + extra_columns).map(|column| (column, kind)));
        }
    }
    true
}
