use super::*;

impl Document {
    /// Builds a [`DocumentSelection::TableCells`] covering the half-open row range `start..end`.
    pub fn select_table_rows(
        &self,
        table_id: BlockId,
        start: usize,
        end: usize,
    ) -> Option<DocumentSelection> {
        let table = self.find_block(table_id)?.kind.table_block()?;
        let row_count = table.rows.len();
        let col_count = table.grid_col_count();
        if start >= end || end > row_count || col_count == 0 {
            return None;
        }
        Some(DocumentSelection::TableCells {
            table_id,
            anchor_cell: (start, 0),
            focus_cell: (end - 1, col_count - 1),
        })
    }

    /// Builds a [`DocumentSelection::TableCells`] covering the half-open visual column range `start..end`.
    pub fn select_table_columns(
        &self,
        table_id: BlockId,
        start: usize,
        end: usize,
    ) -> Option<DocumentSelection> {
        let table = self.find_block(table_id)?.kind.table_block()?;
        let row_count = table.rows.len();
        let col_count = table.grid_col_count();
        if start >= end || end > col_count || row_count == 0 {
            return None;
        }
        Some(DocumentSelection::TableCells {
            table_id,
            anchor_cell: (0, start),
            focus_cell: (row_count - 1, end - 1),
        })
    }

    /// Resolves a non-mutating [`GridCommand`] selection update (`SelectRows` or `SelectColumns`).
    pub fn build_grid_selection(
        &self,
        command: &GridCommand,
        selection: Option<&DocumentSelection>,
    ) -> Option<DocumentSelection> {
        match command {
            GridCommand::SelectRows {
                table_id,
                start,
                end,
            } => {
                let resolved_table_id = resolve_table_id(*table_id, selection)?;
                self.select_table_rows(resolved_table_id, *start, *end)
            }
            GridCommand::SelectColumns {
                table_id,
                start,
                end,
            } => {
                let resolved_table_id = resolve_table_id(*table_id, selection)?;
                self.select_table_columns(resolved_table_id, *start, *end)
            }
            _ => None,
        }
    }

