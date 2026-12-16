use super::*;

impl Document {
    /// Builds a span-aware transaction deleting visual columns in `col_range` from `table_id`.
    /// When all columns are deleted, converts the table block into an empty paragraph.
    pub fn build_delete_table_column_transaction(
        &mut self,
        table_id: BlockId,
        col_range: Range<usize>,
        selection_before: Option<DocumentSelection>,
    ) -> Option<Transaction> {
        let BlockKind::Grid {
            kind: grid_kind,
            data: grid_data,
            table,
        } = self.find_block(table_id)?.kind.clone()
        else {
            return None;
        };
        let (col_count, placements, _) = table.resolve_grid();
        let start_col = col_range.start.min(col_count);
        let end_col = col_range.end.min(col_count).max(start_col);
        if start_col >= end_col {
            return None;
        }
        if start_col == 0 && end_col >= col_count {
            let next_pos = self.doc_pos_for_block(table_id, 0);
            return Some(
                Transaction::new(vec![Step::SetBlockKind {
                    block_id: table_id,
                    kind: BlockKind::paragraph(InlineContent::empty()),
                }])
                .with_selections(
                    selection_before,
                    next_pos.map(|pos| DocumentSelection::caret(pos, Affinity::Downstream)),
                ),
            );
        }

        let mut next_table = table;
        while next_table.columns.len() < col_count {
            next_table.columns.push(ColumnSpec::Auto);
        }
        next_table.columns.drain(start_col..end_col);
        next_table.column_kinds = std::mem::take(&mut next_table.column_kinds)
            .into_iter()
            .filter_map(|(column, kind)| {
                if column < start_col {
                    Some((column, kind))
                } else if column >= end_col {
                    Some((column - (end_col - start_col), kind))
                } else {
                    None
                }
            })
            .collect();

        let mut placement_cursor = 0usize;
        for row_idx in 0..next_table.rows.len() {
            while placement_cursor < placements.len()
                && placements[placement_cursor].row_index < row_idx
            {
                placement_cursor += 1;
            }
            let row_start = placement_cursor;
            while placement_cursor < placements.len()
                && placements[placement_cursor].row_index == row_idx
            {
                placement_cursor += 1;
            }
            let row_placements = &placements[row_start..placement_cursor];
            let old_cells = std::mem::take(&mut next_table.rows[row_idx].cells);
            let mut new_cells = Vec::with_capacity(old_cells.len());
            for (placement, mut cell) in row_placements.iter().zip(old_cells) {
                let cell_start = placement.visual_col;
                let cell_end = placement.visual_col + placement.colspan;
                let overlap_start = cell_start.max(start_col);
                let overlap_end = cell_end.min(end_col);
                if overlap_start < overlap_end {
                    let removed = overlap_end - overlap_start;
                    if removed >= placement.colspan {
                        continue;
                    }
                    cell.colspan = (placement.colspan - removed).max(1) as u16;
                }
                new_cells.push(cell);
            }
            next_table.rows[row_idx].cells = new_cells;
        }

        let focus_target = next_table.rows.iter().enumerate().find_map(|(r, row)| {
            let cell = row.cells.first()?;
            let para = cell.blocks.first()?;
            Some((r, 0usize, para.id))
        });
        let selection_after = focus_target
            .and_then(|(row_idx, cell_idx, para_id)| {
                self.table_cell_doc_pos(table_id, row_idx, cell_idx, para_id, 0)
            })
            .map(|pos| DocumentSelection::caret(pos, Affinity::Downstream));

        Some(
            Transaction::new(vec![Step::SetBlockKind {
                block_id: table_id,
                kind: BlockKind::raw_grid(grid_kind, grid_data, next_table),
            }])
            .with_selections(selection_before, selection_after),
        )
    }

