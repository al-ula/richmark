use super::*;

/// A single node in the [`Document`] block tree with a stable [`BlockId`] and revision `version`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlockNode {
    pub(crate) id: BlockId,
    pub(crate) version: u64,
    pub(crate) width_mode: BlockWidth,
    pub(crate) kind: BlockKind,
    pub(crate) style: BlockStyle,
}

impl BlockNode {
    pub fn new(id: BlockId, kind: BlockKind, style: BlockStyle) -> Self {
        Self {
            id,
            version: 1,
            width_mode: BlockWidth::Column,
            kind,
            style,
        }
    }

    /// Returns this block's stable identifier.
    pub const fn id(&self) -> BlockId {
        self.id
    }

    /// Returns this block's monotonic revision counter.
    pub const fn version(&self) -> u64 {
        self.version
    }

    /// Returns this block's horizontal width mode.
    pub const fn width_mode(&self) -> BlockWidth {
        self.width_mode
    }

    /// Borrows this block's structural and semantic kind.
    pub fn kind(&self) -> &BlockKind {
        &self.kind
    }

    /// Borrows this block's paragraph-level style.
    pub fn style(&self) -> &BlockStyle {
        &self.style
    }

    pub fn with_width_mode(mut self, mode: BlockWidth) -> Self {
        self.width_mode = mode;
        self
    }

    /// Updates this block's horizontal width mode and increments its revision version.
    pub fn set_width_mode(&mut self, mode: BlockWidth) {
        self.width_mode = mode;
        self.bump_version();
    }

    /// Replaces this block's paragraph-level style and increments its revision version.
    pub fn set_style(&mut self, style: BlockStyle) {
        self.style = style;
        self.bump_version();
    }

    /// Returns a mutable reference to this block's style and increments its revision version.
    pub fn style_mut(&mut self) -> &mut BlockStyle {
        self.bump_version();
        &mut self.style
    }

    /// Returns a mutable reference to this block's kind and increments its revision version.
    pub fn kind_mut(&mut self) -> &mut BlockKind {
        self.bump_version();
        &mut self.kind
    }

    pub fn bump_version(&mut self) {
        self.version = self.version.wrapping_add(1);
    }

    /// Performs a checked read of this block's payload against [`BlockSpec`] `S`.
    pub fn read_data<S: BlockSpec>(&self) -> Result<Cow<'_, S::Data>, NodeDataError> {
        self.kind.read_data::<S>()
    }
}

/// Root rich text document holding top-level blocks, layout configuration, styles, anchors, and components.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Document {
    pub config: DocumentLayoutConfig,
    pub stylesheet: StyleSheet,
    pub(crate) blocks: Vec<BlockNode>,
    #[serde(default)]
    pub(crate) anchors: crate::model::anchors::AnchorStore,
    #[serde(default)]
    pub(crate) components: crate::model::components::ComponentStore,
    #[serde(default)]
    pub(crate) ordered_lists: crate::model::edit::structure::OrderedListState,
    pub(super) next_block_id: u64,
    #[serde(skip)]
    pub(crate) block_index: BlockIndexCache,
    #[serde(skip)]
    pub(crate) sync_generation: SyncGeneration,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SyncGeneration(u64);

impl Default for SyncGeneration {
    fn default() -> Self {
        Self(1)
    }
}

impl PartialEq for SyncGeneration {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl SyncGeneration {
    pub(crate) fn value(self) -> u64 {
        self.0
    }

    pub(crate) fn bump(&mut self) {
        self.0 = self.0.wrapping_add(1).max(1);
    }
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    pub fn new() -> Self {
        Self {
            config: DocumentLayoutConfig::default(),
            stylesheet: StyleSheet::default(),
            blocks: Vec::new(),
            anchors: crate::model::anchors::AnchorStore::default(),
            components: crate::model::components::ComponentStore::default(),
            ordered_lists: crate::model::edit::structure::OrderedListState::default(),
            next_block_id: 1,
            block_index: BlockIndexCache::default(),
            sync_generation: SyncGeneration::default(),
        }
    }

    pub fn alloc_block_id(&mut self) -> BlockId {
        let id = BlockId(self.next_block_id);
        self.next_block_id += 1;
        id
    }

    /// Returns the next unused raw block ID counter without mutating the document.
    pub fn peek_next_block_id(&self) -> u64 {
        self.next_block_id
    }

    /// Advances the internal block ID counter so future allocations do not collide with reserved IDs.
    pub fn reserve_block_ids_up_to(&mut self, next_block_id: u64) {
        self.next_block_id = self.next_block_id.max(next_block_id);
    }

