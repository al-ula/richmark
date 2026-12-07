//! Command model unifying viewer interactions, GPUI actions, editing operations, and typed
//! downstream extension commands.
//!
//! # Breaking changes and wire compatibility
//!
//! * Built-in [`RichCommand`] variants preserve their existing Serde wire format.
//! * The raw `RichCommand::Custom { id, payload, mutates_document }` variant has been removed.
//!   Old raw custom command JSON fails deserialization, and [`RichCommand::Extension`] invocations
//!   return a serialization error. Extension commands are process-local typed values; consumers
//!   that need a wire protocol decode their own DTO and construct a typed command via
//!   [`RichCommand::extension`].

use crate::model::block::{BlockId, ColumnSpec, Document, ListKind};
use crate::model::clipboard::ClipboardFragment;
use crate::model::inline::{InlineObject, InlineObjectId};
use crate::model::selection::{DocPos, DocumentSelection};
use crate::model::style::{
    BlockStyle, Edges, HorizontalLayout, InlineStyle, LinkTarget, NamedStyle, StyleId, TextAlign,
};
use crate::model::transaction::ChangeSet;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::any::{Any, TypeId, type_name};
use std::fmt;
use std::sync::Arc;

/// Cardinal direction for caret navigation and deletion commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum MoveDirection {
    Backward,
    Forward,
    Up,
    Down,
}

/// Granularity for caret navigation and deletion commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum MoveUnit {
    Grapheme,
    Word,
    Paragraph,
    Line,
    LineBoundary,
    DocumentBoundary,
}

/// Toggleable inline formatting marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum MarkKind {
    Bold,
    Italic,
    Underline,
    Strikethrough,
    InlineCode,
    Superscript,
    Subscript,
}

mod extension_invocation;
pub use extension_invocation::{
    CommandEffect, CommandEffectKind, CommandResolution, Edit, ExtensionCommand,
    ExtensionInvocation, ReadOnly, ResolvedCommand, ResolvedCommandMeta,
};

mod command_effect_sealed {
    pub trait Sealed {}
}

