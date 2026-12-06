use super::*;

pub(super) fn extract_partial_node(
    block: &BlockNode,
    cursor: &mut usize,
    start_index: usize,
    start_offset: usize,
    end_index: usize,
    end_offset: usize,
    whole_cells: bool,
) -> Option<ClipboardBlock> {
    match &block.kind {
        BlockKind::Text { .. } => {
            let index = *cursor;
            *cursor += 1;
            if !(start_index..=end_index).contains(&index) {
                return None;
            }
            let inline = block.kind.inline_content()?;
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
            Some(clipboard_text_block(
                block,
                inline.slice(slice_start..slice_end),
            ))
        }
        BlockKind::Container {
            kind,
            data,
            children,
            editable_slots,
        } => {
            let mut extracted = Vec::new();
            for child in children {
                let child_count = block_text_leaf_count(child);
                if child_count == 0 {
                    if *cursor > start_index && *cursor <= end_index {
                        extracted.push(block_node_to_clipboard_block(child));
                    }
                    continue;
                }
                let child_start = *cursor;
                if let Some(fragment) = extract_partial_node(
                    child,
                    cursor,
                    start_index,
                    start_offset,
                    end_index,
                    end_offset,
                    whole_cells,
                ) {
                    extracted.push(fragment);
                } else {
                    *cursor = child_start + child_count;
                }
            }
            if extracted.is_empty() {
                None
            } else if kind.as_ref() == block_kinds::BLOCKQUOTE {
                Some(ClipboardBlock::Blockquote(extracted))
            } else {
                let editable_slots = editable_slots
                    .as_ref()
                    .filter(|slots| slots.names().len() == extracted.len())
                    .cloned();
                Some(ClipboardBlock::CustomContainer {
                    kind: kind.clone(),
                    data: data.clone(),
                    children: extracted,
                    editable_slots,
                })
            }
        }
        BlockKind::Grid { kind, data, table } => {
            let mut rows = Vec::with_capacity(table.rows.len());
            for row in &table.rows {
                let mut cells = Vec::new();
                for cell in &row.cells {
                    let cell_start = *cursor;
                    let cell_count: usize = cell.blocks.iter().map(block_text_leaf_count).sum();
                    if whole_cells {
                        if cell_count > 0
                            && cell_start <= end_index
                            && cell_start + cell_count > start_index
                        {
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
                        *cursor += cell_count;
                        continue;
                    }
                    let mut cell_blocks = Vec::new();
                    for child in &cell.blocks {
                        let child_count = block_text_leaf_count(child);
                        if child_count == 0 {
                            if *cursor > start_index && *cursor <= end_index {
                                cell_blocks.push(block_node_to_clipboard_block(child));
                            }
                        } else if let Some(fragment) = extract_partial_node(
                            child,
                            cursor,
                            start_index,
                            start_offset,
                            end_index,
                            end_offset,
                            whole_cells,
                        ) {
                            cell_blocks.push(fragment);
                        } else {
                            *cursor += child_count;
                        }
                    }
                    if !cell_blocks.is_empty() {
                        cells.push(ClipboardTableCell {
                            colspan: cell.colspan,
                            rowspan: cell.rowspan,
                            blocks: cell_blocks,
                        });
                    }
                }
                rows.push(ClipboardTableRow {
                    is_header: row.is_header,
                    cells,
                });
            }
            let clipboard_table = ClipboardTable {
                rows,
                column_kinds: Default::default(),
            };
            if kind.as_ref() == block_kinds::TABLE {
                Some(ClipboardBlock::Table(clipboard_table))
            } else {
                Some(ClipboardBlock::CustomGrid {
                    kind: kind.clone(),
                    data: data.clone(),
                    table: clipboard_table,
                })
            }
        }
        BlockKind::Leaf { .. } => {
            if *cursor > start_index && *cursor <= end_index {
                Some(block_node_to_clipboard_block(block))
            } else {
                None
            }
        }
    }
}

fn clipboard_text_block(block: &BlockNode, content: InlineContent) -> ClipboardBlock {
    let align = block.style.align.unwrap_or_default();
    if block.kind.is_paragraph() {
        ClipboardBlock::Paragraph { content, align }
    } else if let Some(heading) = block.kind.heading_data() {
        ClipboardBlock::Heading {
            level: heading.level,
            content,
            align,
        }
    } else if let Some(item) = block.kind.list_item_data() {
        ClipboardBlock::ListItem {
            list_group: item.list_id.0,
            kind: item.kind,
            indent_level: item.indent_level,
            checked: item.checked,
            content,
            align,
        }
    } else if let Some(code) = block.kind.code_block_data() {
        ClipboardBlock::CodeBlock {
            language: code.language.clone(),
            content,
        }
    } else if let BlockKind::Text { kind, data, .. } = &block.kind {
        ClipboardBlock::CustomText {
            kind: kind.clone(),
            data: data.clone(),
            content,
            align,
        }
    } else {
        ClipboardBlock::Paragraph { content, align }
    }
}

pub(super) fn clipboard_block_to_node(
    block: &ClipboardBlock,
    document: &mut Document,
    list_id_map: &mut HashMap<u64, ListId>,
) -> BlockNode {
    let id = document.alloc_block_id();
    match block {
        ClipboardBlock::Paragraph { content, align } => BlockNode::new(
            id,
            BlockKind::paragraph(content.clone()),
            BlockStyle::default().with_align(*align),
        ),
        ClipboardBlock::Heading {
            level,
            content,
            align,
        } => {
            let clamped = (*level).clamp(1, 6);
            BlockNode::new(
                id,
                BlockKind::heading(clamped, false, content.clone()),
                BlockStyle::named(StyleId::heading(clamped)).with_align(*align),
            )
        }
        ClipboardBlock::ListItem {
            list_group,
            kind,
            indent_level,
            checked,
            content,
            align,
        } => {
            let list_id = if let Some(existing) = list_id_map.get(list_group) {
                *existing
            } else {
                let next_base = document.alloc_list_id().0;
                let allocated = ListId(next_base.saturating_add(list_id_map.len() as u64));
                list_id_map.insert(*list_group, allocated);
                allocated
            };
            let indent = 24.0 * (*indent_level as f32 + 1.0);
            let mut style = BlockStyle::default()
                .with_indent(indent, 0.0)
                .with_align(*align);
            style.space_after_pt = Some(4.0);
            BlockNode::new(
                id,
                BlockKind::list_item(list_id, *kind, *indent_level, *checked, content.clone()),
                style,
            )
        }
        ClipboardBlock::Blockquote(children) => {
            let mut child_nodes: Vec<BlockNode> = children
                .iter()
                .map(|child| clipboard_block_to_node(child, document, list_id_map))
                .collect();
            if child_nodes.is_empty() {
                let child_id = document.alloc_block_id();
                child_nodes.push(BlockNode::new(
                    child_id,
                    BlockKind::paragraph(InlineContent::empty()),
                    BlockStyle::default(),
                ));
            }
            let style = BlockStyle {
                indent_start_pt: 16.0,
                space_before_pt: Some(6.0),
                space_after_pt: Some(10.0),
                ..BlockStyle::default()
            };
            BlockNode::new(id, BlockKind::blockquote(child_nodes), style)
        }
        ClipboardBlock::CodeBlock { language, content } => BlockNode::new(
            id,
            BlockKind::code_block(language.clone(), content.clone()),
            BlockStyle::named(StyleId::CODE_BLOCK),
        ),
        ClipboardBlock::Table(table) => {
            let column_count = table
                .rows
                .iter()
                .map(|row| {
                    row.cells
                        .iter()
                        .map(|cell| cell.colspan.max(1) as usize)
                        .sum::<usize>()
                })
                .max()
                .unwrap_or(1)
                .max(1);
            let rows = table
                .rows
                .iter()
                .map(|row| TableRow {
                    is_header: row.is_header,
                    cells: row
                        .cells
                        .iter()
                        .map(|cell| {
                            let cell_id = document.alloc_block_id();
                            let mut cell_blocks: Vec<BlockNode> = cell
                                .blocks
                                .iter()
                                .map(|inner| clipboard_block_to_node(inner, document, list_id_map))
                                .collect();
                            if cell_blocks.is_empty() {
                                let para_id = document.alloc_block_id();
                                cell_blocks.push(BlockNode::new(
                                    para_id,
                                    BlockKind::paragraph(InlineContent::empty()),
                                    BlockStyle::default(),
                                ));
                            }
                            let mut table_cell = TableCell::simple(cell_id, cell_blocks);
                            table_cell.colspan = cell.colspan.max(1);
                            table_cell.rowspan = cell.rowspan.max(1);
                            table_cell
                        })
                        .collect(),
                })
                .collect();
            BlockNode::new(
                id,
                BlockKind::table(TableBlock {
                    columns: vec![ColumnSpec::Auto; column_count],
                    column_kinds: table.column_kinds.clone(),
                    rows,
                    border_style: TableBorderStyle::default(),
                }),
                BlockStyle::default(),
            )
        }
        ClipboardBlock::HorizontalRule => {
            let style = BlockStyle {
                space_before_pt: Some(10.0),
                space_after_pt: Some(10.0),
                ..BlockStyle::default()
            };
            BlockNode::new(id, BlockKind::horizontal_rule(), style)
        }
        ClipboardBlock::Custom { kind, data } => {
            let style = BlockStyle {
                space_before_pt: Some(6.0),
                space_after_pt: Some(8.0),
                ..BlockStyle::default()
            };
            BlockNode::new(id, BlockKind::raw_leaf(kind.clone(), data.clone()), style)
        }
        ClipboardBlock::CustomText {
            kind,
            data,
            content,
            align,
        } => BlockNode::new(
            id,
            BlockKind::raw_text(kind.clone(), data.clone(), content.clone()),
            BlockStyle::default().with_align(*align),
        ),
        ClipboardBlock::CustomContainer {
            kind,
            data,
            children,
            editable_slots,
        } => {
            let mut child_nodes: Vec<BlockNode> = children
                .iter()
                .map(|child| clipboard_block_to_node(child, document, list_id_map))
                .collect();
            if child_nodes.is_empty() {
                let child_id = document.alloc_block_id();
                child_nodes.push(BlockNode::new(
                    child_id,
                    BlockKind::paragraph(InlineContent::empty()),
                    BlockStyle::default(),
                ));
            }
            let style = BlockStyle {
                space_before_pt: Some(6.0),
                space_after_pt: Some(8.0),
                ..BlockStyle::default()
            };
            BlockNode::new(
                id,
                BlockKind::Container {
                    kind: kind.clone(),
                    data: data.clone(),
                    children: child_nodes,
                    editable_slots: editable_slots.clone(),
                },
                style,
            )
        }
        ClipboardBlock::CustomGrid { kind, data, table } => {
            let column_count = table
                .rows
                .iter()
                .map(|row| {
                    row.cells
                        .iter()
                        .map(|cell| cell.colspan.max(1) as usize)
                        .sum::<usize>()
                })
                .max()
                .unwrap_or(1)
                .max(1);
            let rows = table
                .rows
                .iter()
                .map(|row| TableRow {
                    is_header: row.is_header,
                    cells: row
                        .cells
                        .iter()
                        .map(|cell| {
                            let cell_id = document.alloc_block_id();
                            let mut cell_blocks: Vec<BlockNode> = cell
                                .blocks
                                .iter()
                                .map(|inner| clipboard_block_to_node(inner, document, list_id_map))
                                .collect();
                            if cell_blocks.is_empty() {
                                let para_id = document.alloc_block_id();
                                cell_blocks.push(BlockNode::new(
                                    para_id,
                                    BlockKind::paragraph(InlineContent::empty()),
                                    BlockStyle::default(),
                                ));
                            }
                            let mut table_cell = TableCell::simple(cell_id, cell_blocks);
                            table_cell.colspan = cell.colspan.max(1);
                            table_cell.rowspan = cell.rowspan.max(1);
                            table_cell
                        })
                        .collect(),
                })
                .collect();
            BlockNode::new(
                id,
                BlockKind::raw_grid(
                    kind.clone(),
                    data.clone(),
                    TableBlock {
                        columns: vec![ColumnSpec::Auto; column_count],
                        column_kinds: table.column_kinds.clone(),
                        rows,
                        border_style: TableBorderStyle::default(),
                    },
                ),
                BlockStyle::default(),
            )
        }
    }
}

// ============================================================================
// Plain-Text Serialization
// ============================================================================

pub(super) fn table_to_plain_text(
    table: &ClipboardTable,
    formatter: &dyn ClipboardCustomFormatter,
) -> String {
    table
        .rows
        .iter()
        .map(|row| {
            row.cells
                .iter()
                .map(|cell| {
                    cell.blocks
                        .iter()
                        .map(|inner| block_to_plain_text(inner, formatter))
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect::<Vec<_>>()
                .join("\t")
        })
        .collect::<Vec<_>>()
        .join("\n")
}
