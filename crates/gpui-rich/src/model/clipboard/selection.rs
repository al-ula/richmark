use super::*;

impl Document {
    /// Extracts a rich [`ClipboardFragment`] covering `selection`.
    pub fn extract_selection_fragment(
        &self,
        selection: &DocumentSelection,
    ) -> Option<ClipboardFragment> {
        match selection {
            DocumentSelection::TableCells {
                table_id,
                anchor_cell,
                focus_cell,
            } => {
                let table = self.find_block(*table_id)?.kind.table_block()?;
                let (col_count, placements, occupancy) = table.resolve_grid();
                if col_count == 0 || table.rows.is_empty() {
                    return None;
                }
                let mut row_min = anchor_cell.0.min(focus_cell.0).min(table.rows.len() - 1);
                let mut row_max = anchor_cell.0.max(focus_cell.0).min(table.rows.len() - 1);
                let mut col_min = anchor_cell.1.min(focus_cell.1).min(col_count - 1);
                let mut col_max = anchor_cell.1.max(focus_cell.1).min(col_count - 1);
                loop {
                    let (start_row, end_row, start_col, end_col) =
                        (row_min, row_max, col_min, col_max);
                    for occupancy_row in occupancy.get(start_row..=end_row).into_iter().flatten() {
                        for &placement_index in occupancy_row
                            .get(start_col..=end_col)
                            .into_iter()
                            .flatten()
                            .flatten()
                        {
                            let Some(placement) = placements.get(placement_index) else {
                                continue;
                            };
                            row_min = row_min.min(placement.row_index);
                            row_max = row_max.max(placement.row_index + placement.rowspan - 1);
                            col_min = col_min.min(placement.visual_col);
                            col_max = col_max.max(placement.visual_col + placement.colspan - 1);
                        }
                    }
                    if (start_row, end_row, start_col, end_col)
                        == (row_min, row_max, col_min, col_max)
                    {
                        break;
                    }
                }
                let mut rows = Vec::new();
                for (row_index, row) in table
                    .rows
                    .iter()
                    .enumerate()
                    .take(row_max + 1)
                    .skip(row_min)
                {
                    let mut cells = Vec::new();
                    for placement in placements.iter().filter(|placement| {
                        placement.row_index == row_index
                            && placement.visual_col <= col_max
                            && placement.visual_col + placement.colspan > col_min
                    }) {
                        let cell = &row.cells[placement.cell_index];
                        cells.push(ClipboardTableCell {
                            colspan: cell.colspan,
                            rowspan: cell.rowspan,
                            blocks: cell
                                .blocks
                                .iter()
                                .map(block_node_to_clipboard_block)
                                .collect(),
                        });
                    }
                    rows.push(ClipboardTableRow {
                        is_header: row.is_header,
                        cells,
                    });
                }
                Some(ClipboardFragment {
                    blocks: vec![ClipboardBlock::Table(ClipboardTable {
                        rows,
                        column_kinds: table
                            .column_kinds
                            .range(col_min..=col_max)
                            .map(|(&column, &kind)| (column - col_min, kind))
                            .collect(),
                    })],
                    start_open: false,
                    end_open: false,
                })
            }
            DocumentSelection::Text { anchor, focus, .. } => {
                if anchor == focus {
                    return None;
                }
                let anchor_leaf_id = anchor.leaf_block_id()?;
                let focus_leaf_id = focus.leaf_block_id()?;
                let leaves = self.collect_leaf_blocks();
                let anchor_index = leaves.iter().position(|block| block.id == anchor_leaf_id)?;
                let focus_index = leaves.iter().position(|block| block.id == focus_leaf_id)?;

                let ((start_index, start_offset), (end_index, end_offset)) =
                    if (anchor_index, anchor.offset) <= (focus_index, focus.offset) {
                        ((anchor_index, anchor.offset), (focus_index, focus.offset))
                    } else {
                        ((focus_index, focus.offset), (anchor_index, anchor.offset))
                    };
                let anchor_cell_path = anchor.path.iter().rev().find_map(|segment| match segment {
                    crate::model::selection::PathSegment::TableCell { table_id, row, col } => {
                        Some((*table_id, *row, *col))
                    }
                    crate::model::selection::PathSegment::Block(_) => None,
                });
                let focus_cell_path = focus.path.iter().rev().find_map(|segment| match segment {
                    crate::model::selection::PathSegment::TableCell { table_id, row, col } => {
                        Some((*table_id, *row, *col))
                    }
                    crate::model::selection::PathSegment::Block(_) => None,
                });
                let same_table_cell =
                    anchor_cell_path.is_some() && anchor_cell_path == focus_cell_path;
                let crosses_table_cells = anchor_cell_path.is_some()
                    && focus_cell_path.is_some()
                    && anchor_cell_path != focus_cell_path;
                let mut full_structures = Vec::new();
                let mut root_leaf_start = 0usize;
                let copying_slot_text =
                    anchor_leaf_id == focus_leaf_id && self.is_editable_slot(anchor_leaf_id);
                for root in self.blocks.iter().filter(|_| !copying_slot_text) {
                    let leaf_count = block_text_leaf_count(root);
                    let root_leaf_end = root_leaf_start + leaf_count;
                    let covers_start = root_leaf_start > start_index
                        || (root_leaf_start == start_index && start_offset == 0);
                    let covers_end = root_leaf_end <= end_index
                        || (root_leaf_end == end_index + 1
                            && leaves[end_index]
                                .kind
                                .inline_content()
                                .is_some_and(|inline| end_offset >= inline.len()));
                    if leaf_count == 0 {
                        if root_leaf_start > start_index && root_leaf_start <= end_index {
                            full_structures.push((
                                root_leaf_start,
                                root_leaf_end,
                                block_node_to_clipboard_block(root),
                            ));
                        }
                    } else if covers_start
                        && covers_end
                        && (matches!(root.kind, BlockKind::Container { .. })
                            || (!same_table_cell && matches!(root.kind, BlockKind::Grid { .. })))
                    {
                        full_structures.push((
                            root_leaf_start,
                            root_leaf_end,
                            block_node_to_clipboard_block(root),
                        ));
                    } else if leaf_count > 0
                        && root_leaf_start <= end_index
                        && root_leaf_end > start_index
                        && (matches!(root.kind, BlockKind::Container { .. })
                            || (!same_table_cell && matches!(root.kind, BlockKind::Grid { .. })))
                    {
                        let mut cursor = root_leaf_start;
                        if let Some(fragment) = extract_partial_node(
                            root,
                            &mut cursor,
                            start_index,
                            start_offset,
                            end_index,
                            end_offset,
                            crosses_table_cells,
                        ) {
                            full_structures.push((
                                root_leaf_start.max(start_index),
                                root_leaf_end.min(end_index + 1),
                                fragment,
                            ));
                        }
                    }
                    root_leaf_start = root_leaf_end;
                }
                let mut blocks = Vec::new();
                for index in start_index..=end_index {
                    for (_, _, structure) in full_structures
                        .iter()
                        .filter(|(start, _, _)| *start == index)
                    {
                        blocks.push(structure.clone());
                    }
                    if full_structures
                        .iter()
                        .any(|(start, end, _)| index >= *start && index < *end)
                    {
                        continue;
                    }
                    let Some(block) = leaves.get(index) else {
                        continue;
                    };
                    let Some(inline) = block.kind.inline_content() else {
                        continue;
                    };
                    let slice_start = if index == start_index {
                        clamp_char_boundary(&inline.text, start_offset)
                    } else {
                        0
                    };
                    let slice_end = if index == end_index {
                        clamp_char_boundary(&inline.text, end_offset).max(slice_start)
                    } else {
                        inline.len()
                    };
                    let sliced = inline.slice(slice_start..slice_end);
                    let align = block.style.align.unwrap_or_default();
                    let clipboard_block = if block.kind.is_paragraph() {
                        ClipboardBlock::Paragraph {
                            content: sliced,
                            align,
                        }
                    } else if let Some(heading) = block.kind.heading_data() {
                        ClipboardBlock::Heading {
                            level: heading.level,
                            content: sliced,
                            align,
                        }
                    } else if let Some(item) = block.kind.list_item_data() {
                        ClipboardBlock::ListItem {
                            list_group: item.list_id.0,
                            kind: item.kind,
                            indent_level: item.indent_level,
                            checked: item.checked,
                            content: sliced,
                            align,
                        }
                    } else if let Some(code) = block.kind.code_block_data() {
                        ClipboardBlock::CodeBlock {
                            language: code.language.clone(),
                            content: sliced,
                        }
                    } else if let BlockKind::Text { kind, data, .. } = &block.kind {
                        ClipboardBlock::CustomText {
                            kind: kind.clone(),
                            data: data.clone(),
                            content: sliced,
                            align,
                        }
                    } else {
                        ClipboardBlock::Paragraph {
                            content: sliced,
                            align,
                        }
                    };
                    blocks.push(clipboard_block);
                }
                if blocks.is_empty() {
                    None
                } else {
                    let start_len = leaves[start_index]
                        .kind
                        .inline_content()
                        .map_or(0, |inline| inline.len());
                    let end_len = leaves[end_index]
                        .kind
                        .inline_content()
                        .map_or(0, |inline| inline.len());
                    let start_open = if start_index == end_index {
                        true
                    } else {
                        start_offset > 0 && start_offset < start_len
                    };
                    let end_open = if start_index == end_index {
                        true
                    } else {
                        end_offset > 0 && end_offset < end_len
                    };
                    Some(ClipboardFragment {
                        blocks,
                        start_open,
                        end_open,
                    })
                }
            }
        }
    }
}