/// Unified command representation for toolbar controls, keybindings, command palettes,
/// mouse interactions, editing mutations, and typed downstream extension commands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum RichCommand {
    // View & canvas commands
    SetHorizontalLayout(HorizontalLayout),
    SetMargins(Edges),
    SetZoom(f32),
    AdjustZoom(f32),
    /// Adjust zoom around a point in viewport-local pixels.
    AdjustZoomAt {
        delta: f32,
        viewport_x: f32,
        viewport_y: f32,
    },
    ResetZoom,
    ScrollBy {
        delta_x: f32,
        delta_y: f32,
    },
    ToggleDebugOverlay,

    /// Sets the saved default, not the collapse override in an individual view.
    SetHeadingCollapseDefault {
        block_id: BlockId,
        collapsed: bool,
    },

    // Navigation, selection, and reader interactions
    SetSelection(Option<Box<DocumentSelection>>),
    ClearSelection,
    SelectAll,
    SelectWordAt(DocPos),
    MoveCaret {
        direction: MoveDirection,
        unit: MoveUnit,
        extend_selection: bool,
    },
    CopySelection,
    CopyCodeBlock(BlockId),
    ActivateCodeBlockLanguage {
        block_id: BlockId,
    },
    OpenLink(String),
    ActivateSmartChip {
        block_id: BlockId,
        object_id: InlineObjectId,
    },
    ToggleHeadingCollapsed(BlockId),

    // History & Phase 2/3 document editing commands
    Undo,
    Redo,
    InsertText(String),
    /// Replaces an explicit document range without first changing the active selection.
    ReplaceText {
        range: Box<std::ops::Range<DocPos>>,
        text: String,
    },
    InsertInlineObject(InlineObject),
    ReplaceWithInlineObject {
        range: Box<std::ops::Range<DocPos>>,
        object: InlineObject,
    },
    ToggleChecklistItem(BlockId),
    ResizeInlineImage {
        block_id: BlockId,
        object_id: InlineObjectId,
        width_pt: f32,
        height_pt: f32,
    },
    /// Updates the source asset and alt text of an inline image while preserving its dimensions.
    UpdateInlineImage {
        block_id: BlockId,
        object_id: InlineObjectId,
        asset_id: crate::model::inline::ImageAssetId,
        alt: String,
    },
    /// Deletes an inline atomic object (such as an image) from `block_id`.
    DeleteInlineObject {
        block_id: BlockId,
        object_id: InlineObjectId,
    },
    Delete {
        direction: MoveDirection,
        unit: MoveUnit,
    },
    SplitBlock,
    ExitBlock,
    InsertSoftBreak,
    Indent,
    Outdent,
    ToggleMark(MarkKind),
    SetInlineStyle(InlineStyle),
    ClearFormatting,
    AdjustFontSize(f32),
    SetLink(Option<LinkTarget>),
    /// Updates or removes a hyperlink over an explicit UTF-8 byte range inside `block_id`.
    UpdateLinkRange {
        block_id: BlockId,
        range: std::ops::Range<usize>,
        text: Option<String>,
        target: Option<LinkTarget>,
    },
    SetBlockStyle(BlockStyle),
    UpdateNamedStyle {
        style_id: StyleId,
        style: NamedStyle,
    },
    SetHeading(Option<u8>),
    ToggleList(ListKind),
    ToggleBlockquote,
    ToggleCodeBlock,
    SetCodeBlockLanguage(Option<String>),
    /// Sets the syntax language on a specific code block without moving the active selection.
    SetCodeBlockLanguageFor {
        block_id: BlockId,
        language: Option<String>,
    },
    InsertHorizontalRule,
    /// Deletes a specific top-level block (such as a horizontal rule leaf block).
    DeleteBlock {
        block_id: BlockId,
    },
    InsertTable {
        rows: usize,
        columns: usize,
        with_header: bool,
    },
    SetTextAlign(TextAlign),
    PasteHtml {
        html: String,
        plain_text: Option<String>,
    },
    /// Same-process structured rich clipboard paste preserving custom node shapes and payloads.
    PasteFragment {
        fragment: ClipboardFragment,
        html_fallback: Option<String>,
        plain_text: Option<String>,
    },
    PasteText(String),

    // Phase 3 interactive table commands
    SetTableColumns {
        table_id: BlockId,
        columns: Vec<ColumnSpec>,
    },
    InsertTableRow {
        after: bool,
    },
    DeleteTableRow,
    InsertTableColumn {
        after: bool,
    },
    DeleteTableColumn,
    MergeTableCells,
    SplitTableCell,
    NavigateTableCell {
        forward: bool,
    },

    Navigation(crate::model::navigation::NavigationCommand),
    Grid(crate::model::edit::table::GridCommand),
    Component(crate::model::components::ComponentCommand),
    Structure(crate::model::edit::structure::StructureCommand),
    Anchor(crate::model::anchors::AnchorCommand),

    /// Opaque, type-checked downstream extension command routed through the unified dispatcher.
    Extension(ExtensionInvocation),
}

impl RichCommand {
    /// Wraps a typed [`ExtensionCommand`] inside the unified [`RichCommand`] pipeline.
    pub fn extension<C: ExtensionCommand>(command: C) -> Self {
        Self::Extension(ExtensionInvocation::new(command))
    }

    /// Performs a checked borrow of typed extension arguments when this command wraps `C`.
    pub fn extension_args<C: ExtensionCommand>(&self) -> Option<&C> {
        match self {
            Self::Extension(invocation) => invocation.args::<C>(),
            _ => None,
        }
    }

    /// Returns the effect classification of this command.
    pub fn effect(&self) -> CommandEffectKind {
        if self.is_document_mutation() {
            CommandEffectKind::Edit
        } else {
            CommandEffectKind::NonDocument
        }
    }