    pub fn build_grid_transaction(
        &mut self,
        command: &GridCommand,
        selection: Option<&DocumentSelection>,
    ) -> Option<Transaction> {
        match command {
            GridCommand::SelectRows { .. } | GridCommand::SelectColumns { .. } => return None,
            GridCommand::InsertRow { target, after } => {
                let table_id = resolve_target_table_id(*target, selection)?;
                let table = self.find_block(table_id)?.kind.table_block()?;
                let range = resolve_row_range(table, table_id, *target, selection)?;
                let target_row = if *after { range.end - 1 } else { range.start };
                let selection_in_table = selection
                    .and_then(table_position)
                    .is_some_and(|(id, _, _)| id == table_id);
                let mut transaction = self.build_insert_table_row_transaction(
                    table_id,
                    target_row,
                    *after,
                    selection.cloned(),
                )?;
                if !selection_in_table {
                    transaction.selection_after = selection.cloned();
                }
                return Some(transaction);
            }
            GridCommand::DeleteRows { target } => {
                let table_id = resolve_target_table_id(*target, selection)?;
                let table = self.find_block(table_id)?.kind.table_block()?;
                let range = resolve_row_range(table, table_id, *target, selection)?;
                let selection_in_table = selection
                    .and_then(table_position)
                    .is_some_and(|(id, _, _)| id == table_id);
                let mut transaction =
                    self.build_delete_table_row_transaction(table_id, range, selection.cloned())?;
                if !selection_in_table {
                    transaction.selection_after = selection.cloned();
                }
                return Some(transaction);
            }
            GridCommand::InsertColumn { target, after } => {
                let table_id = resolve_target_table_id(*target, selection)?;
                let table = self.find_block(table_id)?.kind.table_block()?;
                let range = resolve_column_range(table, table_id, *target, selection)?;
                let target_col = if *after { range.end - 1 } else { range.start };
                let selection_in_table = selection
                    .and_then(table_position)
                    .is_some_and(|(id, _, _)| id == table_id);
                let mut transaction = self.build_insert_table_column_transaction(
                    table_id,
                    target_col,
                    *after,
                    selection.cloned(),
                )?;
                if !selection_in_table {
                    transaction.selection_after = selection.cloned();
                }
                return Some(transaction);
            }
            GridCommand::DeleteColumns { target } => {
                let table_id = resolve_target_table_id(*target, selection)?;
                let table = self.find_block(table_id)?.kind.table_block()?;
                let range = resolve_column_range(table, table_id, *target, selection)?;
                let selection_in_table = selection
                    .and_then(table_position)
                    .is_some_and(|(id, _, _)| id == table_id);
                let mut transaction = self.build_delete_table_column_transaction(
                    table_id,
                    range,
                    selection.cloned(),
                )?;
                if !selection_in_table {
                    transaction.selection_after = selection.cloned();
                }
                return Some(transaction);
            }
            GridCommand::DeleteTable { target } => {
                let table_id = resolve_target_table_id(*target, selection)?;
                let index = self.top_level_index(table_id)?;
                let mut steps = vec![Step::RemoveBlock { index }];
                let selection_after = if self.blocks.len() <= 1 {
                    let next_id = self.alloc_block_id();
                    steps.push(Step::InsertBlock {
                        index: 0,
                        block: BlockNode::new(
                            next_id,
                            BlockKind::paragraph(InlineContent::empty()),
                            BlockStyle::default(),
                        ),
                    });
                    Some(DocumentSelection::caret(
                        crate::model::selection::DocPos::top_level(next_id, 0),
                        Affinity::Downstream,
                    ))
                } else {
                    let target_index = index.min(self.blocks.len() - 2);
                    let fallback_id = self
                        .blocks
                        .iter()
                        .enumerate()
                        .filter(|&(block_index, _)| block_index != index)
                        .nth(target_index)
                        .map(|(_, block)| block.id);
                    fallback_id
                        .and_then(|id| self.doc_pos_for_block(id, 0))
                        .map(|pos| DocumentSelection::caret(pos, Affinity::Downstream))
                };
                return Some(
                    Transaction::new(steps).with_selections(selection.cloned(), selection_after),
                );
            }
            _ => {}
        }

        let target_table_id = match command {
            GridCommand::ClearSelection
            | GridCommand::PasteHtml { .. }
            | GridCommand::PasteTsv { .. } => resolve_table_id(None, selection)?,
            GridCommand::ClearCells { target }
            | GridCommand::DuplicateRows { target }
            | GridCommand::DuplicateColumns { target }
            | GridCommand::ToggleHeaderRow { target }
            | GridCommand::SetCellBackground { target, .. }
            | GridCommand::SetCellVAlign { target, .. }
            | GridCommand::SetColumnAlign { target, .. }
            | GridCommand::Subdivide { target, .. } => resolve_target_table_id(*target, selection)?,
            GridCommand::MoveRows { table_id, .. }
            | GridCommand::MoveColumns { table_id, .. }
            | GridCommand::SortRows { table_id, .. }
            | GridCommand::SetColumnKind { table_id, .. } => {
                resolve_table_id(*table_id, selection)?
            }
            GridCommand::InsertRow { .. }
            | GridCommand::DeleteRows { .. }
            | GridCommand::InsertColumn { .. }
            | GridCommand::DeleteColumns { .. }
            | GridCommand::DeleteTable { .. }
            | GridCommand::SelectRows { .. }
            | GridCommand::SelectColumns { .. } => return None,
        };

        self.build_grid_edit_transaction_for_table(
            target_table_id,
            selection,
            |document, table, into| match command {
                GridCommand::ClearSelection => {
                    let Some(selection) = selection else {
                        return false;
                    };
                    clear_cells(document, table, selection)
                }
                GridCommand::ClearCells { target } => {
                    let Some((rows, cols)) =
                        resolve_cell_rect(table, target_table_id, *target, selection)
                    else {
                        return false;
                    };
                    clear_cell_rect(document, table, rows, cols)
                }
                GridCommand::PasteTsv { text } => {
                    let Some(into) = into else {
                        return false;
                    };
                    paste_cells(document, table, into, &tsv_table(text))
                }
                GridCommand::PasteHtml { html } => {
                    let Some(into) = into else {
                        return false;
                    };
                    let fragment = ClipboardFragment::from_html(html);
                    if let [ClipboardBlock::Table(source)] = fragment.blocks.as_slice() {
                        paste_cells(document, table, into, source)
                    } else {
                        false
                    }
                }
                GridCommand::DuplicateRows { target } => {
                    let Some(range) = resolve_row_range(table, target_table_id, *target, selection)
                    else {
                        return false;
                    };
                    duplicate_rows(document, table, range)
                }
                GridCommand::DuplicateColumns { target } => {
                    let Some(range) =
                        resolve_column_range(table, target_table_id, *target, selection)
                    else {
                        return false;
                    };
                    duplicate_columns(document, table, range)
                }
                GridCommand::ToggleHeaderRow { target } => {
                    let Some(range) = resolve_row_range(table, target_table_id, *target, selection)
                    else {
                        return false;
                    };
                    toggle_header_rows(table, range)
                }
                GridCommand::SetCellBackground { target, background } => {
                    let Some((rows, cols)) =
                        resolve_cell_rect(table, target_table_id, *target, selection)
                    else {
                        return false;
                    };
                    set_cell_background(table, rows, cols, *background)
                }
                GridCommand::SetCellVAlign { target, valign } => {
                    let Some((rows, cols)) =
                        resolve_cell_rect(table, target_table_id, *target, selection)
                    else {
                        return false;
                    };
                    set_cell_valign(table, rows, cols, *valign)
                }
                GridCommand::SetColumnAlign { target, align } => {
                    let Some(cols) =
                        resolve_column_range(table, target_table_id, *target, selection)
                    else {
                        return false;
                    };
                    let (_, placements, _) = table.resolve_grid();
                    let mut changed = false;
                    for placement in placements {
                        let col_end = placement.visual_col + placement.colspan;
                        if placement.visual_col < cols.end
                            && col_end > cols.start
                            && let Some(cell) = table
                                .rows
                                .get_mut(placement.row_index)
                                .and_then(|row| row.cells.get_mut(placement.cell_index))
                        {
                            for block in &mut cell.blocks {
                                if block.style.align != Some(*align) {
                                    block.style.align = Some(*align);
                                    changed = true;
                                }
                            }
                        }
                    }
                    changed
                }
                GridCommand::MoveRows { start, end, to, .. } => move_rows(table, *start..*end, *to),
                GridCommand::MoveColumns { start, end, to, .. } => {
                    move_columns(table, *start..*end, *to)
                }
                GridCommand::SortRows {
                    start,
                    end,
                    column,
                    descending,
                    ..
                } => sort_rows(table, *start..*end, *column, *descending),
                GridCommand::SetColumnKind { column, kind, .. } => {
                    if *column >= table.grid_col_count()
                        || table.column_kinds.get(column).copied() == *kind
                    {
                        return false;
                    }
                    match kind {
                        Some(kind) => {
                            table.column_kinds.insert(*column, *kind);
                        }
                        None => {
                            table.column_kinds.remove(column);
                        }
                    }
                    true
                }
                GridCommand::Subdivide {
                    target,
                    rows,
                    columns,
                } => {
                    let Some(origin) =
                        resolve_single_visual_cell(table, target_table_id, *target, selection)
                    else {
                        return false;
                    };
                    subdivide(document, table, origin, *rows, *columns)
                }
                GridCommand::InsertRow { .. }
                | GridCommand::DeleteRows { .. }
                | GridCommand::InsertColumn { .. }
                | GridCommand::DeleteColumns { .. }
                | GridCommand::DeleteTable { .. }
                | GridCommand::SelectRows { .. }
                | GridCommand::SelectColumns { .. } => false,
            },
        )
    }