    pub(crate) fn advance_next_block_id_for_node(&mut self, block: &BlockNode) {
        let max_id = max_block_id_in_node(block);
        self.next_block_id = self.next_block_id.max(max_id.saturating_add(1));
    }

    pub(crate) fn invalidate_block_index(&mut self) {
        self.block_index.invalidate();
        self.sync_generation.bump();
    }

    pub(crate) fn bump_sync_generation(&mut self) {
        self.sync_generation.bump();
    }

    pub fn push_block(&mut self, block: BlockNode) -> BlockId {
        let id = block.id;
        self.sync_generation.bump();
        self.advance_next_block_id_for_node(&block);
        if crate::model::anchors::is_footnote_body(&block) {
            let root_index = self.blocks.len();
            self.blocks.push(block);
            let new_len = self.blocks.len();
            if let Some(pushed) = self.blocks.get(root_index) {
                self.block_index
                    .insert_root_subtree(pushed, root_index, new_len);
            }
        } else {
            let insert_index = self.content_end_index();
            let appended_at_end = insert_index == self.blocks.len();
            self.blocks.insert(insert_index, block);
            if appended_at_end {
                let new_len = self.blocks.len();
                if let Some(pushed) = self.blocks.get(insert_index) {
                    self.block_index
                        .insert_root_subtree(pushed, insert_index, new_len);
                }
            } else {
                self.block_index.invalidate();
            }
        }
        id
    }

    /// Appends multiple blocks in order while preserving block ID and footnote ordering invariants.
    pub fn extend_blocks(&mut self, blocks: impl IntoIterator<Item = BlockNode>) {
        for block in blocks {
            self.push_block(block);
        }
    }

    /// Returns the top-level block list in document order.
    pub fn blocks(&self) -> &[BlockNode] {
        &self.blocks
    }

    /// Borrows this document's durable anchor store (bookmarks and footnote bodies).
    pub fn anchors(&self) -> &crate::model::anchors::AnchorStore {
        &self.anchors
    }

    /// Returns a mutable reference to this document's durable anchor store.
    pub fn anchors_mut(&mut self) -> &mut crate::model::anchors::AnchorStore {
        &mut self.anchors
    }

    /// Borrows this document's component store (dropdowns, variables, building blocks).
    pub fn components(&self) -> &crate::model::components::ComponentStore {
        &self.components
    }

    /// Returns a mutable reference to this document's component store.
    pub fn components_mut(&mut self) -> &mut crate::model::components::ComponentStore {
        &mut self.components
    }

    pub fn add_paragraph(&mut self, content: InlineContent, style: BlockStyle) -> BlockId {
        let id = self.alloc_block_id();
        self.push_block(BlockNode::new(id, BlockKind::paragraph(content), style))
    }

    pub fn add_heading(&mut self, level: u8, content: InlineContent) -> BlockId {
        let id = self.alloc_block_id();
        let style = BlockStyle::named(StyleId::heading(level));
        self.push_block(BlockNode::new(
            id,
            BlockKind::heading(level.clamp(1, 6), false, content),
            style,
        ))
    }

    pub fn add_list_item(
        &mut self,
        list_id: ListId,
        kind: ListKind,
        indent_level: u8,
        checked: Option<bool>,
        content: InlineContent,
    ) -> BlockId {
        let id = self.alloc_block_id();
        let indent = 24.0 * (indent_level as f32 + 1.0);
        let mut style = BlockStyle::default().with_indent(indent, 0.0);
        style.space_after_pt = Some(4.0);
        self.push_block(BlockNode::new(
            id,
            BlockKind::list_item(list_id, kind, indent_level, checked, content),
            style,
        ))
    }

    pub fn add_code_block(&mut self, language: Option<String>, content: InlineContent) -> BlockId {
        let id = self.alloc_block_id();
        let style = BlockStyle::named(StyleId::CODE_BLOCK);
        self.push_block(BlockNode::new(
            id,
            BlockKind::code_block(language, content),
            style,
        ))
    }

    pub fn add_blockquote(&mut self, children: Vec<BlockNode>) -> BlockId {
        let id = self.alloc_block_id();
        let style = BlockStyle {
            indent_start_pt: 16.0,
            space_before_pt: Some(6.0),
            space_after_pt: Some(10.0),
            ..BlockStyle::default()
        };
        self.push_block(BlockNode::new(id, BlockKind::blockquote(children), style))
    }