    /// Returns true when the command mutates document content or document styles.
    pub fn is_document_mutation(&self) -> bool {
        match self {
            Self::SetHorizontalLayout(_)
            | Self::SetMargins(_)
            | Self::SetHeadingCollapseDefault { .. }
            | Self::Undo
            | Self::Redo
            | Self::InsertText(_)
            | Self::ReplaceText { .. }
            | Self::InsertInlineObject(_)
            | Self::ReplaceWithInlineObject { .. }
            | Self::ToggleChecklistItem(_)
            | Self::ResizeInlineImage { .. }
            | Self::UpdateInlineImage { .. }
            | Self::DeleteInlineObject { .. }
            | Self::Delete { .. }
            | Self::SplitBlock
            | Self::ExitBlock
            | Self::InsertSoftBreak
            | Self::Indent
            | Self::Outdent
            | Self::ToggleMark(_)
            | Self::SetInlineStyle(_)
            | Self::ClearFormatting
            | Self::AdjustFontSize(_)
            | Self::SetLink(_)
            | Self::UpdateLinkRange { .. }
            | Self::SetBlockStyle(_)
            | Self::UpdateNamedStyle { .. }
            | Self::SetHeading(_)
            | Self::ToggleList(_)
            | Self::ToggleBlockquote
            | Self::ToggleCodeBlock
            | Self::SetCodeBlockLanguage(_)
            | Self::SetCodeBlockLanguageFor { .. }
            | Self::InsertHorizontalRule
            | Self::DeleteBlock { .. }
            | Self::InsertTable { .. }
            | Self::SetTextAlign(_)
            | Self::PasteHtml { .. }
            | Self::PasteFragment { .. }
            | Self::PasteText(_)
            | Self::SetTableColumns { .. }
            | Self::InsertTableRow { .. }
            | Self::DeleteTableRow
            | Self::InsertTableColumn { .. }
            | Self::DeleteTableColumn
            | Self::MergeTableCells
            | Self::SplitTableCell => true,
            Self::Navigation(command) => command.is_document_mutation(),
            Self::Grid(command) => command.is_document_mutation(),
            Self::Component(command) => command.is_document_mutation(),
            Self::Structure(command) => command.is_document_mutation(),
            Self::Anchor(command) => command.is_document_mutation(),
            Self::Extension(invocation) => invocation.effect() == CommandEffectKind::Edit,
            _ => false,
        }
    }

