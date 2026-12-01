//! Rich clipboard fragment extraction, `text/html` + `text/plain` serialization,
//! and normalized HTML parsing for copy/paste.

use crate::model::block::{
    BlockKind, BlockNode, BlockShapeKind, ColumnSpec, Document, EditableSlots, ListId, ListKind,
    NumberStyle, TableBlock, TableBorderStyle, TableCell, TableRow, block_kinds,
};
use crate::model::components::PlaceholderKind;
use crate::model::inline::{
    ChipKind, ImageAssetId, ImageAssetSource, InlineContent, InlineObject, InlineVAlign,
    OBJECT_REPLACEMENT_CHAR, OBJECT_REPLACEMENT_UTF8_LEN,
};
use crate::model::payload::CustomPayload;
use crate::model::selection::DocumentSelection;
use crate::model::style::{
    BaselineShift, BlockStyle, FontWeight, InlineStyle, LinkTarget, RgbaColor, SharedStr, StyleId,
    TextAlign, UnderlineKind,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fmt;

mod html;

/// Current wire version for same-process structured [`ClipboardFragment`] serialization.
pub const CLIPBOARD_FRAGMENT_VERSION: u32 = 1;

/// Failure returned when decoding or validating a versioned structured [`ClipboardFragment`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardFragmentError {
    /// Input was not valid JSON or did not match the versioned fragment envelope.
    Parse(String),
    /// Envelope version is not supported by this library version.
    UnsupportedVersion { found: u32, expected: u32 },
    /// Fragment violated structural invariants such as UTF-8 boundaries or object sentinels.
    Malformed(String),
}

impl fmt::Display for ClipboardFragmentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(message) => write!(formatter, "clipboard fragment parse error: {message}"),
            Self::UnsupportedVersion { found, expected } => write!(
                formatter,
                "unsupported clipboard fragment version {found} (expected {expected})"
            ),
            Self::Malformed(message) => {
                write!(formatter, "malformed clipboard fragment: {message}")
            }
        }
    }
}

impl std::error::Error for ClipboardFragmentError {}

/// Custom node clipboard presentation formatter implemented by host registries
/// (such as `ExtensionRegistry`).
///
/// Controls readable plain-text and HTML output only. Same-process structured clipboard fragments
/// preserve custom node kinds, shapes, and payloads independently of this formatter.
pub trait ClipboardCustomFormatter {
    fn plain_text_block(
        &self,
        shape: BlockShapeKind,
        kind: &str,
        data: &CustomPayload,
    ) -> Option<String> {
        let _ = (shape, kind, data);
        None
    }

    fn html_block(
        &self,
        shape: BlockShapeKind,
        kind: &str,
        data: &CustomPayload,
    ) -> Option<String> {
        let _ = (shape, kind, data);
        None
    }

    fn plain_text_inline(&self, kind: &str, data: &CustomPayload) -> Option<String> {
        let _ = (kind, data);
        None
    }

    fn html_inline(&self, kind: &str, data: &CustomPayload) -> Option<String> {
        let _ = (kind, data);
        None
    }
}

/// Default clipboard formatter used when no custom node extensions are registered.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultClipboardFormatter;

impl ClipboardCustomFormatter for DefaultClipboardFormatter {}

/// Serializable block inside a [`ClipboardFragment`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClipboardBlock {
    Paragraph {
        content: InlineContent,
        align: TextAlign,
    },
    Heading {
        level: u8,
        content: InlineContent,
        align: TextAlign,
    },
    ListItem {
        list_group: u64,
        kind: ListKind,
        indent_level: u8,
        checked: Option<bool>,
        content: InlineContent,
        align: TextAlign,
    },
    Blockquote(Vec<ClipboardBlock>),
    CodeBlock {
        language: Option<String>,
        content: InlineContent,
    },
    Table(ClipboardTable),
    HorizontalRule,
    Custom {
        kind: SharedStr,
        data: CustomPayload,
    },
    CustomText {
        kind: SharedStr,
        data: CustomPayload,
        content: InlineContent,
        align: TextAlign,
    },
    CustomContainer {
        kind: SharedStr,
        data: CustomPayload,
        children: Vec<ClipboardBlock>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        editable_slots: Option<EditableSlots>,
    },
    CustomGrid {
        kind: SharedStr,
        data: CustomPayload,
        table: ClipboardTable,
    },
}

/// Portable table representation inside a [`ClipboardFragment`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClipboardTable {
    pub rows: Vec<ClipboardTableRow>,
    #[serde(default)]
    pub column_kinds: BTreeMap<usize, PlaceholderKind>,
}

/// Portable table row inside a [`ClipboardTable`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClipboardTableRow {
    pub is_header: bool,
    pub cells: Vec<ClipboardTableCell>,
}

