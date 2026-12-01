//! Pure-Rust CQRS query model for inspecting [`Document`] and [`DocumentSelection`] state,
//! extracting derived views, exporting via [`DocumentCodec`], and defining typed
//! [`ExtensionQuery`] contracts.

use crate::model::anchors::{AnchorId, Bookmark, footnote_reference_id_from_payload};
use crate::model::block::{BlockId, BlockKind, BlockNode, Document, ListKind, block_kinds};
use crate::model::clipboard::{
    ClipboardCustomFormatter, ClipboardFragment, DefaultClipboardFormatter,
};
use crate::model::codec::{CodecError, DocumentCodec, DynamicDocumentCodec, EncodedDocument};
use crate::model::command::MarkKind;
use crate::model::components::{ComponentStore, DROPDOWN_KIND, PLACEHOLDER_KIND, VARIABLE_KIND};
use crate::model::inline::OBJECT_REPLACEMENT_CHAR;
use crate::model::navigation::{SearchMatch, SearchOptions, find_matches};
use crate::model::payload::CustomPayload;
use crate::model::selection::{DocPos, DocumentSelection, PathSegment, SelectionValue};
use crate::model::style::{LinkTarget, ResolvedTextStyle, RgbaColor, SharedStr, TextAlign};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::cell::OnceCell;
use std::collections::HashMap;
use std::fmt;
use std::ops::Range;

/// Typed downstream read-only query registered on an `ExtensionRegistry` and executed on `&self`.
pub trait ExtensionQuery: Any + Send + Sync + fmt::Debug + 'static {
    /// Stable dot-namespaced query identifier (for example `"acme.callout.count"`).
    const ID: &'static str;
    /// Concrete Rust value returned to callers.
    type Output: Any + 'static;
}

/// Failure returned when executing a registered [`ExtensionQuery`] fails lookup or type checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QueryError {
    /// No handler is registered for this query identifier.
    UnregisteredQuery,
    /// The query identifier is registered for a different Rust query or output type.
    MismatchedQueryType,
}

impl fmt::Display for QueryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnregisteredQuery => formatter.write_str("extension query is not registered"),
            Self::MismatchedQueryType => {
                formatter.write_str("extension query type or output type mismatch")
            }
        }
    }
}

impl std::error::Error for QueryError {}

/// Read-only pure-model context supplied when executing a [`ModelQuery`].
pub struct ModelQueryContext<'document> {
    document: &'document Document,
    selection: Option<&'document DocumentSelection>,
    clipboard_formatter: Option<&'document dyn ClipboardCustomFormatter>,
    exact_selection_text: Option<&'document dyn Fn() -> Option<&'document str>>,
}

impl<'document> ModelQueryContext<'document> {
    /// Creates a model query context for `document` and optional `selection`.
    pub fn new(
        document: &'document Document,
        selection: Option<&'document DocumentSelection>,
    ) -> Self {
        Self {
            document,
            selection,
            clipboard_formatter: None,
            exact_selection_text: None,
        }
    }

    /// Attaches a custom clipboard formatter (such as a view's extension/component formatter).
    pub fn with_clipboard_formatter(
        mut self,
        formatter: &'document dyn ClipboardCustomFormatter,
    ) -> Self {
        self.clipboard_formatter = Some(formatter);
        self
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn with_exact_selection_text(
        mut self,
        selection_text: &'document dyn Fn() -> Option<&'document str>,
    ) -> Self {
        self.exact_selection_text = Some(selection_text);
        self
    }

    /// Borrows the queried [`Document`].
    pub fn document(&self) -> &'document Document {
        self.document
    }

    /// Borrows the active [`DocumentSelection`], if any.
    pub fn selection(&self) -> Option<&'document DocumentSelection> {
        self.selection
    }

    /// Borrows the attached [`ClipboardCustomFormatter`], if any.
    pub fn clipboard_formatter(&self) -> Option<&'document dyn ClipboardCustomFormatter> {
        self.clipboard_formatter
    }

    /// Executes a [`ModelQuery`] against this context.
    pub fn query<Q: ModelQuery>(&self, query: Q) -> Q::Output {
        query.execute(self)
    }
}

