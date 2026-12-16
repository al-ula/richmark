use super::*;
use std::sync::OnceLock;

pub(crate) fn intern_builtin_kind(kind: &str) -> Option<SharedStr> {
    static PARAGRAPH: OnceLock<SharedStr> = OnceLock::new();
    static HEADING: OnceLock<SharedStr> = OnceLock::new();
    static LIST_ITEM: OnceLock<SharedStr> = OnceLock::new();
    static CODE_BLOCK: OnceLock<SharedStr> = OnceLock::new();
    static BLOCKQUOTE: OnceLock<SharedStr> = OnceLock::new();
    static TABLE: OnceLock<SharedStr> = OnceLock::new();
    static HORIZONTAL_RULE: OnceLock<SharedStr> = OnceLock::new();

    match kind {
        block_kinds::PARAGRAPH => Some(Arc::clone(
            PARAGRAPH.get_or_init(|| Arc::from(block_kinds::PARAGRAPH)),
        )),
        block_kinds::HEADING => Some(Arc::clone(
            HEADING.get_or_init(|| Arc::from(block_kinds::HEADING)),
        )),
        block_kinds::LIST_ITEM => Some(Arc::clone(
            LIST_ITEM.get_or_init(|| Arc::from(block_kinds::LIST_ITEM)),
        )),
        block_kinds::CODE_BLOCK => Some(Arc::clone(
            CODE_BLOCK.get_or_init(|| Arc::from(block_kinds::CODE_BLOCK)),
        )),
        block_kinds::BLOCKQUOTE => Some(Arc::clone(
            BLOCKQUOTE.get_or_init(|| Arc::from(block_kinds::BLOCKQUOTE)),
        )),
        block_kinds::TABLE => Some(Arc::clone(
            TABLE.get_or_init(|| Arc::from(block_kinds::TABLE)),
        )),
        block_kinds::HORIZONTAL_RULE => Some(Arc::clone(
            HORIZONTAL_RULE.get_or_init(|| Arc::from(block_kinds::HORIZONTAL_RULE)),
        )),
        _ => None,
    }
}

fn shared_builtin_kind(kind: &'static str) -> SharedStr {
    intern_builtin_kind(kind).unwrap_or_else(|| Arc::from(kind))
}

/// Structural block shape with an open semantic `kind` identifier and typed [`CustomPayload`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum BlockKind {
    /// Text-bearing leaf block (paragraphs, headings, list items, code blocks, and custom text blocks).
    Text {
        kind: SharedStr,
        #[serde(default)]
        data: CustomPayload,
        content: InlineContent,
    },
    /// Vertical container of editable child blocks (blockquotes, callouts, toggles, admonitions).
    Container {
        kind: SharedStr,
        #[serde(default)]
        data: CustomPayload,
        children: Vec<BlockNode>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        editable_slots: Option<EditableSlots>,
    },
    /// Two-dimensional table/grid container.
    Grid {
        kind: SharedStr,
        #[serde(default)]
        data: CustomPayload,
        table: TableBlock,
    },
    /// Atomic non-text leaf block (horizontal rules, embeds, charts, custom widgets).
    Leaf {
        kind: SharedStr,
        #[serde(default)]
        data: CustomPayload,
    },
}

impl BlockKind {
    pub fn paragraph(content: InlineContent) -> Self {
        Self::Text {
            kind: shared_builtin_kind(block_kinds::PARAGRAPH),
            data: CustomPayload::empty(),
            content,
        }
    }

    pub fn heading(level: u8, collapsed: bool, content: InlineContent) -> Self {
        Self::Text {
            kind: shared_builtin_kind(block_kinds::HEADING),
            data: CustomPayload::typed(HeadingData {
                level: level.clamp(1, 6),
                collapsed,
            }),
            content,
        }
    }

    pub fn list_item(
        list_id: ListId,
        kind: ListKind,
        indent_level: u8,
        checked: Option<bool>,
        content: InlineContent,
    ) -> Self {
        Self::Text {
            kind: shared_builtin_kind(block_kinds::LIST_ITEM),
            data: CustomPayload::typed(ListItemData {
                list_id,
                kind,
                indent_level,
                checked,
            }),
            content,
        }
    }

    pub fn code_block(language: Option<String>, content: InlineContent) -> Self {
        Self::Text {
            kind: shared_builtin_kind(block_kinds::CODE_BLOCK),
            data: CustomPayload::typed(CodeBlockData { language }),
            content,
        }
    }

    pub fn blockquote(children: Vec<BlockNode>) -> Self {
        Self::Container {
            kind: shared_builtin_kind(block_kinds::BLOCKQUOTE),
            data: CustomPayload::empty(),
            children,
            editable_slots: None,
        }
    }