    pub fn build_grid_paste_transaction(
        &mut self,
        source: &ClipboardTable,
        selection: &DocumentSelection,
    ) -> Option<Transaction> {
        let (table_id, _, _) = table_position(selection)?;
        self.build_grid_edit_transaction_for_table(
            table_id,
            Some(selection),
            |document, table, into| {
                let Some(into) = into else {
                    return false;
                };
                paste_cells(document, table, into, source)
            },
        )
    }

    pub(super) fn build_grid_edit_transaction_for_table(
        &mut self,
        table_id: BlockId,
        selection: Option<&DocumentSelection>,
        edit: impl FnOnce(&mut Self, &mut TableBlock, Option<(usize, usize)>) -> bool,
    ) -> Option<Transaction> {
        let BlockKind::Grid {
            kind,
            data,
            mut table,
        } = self.find_block(table_id)?.kind.clone()
        else {
            return None;
        };
        let into = selection.and_then(|sel| {
            let (selected_table_id, pos, visual) = table_position(sel)?;
            if selected_table_id != table_id {
                return None;
            }
            if visual {
                Some(pos)
            } else {
                let placement = table.placement_for_stored_cell(pos.0, pos.1)?;
                Some((placement.row_index, placement.visual_col))
            }
        });
        let mut selection_after = selection.cloned();
        if !edit(self, &mut table, into) {
            return None;
        }
        let step = Step::SetBlockKind {
            block_id: table_id,
            kind: BlockKind::raw_grid(kind, data, table),
        };
        if let Some(DocumentSelection::Text {
            anchor,
            focus,
            affinity,
            goal_x,
            stored_marks,
        }) = selection
            && into.is_some()
            && let Step::SetBlockKind {
                kind: BlockKind::Grid { table, .. },
                ..
            } = &step
        {
            let remap = |position: &crate::model::selection::DocPos| {
                let mut path = position.path.clone();
                let leaf = position.leaf_block_id()?;
                for (row, line) in table.rows.iter().enumerate() {
                    for (col, cell) in line.cells.iter().enumerate() {
                        if let Some(length) = text_length(&cell.blocks, leaf) {
                            if let Some(segment) = path.iter_mut().find(|segment| matches!(
                                segment, PathSegment::TableCell { table_id: id, .. } if *id == table_id
                            )) {
                                *segment = PathSegment::TableCell { table_id, row, col };
                            }
                            return Some(crate::model::selection::DocPos {
                                path,
                                offset: position.offset.min(length),
                            });
                        }
                    }
                }
                None
            };
            if let (Some(anchor), Some(focus)) = (remap(anchor), remap(focus)) {
                selection_after = Some(DocumentSelection::Text {
                    anchor,
                    focus,
                    affinity: *affinity,
                    goal_x: *goal_x,
                    stored_marks: stored_marks.clone(),
                });
            } else if let Some(origin) = into
                && let (_, placements, occupancy) = table.resolve_grid()
                && let Some(placement) = occupancy
                    .get(origin.0)
                    .and_then(|slots| slots.get(origin.1))
                    .and_then(|slot| *slot)
                    .and_then(|index| placements.get(index))
                && let Some(first) = table
                    .rows
                    .get(placement.row_index)
                    .and_then(|row| row.cells.get(placement.cell_index))
                    .and_then(|cell| cell.blocks.first())
                && let Some(position) = self.table_cell_doc_pos(
                    table_id,
                    placement.row_index,
                    placement.cell_index,
                    first.id,
                    0,
                )
            {
                selection_after = Some(DocumentSelection::caret(position, Affinity::Downstream));
            }
        }
        Some(Transaction::new(vec![step]).with_selections(selection.cloned(), selection_after))
    }
}