impl Document {
    /// Executes a pure-model [`ModelQuery`] against this document and optional `selection`.
    pub fn query<Q: ModelQuery>(
        &self,
        selection: Option<&DocumentSelection>,
        query: Q,
    ) -> Q::Output {
        ModelQueryContext::new(self, selection).query(query)
    }
}

/// Pure-Rust read-only query evaluated against [`ModelQueryContext`].
///
/// Every `ModelQuery` can be executed both headlessly on [`Document`] / [`ModelQueryContext`] and
/// through `RichDocumentView::query`.
pub trait ModelQuery {
    /// Stable dot-namespaced identifier for diagnostics and tooling.
    const ID: &'static str;
    /// Typed value produced by this query.
    type Output;

    /// Evaluates this query against `context`.
    fn execute(self, context: &ModelQueryContext<'_>) -> Self::Output;
}

/// Describes the active table cell or grid selection context for host toolbars.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveTableContext {
    pub table_id: BlockId,
    pub row: usize,
    pub visual_col: usize,
    pub cell_index: usize,
    pub can_merge: bool,
    pub can_split: bool,
}

/// High-level classification of the active selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SelectionKind {
    None,
    Caret,
    TextRange,
    TableCells,
}

/// Snapshot of active inline and block formatting across the current caret or selection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FormattingSnapshot {
    pub active_inline_style: Option<ResolvedTextStyle>,
    pub active_link: Option<LinkTarget>,
    pub bold: Option<SelectionValue<bool>>,
    pub italic: Option<SelectionValue<bool>>,
    pub underline: Option<SelectionValue<bool>>,
    pub strikethrough: Option<SelectionValue<bool>>,
    pub inline_code: Option<SelectionValue<bool>>,
    pub superscript: Option<SelectionValue<bool>>,
    pub subscript: Option<SelectionValue<bool>>,
    pub font_family: Option<SelectionValue<SharedStr>>,
    pub font_size_pt: Option<SelectionValue<f32>>,
    pub text_color: Option<SelectionValue<RgbaColor>>,
    pub text_align: Option<SelectionValue<TextAlign>>,
    pub heading_level: Option<SelectionValue<Option<u8>>>,
    pub active_list_kind: Option<ListKind>,
    pub in_blockquote: Option<SelectionValue<bool>>,
    pub active_code_block: Option<(BlockId, Option<String>)>,
}

impl FormattingSnapshot {
    /// Returns the tri-state selection status for `mark`.
    pub const fn mark_state(&self, mark: MarkKind) -> Option<SelectionValue<bool>> {
        match mark {
            MarkKind::Bold => self.bold,
            MarkKind::Italic => self.italic,
            MarkKind::Underline => self.underline,
            MarkKind::Strikethrough => self.strikethrough,
            MarkKind::InlineCode => self.inline_code,
            MarkKind::Superscript => self.superscript,
            MarkKind::Subscript => self.subscript,
        }
    }

    /// Returns `true` when `mark` is uniformly active across the caret or selection.
    pub fn is_mark_active(&self, mark: MarkKind) -> bool {
        self.mark_state(mark) == Some(SelectionValue::Uniform(true))
    }
}

/// Query returning [`FormattingSnapshot`] for the active caret or selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormattingState;

impl ModelQuery for FormattingState {
    const ID: &'static str = "rich.query.formatting_state";
    type Output = FormattingSnapshot;

    fn execute(self, context: &ModelQueryContext<'_>) -> Self::Output {
        compute_formatting_snapshot(context.document(), context.selection())
    }
}

/// Snapshot describing the current selection, focused leaf block, and table cell context.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SelectionSnapshot {
    pub selection: Option<DocumentSelection>,
    pub kind: SelectionKind,
    pub active_block_id: Option<BlockId>,
    pub table_context: Option<ActiveTableContext>,
}

/// Query returning [`SelectionSnapshot`] for the active selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionState;

impl ModelQuery for SelectionState {
    const ID: &'static str = "rich.query.selection_state";
    type Output = SelectionSnapshot;

