//! Source-backed editing, independent of the native rich document format.

use crate::model::block::BlockNode;
use crate::model::command::RichCommand;
use crate::model::decoration::DecorationWriter;
use crate::model::inline::StyleSpan;
use crate::model::style::BlockStyle;
use std::ops::Range;

mod buffer;
pub use buffer::{
    AppliedSourceEdit, SourceBias, SourceBuffer, SourceChange, SourceChangeSet, SourceEdit,
    SourceEditError,
};

/// Visual properties of a source line. Ranges are grapheme-aligned and line-local.
/// No part of this output is written to the source file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SourceLinePresentation {
    pub line: usize,
    pub style: BlockStyle,
    pub hidden: Vec<Range<usize>>,
}

/// Rich source-derived presentation. All ranges refer to the unmodified source.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SourceRichPresentation {
    pub lines: Vec<SourceLinePresentation>,
    pub inline_styles: Vec<SourceInlinePresentation>,
    pub blocks: Vec<SourceBlockPresentation>,
    /// Ordered, non-overlapping ranges of interior physical lines omitted in formatted mode.
    /// These must not intersect projected blocks. Adjacent blocks supply their own spacing.
    pub hidden_lines: Vec<Range<usize>>,
    /// Ordered, non-overlapping ranges of non-rendering metadata lines omitted in formatted mode.
    /// These may appear at BOF or EOF, stay visible while intersected by the selection, and are
    /// protected from accidental deletion across adjacent block boundaries.
    pub protected_hidden_lines: Vec<Range<usize>>,
}

/// Inline [`StyleSpan`] overrides projected onto a single physical source line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SourceInlinePresentation {
    pub line: usize,
    /// Sorted, non-overlapping byte slices of the original source line.
    /// Plain gaps need not be included.
    pub spans: Vec<StyleSpan>,
}

/// How a projected block behaves when clicked or focused in source-preserving mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SourceBlockInteraction {
    /// Stays rendered and directly interactable like normal rich mode. Only
    /// `reveal_source(true)` expands it to raw source lines.
    #[default]
    Interactive,
    /// Expands back to raw source lines whenever clicked or intersected by the selection.
    CollapseOnFocus,
}

/// Byte mapping for a projected inline block that copies source text with substitutions.
/// Both endpoints of a substitution are caret stops; interior offsets snap to its start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceTextMap {
    /// Absolute byte range covered by the block, including physical line separators.
    pub source: Range<usize>,
    /// Ordered substitutions. `old` is nonempty and absolute; `new` is block-local.
    /// Between substitutions the source and projected text must match byte for byte.
    pub substitutions: Vec<SourceChange>,
    /// Block-local syntax ranges hidden by the formatted view.
    pub hidden: Vec<Range<usize>>,
}

impl SourceTextMap {
    /// Maps an absolute source position into the projected block.
    pub fn projected_offset(&self, offset: usize) -> Option<usize> {
        if offset < self.source.start || offset > self.source.end {
            return None;
        }
        let index = self
            .substitutions
            .partition_point(|edit| edit.old.end <= offset);
        if let Some(edit) = self.substitutions.get(index)
            && edit.old.contains(&offset)
        {
            return Some(edit.new.start);
        }
        let (source, projected) = index
            .checked_sub(1)
            .map(|previous| &self.substitutions[previous])
            .map_or((self.source.start, 0), |edit| (edit.old.end, edit.new.end));
        projected.checked_add(offset.checked_sub(source)?)
    }

