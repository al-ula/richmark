//! Markdown import, export, and source-preserving projection for Richmark.

mod blocks;
mod incremental;
mod inline;
mod links;
mod source;
#[cfg(test)]
mod tests;
mod writer;

use self::blocks::parse_markdown_blocks;
pub(crate) use self::links::parse_footnote_definition;
pub use self::links::{
    ParsedWikilink, ParsedWikilinkImage, ScannedWikilink, WIKILINK_IMAGE_SCHEME, WIKILINK_SCHEME,
    decode_wikilink_href, decode_wikilink_image_asset_id, encode_wikilink_href,
    encode_wikilink_image_asset_id, format_wikilink_image_markdown, format_wikilink_markdown,
    is_wikilink_image_extension, parse_wikilink, parse_wikilink_image,
    scan_wikilink_images_in_markdown, scan_wikilinks_in_markdown, split_wikilink_target,
};
use self::source::{
    complete_markdown_source_fence, plan_markdown_source_edit, serialize_markdown_source_block,
};
use self::writer::encode_markdown_document;
use gpui_rich::model::block::{BlockId, BlockNode, Document};
use gpui_rich::model::codec::{CodecError, DocumentCodec, EncodedDocument};
use gpui_rich::model::command::RichCommand;
use gpui_rich::model::edit::ListNumbering;
use gpui_rich::model::source::{
    SourceBlockInteraction, SourceBuffer, SourceChangeSet, SourceEdit, SourceLinePresentation,
    SourcePresentation, SourceRichPresentation,
};
use gpui_rich::model::transaction::{Step, Transaction};
use std::ops::Range;
use std::sync::Arc;

/// Format marker for [`MarkdownCodec`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MarkdownFormat;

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
    /// Hide leading YAML/TOML frontmatter in formatted mode while preserving it in source.
    pub hide_frontmatter: bool,
    projection_cache: Option<incremental::CachedProjection>,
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

    /// Hides leading YAML/TOML frontmatter in formatted mode when `hidden` is `true`.
    pub fn with_hidden_frontmatter(mut self, hidden: bool) -> Self {
        self.hide_frontmatter = hidden;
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

    /// Registers a custom fenced block codec for third-party [`gpui_rich::model::block::BlockSpec`]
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
        change: Option<&SourceChangeSet>,
    ) -> SourceRichPresentation {
        let mut cache = self.projection_cache.take();
        let result =
            incremental::CachedProjection::project_or_rebuild(&mut cache, source, change, self);
        self.projection_cache = cache;
        result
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
    /// When `true` (default), ```` ```mermaid ```` fenced blocks decode into [`gpui_rich::model::extensions::mermaid::MermaidSpec`] leaf
    /// blocks and [`gpui_rich::model::extensions::mermaid::MermaidSpec`] blocks encode back to standard ```` ```mermaid ```` fences.
    pub mermaid_fences: bool,
    /// When `true` (default), `$$ ... $$` / ```` ```math ```` blocks and `$ ... $` inline spans
    /// round-trip with [`gpui_rich::model::extensions::equation::EquationBlockSpec`] and [`gpui_rich::model::extensions::equation::InlineEquationSpec`].
    pub math_expressions: bool,
    /// When `true` (default), `[[target]]`, `[[target|alias]]`, and `[[target#heading]]`
    /// wikilinks decode into `wikilink:` links and round-trip back to `[[...]]`.
    pub wikilinks: bool,
    /// When `true` (default), leading YAML (`---`) and TOML (`+++`) frontmatter blocks
    /// decode into [`crate::frontmatter::FrontmatterSpec`] blocks and round-trip cleanly.
    pub frontmatter: bool,
}

impl Default for MarkdownCodecConfig {
    fn default() -> Self {
        Self {
            mermaid_fences: true,
            math_expressions: true,
            wikilinks: true,
            frontmatter: true,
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
        encode_markdown_document(document, self.config, &mut output)?;
        Ok(EncodedDocument::from_raw(output))
    }

    fn decode(&self, input: &EncodedDocument<Self::Format>) -> Result<Document, CodecError> {
        let raw = input.as_str();
        let normalized: std::borrow::Cow<'_, str> = if raw.contains('\r') {
            std::borrow::Cow::Owned(raw.replace("\r\n", "\n").replace('\r', "\n"))
        } else {
            std::borrow::Cow::Borrowed(raw)
        };
        let lines: Vec<&str> = normalized.split('\n').collect();
        let mut document = Document::new();
        let (blocks, ordered_restarts) = parse_markdown_blocks(&lines, self.config, &mut document);
        for block in blocks {
            document.push_block(block);
        }
        if !ordered_restarts.is_empty() {
            let steps = ordered_restarts
                .into_iter()
                .map(|(block_id, start)| Step::SetListNumbering {
                    block_id,
                    numbering: Some(ListNumbering::Restart(start)),
                })
                .collect();
            document.apply(Transaction::new(steps));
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
