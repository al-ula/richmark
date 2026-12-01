use super::*;

pub(super) fn collect_leaves_in_slice<'doc>(
    blocks: &'doc [BlockNode],
    out: &mut Vec<&'doc BlockNode>,
) {
    for block in blocks {
        match &block.kind {
            BlockKind::Container { children, .. } => collect_leaves_in_slice(children, out),
            BlockKind::Grid { table, .. } => {
                for row in &table.rows {
                    for cell in &row.cells {
                        collect_leaves_in_slice(&cell.blocks, out);
                    }
                }
            }
            BlockKind::Text { .. } => out.push(block),
            BlockKind::Leaf { .. } => {}
        }
    }
}

pub(super) fn max_list_id_in_slice(blocks: &[BlockNode]) -> u64 {
    let mut max_id = 0u64;
    for block in blocks {
        if let Some(item) = block.kind.list_item_data() {
            max_id = max_id.max(item.list_id.0);
        }
        match &block.kind {
            BlockKind::Container { children, .. } => {
                max_id = max_id.max(max_list_id_in_slice(children));
            }
            BlockKind::Grid { table, .. } => {
                for row in &table.rows {
                    for cell in &row.cells {
                        max_id = max_id.max(max_list_id_in_slice(&cell.blocks));
                    }
                }
            }
            BlockKind::Text { .. } | BlockKind::Leaf { .. } => {}
        }
    }
    max_id
}

pub(super) fn locate_in_slice(
    blocks: &[BlockNode],
    current_target: ContainerTarget,
    block_id: BlockId,
) -> Option<(ContainerTarget, usize)> {
    for (index, block) in blocks.iter().enumerate() {
        if block.id == block_id {
            return Some((current_target, index));
        }
        match &block.kind {
            BlockKind::Container { children, .. } => {
                if let Some(found) =
                    locate_in_slice(children, ContainerTarget::Container(block.id), block_id)
                {
                    return Some(found);
                }
            }
            BlockKind::Grid { table, .. } => {
                for (row_index, row) in table.rows.iter().enumerate() {
                    for (col_index, cell) in row.cells.iter().enumerate() {
                        let cell_target = ContainerTarget::TableCell {
                            table_id: block.id,
                            row: row_index,
                            col: col_index,
                        };
                        if let Some(found) = locate_in_slice(&cell.blocks, cell_target, block_id) {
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

pub(super) fn build_path_in_slice(
    blocks: &[BlockNode],
    block_id: BlockId,
    path: &mut SmallVec<[PathSegment; 4]>,
) -> bool {
    for block in blocks {
        if block.id == block_id {
            path.push(PathSegment::Block(block.id));
            return true;
        }
        match &block.kind {
            BlockKind::Container { children, .. } => {
                path.push(PathSegment::Block(block.id));
                if build_path_in_slice(children, block_id, path) {
                    return true;
                }
                path.pop();
            }
            BlockKind::Grid { table, .. } => {
                for (row_index, row) in table.rows.iter().enumerate() {
                    for (col_index, cell) in row.cells.iter().enumerate() {
                        path.push(PathSegment::TableCell {
                            table_id: block.id,
                            row: row_index,
                            col: col_index,
                        });
                        if build_path_in_slice(&cell.blocks, block_id, path) {
                            return true;
                        }
                        path.pop();
                    }
                }
            }
            BlockKind::Text { .. } | BlockKind::Leaf { .. } => {}
        }
    }
    false
}

pub(super) fn find_in_slice(blocks: &[BlockNode], id: BlockId) -> Option<&BlockNode> {
    for block in blocks {
        if block.id == id {
            return Some(block);
        }
        match &block.kind {
            BlockKind::Container { children, .. } => {
                if let Some(found) = find_in_slice(children, id) {
                    return Some(found);
                }
            }
            BlockKind::Grid { table, .. } => {
                for row in &table.rows {
                    for cell in &row.cells {
                        if let Some(found) = find_in_slice(&cell.blocks, id) {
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

pub(super) fn max_block_id_in_node(block: &BlockNode) -> u64 {
    let mut max_id = block.id.0;
    match &block.kind {
        BlockKind::Container { children, .. } => {
            for child in children {
                max_id = max_id.max(max_block_id_in_node(child));
            }
        }
        BlockKind::Grid { table, .. } => {
            for row in &table.rows {
                for cell in &row.cells {
                    max_id = max_id.max(cell.id.0);
                    for child in &cell.blocks {
                        max_id = max_id.max(max_block_id_in_node(child));
                    }
                }
            }
        }
        BlockKind::Text { .. } | BlockKind::Leaf { .. } => {}
    }
    max_id
}

pub(super) fn find_in_slice_mut(blocks: &mut [BlockNode], id: BlockId) -> Option<&mut BlockNode> {
    for block in blocks {
        if block.id == id {
            return Some(block);
        }
        match &mut block.kind {
            BlockKind::Container { children, .. } => {
                if let Some(found) = find_in_slice_mut(children, id) {
                    return Some(found);
                }
            }
            BlockKind::Grid { table, .. } => {
                for row in &mut table.rows {
                    for cell in &mut row.cells {
                        if let Some(found) = find_in_slice_mut(&mut cell.blocks, id) {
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