    pub fn add_horizontal_rule(&mut self) -> BlockId {
        let id = self.alloc_block_id();
        let style = BlockStyle {
            space_before_pt: Some(10.0),
            space_after_pt: Some(10.0),
            ..BlockStyle::default()
        };
        self.push_block(BlockNode::new(id, BlockKind::horizontal_rule(), style))
    }

    /// Appends a typed custom leaf block node bound to [`BlockSpec`] `S`.
    pub fn add_leaf_block<S: BlockSpec<Shape = block_shape::Leaf>>(
        &mut self,
        data: S::Data,
    ) -> BlockId {
        let id = self.alloc_block_id();
        let style = BlockStyle {
            space_before_pt: Some(6.0),
            space_after_pt: Some(8.0),
            ..BlockStyle::default()
        };
        self.push_block(BlockNode::new(id, BlockKind::leaf::<S>(data), style))
    }

    /// Appends a typed custom text block node bound to [`BlockSpec`] `S`.
    pub fn add_text_block<S: BlockSpec<Shape = block_shape::Text>>(
        &mut self,
        data: S::Data,
        content: InlineContent,
        style: BlockStyle,
    ) -> BlockId {
        let id = self.alloc_block_id();
        self.push_block(BlockNode::new(
            id,
            BlockKind::text::<S>(data, content),
            style,
        ))
    }

    /// Appends a typed custom container block node bound to [`BlockSpec`] `S`.
    pub fn add_container_block<S: BlockSpec<Shape = block_shape::Container>>(
        &mut self,
        data: S::Data,
        children: Vec<BlockNode>,
    ) -> BlockId {
        let id = self.alloc_block_id();
        let style = BlockStyle {
            space_before_pt: Some(6.0),
            space_after_pt: Some(8.0),
            ..BlockStyle::default()
        };
        self.push_block(BlockNode::new(
            id,
            BlockKind::container::<S>(data, children),
            style,
        ))
    }

    /// Appends a typed custom grid block node bound to [`BlockSpec`] `S`.
    pub fn add_grid_block<S: BlockSpec<Shape = block_shape::Grid>>(
        &mut self,
        data: S::Data,
        table: TableBlock,
    ) -> BlockId {
        let id = self.alloc_block_id();
        self.push_block(BlockNode::new(
            id,
            BlockKind::grid::<S>(data, table),
            BlockStyle::default(),
        ))
    }

    /// Allocates a [`ListId`] greater than any list currently in this document.
    pub fn alloc_list_id(&self) -> ListId {
        let max_id = max_list_id_in_slice(&self.blocks);
        ListId(max_id.saturating_add(1))
    }

    pub fn top_level_index(&self, id: BlockId) -> Option<usize> {
        let index = self.block_index.get_or_build(&self.blocks);
        if index.root_len == self.blocks.len() {
            let entry = index.entries.get(&id)?;
            if entry.parent == ContainerTarget::Root
                && self
                    .blocks
                    .get(entry.index_in_parent)
                    .is_some_and(|block| block.id == id)
            {
                return Some(entry.index_in_parent);
            }
            if entry.parent != ContainerTarget::Root && index.find(&self.blocks, id).is_some() {
                return None;
            }
        }
        self.blocks.iter().position(|b| b.id == id)
    }

    pub fn find_block(&self, id: BlockId) -> Option<&BlockNode> {
        let index = self.block_index.get_or_build(&self.blocks);
        if index.root_len == self.blocks.len() {
            if let Some(found) = index.find(&self.blocks, id) {
                return Some(found);
            }
            if !index.entries.contains_key(&id) {
                return None;
            }
        }
        find_in_slice(&self.blocks, id)
    }

    pub fn find_block_mut(&mut self, id: BlockId) -> Option<&mut BlockNode> {
        let valid_steps = {
            let index = self.block_index.get_or_build_mut(&self.blocks);
            if index.find(&self.blocks, id).is_some() {
                index.steps_to(id)
            } else {
                None
            }
        };
        if let Some(steps) = valid_steps {
            return BlockIndex::follow_steps_mut(&mut self.blocks, &steps, id);
        }
        let had_entry = self
            .block_index
            .get_or_build(&self.blocks)
            .entries
            .contains_key(&id);
        if !had_entry {
            return None;
        }
        self.block_index.invalidate();
        find_in_slice_mut(&mut self.blocks, id)
    }

    /// Collects all text-bearing leaf blocks (including container and table cell children) in reading order.
    pub fn collect_leaf_blocks(&self) -> Vec<&BlockNode> {
        let mut leaves = Vec::new();
        collect_leaves_in_slice(&self.blocks, &mut leaves);
        leaves
    }

