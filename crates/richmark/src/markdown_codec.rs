//! Markdown import, export, and source-preserving projection for Richmark.

use gpui_rich::model::block::{
    BlockId, BlockKind, BlockNode, ColumnSpec, Document, ListId, ListKind, NumberStyle, TableBlock,
    TableBorderStyle, TableCell, TableRow, block_kinds,
};
use gpui_rich::model::codec::{CodecError, DocumentCodec, EncodedDocument};
use gpui_rich::model::command::RichCommand;
use gpui_rich::model::extensions::equation::{
    EQUATION_BLOCK_KIND, EquationBlockData, EquationBlockSpec, INLINE_EQUATION_KIND,
    InlineEquationData, InlineEquationSpec, UpdateInlineEquation,
};
use gpui_rich::model::extensions::mermaid::{MERMAID_KIND, MermaidData, MermaidSpec};
use gpui_rich::model::inline::{
    ChipKind, ImageAssetId, InlineContent, InlineObject, InlineVAlign, OBJECT_REPLACEMENT_CHAR,
    StyleSpan,
};
use gpui_rich::model::payload::CustomPayload;
use gpui_rich::model::source::{
    SourceBlockInteraction, SourceBlockMapping, SourceBlockPresentation, SourceBuffer,
    SourceChange, SourceChangeSet, SourceEdit, SourceInlinePresentation, SourceLinePresentation,
    SourcePresentation, SourceRichPresentation, SourceTextMap,
};
use gpui_rich::model::style::{
    BaselineShift, BlockStyle, FontWeight, InlineStyle, StyleId, TextAlign, UnderlineKind,
};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// Format marker for [`MarkdownCodec`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MarkdownFormat;

#[path = "markdown_writer.rs"]
mod markdown_writer;
use markdown_writer::encode_markdown_blocks;

#[path = "markdown_blocks.rs"]
mod markdown_blocks;
use markdown_blocks::project_markdown_source;
use markdown_blocks::{parse_markdown_blocks, parse_source_heading, quote_prefix};

#[path = "source_paragraphs.rs"]
mod source_paragraphs;
use source_paragraphs::{
    code_fence_language_range, is_source_paragraph_continuation, is_source_paragraph_line,
    parse_markdown_fence, parse_markdown_table, parse_source_markdown_fence,
    project_source_paragraph, project_source_quote, source_paragraph_break, split_table_row_ranges,
};

#[path = "source_tables.rs"]
mod source_tables;
use source_tables::serialize_markdown_source_block;
use source_tables::{
    find_markdown_table_containing, parse_source_markdown_table, repair_pasted_markdown_table,
    source_table_alignments, split_at_source_line_break, table_column_at_offset,
    table_pipe_positions,
};

#[path = "source_edits.rs"]
mod source_edits;
use source_edits::complete_markdown_source_fence;
use source_edits::plan_markdown_source_edit;
use source_edits::{
    build_markdown_table_row, is_code_fence_close, is_horizontal_rule, looks_like_table_row,
    parse_atx_heading, parse_code_fence_open, parse_list_item_line, parse_markdown_inline,
    parse_table_separator, split_table_row,
};

#[path = "markdown_inline.rs"]
mod markdown_inline;
use markdown_inline::{
    SourceMarkdownInline, parse_markdown_inline_into, parse_markdown_inline_math,
    project_source_inline,
};

/// Parser callback turning a fenced Markdown block body into a projected [`BlockNode`].
pub type MarkdownFenceParser = Arc<dyn Fn(BlockId, &str) -> Option<BlockNode> + Send + Sync>;

/// Serializer callback turning an updated projected [`BlockNode`] back into a fence body string.
pub type MarkdownFenceSerializer = Arc<dyn Fn(&BlockNode) -> Option<String> + Send + Sync>;

/// Extension-registered parser and serializer for a fenced Markdown block language.
#[derive(Clone)]
pub struct MarkdownFenceCodec {
    /// Fence info-string language identifier (matched ASCII case-insensitively).
    pub language: String,
    /// How the projected block behaves when clicked or focused.
    pub interaction: SourceBlockInteraction,
    /// Parses the raw fence body into a projected [`BlockNode`].
    pub parse: MarkdownFenceParser,
    /// Serializes an updated [`BlockNode`] back into the raw fence body text.
    pub serialize: MarkdownFenceSerializer,
}

