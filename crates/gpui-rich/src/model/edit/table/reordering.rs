use super::*;

fn permutation(length: usize, range: Range<usize>, to: usize) -> Option<Vec<usize>> {
    if range.is_empty()
        || range.end > length
        || to > length
        || (range.start..=range.end).contains(&to)
    {
        return None;
    }
    let mut order: Vec<_> = (0..length).collect();
    move_range(&mut order, range, to);
    let mut positions = vec![0; length];
    for (index, original) in order.into_iter().enumerate() {
        positions[original] = index;
    }
    Some(positions)
}

fn move_range<T>(items: &mut [T], range: Range<usize>, to: usize) {
    if to < range.start {
        items[to..range.end].rotate_right(range.len());
    } else {
        items[range.start..to].rotate_left(range.len());
    }
}

fn survives_move(positions: &[usize], start: usize, span: usize) -> bool {
    positions[start..start + span]
        .windows(2)
        .all(|pair| pair[0] + 1 == pair[1])
}

pub(super) fn move_rows(table: &mut TableBlock, range: Range<usize>, to: usize) -> bool {
    let Some(positions) = permutation(table.rows.len(), range.clone(), to) else {
        return false;
    };
    if table
        .resolve_grid()
        .1
        .iter()
        .any(|cell| !survives_move(&positions, cell.row_index, cell.rowspan))
    {
        return false;
    }
    move_range(&mut table.rows, range, to);
    true
}

pub(super) fn move_columns(table: &mut TableBlock, range: Range<usize>, to: usize) -> bool {
    let (width, cells, _) = table.resolve_grid();
    let Some(positions) = permutation(width, range.clone(), to) else {
        return false;
    };
    if cells
        .iter()
        .any(|cell| !survives_move(&positions, cell.visual_col, cell.colspan))
    {
        return false;
    }
    let mut by_row = vec![Vec::new(); table.rows.len()];
    for cell in cells {
        by_row[cell.row_index].push(positions[cell.visual_col]);
    }
    for (row, positions) in table.rows.iter_mut().zip(by_row) {
        let mut cells: Vec<_> = positions
            .into_iter()
            .zip(std::mem::take(&mut row.cells))
            .collect();
        cells.sort_unstable_by_key(|(position, _)| *position);
        row.cells = cells.into_iter().map(|(_, cell)| cell).collect();
    }
    table.columns.resize(width, ColumnSpec::Auto);
    move_range(&mut table.columns, range, to);
    table.column_kinds = std::mem::take(&mut table.column_kinds)
        .into_iter()
        .filter_map(|(column, kind)| Some((*positions.get(column)?, kind)))
        .collect();
    true
}

pub(super) fn sort_rows(
    table: &mut TableBlock,
    range: Range<usize>,
    column: usize,
    descending: bool,
) -> bool {
    let (width, placements, grid) = table.resolve_grid();
    if range.is_empty()
        || range.end > table.rows.len()
        || column >= width
        || placements.iter().any(|cell| {
            cell.rowspan > 1
                && cell.row_index < range.end
                && cell.row_index + cell.rowspan > range.start
        })
    {
        return false;
    }
    let mut order: Vec<_> = range
        .filter(|&index| !table.rows[index].is_header)
        .map(|index| {
            let key = grid[index][column]
                .and_then(|slot| placements.get(slot))
                .map(|cell| {
                    table.rows[cell.row_index].cells[cell.cell_index]
                        .blocks
                        .iter()
                        .filter_map(|block| block.kind.inline_content())
                        .map(|inline| inline.text.as_str())
                        .collect::<String>()
                })
                .unwrap_or_default();
            (index, key)
        })
        .collect();
    let destination: Vec<_> = order.iter().map(|(index, _)| *index).collect();
    order.sort_by(|(_, left), (_, right)| {
        if descending {
            right.cmp(left)
        } else {
            left.cmp(right)
        }
    });
    if order
        .iter()
        .map(|(index, _)| *index)
        .eq(destination.iter().copied())
    {
        return false;
    }
    let moved: Vec<_> = order
        .into_iter()
        .map(|(index, _)| std::mem::take(&mut table.rows[index].cells))
        .collect();
    for (index, cells) in destination.into_iter().zip(moved) {
        table.rows[index].cells = cells;
    }
    true
}
