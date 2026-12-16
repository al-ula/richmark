use super::*;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug)]
pub(super) struct BlockIndexEntry {
    pub(super) parent: ContainerTarget,
    pub(super) index_in_parent: usize,
}

#[derive(Clone, Debug, Default)]
pub(super) struct BlockIndex {
    pub(super) root_len: usize,
    pub(super) entries: HashMap<BlockId, BlockIndexEntry>,
}

/// Lazily built `BlockId -> location` index stored on [`Document`].
///
/// Uses `OnceLock` so `&Document` lookups stay lock-free and `Send + Sync`, while `Clone`
/// and `Deserialize` reset to an empty cache that populates on first access.
#[derive(Debug, Default)]
pub(crate) struct BlockIndexCache {
    cell: OnceLock<BlockIndex>,
}

impl Clone for BlockIndexCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for BlockIndexCache {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl BlockIndexCache {
    pub(crate) fn invalidate(&mut self) {
        self.cell = OnceLock::new();
    }

    pub(super) fn get_or_build(&self, blocks: &[BlockNode]) -> &BlockIndex {
        self.cell.get_or_init(|| BlockIndex::build(blocks))
    }

    pub(super) fn get_or_build_mut(&mut self, blocks: &[BlockNode]) -> &mut BlockIndex {
        if self
            .cell
            .get()
            .is_some_and(|index| index.root_len != blocks.len())
        {
            self.cell = OnceLock::new();
        }
        let _ = self.cell.get_or_init(|| BlockIndex::build(blocks));
        // `get_or_init` above guarantees the cell is initialized.
        match self.cell.get_mut() {
            Some(index) => index,
            None => unreachable!("OnceLock was just initialized"),
        }
    }

    pub(crate) fn insert_root_subtree(
        &mut self,
        block: &BlockNode,
        root_index: usize,
        new_len: usize,
    ) {
        let Some(index) = self.cell.get_mut() else {
            return;
        };
        if index.root_len + 1 != new_len || root_index + 1 != new_len {
            self.cell = OnceLock::new();
            return;
        }
        index.root_len = new_len;
        index_block_subtree(block, ContainerTarget::Root, root_index, &mut index.entries);
    }
}

#[derive(Clone, Copy)]
pub(super) enum IndexStep {
    Root(usize),
    Container(usize),
    TableCell {
        row: usize,
        col: usize,
        index: usize,
    },
}

impl BlockIndex {
    fn build(blocks: &[BlockNode]) -> Self {
        let mut entries = HashMap::with_capacity(blocks.len());
        for (root_index, block) in blocks.iter().enumerate() {
            index_block_subtree(block, ContainerTarget::Root, root_index, &mut entries);
        }
        Self {
            root_len: blocks.len(),
            entries,
        }
    }

    pub(super) fn steps_to(&self, id: BlockId) -> Option<SmallVec<[IndexStep; 4]>> {
        let mut reversed = SmallVec::<[IndexStep; 4]>::new();
        let mut current_id = id;
        loop {
            let entry = *self.entries.get(&current_id)?;
            match entry.parent {
                ContainerTarget::Root => {
                    reversed.push(IndexStep::Root(entry.index_in_parent));
                    break;
                }
                ContainerTarget::Container(parent_id) => {
                    reversed.push(IndexStep::Container(entry.index_in_parent));
                    current_id = parent_id;
                }
                ContainerTarget::TableCell { table_id, row, col } => {
                    reversed.push(IndexStep::TableCell {
                        row,
                        col,
                        index: entry.index_in_parent,
                    });
                    current_id = table_id;
                }
            }
        }
        reversed.reverse();
        Some(reversed)
    }