impl std::fmt::Debug for MarkdownFenceCodec {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MarkdownFenceCodec")
            .field("language", &self.language)
            .field("interaction", &self.interaction)
            .finish_non_exhaustive()
    }
}

/// Built-in Markdown presentation for use with a source-backed document.
///
/// Uses hidden ghost tags for ATX heading prefixes and inline Markdown marks, while projecting
/// fenced blocks (code, Mermaid, equations, and custom fence codecs) and tables as interactive
/// rich blocks by default. Rendering Mermaid diagrams requires installing a Mermaid renderer in
/// the document view.
#[derive(Clone, Debug, Default)]
pub struct MarkdownSourcePresentation {
    pub config: MarkdownCodecConfig,
    /// Interaction mode for projected Markdown tables.
    pub table_interaction: SourceBlockInteraction,
    /// Interaction mode for projected fenced code blocks.
    pub code_block_interaction: SourceBlockInteraction,
    /// Interaction mode for built-in fenced rich blocks (Mermaid diagrams and math equations).
    pub fence_interaction: SourceBlockInteraction,
    /// Extension-registered fenced block codecs matched by info-string language.
    pub custom_fences: Vec<MarkdownFenceCodec>,
    /// Whether ordinary text is projected as Markdown paragraphs instead of physical lines.
    pub paragraph_mode: bool,
    /// Render soft breaks as line breaks instead of spaces within projected paragraphs.
    pub show_soft_breaks: bool,
}

impl MarkdownSourcePresentation {
    /// Enables renderer-style paragraphs and Markdown break insertion in formatted mode.
    pub fn with_paragraph_mode(mut self, enabled: bool) -> Self {
        self.paragraph_mode = enabled;
        self
    }

    /// Changes soft-break display without changing paragraph boundaries or source edits.
    pub fn with_visible_soft_breaks(mut self, visible: bool) -> Self {
        self.show_soft_breaks = visible;
        self
    }

    /// Sets how projected Markdown tables behave when clicked or focused.
    pub fn with_table_interaction(mut self, interaction: SourceBlockInteraction) -> Self {
        self.table_interaction = interaction;
        self
    }

    /// Sets how projected fenced code blocks behave when clicked or focused.
    pub fn with_code_block_interaction(mut self, interaction: SourceBlockInteraction) -> Self {
        self.code_block_interaction = interaction;
        self
    }

    /// Sets how built-in fenced rich blocks (Mermaid and equations) behave when clicked or focused.
    pub fn with_fence_interaction(mut self, interaction: SourceBlockInteraction) -> Self {
        self.fence_interaction = interaction;
        self
    }

    /// Registers a custom fenced block codec for third-party [`crate::model::block::BlockSpec`]
    /// extensions.
    pub fn with_fence_codec(mut self, codec: MarkdownFenceCodec) -> Self {
        self.custom_fences.push(codec);
        self
    }
}

impl SourcePresentation for MarkdownSourcePresentation {
    fn project(
        &mut self,
        source: &SourceBuffer,
        change: Option<&SourceChangeSet>,
    ) -> Vec<SourceLinePresentation> {
        self.project_rich(source, change).lines
    }

    fn project_rich(
        &mut self,
        source: &SourceBuffer,
        _change: Option<&SourceChangeSet>,
    ) -> SourceRichPresentation {
        project_markdown_source(source, self)
    }

    fn plan_edit(
        &mut self,
        source: &SourceBuffer,
        selection: Range<usize>,
        command: &RichCommand,
    ) -> Option<Vec<SourceEdit>> {
        plan_markdown_source_edit(source, selection, command, self)
    }

    fn complete_code_block(
        &self,
        source: &SourceBuffer,
        opening_line: usize,
    ) -> Option<(SourceEdit, usize)> {
        complete_markdown_source_fence(source, opening_line)
    }