/// Portable table cell inside a [`ClipboardTableRow`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClipboardTableCell {
    pub colspan: u16,
    pub rowspan: u16,
    pub blocks: Vec<ClipboardBlock>,
}

/// Structured rich clipboard payload convertible to/from `text/html`, `text/plain`, and versioned
/// same-process JSON metadata.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ClipboardFragment {
    pub blocks: Vec<ClipboardBlock>,
    /// The leading block boundary was not selected; this fragment starts inside its text.
    pub start_open: bool,
    /// The trailing block boundary was not selected; this fragment ends inside its text.
    pub end_open: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct VersionedClipboardFragment {
    version: u32,
    fragment: ClipboardFragment,
}

impl ClipboardFragment {
    /// Returns true when the fragment contains no blocks.
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// Builds a fragment from plain text lines split on `\n`.
    pub fn from_plain_text(text: &str) -> Self {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let blocks = normalized
            .split('\n')
            .map(|line| ClipboardBlock::Paragraph {
                content: InlineContent::plain(line),
                align: TextAlign::Left,
            })
            .collect();
        Self {
            blocks,
            start_open: false,
            end_open: false,
        }
    }

    /// Serializes this fragment as plain UTF-8 text (TSV for tables) with default custom fallbacks.
    pub fn to_plain_text(&self) -> String {
        self.to_plain_text_with(&DefaultClipboardFormatter)
    }

    /// Serializes this fragment as plain UTF-8 text using `formatter` for custom nodes.
    pub fn to_plain_text_with(&self, formatter: &dyn ClipboardCustomFormatter) -> String {
        let mut parts = Vec::with_capacity(self.blocks.len());
        for block in &self.blocks {
            let rendered = block_to_plain_text(block, formatter);
            parts.push(rendered);
        }
        parts.join("\n")
    }

    /// Serializes this fragment as normalized semantic HTML with default custom fallbacks.
    pub fn to_html(&self) -> String {
        self.to_html_with(&DefaultClipboardFormatter)
    }

    /// Serializes this fragment as normalized semantic HTML using `formatter` for custom nodes.
    pub fn to_html_with(&self, formatter: &dyn ClipboardCustomFormatter) -> String {
        let mut output = String::new();
        if self.is_open_inline()
            && let Some(ClipboardBlock::Paragraph { content, .. }) = self.blocks.first()
        {
            html::write_inline_html(content, formatter, &mut output);
        } else {
            html::write_blocks_html(&self.blocks, formatter, &mut output);
        }
        output
    }

    /// Parses and normalizes an HTML clipboard string into a [`ClipboardFragment`].
    pub fn from_html(html: &str) -> Self {
        html::parse_html_fragment(html)
    }

    /// Builds a fragment capturing every top-level block of `document`.
    pub fn from_document(document: &Document) -> Self {
        Self {
            blocks: document
                .blocks
                .iter()
                .map(block_node_to_clipboard_block)
                .collect(),
            start_open: false,
            end_open: false,
        }
    }

    /// Converts all blocks in this fragment into fresh [`BlockNode`]s allocating IDs from `document`.
    pub fn to_block_nodes(&self, document: &mut Document) -> Vec<BlockNode> {
        let mut list_id_map: HashMap<u64, ListId> = HashMap::new();
        self.blocks
            .iter()
            .map(|block| clipboard_block_to_node(block, document, &mut list_id_map))
            .collect()
    }
    /// Builds a structured fragment from already-normalized blocks.
    pub fn from_blocks(blocks: Vec<ClipboardBlock>) -> Self {
        Self {
            blocks,
            start_open: false,
            end_open: false,
        }
    }

    /// Whether both edges can merge into surrounding text without paragraph boundaries.
    pub fn is_open_inline(&self) -> bool {
        self.start_open
            && self.end_open
            && matches!(self.blocks.as_slice(), [ClipboardBlock::Paragraph { .. }])
    }

    /// Serializes this fragment into a versioned JSON envelope for same-process rich clipboard paste.
    pub fn to_versioned_json(&self) -> Result<String, serde_json::Error> {
        let envelope = VersionedClipboardFragment {
            version: CLIPBOARD_FRAGMENT_VERSION,
            fragment: self.clone(),
        };
        serde_json::to_string(&envelope)
    }