    /// Builds a transaction merging all cells covering the rectangular visual range
    /// defined by `anchor_visual` `(row, col)` and `focus_visual` `(row, col)`.
    pub fn build_merge_table_cells_transaction(
        &mut self,
        table_id: BlockId,
        anchor_visual: (usize, usize),
        focus_visual: (usize, usize),
        selection_before: Option<DocumentSelection>,
    ) -> Option<Transaction> {
        let BlockKind::Grid {
            kind: grid_kind,
            data: grid_data,
            table,
        } = self.find_block(table_id)?.kind.clone()
        else {
            return None;
        };
        let row_count = table.rows.len();
        let (col_count, placements, occupancy) = table.resolve_grid();
        if row_count == 0 || col_count == 0 {
            return None;
        }

        let mut r_min = anchor_visual.0.min(focus_visual.0).min(row_count - 1);
        let mut r_max = anchor_visual.0.max(focus_visual.0).min(row_count - 1);
        let mut c_min = anchor_visual.1.min(focus_visual.1).min(col_count - 1);
        let mut c_max = anchor_visual.1.max(focus_visual.1).min(col_count - 1);

        // Expand selection rectangle until it fully encloses every intersecting spanned cell.
        loop {
            let mut next_r_min = r_min;
            let mut next_r_max = r_max;
            let mut next_c_min = c_min;
            let mut next_c_max = c_max;
            for row_slots in occupancy.iter().take(r_max + 1).skip(r_min) {
                for slot in row_slots.iter().take(c_max + 1).skip(c_min) {
                    if let Some(idx) = *slot {
                        let placement = placements[idx];
                        let p_r_end = (placement.row_index + placement.rowspan).saturating_sub(1);
                        let p_c_end = (placement.visual_col + placement.colspan).saturating_sub(1);
                        next_r_min = next_r_min.min(placement.row_index);
                        next_r_max = next_r_max.max(p_r_end);
                        next_c_min = next_c_min.min(placement.visual_col);
                        next_c_max = next_c_max.max(p_c_end);
                    }
                }
            }
            if (next_r_min, next_r_max, next_c_min, next_c_max) == (r_min, r_max, c_min, c_max) {
                break;
            }
            r_min = next_r_min;
            r_max = next_r_max;
            c_min = next_c_min;
            c_max = next_c_max;
        }

        let mut covered_indices: Vec<usize> = Vec::new();
        for row_slots in occupancy.iter().take(r_max + 1).skip(r_min) {
            for slot in row_slots.iter().take(c_max + 1).skip(c_min) {
                if let Some(idx) = *slot
                    && !covered_indices.contains(&idx)
                {
                    covered_indices.push(idx);
                }
            }
        }
        if covered_indices.len() <= 1 {
            return None;
        }
        covered_indices.sort_by_key(|&idx| (placements[idx].row_index, placements[idx].visual_col));

        let anchor_placement = placements[covered_indices[0]];
        let mut next_table = table;
        let mut absorbed_blocks = Vec::new();
        for &idx in covered_indices.iter().skip(1) {
            let placement = placements[idx];
            if let Some(cell) = next_table
                .rows
                .get(placement.row_index)
                .and_then(|row| row.cells.get(placement.cell_index))
            {
                for block in &cell.blocks {
                    let is_empty_para = block.kind.is_paragraph()
                        && block
                            .kind
                            .inline_content()
                            .is_some_and(InlineContent::is_empty);
                    if !is_empty_para {
                        absorbed_blocks.push(block.clone());
                    }
                }
            }
        }

        let anchor_para_id = if let Some(anchor_cell) = next_table
            .rows
            .get_mut(anchor_placement.row_index)
            .and_then(|row| row.cells.get_mut(anchor_placement.cell_index))
        {
            anchor_cell.colspan = (c_max - c_min + 1) as u16;
            anchor_cell.rowspan = (r_max - r_min + 1) as u16;
            if !absorbed_blocks.is_empty() {
                if anchor_cell.blocks.len() == 1
                    && anchor_cell.blocks[0].kind.is_paragraph()
                    && anchor_cell.blocks[0]
                        .kind
                        .inline_content()
                        .is_some_and(InlineContent::is_empty)
                {
                    anchor_cell.blocks = absorbed_blocks;
                } else {
                    anchor_cell.blocks.extend(absorbed_blocks);
                }
            }
            anchor_cell.blocks.first().map(|block| block.id)
        } else {
            None
        };

        // Remove absorbed secondary cells in reverse `(row_index, cell_index)` order.
        let mut removals: Vec<(usize, usize)> = covered_indices
            .iter()
            .skip(1)
            .map(|&idx| (placements[idx].row_index, placements[idx].cell_index))
            .collect();
        removals.sort_unstable();
        for (row_idx, cell_idx) in removals.into_iter().rev() {
            if let Some(row) = next_table.rows.get_mut(row_idx)
                && cell_idx < row.cells.len()
            {
                row.cells.remove(cell_idx);
            }
        }

        let selection_after = anchor_para_id
            .and_then(|para_id| {
                self.table_cell_doc_pos(
                    table_id,
                    anchor_placement.row_index,
                    anchor_placement.cell_index,
                    para_id,
                    0,
                )
            })
            .map(|pos| DocumentSelection::caret(pos, Affinity::Downstream));

        Some(
            Transaction::new(vec![Step::SetBlockKind {
                block_id: table_id,
                kind: BlockKind::raw_grid(grid_kind, grid_data, next_table),
            }])
            .with_selections(selection_before, selection_after),
        )
    }