    /// Returns a stable dot-namespaced identifier for keymaps, palettes, middleware, and logging.
    pub fn command_id(&self) -> &'static str {
        match self {
            Self::SetHorizontalLayout(_) => "rich.view.set_horizontal_layout",
            Self::SetMargins(_) => "rich.view.set_margins",
            Self::SetZoom(_) => "rich.view.set_zoom",
            Self::AdjustZoom(_) | Self::AdjustZoomAt { .. } => "rich.view.adjust_zoom",
            Self::ResetZoom => "rich.view.reset_zoom",
            Self::ScrollBy { .. } => "rich.view.scroll_by",
            Self::ToggleDebugOverlay => "rich.view.toggle_debug_overlay",
            Self::SetSelection(_) => "rich.selection.set",
            Self::ClearSelection => "rich.selection.clear",
            Self::SelectAll => "rich.selection.select_all",
            Self::SelectWordAt(_) => "rich.selection.select_word",
            Self::MoveCaret { .. } => "rich.selection.move_caret",
            Self::CopySelection => "rich.clipboard.copy",
            Self::CopyCodeBlock(_) => "rich.clipboard.copy_code_block",
            Self::ActivateCodeBlockLanguage { .. } => "rich.view.activate_code_block_language",
            Self::OpenLink(_) => "rich.navigation.open_link",
            Self::ActivateSmartChip { .. } => "rich.navigation.activate_smart_chip",
            Self::ToggleHeadingCollapsed(_) => "rich.view.toggle_heading_collapsed",
            Self::SetHeadingCollapseDefault { .. } => "rich.document.set_heading_collapse_default",
            Self::Undo => "rich.history.undo",
            Self::Redo => "rich.history.redo",
            Self::InsertText(_) => "rich.edit.insert_text",
            Self::ReplaceText { .. } => "rich.edit.replace_text",
            Self::InsertInlineObject(_) => "rich.edit.insert_inline_object",
            Self::ReplaceWithInlineObject { .. } => "rich.edit.replace_with_inline_object",
            Self::ToggleChecklistItem(_) => "rich.edit.toggle_checklist_item",
            Self::ResizeInlineImage { .. } => "rich.edit.resize_inline_image",
            Self::UpdateInlineImage { .. } => "rich.edit.update_inline_image",
            Self::DeleteInlineObject { .. } => "rich.edit.delete_inline_object",
            Self::Delete { .. } => "rich.edit.delete",
            Self::SplitBlock => "rich.edit.split_block",
            Self::ExitBlock => "rich.edit.exit_block",
            Self::InsertSoftBreak => "rich.edit.insert_soft_break",
            Self::Indent => "rich.edit.indent",
            Self::Outdent => "rich.edit.outdent",
            Self::ToggleMark(_) => "rich.format.toggle_mark",
            Self::SetInlineStyle(_) => "rich.format.set_inline_style",
            Self::ClearFormatting => "rich.format.clear_formatting",
            Self::AdjustFontSize(_) => "rich.format.adjust_font_size",
            Self::SetLink(_) => "rich.format.set_link",
            Self::UpdateLinkRange { .. } => "rich.format.update_link_range",
            Self::SetBlockStyle(_) => "rich.format.set_block_style",
            Self::UpdateNamedStyle { .. } => "rich.format.update_named_style",
            Self::SetHeading(_) => "rich.format.set_heading",
            Self::ToggleList(_) => "rich.format.toggle_list",
            Self::ToggleBlockquote => "rich.format.toggle_blockquote",
            Self::ToggleCodeBlock => "rich.format.toggle_code_block",
            Self::SetCodeBlockLanguage(_) => "rich.format.set_code_block_language",
            Self::SetCodeBlockLanguageFor { .. } => "rich.format.set_code_block_language_for",
            Self::InsertHorizontalRule => "rich.edit.insert_horizontal_rule",
            Self::DeleteBlock { .. } => "rich.edit.delete_block",
            Self::InsertTable { .. } => "rich.table.insert",
            Self::SetTextAlign(_) => "rich.format.set_text_align",
            Self::PasteHtml { .. } => "rich.clipboard.paste_html",
            Self::PasteFragment { .. } => "rich.clipboard.paste_fragment",
            Self::PasteText(_) => "rich.clipboard.paste_text",
            Self::SetTableColumns { .. } => "rich.table.set_columns",
            Self::InsertTableRow { .. } => "rich.table.insert_row",
            Self::DeleteTableRow => "rich.table.delete_row",
            Self::InsertTableColumn { .. } => "rich.table.insert_column",
            Self::DeleteTableColumn => "rich.table.delete_column",
            Self::MergeTableCells => "rich.table.merge_cells",
            Self::SplitTableCell => "rich.table.split_cell",
            Self::NavigateTableCell { .. } => "rich.table.navigate_cell",
            Self::Navigation(command) => command.command_id(),
            Self::Grid(command) => command.command_id(),
            Self::Component(command) => command.command_id(),
            Self::Structure(command) => command.command_id(),
            Self::Anchor(command) => command.command_id(),
            Self::Extension(invocation) => invocation.id(),
        }
    }
}

mod interaction_policy;
pub use interaction_policy::{
    CommandSource, EditingFeatures, FormattingFeatures, InteractionPolicy, ReadingFeatures,
    TableEditingFeatures,
};

mod middleware;
pub use middleware::{CommandDecision, CommandMiddleware, CommandOutcome, MiddlewareContext};
