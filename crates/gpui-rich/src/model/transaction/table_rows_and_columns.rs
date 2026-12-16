use super::*;

impl Document {
    pub(super) fn path_for_container_target(
        &self,
        target: ContainerTarget,
    ) -> Option<SmallVec<[PathSegment; 4]>> {
        match target {
            ContainerTarget::Root => Some(SmallVec::new()),
            ContainerTarget::Container(container_id) => self.path_for_block(container_id),
            ContainerTarget::TableCell { table_id, row, col } => {
                let mut path = self.path_for_block(table_id)?;
                path.pop();
                path.push(PathSegment::TableCell { table_id, row, col });
                Some(path)
            }
        }
    }

    pub(super) fn doc_pos_for_container_child(
        &self,
        target: ContainerTarget,
        block_id: BlockId,
        offset: usize,
    ) -> Option<DocPos> {
        let mut path = self.path_for_container_target(target)?;
        path.push(PathSegment::Block(block_id));
        Some(DocPos { path, offset })
    }

    pub(super) fn enclosing_blockquote_id(&self, block_id: BlockId) -> Option<BlockId> {
        let path = self.path_for_block(block_id)?;
        path.iter()
            .rev()
            .skip(1)
            .find_map(|segment| match *segment {
                PathSegment::Block(id) => self
                    .find_block(id)
                    .filter(|block| block.kind.semantic_kind() == block_kinds::BLOCKQUOTE)
                    .map(|_| id),
                PathSegment::TableCell { .. } => None,
            })
    }

    pub(super) fn first_text_pos_in_node(&self, node: &BlockNode) -> Option<DocPos> {
        match &node.kind {
            BlockKind::Text { .. } => self.doc_pos_for_block(node.id, 0),
            BlockKind::Container { children, .. } => children
                .iter()
                .find_map(|child| self.first_text_pos_in_node(child)),
            BlockKind::Grid { table, .. } => table.rows.iter().find_map(|row| {
                row.cells.iter().find_map(|cell| {
                    cell.blocks
                        .iter()
                        .find_map(|child| self.first_text_pos_in_node(child))
                })
            }),
            BlockKind::Leaf { .. } => None,
        }
    }

    pub(super) fn last_text_pos_in_node(&self, node: &BlockNode) -> Option<DocPos> {
        match &node.kind {
            BlockKind::Text { content, .. } => self.doc_pos_for_block(node.id, content.len()),
            BlockKind::Container { children, .. } => children
                .iter()
                .rev()
                .find_map(|child| self.last_text_pos_in_node(child)),
            BlockKind::Grid { table, .. } => table.rows.iter().rev().find_map(|row| {
                row.cells.iter().rev().find_map(|cell| {
                    cell.blocks
                        .iter()
                        .rev()
                        .find_map(|child| self.last_text_pos_in_node(child))
                })
            }),
            BlockKind::Leaf { .. } => None,
        }
    }

    /// Builds a transaction converting `block_id` to `new_kind` and `new_style`.
    pub fn build_convert_block_transaction(
        &self,
        block_id: BlockId,
        new_kind: BlockKind,
        new_style: BlockStyle,
        selection_before: Option<DocumentSelection>,
        selection_after: Option<DocumentSelection>,
    ) -> Option<Transaction> {
        let _ = self.find_block(block_id)?;
        Some(
            Transaction::new(vec![
                Step::SetBlockKind {
                    block_id,
                    kind: new_kind,
                },
                Step::SetBlockStyle {
                    block_id,
                    style: new_style,
                },
            ])
            .with_selections(selection_before, selection_after),
        )
    }

    /// Builds a transaction updating column width specs for `table_id`.
    pub fn build_set_table_columns_transaction(
        &self,
        table_id: BlockId,
        columns: Vec<ColumnSpec>,
        selection_before: Option<DocumentSelection>,
    ) -> Option<Transaction> {
        let BlockKind::Grid { kind, data, table } = &self.find_block(table_id)?.kind else {
            return None;
        };
        let mut next_table = table.clone();
        next_table.columns = columns;
        Some(
            Transaction::new(vec![Step::SetBlockKind {
                block_id: table_id,
                kind: BlockKind::raw_grid(kind.clone(), data.clone(), next_table),
            }])
            .with_selections(selection_before.clone(), selection_before),
        )
    }