    /// Builds a transaction splitting a merged cell (`colspan > 1` or `rowspan > 1`) at
    /// stored `(row_index, cell_index)` back into 1×1 cells.
    pub fn build_split_table_cell_transaction(
        &mut self,
        table_id: BlockId,
        row_index: usize,
        cell_index: usize,
        selection_before: Option<DocumentSelection>,
    ) -> Option<Transaction> {
        let BlockKind::Grid {
            kind: grid_kind,
            data: grid_data,
            table,
        } = self.find_block(table_id)?.kind.clone()
        else {
            return None;
        };
        let (_, placements, _) = table.resolve_grid();
        let target = placements.iter().copied().find(|placement| {
            placement.row_index == row_index && placement.cell_index == cell_index
        })?;
        if target.colspan <= 1 && target.rowspan <= 1 {
            return None;
        }

        let mut next_table = table;
        let anchor_para_id = next_table
            .rows
            .get_mut(target.row_index)
            .and_then(|row| row.cells.get_mut(target.cell_index))
            .and_then(|cell| {
                cell.colspan = 1;
                cell.rowspan = 1;
                cell.blocks.first().map(|block| block.id)
            });

        for r in target.row_index..(target.row_index + target.rowspan) {
            let start_c = if r == target.row_index {
                target.visual_col + 1
            } else {
                target.visual_col
            };
            let end_c = target.visual_col + target.colspan;
            if start_c >= end_c {
                continue;
            }
            let mut insert_idx = placements
                .iter()
                .filter(|placement| placement.row_index == r && placement.visual_col < start_c)
                .count();
            for _ in start_c..end_c {
                let cell_id = self.alloc_block_id();
                let para_id = self.alloc_block_id();
                if let Some(row) = next_table.rows.get_mut(r) {
                    let clamped = insert_idx.min(row.cells.len());
                    row.cells.insert(
                        clamped,
                        TableCell::simple(
                            cell_id,
                            vec![BlockNode::new(
                                para_id,
                                BlockKind::paragraph(InlineContent::empty()),
                                BlockStyle::default(),
                            )],
                        ),
                    );
                    insert_idx += 1;
                }
            }
        }

        let selection_after = anchor_para_id
            .and_then(|para_id| {
                self.table_cell_doc_pos(table_id, target.row_index, target.cell_index, para_id, 0)
            })
            .map(|pos| DocumentSelection::caret(pos, Affinity::Downstream));

        Some(
            Transaction::new(vec![Step::SetBlockKind {
                block_id: table_id,
                kind: BlockKind::raw_grid(grid_kind, grid_data, next_table),
            }])
            .with_selections(selection_before, selection_after),
        )
    }

    /// Result of stepping horizontally across cells in a table with Tab / Shift+Tab.
    /// Returns `Some(TableCellStep::MoveTo(pos))` for an adjacent cell, `Some(TableCellStep::AtBoundary)`
    /// when stepping past the first or final cell, or `None` when not inside a valid table cell.
    pub fn next_table_cell_pos(
        &self,
        table_id: BlockId,
        current_row: usize,
        current_cell_index: usize,
        forward: bool,
    ) -> Option<TableCellStep> {
        let table = self.find_block(table_id)?.kind.table_block()?;
        let mut cell_order: Vec<(usize, usize, BlockId)> = Vec::new();
        for (row_idx, row) in table.rows.iter().enumerate() {
            for (cell_idx, cell) in row.cells.iter().enumerate() {
                if let Some(first_block) = cell.blocks.first() {
                    cell_order.push((row_idx, cell_idx, first_block.id));
                }
            }
        }
        let current_pos = cell_order
            .iter()
            .position(|&(r, c, _)| r == current_row && c == current_cell_index)?;

        let target_index = if forward {
            if current_pos + 1 >= cell_order.len() {
                return Some(TableCellStep::AtBoundary);
            }
            current_pos + 1
        } else {
            let Some(prev) = current_pos.checked_sub(1) else {
                return Some(TableCellStep::AtBoundary);
            };
            prev
        };

        let (_, _, block_id) = cell_order[target_index];
        self.doc_pos_for_block(block_id, 0)
            .map(TableCellStep::MoveTo)
    }