    /// Maps a projected position back to its absolute source position.
    pub fn source_offset(&self, offset: usize) -> Option<usize> {
        let index = self
            .substitutions
            .partition_point(|edit| edit.new.end <= offset);
        if let Some(edit) = self.substitutions.get(index)
            && edit.new.contains(&offset)
        {
            return Some(edit.old.start);
        }
        let (source, projected) = index
            .checked_sub(1)
            .map(|previous| &self.substitutions[previous])
            .map_or((self.source.start, 0), |edit| (edit.old.end, edit.new.end));
        source
            .checked_add(offset.checked_sub(projected)?)
            .filter(|&offset| offset <= self.source.end)
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn matches_text(&self, source: &str, projected: &str) -> bool {
        let mut source_end = self.source.start;
        let mut projected_end = 0;
        for edit in &self.substitutions {
            if edit.old.is_empty()
                || edit.old.end > self.source.end
                || source.get(edit.old.clone()).is_none()
                || projected.get(edit.new.clone()).is_none()
                || source
                    .get(source_end..edit.old.start)
                    .is_none_or(|gap| Some(gap) != projected.get(projected_end..edit.new.start))
            {
                return false;
            }
            source_end = edit.old.end;
            projected_end = edit.new.end;
        }
        source
            .get(source_end..self.source.end)
            .is_some_and(|tail| Some(tail) == projected.get(projected_end..))
    }
}

/// Optional byte-level source mapping for in-place editing inside a projected block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SourceBlockMapping {
    /// Atomic or custom block edited through overlays/extension commands and
    /// [`SourcePresentation::serialize_block`].
    #[default]
    Opaque,
    /// Editable top-level inline block spanning one or more physical lines.
    Text(SourceTextMap),
    /// One map per text leaf of an interactive projected tree, in document order.
    ///
    /// Source ranges must be strictly separated and ordered, with the first and
    /// last endpoints matching the projected lines' outer endpoints. Unmapped
    /// bytes between leaves resolve to the following leaf's start.
    TextLeaves(Vec<SourceTextMap>),
    /// Projected code block with a source language tag and per-line body byte ranges.
    CodeBlock {
        /// Byte range of the language tag (empty when omitted).
        language: Range<usize>,
        /// Byte range in [`SourceBuffer`] for each body line, matching the `\n`-separated
        /// lines of the projected code block's [`crate::model::inline::InlineContent`].
        body_lines: Vec<Range<usize>>,
        /// Source line containing the closing syntax, if present.
        closing_line: Option<usize>,
    },
    /// Per-row and per-cell source coordinates for a projected table.
    Table {
        /// Physical line index of each projected table row.
        row_lines: Vec<usize>,
        /// Per-row, per-column cell byte mappings matching `TableBlock::rows`.
        cells: Vec<Vec<SourceTextMap>>,
    },
}

/// Native block projected over a range of physical source lines.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceBlockPresentation {
    /// Half-open physical line range covered by the projected block.
    pub lines: Range<usize>,
    /// The derived block. The editor assigns its own block identities.
    pub block: BlockNode,
    /// Whether the block stays interactive in place or collapses to raw lines on focus.
    pub interaction: SourceBlockInteraction,
    /// Optional byte-level mapping for in-place text editing inside the block.
    pub mapping: SourceBlockMapping,
}

/// A language-independent presentation extension. Results belong to the supplied revision.
/// Returning no presentation for a line leaves it as ordinary source text.
pub trait SourcePresentation {
    fn project(
        &mut self,
        source: &SourceBuffer,
        change: Option<&SourceChangeSet>,
    ) -> Vec<SourceLinePresentation>;

    /// Projects inline marks and native block previews. The default adapts line-only providers.
    fn project_rich(
        &mut self,
        source: &SourceBuffer,
        change: Option<&SourceChangeSet>,
    ) -> SourceRichPresentation {
        SourceRichPresentation {
            lines: self.project(source, change),
            ..Default::default()
        }
    }

    /// Emits paint-only decorations for an active projected text block.
    /// `mapping` relates its displayed byte offsets to the original source.
    fn decorate_text(
        &self,
        _source: &SourceBuffer,
        _mapping: &SourceTextMap,
        _block: &BlockNode,
        _writer: &mut DecorationWriter<'_>,
    ) {
    }

    /// Translates a rich edit intent into a source patch, if the dialect supports it.
    /// Returning `None` leaves unsupported structural edits disabled in source mode.
    /// For paragraph and soft breaks, the formatted editor consults this before
    /// its literal-newline fallback. Raw source does not consult it for breaks.
    /// Formatted paste can also use this to normalize pasted text; raw paste bypasses it.
    fn plan_edit(
        &mut self,
        _source: &SourceBuffer,
        _selection: Range<usize>,
        _command: &RichCommand,
    ) -> Option<Vec<SourceEdit>> {
        None
    }

    /// Plans completion of an open projected code block, returning the edit and caret offset.
    fn complete_code_block(
        &self,
        _source: &SourceBuffer,
        _opening_line: usize,
    ) -> Option<(SourceEdit, usize)> {
        None
    }

    /// Encodes text for a projected table cell. The default inserts the text literally.
    fn encode_table_cell_text<'a>(&self, text: &'a str) -> std::borrow::Cow<'a, str> {
        std::borrow::Cow::Borrowed(text)
    }

    /// Serializes an updated projected block back into minimal [`SourceEdit`]s for `lines`.
    ///
    /// Called when an interactive block component (including third-party `BlockSpec`
    /// extensions) commits a rich edit transaction in source-preserving mode.
    fn serialize_block(
        &mut self,
        _source: &SourceBuffer,
        _lines: Range<usize>,
        _block: &BlockNode,
    ) -> Option<Vec<SourceEdit>> {
        None
    }
}

#[cfg(test)]
mod tests;