    /// Builds a span-aware transaction inserting a new row above or below `row_index`.
    pub fn build_insert_table_row_transaction(
        &mut self,
        table_id: BlockId,
        row_index: usize,
        after: bool,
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
        if table.rows.is_empty() {
            return None;
        }
        let clamped_row = row_index.min(table.rows.len() - 1);
        let insert_at = if after { clamped_row + 1 } else { clamped_row };
        let (col_count, placements, _) = table.resolve_grid();

        let mut next_table = table;
        let mut covered_columns = vec![false; col_count];
        for placement in &placements {
            if placement.row_index < insert_at
                && placement.row_index + placement.rowspan > insert_at
            {
                if let Some(cell) = next_table
                    .rows
                    .get_mut(placement.row_index)
                    .and_then(|row| row.cells.get_mut(placement.cell_index))
                {
                    cell.rowspan = cell.rowspan.saturating_add(1);
                }
                for col in placement.visual_col..(placement.visual_col + placement.colspan) {
                    if let Some(slot) = covered_columns.get_mut(col) {
                        *slot = true;
                    }
                }
            }
        }

        let mut new_cells = Vec::new();
        let mut first_new_para_id = None;
        for is_covered in covered_columns {
            if is_covered {
                continue;
            }
            let cell_id = self.alloc_block_id();
            let para_id = self.alloc_block_id();
            if first_new_para_id.is_none() {
                first_new_para_id = Some(para_id);
            }
            new_cells.push(TableCell::simple(
                cell_id,
                vec![BlockNode::new(
                    para_id,
                    BlockKind::paragraph(InlineContent::empty()),
                    BlockStyle::default(),
                )],
            ));
        }
        next_table.rows.insert(
            insert_at,
            TableRow {
                is_header: false,
                cells: new_cells,
            },
        );

        let selection_after = first_new_para_id
            .and_then(|para_id| self.table_cell_doc_pos(table_id, insert_at, 0, para_id, 0))
            .map(|pos| DocumentSelection::caret(pos, Affinity::Downstream));

        Some(
            Transaction::new(vec![Step::SetBlockKind {
                block_id: table_id,
                kind: BlockKind::raw_grid(grid_kind, grid_data, next_table),
            }])
            .with_selections(selection_before, selection_after),
        )
    }