    pub(crate) fn table_cell_doc_pos(
        &self,
        table_id: BlockId,
        row_index: usize,
        cell_index: usize,
        para_id: BlockId,
        offset: usize,
    ) -> Option<DocPos> {
        let mut path = self.path_for_block(table_id)?;
        path.pop();
        path.push(PathSegment::TableCell {
            table_id,
            row: row_index,
            col: cell_index,
        });
        path.push(PathSegment::Block(para_id));
        Some(DocPos { path, offset })
    }

    pub(super) fn bump_ancestors_of_block(
        &mut self,
        block_id: BlockId,
        change_set: &mut ChangeSet,
    ) {
        if let Some((target, _)) = self.locate_block(block_id) {
            self.bump_ancestors_of_target(target, change_set);
        }
    }

    pub(super) fn bump_ancestors_of_target(
        &mut self,
        target: ContainerTarget,
        change_set: &mut ChangeSet,
    ) {
        let mut current = target;
        while let Some(parent_id) = match current {
            ContainerTarget::Root => None,
            ContainerTarget::Container(container_id) => Some(container_id),
            ContainerTarget::TableCell { table_id, .. } => Some(table_id),
        } {
            if let Some(parent_block) = self.find_block_mut(parent_id) {
                parent_block.bump_version();
            }
            change_set.mark_dirty(parent_id);
            match self.locate_block(parent_id) {
                Some((parent_target, _)) => current = parent_target,
                None => break,
            }
        }
    }
}

pub(super) fn collect_editable_slots(
    kind: &BlockKind,
    id: BlockId,
    parents: &mut HashSet<BlockId>,
    slots: &mut HashSet<BlockId>,
) {
    if let Some(children) = kind.children() {
        if kind.editable_slots().is_some() {
            parents.insert(id);
            slots.extend(children.iter().map(|block| block.id));
            return;
        }
        for block in children {
            collect_editable_slots(&block.kind, block.id, parents, slots);
        }
    } else if let Some(table) = kind.table_block() {
        for block in table
            .rows
            .iter()
            .flat_map(|row| &row.cells)
            .flat_map(|cell| &cell.blocks)
        {
            collect_editable_slots(&block.kind, block.id, parents, slots);
        }
    }
}

pub(super) fn default_blockquote_style() -> BlockStyle {
    BlockStyle {
        indent_start_pt: 16.0,
        space_before_pt: Some(6.0),
        space_after_pt: Some(10.0),
        ..BlockStyle::default()
    }
}

pub(super) fn default_horizontal_rule_style() -> BlockStyle {
    BlockStyle {
        space_before_pt: Some(10.0),
        space_after_pt: Some(10.0),
        ..BlockStyle::default()
    }
}

pub(super) fn contains_block_id(node: &BlockNode, target_id: BlockId) -> bool {
    if node.id == target_id {
        return true;
    }
    match &node.kind {
        BlockKind::Container { children, .. } => children
            .iter()
            .any(|child| contains_block_id(child, target_id)),
        BlockKind::Grid { table, .. } => table.rows.iter().any(|row| {
            row.cells.iter().any(|cell| {
                cell.blocks
                    .iter()
                    .any(|child| contains_block_id(child, target_id))
            })
        }),
        BlockKind::Text { .. } | BlockKind::Leaf { .. } => false,
    }
}

pub(super) fn remove_path_segment_from_pos(mut pos: DocPos, removed_id: BlockId) -> DocPos {
    pos.path
        .retain(|segment| *segment != PathSegment::Block(removed_id));
    pos
}