    fn execute(self, context: &ModelQueryContext<'_>) -> Self::Output {
        let selection = context.selection();
        let (kind, active_block_id) = match selection {
            None => (SelectionKind::None, None),
            Some(DocumentSelection::Text { anchor, focus, .. }) => {
                let kind = if anchor == focus {
                    SelectionKind::Caret
                } else {
                    SelectionKind::TextRange
                };
                (kind, focus.leaf_block_id())
            }
            Some(DocumentSelection::TableCells {
                table_id,
                focus_cell,
                ..
            }) => {
                let block_id = first_pos_in_table_cell(context.document(), *table_id, *focus_cell)
                    .and_then(|pos| pos.leaf_block_id());
                (SelectionKind::TableCells, block_id)
            }
        };
        SelectionSnapshot {
            selection: selection.cloned(),
            kind,
            active_block_id,
            table_context: compute_active_table_context(context.document(), selection),
        }
    }
}

/// Query returning the active selection as a structured [`ClipboardFragment`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectedFragment;

impl ModelQuery for SelectedFragment {
    const ID: &'static str = "rich.query.selected_fragment";
    type Output = Option<ClipboardFragment>;

    fn execute(self, context: &ModelQueryContext<'_>) -> Self::Output {
        let selection = context.selection()?;
        context.document().extract_selection_fragment(selection)
    }
}

/// Query returning the active selection as plain UTF-8 text (TSV for multi-cell tables).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectedPlainText;

impl ModelQuery for SelectedPlainText {
    const ID: &'static str = "rich.query.selected_plain_text";
    type Output = Option<String>;

    fn execute(self, context: &ModelQueryContext<'_>) -> Self::Output {
        if let Some(selection_text) = context.exact_selection_text {
            return selection_text().map(str::to_owned);
        }
        let fragment = SelectedFragment.execute(context)?;
        if let Some(formatter) = context.clipboard_formatter() {
            Some(fragment.to_plain_text_with(formatter))
        } else {
            let fallback = ModelClipboardFormatter::new(context.document());
            Some(fragment.to_plain_text_with(&fallback))
        }
    }
}

/// Query returning the active selection as normalized semantic HTML.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectedHtml;

impl ModelQuery for SelectedHtml {
    const ID: &'static str = "rich.query.selected_html";
    type Output = Option<String>;

    fn execute(self, context: &ModelQueryContext<'_>) -> Self::Output {
        let fragment = SelectedFragment.execute(context)?;
        if let Some(formatter) = context.clipboard_formatter() {
            Some(fragment.to_html_with(formatter))
        } else {
            let fallback = ModelClipboardFormatter::new(context.document());
            Some(fragment.to_html_with(&fallback))
        }
    }
}

/// Query returning the entire document as plain UTF-8 text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlainText;

impl ModelQuery for PlainText {
    const ID: &'static str = "rich.query.plain_text";
    type Output = String;

    fn execute(self, context: &ModelQueryContext<'_>) -> Self::Output {
        let fragment = ClipboardFragment::from_document(context.document());
        if let Some(formatter) = context.clipboard_formatter() {
            fragment.to_plain_text_with(formatter)
        } else {
            let fallback = ModelClipboardFormatter::new(context.document());
            fragment.to_plain_text_with(&fallback)
        }
    }
}

/// Heading entry in a document outline.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutlineEntry {
    pub block_id: BlockId,
    pub level: u8,
    pub text: String,
    pub collapsed: bool,
    pub visible: bool,
}

/// Query returning all document headings in reading order along with collapse visibility.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentOutline;

impl ModelQuery for DocumentOutline {
    const ID: &'static str = "rich.query.document_outline";
    type Output = Vec<OutlineEntry>;

    fn execute(self, context: &ModelQueryContext<'_>) -> Self::Output {
        let document = context.document();
        let mut entries = Vec::new();
        for (block, visible) in document.blocks.iter().zip(document.top_level_visibility()) {
            collect_outline_entries(block, visible, &mut entries);
        }
        entries
    }
}

/// Aggregate structural and text counts across a [`Document`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentStatsSnapshot {
    pub word_count: usize,
    pub char_count: usize,
    pub block_count: usize,
    pub leaf_block_count: usize,
    pub heading_count: usize,
    pub table_count: usize,
}

