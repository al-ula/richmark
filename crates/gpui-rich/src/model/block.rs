//! Hierarchical [`Document`] and [`BlockNode`] tree, [`BlockKind`] structural shapes,
//! typed [`BlockSpec`] contracts, and table/grid structures.

use crate::model::components::{PLACEHOLDER_KIND, PlaceholderKind};
use crate::model::inline::{ChipKind, InlineContent, InlineObject};
use crate::model::payload::{CustomData, CustomPayload};
use crate::model::selection::{DocPos, PathSegment};
use crate::model::style::{
    BlockStyle, BlockWidth, DocumentLayoutConfig, Edges, RgbaColor, SharedStr, StyleId, StyleSheet,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

/// Structural shape of a [`BlockKind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BlockShapeKind {
    Leaf,
    Text,
    Container,
    Grid,
}

impl fmt::Display for BlockShapeKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Leaf => formatter.write_str("leaf"),
            Self::Text => formatter.write_str("text"),
            Self::Container => formatter.write_str("container"),
            Self::Grid => formatter.write_str("grid"),
        }
    }
}

mod block_shape_sealed {
    pub trait Sealed {}
}

/// Sealed trait identifying one of the four structural shapes supported by [`BlockKind`].
pub trait BlockShape: block_shape_sealed::Sealed + 'static {
    const KIND: BlockShapeKind;
}

/// Marker types implementing [`BlockShape`] for [`BlockSpec::Shape`].
pub mod block_shape {
    use super::{BlockShape, BlockShapeKind, block_shape_sealed};

    /// Atomic non-text leaf block shape (`BlockKind::Leaf`).
    pub struct Leaf;
    /// Editable inline text block shape (`BlockKind::Text`).
    pub struct Text;
    /// Vertical child-block container shape (`BlockKind::Container`).
    pub struct Container;
    /// Table/grid container shape (`BlockKind::Grid`).
    pub struct Grid;

    impl block_shape_sealed::Sealed for Leaf {}
    impl block_shape_sealed::Sealed for Text {}
    impl block_shape_sealed::Sealed for Container {}
    impl block_shape_sealed::Sealed for Grid {}

    impl BlockShape for Leaf {
        const KIND: BlockShapeKind = BlockShapeKind::Leaf;
    }

    impl BlockShape for Text {
        const KIND: BlockShapeKind = BlockShapeKind::Text;
    }

    impl BlockShape for Container {
        const KIND: BlockShapeKind = BlockShapeKind::Container;
    }

    impl BlockShape for Grid {
        const KIND: BlockShapeKind = BlockShapeKind::Grid;
    }
}

/// Error returned by checked node payload reads such as [`BlockKind::read_data`] and
/// [`crate::model::inline::InlineObject::read_data`].
///
/// Distinguishes a node having another kind or shape from a node matching the specification
/// whose payload cannot be decoded into the expected Rust type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeDataError {
    /// The node carries a different semantic kind identifier than the requested specification.
    KindMismatch {
        expected: &'static str,
        actual: String,
    },
    /// The block matches `kind` but has a different structural [`BlockShapeKind`].
    ShapeMismatch {
        kind: &'static str,
        expected: BlockShapeKind,
        actual: BlockShapeKind,
    },
    /// The node matches the specification's kind and shape, but its payload is invalid or incompatible.
    InvalidData { kind: &'static str, message: String },
}

impl fmt::Display for NodeDataError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KindMismatch { expected, actual } => {
                write!(
                    formatter,
                    "expected node kind '{expected}', found '{actual}'"
                )
            }
            Self::ShapeMismatch {
                kind,
                expected,
                actual,
            } => write!(
                formatter,
                "node kind '{kind}' expected {expected} shape, found {actual}"
            ),
            Self::InvalidData { kind, message } => {
                write!(
                    formatter,
                    "invalid payload for node kind '{kind}': {message}"
                )
            }
        }
    }
}

impl std::error::Error for NodeDataError {}

/// GPUI-free specification binding a custom block kind identifier to its structural [`BlockShape`]
/// and typed payload [`Self::Data`].
///
/// Constructors on [`BlockKind`] and [`Document`] enforce `Self::Shape` at compile time, while
/// [`BlockKind::read_data`] validates heterogeneous or deserialized nodes at runtime.
///
/// # Example
/// ```rust
/// use gpui_rich::model::block::{BlockKind, BlockSpec, block_shape};
/// use serde::{Deserialize, Serialize};
///
/// #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
/// struct CalloutData {
///     title: String,
/// }
///
/// struct CalloutSpec;
/// impl BlockSpec for CalloutSpec {
///     const KIND: &'static str = "callout";
///     type Shape = block_shape::Container;
///     type Data = CalloutData;
/// }
///
/// let kind = BlockKind::container::<CalloutSpec>(
///     CalloutData { title: "Note".into() },
///     Vec::new(),
/// );
/// assert_eq!(kind.read_data::<CalloutSpec>().unwrap().title, "Note");
/// ```
///
/// Passing the wrong shape or payload type fails at compile time:
/// ```compile_fail
/// use gpui_rich::model::block::{BlockKind, BlockSpec, block_shape};
/// use serde::{Deserialize, Serialize};
///
/// #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
/// struct CalloutData {
///     title: String,
/// }
///
/// struct CalloutSpec;
/// impl BlockSpec for CalloutSpec {
///     const KIND: &'static str = "callout";
///     type Shape = block_shape::Container;
///     type Data = CalloutData;
/// }
///
/// // Container spec cannot be constructed as a Leaf block.
/// let _ = BlockKind::leaf::<CalloutSpec>(CalloutData { title: "Note".into() });
/// ```
///
/// ```compile_fail
/// use gpui_rich::model::block::{BlockKind, BlockSpec, block_shape};
/// use serde::{Deserialize, Serialize};
///
/// #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
/// struct CalloutData {
///     title: String,
/// }
///
/// struct CalloutSpec;
/// impl BlockSpec for CalloutSpec {
///     const KIND: &'static str = "callout";
///     type Shape = block_shape::Container;
///     type Data = CalloutData;
/// }
///
/// // Wrong payload type cannot be passed to CalloutSpec constructor.
/// let _ = BlockKind::container::<CalloutSpec>("not callout data", Vec::new());
/// ```
pub trait BlockSpec: 'static {
    /// Stable persisted kind identifier stored in [`BlockKind`].
    const KIND: &'static str;
    /// Sealed structural shape required for this block kind.
    type Shape: BlockShape;
    /// Typed payload persisted as JSON and borrowed directly when stored in memory.
    type Data: CustomData + Clone + DeserializeOwned + 'static;
}