    pub fn table(table: TableBlock) -> Self {
        Self::Grid {
            kind: shared_builtin_kind(block_kinds::TABLE),
            data: CustomPayload::empty(),
            table,
        }
    }

    pub fn horizontal_rule() -> Self {
        Self::Leaf {
            kind: shared_builtin_kind(block_kinds::HORIZONTAL_RULE),
            data: CustomPayload::empty(),
        }
    }

    /// Constructs a custom text block bound to [`BlockSpec`] `S`.
    pub fn text<S: BlockSpec<Shape = block_shape::Text>>(
        data: S::Data,
        content: InlineContent,
    ) -> Self {
        Self::Text {
            kind: Arc::from(S::KIND),
            data: CustomPayload::typed(data),
            content,
        }
    }

    /// Constructs a custom container block bound to [`BlockSpec`] `S`.
    pub fn container<S: BlockSpec<Shape = block_shape::Container>>(
        data: S::Data,
        children: Vec<BlockNode>,
    ) -> Self {
        Self::Container {
            kind: Arc::from(S::KIND),
            data: CustomPayload::typed(data),
            children,
            editable_slots: None,
        }
    }

    /// Constructs a custom container with required, named native text slots.
    ///
    /// Each slot is one editable text block. Enter inserts a line break; structural edits cannot
    /// split, remove, reorder, or replace individual slots with non-text blocks. The container
    /// can still be copied, moved, or deleted as a whole.
    ///
    /// Returns `None` for no slots, blank or duplicate names, or non-text children.
    pub fn slotted_container<S: BlockSpec<Shape = block_shape::Container>>(
        data: S::Data,
        layout: EditableSlotLayout,
        slots: Vec<(SharedStr, BlockNode)>,
    ) -> Option<Self> {
        let (names, children): (Vec<_>, Vec<_>) = slots.into_iter().unzip();
        let editable_slots = EditableSlots { layout, names };
        if !editable_slots.matches_children(&children) {
            return None;
        }
        Some(Self::Container {
            kind: Arc::from(S::KIND),
            data: CustomPayload::typed(data),
            children,
            editable_slots: Some(editable_slots),
        })
    }

    /// Returns the fixed slot schema, if this is a slotted container.
    pub fn editable_slots(&self) -> Option<&EditableSlots> {
        match self {
            Self::Container { editable_slots, .. } => editable_slots.as_ref(),
            _ => None,
        }
    }

    /// Finds a native text child by its slot name.
    pub fn editable_slot(&self, name: &str) -> Option<&BlockNode> {
        let index = self
            .editable_slots()?
            .names()
            .iter()
            .position(|slot| slot.as_ref() == name)?;
        self.children()?.get(index)
    }

    /// Constructs a custom grid block bound to [`BlockSpec`] `S`.
    pub fn grid<S: BlockSpec<Shape = block_shape::Grid>>(data: S::Data, table: TableBlock) -> Self {
        Self::Grid {
            kind: Arc::from(S::KIND),
            data: CustomPayload::typed(data),
            table,
        }
    }

    /// Constructs a custom leaf block bound to [`BlockSpec`] `S`.
    pub fn leaf<S: BlockSpec<Shape = block_shape::Leaf>>(data: S::Data) -> Self {
        Self::Leaf {
            kind: Arc::from(S::KIND),
            data: CustomPayload::typed(data),
        }
    }

    pub(crate) fn raw_text(
        kind: impl Into<SharedStr>,
        data: CustomPayload,
        content: InlineContent,
    ) -> Self {
        Self::Text {
            kind: kind.into(),
            data,
            content,
        }
    }

    pub(crate) fn raw_container(
        kind: impl Into<SharedStr>,
        data: CustomPayload,
        children: Vec<BlockNode>,
    ) -> Self {
        Self::Container {
            kind: kind.into(),
            data,
            children,
            editable_slots: None,
        }
    }

    pub(crate) fn raw_grid(
        kind: impl Into<SharedStr>,
        data: CustomPayload,
        table: TableBlock,
    ) -> Self {
        Self::Grid {
            kind: kind.into(),
            data,
            table,
        }
    }

    pub(crate) fn raw_leaf(kind: impl Into<SharedStr>, data: CustomPayload) -> Self {
        Self::Leaf {
            kind: kind.into(),
            data,
        }
    }

    /// Returns the structural [`BlockShapeKind`] of this block.
    pub const fn shape_kind(&self) -> BlockShapeKind {
        match self {
            Self::Text { .. } => BlockShapeKind::Text,
            Self::Container { .. } => BlockShapeKind::Container,
            Self::Grid { .. } => BlockShapeKind::Grid,
            Self::Leaf { .. } => BlockShapeKind::Leaf,
        }
    }