    /// Collects text-bearing leaf blocks currently visible under collapsible heading rules.
    pub fn collect_visible_leaf_blocks(&self) -> Vec<&BlockNode> {
        self.collect_visible_leaf_blocks_with(|_, collapsed| collapsed)
    }

    pub(crate) fn collect_visible_leaf_blocks_with(
        &self,
        collapsed: impl Fn(&BlockNode, bool) -> bool,
    ) -> Vec<&BlockNode> {
        let mut leaves = Vec::new();
        for (block, visible) in self
            .blocks
            .iter()
            .zip(self.top_level_visibility_with(collapsed))
        {
            if visible {
                collect_leaves_in_slice(std::slice::from_ref(block), &mut leaves);
            }
        }
        leaves
    }

    /// Reports visibility in top-level block order; footnote bodies are outside heading sections.
    pub fn top_level_visibility(&self) -> impl Iterator<Item = bool> + '_ {
        self.top_level_visibility_with(|_, collapsed| collapsed)
    }

    pub(crate) fn top_level_visibility_with<'document>(
        &'document self,
        collapsed: impl Fn(&BlockNode, bool) -> bool + 'document,
    ) -> impl Iterator<Item = bool> + 'document {
        let mut collapsed_level = None;
        let footnotes = self.content_end_index();
        self.blocks.iter().enumerate().map(move |(index, block)| {
            if index >= footnotes {
                return true;
            }
            let Some(heading) = block.kind.heading_data() else {
                return collapsed_level.is_none();
            };
            if collapsed_level.is_some_and(|level| heading.level > level) {
                return false;
            }
            collapsed_level = collapsed(block, heading.collapsed).then_some(heading.level);
            true
        })
    }

    /// Finds the enclosing [`ContainerTarget`] and child index of `block_id`.
    pub fn locate_block(&self, block_id: BlockId) -> Option<(ContainerTarget, usize)> {
        let index = self.block_index.get_or_build(&self.blocks);
        if index.root_len == self.blocks.len() {
            let entry = index.entries.get(&block_id)?;
            if index.find(&self.blocks, block_id).is_some() {
                return Some((entry.parent, entry.index_in_parent));
            }
        }
        locate_in_slice(&self.blocks, ContainerTarget::Root, block_id)
    }

    /// Resolves the full [`PathSegment`] chain leading to `block_id`.
    pub fn path_for_block(&self, block_id: BlockId) -> Option<SmallVec<[PathSegment; 4]>> {
        let index = self.block_index.get_or_build(&self.blocks);
        if index.root_len == self.blocks.len() {
            if let Some(path) = index.path_for(block_id)
                && index.find(&self.blocks, block_id).is_some()
            {
                return Some(path);
            }
            if !index.entries.contains_key(&block_id) {
                return None;
            }
        }
        let mut path = SmallVec::new();
        if build_path_in_slice(&self.blocks, block_id, &mut path) {
            Some(path)
        } else {
            None
        }
    }

    /// Constructs a [`DocPos`] targeting `block_id` at UTF-8 byte `offset`, preserving nested container paths.
    pub fn doc_pos_for_block(&self, block_id: BlockId, offset: usize) -> Option<DocPos> {
        let path = self.path_for_block(block_id)?;
        Some(DocPos { path, offset })
    }

    /// Returns an immutable slice of the blocks inside `target`.
    pub fn container_blocks(&self, target: ContainerTarget) -> Option<&[BlockNode]> {
        match target {
            ContainerTarget::Root => Some(&self.blocks),
            ContainerTarget::Container(container_id) => {
                let block = self.find_block(container_id)?;
                block.kind.children()
            }
            ContainerTarget::TableCell { table_id, row, col } => {
                let block = self.find_block(table_id)?;
                let table = block.kind.table_block()?;
                table
                    .rows
                    .get(row)
                    .and_then(|table_row| table_row.cells.get(col))
                    .map(|cell| cell.blocks.as_slice())
            }
        }
    }

    pub(crate) fn is_slotted_target(&self, target: ContainerTarget) -> bool {
        match target {
            ContainerTarget::Container(id) => self
                .find_block(id)
                .is_some_and(|block| block.kind.editable_slots().is_some()),
            _ => false,
        }
    }

    pub(crate) fn is_editable_slot(&self, id: BlockId) -> bool {
        self.locate_block(id)
            .is_some_and(|(parent, _)| self.is_slotted_target(parent))
    }

    /// Returns a mutable reference to the block list inside `target`.
    pub fn container_blocks_mut(&mut self, target: ContainerTarget) -> Option<&mut Vec<BlockNode>> {
        match target {
            ContainerTarget::Root => {
                self.block_index.invalidate();
                Some(&mut self.blocks)
            }
            ContainerTarget::Container(container_id) => {
                let valid_steps = {
                    let index = self.block_index.get_or_build_mut(&self.blocks);
                    index
                        .find(&self.blocks, container_id)
                        .and_then(|_| index.steps_to(container_id))
                };
                self.block_index.invalidate();
                let block = match valid_steps {
                    Some(steps) => {
                        BlockIndex::follow_steps_mut(&mut self.blocks, &steps, container_id)?
                    }
                    None => find_in_slice_mut(&mut self.blocks, container_id)?,
                };
                block.kind.children_mut()
            }
            ContainerTarget::TableCell { table_id, row, col } => {
                let valid_steps = {
                    let index = self.block_index.get_or_build_mut(&self.blocks);
                    index
                        .find(&self.blocks, table_id)
                        .and_then(|_| index.steps_to(table_id))
                };
                self.block_index.invalidate();
                let block = match valid_steps {
                    Some(steps) => {
                        BlockIndex::follow_steps_mut(&mut self.blocks, &steps, table_id)?
                    }
                    None => find_in_slice_mut(&mut self.blocks, table_id)?,
                };
                let table = block.kind.table_block_mut()?;
                table
                    .rows
                    .get_mut(row)
                    .and_then(|table_row| table_row.cells.get_mut(col))
                    .map(|cell| &mut cell.blocks)
            }
        }
    }

    pub fn toggle_heading_collapsed(&mut self, id: BlockId) -> Option<bool> {
        let block = self.find_block_mut(id)?;
        let mut heading = block.kind.heading_data()?;
        heading.collapsed = !heading.collapsed;
        let state = heading.collapsed;
        *block.kind.data_mut() = CustomPayload::typed(heading);
        block.bump_version();
        self.sync_generation.bump();
        Some(state)
    }

    /// Toggles the checked state of a checklist list item, returning the new state.
    pub fn toggle_checklist_item(&mut self, id: BlockId) -> Option<bool> {
        let block = self.find_block_mut(id)?;
        let mut item = block.kind.list_item_data()?;
        let is_checked = item.checked.as_mut()?;
        *is_checked = !*is_checked;
        let state = *is_checked;
        *block.kind.data_mut() = CustomPayload::typed(item);
        block.bump_version();
        self.sync_generation.bump();
        Some(state)
    }

    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let mut document: Self = serde_json::from_str(json)?;
        for block in &mut document.blocks {
            promote_builtin_block_payloads(block);
        }
        Ok(document)
    }
}