/// Built-in semantic kind identifiers for [`BlockKind`].
pub mod block_kinds {
    /// Standard body paragraph (`BlockKind::Text`).
    pub const PARAGRAPH: &str = "paragraph";
    /// Section heading (`BlockKind::Text`, metadata [`super::HeadingData`]).
    pub const HEADING: &str = "heading";
    /// Bullet, ordered, or checklist item (`BlockKind::Text`, metadata [`super::ListItemData`]).
    pub const LIST_ITEM: &str = "list_item";
    /// Fenced or indented code block (`BlockKind::Text`, metadata [`super::CodeBlockData`]).
    pub const CODE_BLOCK: &str = "code_block";
    /// Quoted child-block container (`BlockKind::Container`).
    pub const BLOCKQUOTE: &str = "blockquote";
    /// Multi-row, multi-column table (`BlockKind::Grid`).
    pub const TABLE: &str = "table";
    /// Thematic horizontal divider (`BlockKind::Leaf`).
    pub const HORIZONTAL_RULE: &str = "horizontal_rule";
}

/// Built-in typed metadata for [`block_kinds::HEADING`] text blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct HeadingData {
    pub level: u8,
    pub collapsed: bool,
}

impl HeadingData {
    /// Creates heading metadata for `level` and collapse state.
    pub const fn new(level: u8, collapsed: bool) -> Self {
        Self { level, collapsed }
    }
}

/// Built-in typed metadata for [`block_kinds::LIST_ITEM`] text blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ListItemData {
    pub list_id: ListId,
    pub kind: ListKind,
    pub indent_level: u8,
    pub checked: Option<bool>,
}

impl ListItemData {
    /// Creates list item metadata.
    pub const fn new(
        list_id: ListId,
        kind: ListKind,
        indent_level: u8,
        checked: Option<bool>,
    ) -> Self {
        Self {
            list_id,
            kind,
            indent_level,
            checked,
        }
    }
}

/// Built-in typed metadata for [`block_kinds::CODE_BLOCK`] text blocks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct CodeBlockData {
    pub language: Option<String>,
}

impl CodeBlockData {
    /// Creates code block metadata with an optional language tag.
    pub fn new(language: Option<String>) -> Self {
        Self { language }
    }
}

/// Stable, monotonically allocated identifier for a [`BlockNode`] or [`TableCell`] within a [`Document`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BlockId(pub u64);

/// Identifies a block list within the document tree (top-level or nested inside a container).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ContainerTarget {
    /// Top-level `Document::blocks`.
    Root,
    /// Children of any [`BlockKind::Container`] (blockquote or custom container) with the given [`BlockId`].
    Container(BlockId),
    /// Children of a specific cell inside a [`BlockKind::Grid`].
    TableCell {
        table_id: BlockId,
        row: usize,
        col: usize,
    },
}

/// Identifier grouping contiguous list items that share numbering state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ListId(pub u64);

/// Numbering format for [`ListKind::Ordered`] lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NumberStyle {
    Decimal,
    LowerAlpha,
    LowerRoman,
}

/// Marker style for a [`block_kinds::LIST_ITEM`] block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ListKind {
    Bullet,
    Ordered(NumberStyle),
    Checklist,
}

mod table_types;
pub use table_types::{
    CellVAlign, ColumnSpec, TableBlock, TableBorderStyle, TableCell, TableCellPlacement, TableRow,
};

/// Visual arrangement of the fixed text children in a custom container.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EditableSlotLayout {
    Stack,
    /// Equal-width columns in document order. Narrow containers fall back to a stack.
    SideBySide,
}

/// Names indexed by direct child order, independent of block IDs and visual placement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditableSlots {
    layout: EditableSlotLayout,
    names: Vec<SharedStr>,
}

impl EditableSlots {
    pub const fn layout(&self) -> EditableSlotLayout {
        self.layout
    }

    pub fn names(&self) -> &[SharedStr] {
        &self.names
    }

    pub(crate) fn matches_children(&self, children: &[BlockNode]) -> bool {
        self.valid_names(children.len())
            && children
                .iter()
                .all(|child| child.kind.inline_content().is_some())
    }

    pub(crate) fn valid_names(&self, count: usize) -> bool {
        count > 0
            && self.names.len() == count
            && self
                .names
                .iter()
                .enumerate()
                .all(|(index, name)| !name.trim().is_empty() && !self.names[..index].contains(name))
    }
}

mod kinds;
pub use kinds::BlockKind;

mod document_tree;
pub use document_tree::{BlockNode, Document};

mod tree_lookup;
use tree_lookup::{
    BlockIndex, BlockIndexCache, build_path_in_slice, collect_leaves_in_slice, find_in_slice,
    find_in_slice_mut, locate_in_slice, max_block_id_in_node, max_list_id_in_slice,
};