/// Query returning [`DocumentStatsSnapshot`] for the current document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentStats;

impl ModelQuery for DocumentStats {
    const ID: &'static str = "rich.query.document_stats";
    type Output = DocumentStatsSnapshot;

    fn execute(self, context: &ModelQueryContext<'_>) -> Self::Output {
        let mut stats = DocumentStatsSnapshot::default();
        collect_document_stats(&context.document().blocks, &mut stats);
        stats
    }
}

/// Numbered footnote summary combining reading-order numbering and footnote body identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentFootnoteEntry {
    pub id: AnchorId,
    pub number: u32,
    pub body_block_id: BlockId,
}

/// Snapshot of durable bookmarks and reading-order numbered footnotes in a [`Document`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentAnchorsSnapshot {
    pub bookmarks: Vec<Bookmark>,
    pub footnotes: Vec<DocumentFootnoteEntry>,
}

/// Query returning bookmarks and numbered footnotes stored on the document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentAnchors;

impl ModelQuery for DocumentAnchors {
    const ID: &'static str = "rich.query.document_anchors";
    type Output = DocumentAnchorsSnapshot;

    fn execute(self, context: &ModelQueryContext<'_>) -> Self::Output {
        let document = context.document();
        let bookmarks = document.anchors.bookmarks().cloned().collect();
        let footnotes = document
            .anchors
            .numbered_document_notes(document)
            .into_iter()
            .filter_map(|note| {
                let body_block_id = document.anchors.footnote(note.id)?.block_id;
                Some(DocumentFootnoteEntry {
                    id: note.id,
                    number: note.number,
                    body_block_id,
                })
            })
            .collect();
        DocumentAnchorsSnapshot {
            bookmarks,
            footnotes,
        }
    }
}

/// Query returning the document's dropdown definitions and shared variables.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentComponents;

impl ModelQuery for DocumentComponents {
    const ID: &'static str = "rich.query.document_components";
    type Output = ComponentStore;

    fn execute(self, context: &ModelQueryContext<'_>) -> Self::Output {
        context.document().components.clone()
    }
}

/// Query finding all matches for `query` under `options` across the document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindMatches {
    pub query: String,
    pub options: SearchOptions,
}

impl FindMatches {
    /// Creates a search query using [`SearchOptions::default`].
    pub fn new(query: impl Into<String>) -> Self {
        Self {
            query: query.into(),
            options: SearchOptions::default(),
        }
    }

    /// Overrides the [`SearchOptions`] used for matching.
    pub fn with_options(mut self, options: SearchOptions) -> Self {
        self.options = options;
        self
    }
}

impl ModelQuery for FindMatches {
    const ID: &'static str = "rich.query.find_matches";
    type Output = Vec<SearchMatch>;

    fn execute(self, context: &ModelQueryContext<'_>) -> Self::Output {
        find_matches(context.document(), &self.query, self.options)
    }
}

/// Format-typed document export query over any [`DocumentCodec`].
#[derive(Clone, Copy, Debug)]
pub struct ExportDocument<'codec, C: DocumentCodec>(pub &'codec C);

impl<C: DocumentCodec> ModelQuery for ExportDocument<'_, C> {
    const ID: &'static str = "rich.query.export_document";
    type Output = Result<EncodedDocument<C::Format>, CodecError>;

    fn execute(self, context: &ModelQueryContext<'_>) -> Self::Output {
        self.0.encode(context.document())
    }
}

mod selection_and_document_queries;
pub use selection_and_document_queries::ExportDocumentDynamic;
pub(crate) use selection_and_document_queries::compute_active_table_context;
use selection_and_document_queries::{
    ModelClipboardFormatter, active_text_selection, collect_document_stats,
    collect_outline_entries, collect_resolved_styles, covered_leaf_ranges, first_pos_in_table_cell,
    mark_state_from_styles, resolve_active_inline_style, uniform_or_mixed,
};

mod formatting;
pub(crate) use formatting::compute_formatting_snapshot;

#[cfg(test)]
mod tests;