fn promote_builtin_block_payloads(block: &mut BlockNode) {
    match &mut block.kind {
        BlockKind::Text { kind, data, .. } => {
            if let Some(interned) = kinds::intern_builtin_kind(kind.as_ref()) {
                *kind = interned;
            }
            if !data.is_typed() {
                match kind.as_ref() {
                    block_kinds::HEADING => {
                        if let Some(parsed) = data.as_typed::<HeadingData>() {
                            *data = CustomPayload::typed(parsed.into_owned());
                        }
                    }
                    block_kinds::LIST_ITEM => {
                        if let Some(parsed) = data.as_typed::<ListItemData>() {
                            *data = CustomPayload::typed(parsed.into_owned());
                        }
                    }
                    block_kinds::CODE_BLOCK => {
                        if let Some(parsed) = data.as_typed::<CodeBlockData>() {
                            *data = CustomPayload::typed(parsed.into_owned());
                        }
                    }
                    _ => {}
                }
            }
        }
        BlockKind::Container { kind, children, .. } => {
            if let Some(interned) = kinds::intern_builtin_kind(kind.as_ref()) {
                *kind = interned;
            }
            for child in children {
                promote_builtin_block_payloads(child);
            }
        }
        BlockKind::Grid { kind, table, .. } => {
            if let Some(interned) = kinds::intern_builtin_kind(kind.as_ref()) {
                *kind = interned;
            }
            for row in &mut table.rows {
                for cell in &mut row.cells {
                    for child in &mut cell.blocks {
                        promote_builtin_block_payloads(child);
                    }
                }
            }
        }
        BlockKind::Leaf { kind, .. } => {
            if let Some(interned) = kinds::intern_builtin_kind(kind.as_ref()) {
                *kind = interned;
            }
        }
    }
}