    fn encode_table_cell_text<'a>(&self, text: &'a str) -> std::borrow::Cow<'a, str> {
        if !text.contains(['\r', '\n', '|']) {
            return std::borrow::Cow::Borrowed(text);
        }
        let normalized = text.replace("\r\n", "<br>").replace(['\n', '\r'], "<br>");
        let mut output = String::with_capacity(normalized.len());
        let mut escaped = false;
        for character in normalized.chars() {
            if escaped {
                output.push(character);
                escaped = false;
            } else if character == '\\' {
                output.push(character);
                escaped = true;
            } else if character == '|' {
                output.push_str("\\|");
            } else {
                output.push(character);
            }
        }
        std::borrow::Cow::Owned(output)
    }

    fn serialize_block(
        &mut self,
        source: &SourceBuffer,
        lines: Range<usize>,
        block: &BlockNode,
    ) -> Option<Vec<SourceEdit>> {
        serialize_markdown_source_block(source, lines, block, self)
    }
}

/// Configuration options for [`ConfigurableMarkdownCodec`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarkdownCodecConfig {
    /// When `true` (default), ```` ```mermaid ```` fenced blocks decode into [`MermaidSpec`] leaf
    /// blocks and [`MermaidSpec`] blocks encode back to standard ```` ```mermaid ```` fences.
    pub mermaid_fences: bool,
    /// When `true` (default), `$$ ... $$` / ```` ```math ```` blocks and `$ ... $` inline spans
    /// round-trip with [`EquationBlockSpec`] and [`InlineEquationSpec`].
    pub math_expressions: bool,
}

impl Default for MarkdownCodecConfig {
    fn default() -> Self {
        Self {
            mermaid_fences: true,
            math_expressions: true,
        }
    }
}

/// Configurable GitHub-Flavored Markdown [`DocumentCodec`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConfigurableMarkdownCodec {
    pub config: MarkdownCodecConfig,
}

impl ConfigurableMarkdownCodec {
    /// Creates a Markdown codec with explicit `config`.
    pub const fn new(config: MarkdownCodecConfig) -> Self {
        Self { config }
    }
}

impl DocumentCodec for ConfigurableMarkdownCodec {
    type Format = MarkdownFormat;

    fn format_id(&self) -> &str {
        "markdown"
    }

    fn mime_types(&self) -> &[&str] {
        &["text/markdown", "text/x-markdown"]
    }

    fn file_extensions(&self) -> &[&str] {
        &["md", "markdown"]
    }

    fn encode(&self, document: &Document) -> Result<EncodedDocument<Self::Format>, CodecError> {
        let mut output = String::new();
        encode_markdown_blocks(document.blocks(), "", self.config, &mut output)?;
        Ok(EncodedDocument::from_raw(output))
    }

    fn decode(&self, input: &EncodedDocument<Self::Format>) -> Result<Document, CodecError> {
        let normalized = input.as_str().replace("\r\n", "\n").replace('\r', "\n");
        let lines: Vec<&str> = normalized.split('\n').collect();
        let mut document = Document::new();
        let blocks = parse_markdown_blocks(&lines, self.config, &mut document);
        for block in blocks {
            document.push_block(block);
        }
        Ok(document)
    }
}

/// Built-in GitHub-Flavored Markdown [`DocumentCodec`].
#[derive(Clone, Copy, Debug, Default)]
pub struct MarkdownCodec;

impl MarkdownCodec {
    /// Returns a [`ConfigurableMarkdownCodec`] using `config`.
    pub const fn with_config(config: MarkdownCodecConfig) -> ConfigurableMarkdownCodec {
        ConfigurableMarkdownCodec::new(config)
    }
}

impl DocumentCodec for MarkdownCodec {
    type Format = MarkdownFormat;

    fn format_id(&self) -> &str {
        "markdown"
    }

    fn mime_types(&self) -> &[&str] {
        &["text/markdown", "text/x-markdown"]
    }

    fn file_extensions(&self) -> &[&str] {
        &["md", "markdown"]
    }

    fn encode(&self, document: &Document) -> Result<EncodedDocument<Self::Format>, CodecError> {
        ConfigurableMarkdownCodec::default().encode(document)
    }

    fn decode(&self, input: &EncodedDocument<Self::Format>) -> Result<Document, CodecError> {
        ConfigurableMarkdownCodec::default().decode(input)
    }
}

#[cfg(test)]
#[path = "markdown_projection_tests.rs"]
mod tests;