    /// Parses and structurally validates a versioned JSON fragment envelope.
    ///
    /// Unknown custom node kinds are accepted as opaque data. Unsupported versions, invalid JSON,
    /// broken UTF-8 span boundaries, and missing inline object sentinels are rejected.
    pub fn from_versioned_json(input: &str) -> Result<Self, ClipboardFragmentError> {
        let envelope: VersionedClipboardFragment = serde_json::from_str(input)
            .map_err(|error| ClipboardFragmentError::Parse(error.to_string()))?;
        if envelope.version != CLIPBOARD_FRAGMENT_VERSION {
            return Err(ClipboardFragmentError::UnsupportedVersion {
                found: envelope.version,
                expected: CLIPBOARD_FRAGMENT_VERSION,
            });
        }
        let mut fragment = envelope.fragment;
        validate_clipboard_blocks(&mut fragment.blocks)?;
        Ok(fragment)
    }
}

fn validate_clipboard_blocks(blocks: &mut [ClipboardBlock]) -> Result<(), ClipboardFragmentError> {
    for block in blocks {
        match block {
            ClipboardBlock::Paragraph { content, .. }
            | ClipboardBlock::Heading { content, .. }
            | ClipboardBlock::ListItem { content, .. }
            | ClipboardBlock::CodeBlock { content, .. }
            | ClipboardBlock::CustomText { content, .. } => {
                validate_inline_content(content)?;
            }
            ClipboardBlock::Blockquote(children) => validate_clipboard_blocks(children)?,
            ClipboardBlock::CustomContainer {
                children,
                editable_slots,
                ..
            } => {
                if let Some(slots) = editable_slots
                    && (!slots.valid_names(children.len())
                        || children.iter().any(|child| {
                            !matches!(
                                child,
                                ClipboardBlock::Paragraph { .. }
                                    | ClipboardBlock::Heading { .. }
                                    | ClipboardBlock::ListItem { .. }
                                    | ClipboardBlock::CodeBlock { .. }
                                    | ClipboardBlock::CustomText { .. }
                            )
                        }))
                {
                    return Err(ClipboardFragmentError::Parse(
                        "invalid editable slots".into(),
                    ));
                }
                validate_clipboard_blocks(children)?;
            }
            ClipboardBlock::Table(table) | ClipboardBlock::CustomGrid { table, .. } => {
                validate_clipboard_table(table)?;
            }
            ClipboardBlock::HorizontalRule | ClipboardBlock::Custom { .. } => {}
        }
    }
    Ok(())
}

fn validate_clipboard_table(table: &mut ClipboardTable) -> Result<(), ClipboardFragmentError> {
    for row in &mut table.rows {
        for cell in &mut row.cells {
            if cell.colspan == 0 || cell.rowspan == 0 {
                return Err(ClipboardFragmentError::Malformed(
                    "table cell colspan and rowspan must be at least 1".to_owned(),
                ));
            }
            validate_clipboard_blocks(&mut cell.blocks)?;
        }
    }
    Ok(())
}

fn validate_inline_content(content: &mut InlineContent) -> Result<(), ClipboardFragmentError> {
    let text_len = content.text.len();
    let mut previous_end = 0usize;
    for span in &content.spans {
        if span.range.start > span.range.end || span.range.end > text_len {
            return Err(ClipboardFragmentError::Malformed(format!(
                "inline span range {:?} out of bounds for text length {text_len}",
                span.range
            )));
        }
        if !content.text.is_char_boundary(span.range.start)
            || !content.text.is_char_boundary(span.range.end)
        {
            return Err(ClipboardFragmentError::Malformed(format!(
                "inline span range {:?} does not align to UTF-8 boundaries",
                span.range
            )));
        }
        if span.range.start < previous_end {
            return Err(ClipboardFragmentError::Malformed(
                "inline spans overlap or are out of order".to_owned(),
            ));
        }
        previous_end = span.range.end;
    }

    let mut previous_object_end = 0usize;
    for entry in &content.objects {
        let Some(end) = entry.byte_offset.checked_add(OBJECT_REPLACEMENT_UTF8_LEN) else {
            return Err(ClipboardFragmentError::Malformed(
                "inline object byte offset overflow".to_owned(),
            ));
        };
        if end > text_len
            || !content.text.is_char_boundary(entry.byte_offset)
            || !content.text[entry.byte_offset..].starts_with(OBJECT_REPLACEMENT_CHAR)
        {
            return Err(ClipboardFragmentError::Malformed(format!(
                "inline object at byte {} does not match U+FFFC sentinel",
                entry.byte_offset
            )));
        }
        if entry.byte_offset < previous_object_end {
            return Err(ClipboardFragmentError::Malformed(
                "inline objects overlap or are out of order".to_owned(),
            ));
        }
        previous_object_end = end;
    }

    content.normalize();
    Ok(())
}

mod selection;
use selection::{block_node_to_clipboard_block, block_text_leaf_count};

mod conversion;
use conversion::{clipboard_block_to_node, extract_partial_node, table_to_plain_text};

mod plain_text;
use plain_text::{block_to_plain_text, clamp_char_boundary};

#[cfg(test)]
mod clipboard_tests;