    pub(super) fn find<'doc>(
        &self,
        blocks: &'doc [BlockNode],
        id: BlockId,
    ) -> Option<&'doc BlockNode> {
        let steps = self.steps_to(id)?;
        let mut steps_iter = steps.into_iter();
        let IndexStep::Root(root_index) = steps_iter.next()? else {
            return None;
        };
        let mut current = blocks.get(root_index)?;
        for step in steps_iter {
            current = match step {
                IndexStep::Root(_) => return None,
                IndexStep::Container(child_index) => current.kind.children()?.get(child_index)?,
                IndexStep::TableCell { row, col, index } => current
                    .kind
                    .table_block()?
                    .rows
                    .get(row)?
                    .cells
                    .get(col)?
                    .blocks
                    .get(index)?,
            };
        }
        (current.id == id).then_some(current)
    }

    pub(super) fn follow_steps_mut<'doc>(
        blocks: &'doc mut [BlockNode],
        steps: &[IndexStep],
        expected_id: BlockId,
    ) -> Option<&'doc mut BlockNode> {
        let mut steps_iter = steps.iter().copied();
        let IndexStep::Root(root_index) = steps_iter.next()? else {
            return None;
        };
        let mut current = blocks.get_mut(root_index)?;
        for step in steps_iter {
            current = match step {
                IndexStep::Root(_) => return None,
                IndexStep::Container(child_index) => {
                    current.kind.children_mut()?.get_mut(child_index)?
                }
                IndexStep::TableCell { row, col, index } => current
                    .kind
                    .table_block_mut()?
                    .rows
                    .get_mut(row)?
                    .cells
                    .get_mut(col)?
                    .blocks
                    .get_mut(index)?,
            };
        }
        (current.id == expected_id).then_some(current)
    }

    pub(super) fn path_for(&self, id: BlockId) -> Option<SmallVec<[PathSegment; 4]>> {
        let mut reversed = SmallVec::<[PathSegment; 4]>::new();
        let mut current_id = id;
        loop {
            let entry = *self.entries.get(&current_id)?;
            reversed.push(PathSegment::Block(current_id));
            match entry.parent {
                ContainerTarget::Root => break,
                ContainerTarget::Container(parent_id) => {
                    current_id = parent_id;
                }
                ContainerTarget::TableCell { table_id, row, col } => {
                    reversed.push(PathSegment::TableCell { table_id, row, col });
                    let table_entry = *self.entries.get(&table_id)?;
                    match table_entry.parent {
                        ContainerTarget::Root => break,
                        ContainerTarget::Container(parent_id) => {
                            current_id = parent_id;
                        }
                        ContainerTarget::TableCell {
                            table_id: outer_table_id,
                            row: outer_row,
                            col: outer_col,
                        } => {
                            // Nested table inside a table cell: continue upward from table_id's parent.
                            reversed.push(PathSegment::TableCell {
                                table_id: outer_table_id,
                                row: outer_row,
                                col: outer_col,
                            });
                            current_id = outer_table_id;
                            let outer_entry = *self.entries.get(&current_id)?;
                            if outer_entry.parent == ContainerTarget::Root {
                                break;
                            }
                            // For deeper nesting (>2 tables), fall back to recursive path builder.
                            return None;
                        }
                    }
                }
            }
        }
        reversed.reverse();
        Some(reversed)
    }
}

fn index_block_subtree(
    block: &BlockNode,
    parent: ContainerTarget,
    index_in_parent: usize,
    entries: &mut HashMap<BlockId, BlockIndexEntry>,
) {
    entries.insert(
        block.id,
        BlockIndexEntry {
            parent,
            index_in_parent,
        },
    );
    match &block.kind {
        BlockKind::Container { children, .. } => {
            let container = ContainerTarget::Container(block.id);
            for (child_index, child) in children.iter().enumerate() {
                index_block_subtree(child, container, child_index, entries);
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
                    for (child_index, child) in cell.blocks.iter().enumerate() {
                        index_block_subtree(child, cell_target, child_index, entries);
                    }
                }
            }
        }
        BlockKind::Text { .. } | BlockKind::Leaf { .. } => {}
    }
}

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