    /// Builds a span-aware transaction deleting rows in `row_range` from `table_id`.
    /// When all rows are deleted, converts the table block into an empty paragraph.
    pub fn build_delete_table_row_transaction(
        &mut self,
        table_id: BlockId,
        row_range: Range<usize>,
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
        if row_count == 0 {
            return None;
        }
        let start_row = row_range.start.min(row_count);
        let end_row = row_range.end.min(row_count).max(start_row);
        if start_row >= end_row {
            return None;
        }
        if start_row == 0 && end_row >= row_count {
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

        let (_, placements, _) = table.resolve_grid();
        let mut next_table = table;
        // Collect cells starting in a deleted row that continue below `end_row` so they migrate downward.
        let mut migrated: Vec<(usize, TableCell)> = Vec::new();
        for placement in &placements {
            let span_end = placement.row_index + placement.rowspan;
            if placement.row_index < start_row && span_end > start_row {
                let removed_overlap = span_end.min(end_row) - start_row;
                if let Some(cell) = next_table
                    .rows
                    .get_mut(placement.row_index)
                    .and_then(|row| row.cells.get_mut(placement.cell_index))
                {
                    cell.rowspan = cell.rowspan.saturating_sub(removed_overlap as u16).max(1);
                }
            } else if placement.row_index >= start_row
                && placement.row_index < end_row
                && span_end > end_row
                && let Some(cell) = next_table
                    .rows
                    .get(placement.row_index)
                    .and_then(|row| row.cells.get(placement.cell_index))
            {
                let mut cloned = cell.clone();
                cloned.rowspan = (span_end - end_row).max(1) as u16;
                migrated.push((placement.visual_col, cloned));
            }
        }

        if !migrated.is_empty() && end_row < next_table.rows.len() {
            // Reconstruct `end_row` preserving visual column order with migrated spanning cells.
            let mut surviving_in_end: Vec<(usize, TableCell)> = placements
                .iter()
                .filter(|placement| placement.row_index == end_row)
                .filter_map(|placement| {
                    next_table
                        .rows
                        .get(end_row)
                        .and_then(|row| row.cells.get(placement.cell_index))
                        .cloned()
                        .map(|cell| (placement.visual_col, cell))
                })
                .collect();
            surviving_in_end.extend(migrated);
            surviving_in_end.sort_by_key(|(visual_col, _)| *visual_col);
            if let Some(target_row) = next_table.rows.get_mut(end_row) {
                target_row.cells = surviving_in_end.into_iter().map(|(_, cell)| cell).collect();
            }
        }

        next_table.rows.drain(start_row..end_row);
        let focus_row = start_row.min(next_table.rows.len().saturating_sub(1));
        let focus_para_id = next_table
            .rows
            .get(focus_row)
            .and_then(|row| row.cells.first())
            .and_then(|cell| cell.blocks.first())
            .map(|block| block.id);
        let selection_after = focus_para_id
            .and_then(|para_id| self.table_cell_doc_pos(table_id, focus_row, 0, para_id, 0))
            .map(|pos| DocumentSelection::caret(pos, Affinity::Downstream));

        Some(
            Transaction::new(vec![Step::SetBlockKind {
                block_id: table_id,
                kind: BlockKind::raw_grid(grid_kind, grid_data, next_table),
            }])
            .with_selections(selection_before, selection_after),
        )
    }

    /// Builds a span-aware transaction inserting a new visual column before or after `visual_col`.
    pub fn build_insert_table_column_transaction(
        &mut self,
        table_id: BlockId,
        visual_col: usize,
        after: bool,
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
        let clamped_col = visual_col.min(col_count.saturating_sub(1));
        let insert_at = if after { clamped_col + 1 } else { clamped_col };

        let mut next_table = table;
        while next_table.columns.len() < col_count {
            next_table.columns.push(ColumnSpec::Auto);
        }
        next_table
            .columns
            .insert(insert_at.min(next_table.columns.len()), ColumnSpec::Auto);
        next_table.column_kinds = std::mem::take(&mut next_table.column_kinds)
            .into_iter()
            .map(|(column, kind)| (column + usize::from(column >= insert_at), kind))
            .collect();

        let row_count = next_table.rows.len();
        let mut row_spanning_insert = vec![false; row_count];
        for placement in &placements {
            if placement.visual_col < insert_at
                && placement.visual_col + placement.colspan > insert_at
            {
                if let Some(cell) = next_table
                    .rows
                    .get_mut(placement.row_index)
                    .and_then(|row| row.cells.get_mut(placement.cell_index))
                {
                    cell.colspan = cell.colspan.saturating_add(1);
                }
                for row_idx in placement.row_index..(placement.row_index + placement.rowspan) {
                    if let Some(flag) = row_spanning_insert.get_mut(row_idx) {
                        *flag = true;
                    }
                }
            }
        }

        let mut insert_cell_indices = vec![0usize; row_count];
        for placement in &placements {
            if placement.visual_col < insert_at
                && let Some(count) = insert_cell_indices.get_mut(placement.row_index)
            {
                *count += 1;
            }
        }

        let mut focus_target: Option<(usize, usize, BlockId)> = None;
        for (row_idx, &is_spanned) in row_spanning_insert.iter().enumerate().take(row_count) {
            if is_spanned {
                continue;
            }
            let insert_cell_index = insert_cell_indices[row_idx];
            let cell_id = self.alloc_block_id();
            let para_id = self.alloc_block_id();
            if focus_target.is_none() {
                focus_target = Some((row_idx, insert_cell_index, para_id));
            }
            if let Some(row) = next_table.rows.get_mut(row_idx) {
                let clamped_idx = insert_cell_index.min(row.cells.len());
                row.cells.insert(
                    clamped_idx,
                    TableCell::simple(
                        cell_id,
                        vec![BlockNode::new(
                            para_id,
                            BlockKind::paragraph(InlineContent::empty()),
                            BlockStyle::default(),
                        )],
                    ),
                );
            }
        }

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
}
