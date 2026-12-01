//! Reversible [`Transaction`] / [`Step`] document mutations, [`ChangeSet`] reporting, and
//! coalesced undo/redo [`History`].

use crate::model::block::{
    BlockId, BlockKind, BlockNode, BlockShape, BlockShapeKind, BlockSpec, CodeBlockData,
    ColumnSpec, ContainerTarget, Document, TableBlock, TableBorderStyle, TableCell, TableRow,
    block_kinds,
};
use crate::model::inline::{InlineContent, InlineObject, InlineObjectId, InlineSpec, StyleSpan};
use crate::model::payload::CustomPayload;
use crate::model::selection::{Affinity, DocPos, DocumentSelection, PathSegment};
use crate::model::style::{
    BlockStyle, DocumentLayoutConfig, InlineStyle, NamedStyle, SharedStr, StyleId,
};
use smallvec::SmallVec;
use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
#[cfg(not(target_family = "wasm"))]
/// Monotonic timestamp type used for [`History`] coalescing windows.
pub type HistoryInstant = std::time::Instant;
#[cfg(target_family = "wasm")]
/// Monotonic timestamp type used for [`History`] coalescing windows on WebAssembly.
pub type HistoryInstant = web_time::Instant;

/// Atomic, reversible document mutation step.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Step {
    InsertText {
        block_id: BlockId,
        offset: usize,
        text: String,
        style: Option<InlineStyle>,
    },
    InsertContent {
        block_id: BlockId,
        offset: usize,
        content: InlineContent,
    },
    RestoreInlineContent {
        block_id: BlockId,
        offset: usize,
        content: InlineContent,
    },
    DeleteRange {
        block_id: BlockId,
        range: Range<usize>,
    },
    ApplyInlineStyle {
        block_id: BlockId,
        range: Range<usize>,
        style: InlineStyle,
    },
    RestoreSpans {
        block_id: BlockId,
        spans: Vec<StyleSpan>,
    },
    SetBlockStyle {
        block_id: BlockId,
        style: BlockStyle,
    },
    SetBlockKind {
        block_id: BlockId,
        kind: BlockKind,
    },
    /// Replaces only the custom payload on `block_id` when its semantic kind and shape match.
    ///
    /// Preserves the block ID, style, width mode, and any inline content, children, or grid table.
    /// Does not mark the change set as structural.
    UpdateBlockData {
        block_id: BlockId,
        expected_kind: SharedStr,
        expected_shape: BlockShapeKind,
        data: CustomPayload,
    },
    InsertBlock {
        index: usize,
        block: BlockNode,
    },
    RemoveBlock {
        index: usize,
    },
    InsertBlockIn {
        target: ContainerTarget,
        index: usize,
        block: BlockNode,
    },
    RemoveBlockIn {
        target: ContainerTarget,
        index: usize,
    },
    MoveBlockIn {
        target: ContainerTarget,
        from: usize,
        to: usize,
    },
    SetHeadingCollapseDefault {
        block_id: BlockId,
        collapsed: bool,
    },
    SetDocumentLayout(Box<DocumentLayoutConfig>),
    ToggleChecklist {
        block_id: BlockId,
    },
    UpdateInlineObject {
        block_id: BlockId,
        object_id: InlineObjectId,
        object: InlineObject,
    },
    UpdateNamedStyle {
        style_id: StyleId,
        style: Option<NamedStyle>,
    },
    SetAnchors {
        anchors: crate::model::anchors::AnchorStore,
    },
    MapSplitAnchors {
        block_id: BlockId,
        offset: usize,
        new_block_id: BlockId,
    },
    MapMergeAnchors {
        block_id: BlockId,
        offset: usize,
        source_block_id: BlockId,
        source_offset: usize,
    },
    SetComponents {
        components: crate::model::components::ComponentStore,
    },
    SetListNumbering {
        block_id: BlockId,
        numbering: Option<crate::model::edit::structure::ListNumbering>,
    },
}

impl Step {
    /// Builds a reversible, payload-only block update checked against [`BlockSpec`] `S`.
    pub fn update_block_data<S: BlockSpec>(block_id: BlockId, data: S::Data) -> Self {
        Self::UpdateBlockData {
            block_id,
            expected_kind: Arc::from(S::KIND),
            expected_shape: S::Shape::KIND,
            data: CustomPayload::typed(data),
        }
    }

    /// Builds a reversible, checked inline object payload update using [`Step::UpdateInlineObject`].
    pub fn update_inline_data<S: InlineSpec>(
        block_id: BlockId,
        object_id: InlineObjectId,
        data: S::Data,
    ) -> Self {
        Self::UpdateInlineObject {
            block_id,
            object_id,
            object: InlineObject::custom::<S>(data),
        }
    }
}

/// Atomic sequence of [`Step`] mutations paired with optional before/after selections.
#[derive(Clone, Debug, PartialEq)]
pub struct Transaction {
    pub steps: Vec<Step>,
    pub selection_before: Option<DocumentSelection>,
    pub selection_after: Option<DocumentSelection>,
}

impl Transaction {
    pub fn new(steps: Vec<Step>) -> Self {
        Self {
            steps,
            selection_before: None,
            selection_after: None,
        }
    }

    pub fn with_selections(
        mut self,
        before: Option<DocumentSelection>,
        after: Option<DocumentSelection>,
    ) -> Self {
        self.selection_before = before;
        self.selection_after = after;
        self
    }
}

/// Summary of blocks and layout metadata invalidated by applying a [`Transaction`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangeSet {
    pub dirty_blocks: SmallVec<[BlockId; 4]>,
    pub structure_changed: bool,
    pub layout_changed: bool,
}
impl ChangeSet {
    /// Whether the transaction changed persisted document content or metadata.
    pub fn document_changed(&self) -> bool {
        !self.dirty_blocks.is_empty() || self.structure_changed || self.layout_changed
    }

    fn mark_dirty(&mut self, id: BlockId) {
        if !self.dirty_blocks.contains(&id) {
            self.dirty_blocks.push(id);
        }
    }
}

/// Outcome of [`Document::next_table_cell_pos`] when stepping between table cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TableCellStep {
    /// Move the caret to the adjacent cell position.
    MoveTo(DocPos),
    /// Reached the start or end boundary of the table.
    AtBoundary,
}

/// Result of a collapsed boundary deletion or block-exit request.
///
/// Distinguishes document mutations from non-destructive caret moves (for example pressing
/// Backspace immediately after a table or non-empty code block enters it without modifying text).
#[derive(Clone, Debug, PartialEq)]
pub enum BoundaryDeleteOutcome {
    Edit(Box<Transaction>),
    MoveSelection(Box<DocumentSelection>),
}

/// Output of [`Document::apply`], containing the [`ChangeSet`] and the reversible inverse [`Transaction`].
#[derive(Clone, Debug)]
pub struct AppliedTransaction {
    pub change_set: ChangeSet,
    pub inverse: Transaction,
}

mod table_cell_edits;
use table_cell_edits::{
    collect_editable_slots, contains_block_id, default_blockquote_style,
    default_horizontal_rule_style, remove_path_segment_from_pos,
};
mod apply;
mod block_edits;
mod boundary_edits;
mod table_rows_and_columns;
mod text_edits;

mod history;
pub use history::{History, HistoryMergeGroup, HistorySavepoint};
use history::{
    bump_blocks_using_named_style, insert_path_ancestor_in_selection,
    remove_path_segment_from_selection,
};