    /// Performs a checked read of this block's payload against [`BlockSpec`] `S`.
    ///
    /// Distinguishes a wrong kind or shape from a corrupt or incompatible payload.
    pub fn read_data<S: BlockSpec>(&self) -> Result<Cow<'_, S::Data>, NodeDataError> {
        let actual_kind = self.semantic_kind();
        if actual_kind != S::KIND {
            return Err(NodeDataError::KindMismatch {
                expected: S::KIND,
                actual: actual_kind.to_owned(),
            });
        }
        let actual_shape = self.shape_kind();
        if actual_shape != S::Shape::KIND {
            return Err(NodeDataError::ShapeMismatch {
                kind: S::KIND,
                expected: S::Shape::KIND,
                actual: actual_shape,
            });
        }
        self.data()
            .try_as_typed::<S::Data>()
            .map_err(|error| NodeDataError::InvalidData {
                kind: S::KIND,
                message: error.to_string(),
            })
    }

    pub fn semantic_kind(&self) -> &str {
        match self {
            Self::Text { kind, .. }
            | Self::Container { kind, .. }
            | Self::Grid { kind, .. }
            | Self::Leaf { kind, .. } => kind.as_ref(),
        }
    }

    pub fn data(&self) -> &CustomPayload {
        match self {
            Self::Text { data, .. }
            | Self::Container { data, .. }
            | Self::Grid { data, .. }
            | Self::Leaf { data, .. } => data,
        }
    }

    pub fn data_mut(&mut self) -> &mut CustomPayload {
        match self {
            Self::Text { data, .. }
            | Self::Container { data, .. }
            | Self::Grid { data, .. }
            | Self::Leaf { data, .. } => data,
        }
    }

    pub fn inline_content(&self) -> Option<&InlineContent> {
        match self {
            Self::Text { content, .. } => Some(content),
            Self::Container { .. } | Self::Grid { .. } | Self::Leaf { .. } => None,
        }
    }

    pub fn inline_content_mut(&mut self) -> Option<&mut InlineContent> {
        match self {
            Self::Text { content, .. } => Some(content),
            Self::Container { .. } | Self::Grid { .. } | Self::Leaf { .. } => None,
        }
    }

    pub fn children(&self) -> Option<&[BlockNode]> {
        match self {
            Self::Container { children, .. } => Some(children),
            Self::Text { .. } | Self::Grid { .. } | Self::Leaf { .. } => None,
        }
    }

    pub fn children_mut(&mut self) -> Option<&mut Vec<BlockNode>> {
        match self {
            Self::Container { children, .. } => Some(children),
            Self::Text { .. } | Self::Grid { .. } | Self::Leaf { .. } => None,
        }
    }

    pub fn table_block(&self) -> Option<&TableBlock> {
        match self {
            Self::Grid { table, .. } => Some(table),
            Self::Text { .. } | Self::Container { .. } | Self::Leaf { .. } => None,
        }
    }

    pub fn table_block_mut(&mut self) -> Option<&mut TableBlock> {
        match self {
            Self::Grid { table, .. } => Some(table),
            Self::Text { .. } | Self::Container { .. } | Self::Leaf { .. } => None,
        }
    }

    pub fn is_paragraph(&self) -> bool {
        matches!(self, Self::Text { kind, .. } if kind.as_ref() == block_kinds::PARAGRAPH)
    }

    pub fn is_blockquote(&self) -> bool {
        matches!(self, Self::Container { kind, .. } if kind.as_ref() == block_kinds::BLOCKQUOTE)
    }

    pub fn is_horizontal_rule(&self) -> bool {
        matches!(self, Self::Leaf { kind, .. } if kind.as_ref() == block_kinds::HORIZONTAL_RULE)
    }

    pub fn is_builtin_table(&self) -> bool {
        matches!(self, Self::Grid { kind, .. } if kind.as_ref() == block_kinds::TABLE)
    }

    pub fn heading_data(&self) -> Option<HeadingData> {
        match self {
            Self::Text { kind, data, .. } if kind.as_ref() == block_kinds::HEADING => {
                data.as_typed::<HeadingData>().map(|value| *value)
            }
            _ => None,
        }
    }

    pub fn list_item_data(&self) -> Option<ListItemData> {
        match self {
            Self::Text { kind, data, .. } if kind.as_ref() == block_kinds::LIST_ITEM => {
                data.as_typed::<ListItemData>().map(|value| *value)
            }
            _ => None,
        }
    }

    pub fn code_block_data(&self) -> Option<Cow<'_, CodeBlockData>> {
        match self {
            Self::Text { kind, data, .. } if kind.as_ref() == block_kinds::CODE_BLOCK => {
                data.as_typed::<CodeBlockData>()
            }
            _ => None,
        }
    }
}