pub(super) fn block_node_to_clipboard_block(block: &BlockNode) -> ClipboardBlock {
    let align = block.style.align.unwrap_or_default();
    match &block.kind {
        BlockKind::Text {
            kind,
            data,
            content,
        } => match kind.as_ref() {
            block_kinds::PARAGRAPH => ClipboardBlock::Paragraph {
                content: content.clone(),
                align,
            },
            block_kinds::HEADING => ClipboardBlock::Heading {
                level: block.kind.heading_data().map(|h| h.level).unwrap_or(1),
                content: content.clone(),
                align,
            },
            block_kinds::LIST_ITEM => {
                if let Some(item) = block.kind.list_item_data() {
                    ClipboardBlock::ListItem {
                        list_group: item.list_id.0,
                        kind: item.kind,
                        indent_level: item.indent_level,
                        checked: item.checked,
                        content: content.clone(),
                        align,
                    }
                } else {
                    ClipboardBlock::Paragraph {
                        content: content.clone(),
                        align,
                    }
                }
            }
            block_kinds::CODE_BLOCK => ClipboardBlock::CodeBlock {
                language: block
                    .kind
                    .code_block_data()
                    .and_then(|code| code.language.clone()),
                content: content.clone(),
            },
            _ => ClipboardBlock::CustomText {
                kind: kind.clone(),
                data: data.clone(),
                content: content.clone(),
                align,
            },
        },
        BlockKind::Container {
            kind,
            data,
            children,
            editable_slots,
        } => {
            let mapped: Vec<ClipboardBlock> =
                children.iter().map(block_node_to_clipboard_block).collect();
            if kind.as_ref() == block_kinds::BLOCKQUOTE {
                ClipboardBlock::Blockquote(mapped)
            } else {
                ClipboardBlock::CustomContainer {
                    kind: kind.clone(),
                    data: data.clone(),
                    children: mapped,
                    editable_slots: editable_slots.clone(),
                }
            }
        }
        BlockKind::Grid { kind, data, table } => {
            let clipboard_table = ClipboardTable {
                column_kinds: table.column_kinds.clone(),
                rows: table
                    .rows
                    .iter()
                    .map(|row| ClipboardTableRow {
                        is_header: row.is_header,
                        cells: row
                            .cells
                            .iter()
                            .map(|cell| ClipboardTableCell {
                                colspan: cell.colspan,
                                rowspan: cell.rowspan,
                                blocks: cell
                                    .blocks
                                    .iter()
                                    .map(block_node_to_clipboard_block)
                                    .collect(),
                            })
                            .collect(),
                    })
                    .collect(),
            };
            if kind.as_ref() == block_kinds::TABLE {
                ClipboardBlock::Table(clipboard_table)
            } else {
                ClipboardBlock::CustomGrid {
                    kind: kind.clone(),
                    data: data.clone(),
                    table: clipboard_table,
                }
            }
        }
        BlockKind::Leaf { kind, data } => {
            if kind.as_ref() == block_kinds::HORIZONTAL_RULE {
                ClipboardBlock::HorizontalRule
            } else {
                ClipboardBlock::Custom {
                    kind: kind.clone(),
                    data: data.clone(),
                }
            }
        }
    }
}

pub(super) fn block_text_leaf_count(block: &BlockNode) -> usize {
    match &block.kind {
        BlockKind::Text { .. } => 1,
        BlockKind::Container { children, .. } => children.iter().map(block_text_leaf_count).sum(),
        BlockKind::Grid { table, .. } => table
            .rows
            .iter()
            .flat_map(|row| &row.cells)
            .flat_map(|cell| &cell.blocks)
            .map(block_text_leaf_count)
            .sum(),
        BlockKind::Leaf { .. } => 0,
    }
}
