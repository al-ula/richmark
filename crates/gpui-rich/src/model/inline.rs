//! Normalized [`InlineContent`] text storage, contiguous [`StyleSpan`] runs, `\u{FFFC}`
//! [`InlineObject`] sentinels, and typed [`InlineSpec`] contracts.

use crate::model::block::NodeDataError;
use crate::model::payload::{CustomData, CustomPayload};
use crate::model::style::{InlineStyle, LinkTarget, RgbaColor, SharedStr};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

/// Unicode Object Replacement Character used as a 1-scalar (3 UTF-8 bytes, 1 UTF-16 code unit)
/// sentinel for every inline atomic object (image, smart chip, footnote reference).
pub const OBJECT_REPLACEMENT_CHAR: char = '\u{FFFC}';
/// UTF-8 byte length of [`OBJECT_REPLACEMENT_CHAR`].
pub const OBJECT_REPLACEMENT_UTF8_LEN: usize = 3;

/// Where the bytes for an inline image come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageAssetSource<'a> {
    /// A non-blank path or URI interpreted by the host.
    Linked(&'a str),
    /// A `data:` URI carried with the image instead of resolved by the host.
    Bundled(&'a str),
}

/// An inline image source and cache key. Serializes as the existing `asset_id` string.
#[derive(Clone, Debug, Eq, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct ImageAssetId {
    source: Arc<str>,
    // Visible images are hashed each frame. A data URI can be megabytes long.
    #[serde(skip)]
    fingerprint: u64,
}

/// An image was constructed without a path, URI, or embedded data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MissingImageAssetSource;

impl fmt::Display for MissingImageAssetSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("image source must be a non-blank path or URI")
    }
}

impl std::error::Error for MissingImageAssetSource {}

impl ImageAssetId {
    /// Creates an image reference, reserving the `data:` scheme for bundled images.
    ///
    /// Paths and other URIs are stored verbatim; the host decides how to interpret them.
    /// Bundled data is decoded by the renderer when needed, not during construction.
    pub fn new(source: &str) -> Result<Self, MissingImageAssetSource> {
        if source.trim().is_empty() {
            return Err(MissingImageAssetSource);
        }
        Ok(Self::from_non_blank(Arc::from(source)))
    }

    fn from_non_blank(source: Arc<str>) -> Self {
        let mut hasher = DefaultHasher::new();
        source.hash(&mut hasher);
        Self {
            source,
            fingerprint: hasher.finish(),
        }
    }

    /// Returns the original path or URI.
    pub fn as_str(&self) -> &str {
        &self.source
    }

    /// Distinguishes host-resolved links from self-contained data URIs.
    pub fn source(&self) -> ImageAssetSource<'_> {
        let source = self.as_str();
        if source
            .get(..5)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:"))
        {
            ImageAssetSource::Bundled(source)
        } else {
            ImageAssetSource::Linked(source)
        }
    }
}

impl<'de> Deserialize<'de> for ImageAssetId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let source = Arc::<str>::deserialize(deserializer)?;
        if source.trim().is_empty() {
            return Err(serde::de::Error::custom(MissingImageAssetSource));
        }
        Ok(Self::from_non_blank(source))
    }
}

impl PartialEq for ImageAssetId {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.source, &other.source)
            || (self.fingerprint == other.fingerprint && self.source == other.source)
    }
}

impl Hash for ImageAssetId {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.fingerprint);
    }
}

impl AsRef<str> for ImageAssetId {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for ImageAssetId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// GPUI-free specification binding a custom inline object kind identifier to its typed payload.
///
/// Downstream crates implement this trait once per custom inline node kind and pass the
/// specification type to [`InlineObject::custom`], [`InlineObject::read_data`],
/// [`crate::model::transaction::Step::update_inline_data`], and GPUI renderers.
pub trait InlineSpec: 'static {
    /// Stable persisted kind identifier stored in [`InlineObject::Custom::kind`].
    const KIND: &'static str;
    /// Typed payload persisted as JSON and borrowed directly when stored in memory.
    type Data: CustomData + Clone + DeserializeOwned + 'static;
}

/// Unique identifier for an [`InlineObjectEntry`] within a block's [`InlineContent`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct InlineObjectId(pub u64);

/// Vertical alignment mode for an atomic inline object relative to its surrounding text line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum InlineVAlign {
    #[default]
    Baseline,
    Middle,
    Bottom,
}

/// Semantic category for a built-in [`InlineObject::SmartChip`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChipKind {
    Person,
    Date,
    Document,
    Tag,
}

/// Atomic inline object anchored at an [`OBJECT_REPLACEMENT_CHAR`] sentinel inside [`InlineContent`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum InlineObject {
    Image {
        asset_id: ImageAssetId,
        alt: String,
        width_pt: f32,
        height_pt: f32,
        valign: InlineVAlign,
    },
    SmartChip {
        kind: ChipKind,
        label: String,
        accent: Option<RgbaColor>,
    },
    FootnoteRef {
        index: u32,
    },
    /// Host-defined custom inline atomic node rendered and measured via `ExtensionRegistry`.
    Custom {
        kind: SharedStr,
        #[serde(default)]
        data: CustomPayload,
    },
}

impl InlineObject {
    /// Constructs a custom inline object bound to [`InlineSpec`] `S`.
    pub fn custom<S: InlineSpec>(data: S::Data) -> Self {
        Self::Custom {
            kind: Arc::from(S::KIND),
            data: CustomPayload::typed(data),
        }
    }

    /// Interchange constructor used by deserializers and built-in internal objects.
    pub(crate) fn raw_custom(kind: impl Into<SharedStr>, data: CustomPayload) -> Self {
        Self::Custom {
            kind: kind.into(),
            data,
        }
    }

    /// Performs a checked read of this inline object's payload against [`InlineSpec`] `S`.
    ///
    /// Distinguishes a wrong object kind from a corrupt or incompatible payload.
    pub fn read_data<S: InlineSpec>(&self) -> Result<Cow<'_, S::Data>, NodeDataError> {
        match self {
            Self::Custom { kind, data } => {
                if kind.as_ref() != S::KIND {
                    return Err(NodeDataError::KindMismatch {
                        expected: S::KIND,
                        actual: kind.to_string(),
                    });
                }
                data.try_as_typed::<S::Data>()
                    .map_err(|error| NodeDataError::InvalidData {
                        kind: S::KIND,
                        message: error.to_string(),
                    })
            }
            Self::Image { .. } => Err(NodeDataError::KindMismatch {
                expected: S::KIND,
                actual: "image".to_owned(),
            }),
            Self::SmartChip { .. } => Err(NodeDataError::KindMismatch {
                expected: S::KIND,
                actual: "smart_chip".to_owned(),
            }),
            Self::FootnoteRef { .. } => Err(NodeDataError::KindMismatch {
                expected: S::KIND,
                actual: "footnote_ref".to_owned(),
            }),
        }
    }

    /// Returns `true` when `self` and `other` have the same built-in variant or custom kind string.
    pub fn same_kind(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Image { .. }, Self::Image { .. })
            | (Self::SmartChip { .. }, Self::SmartChip { .. })
            | (Self::FootnoteRef { .. }, Self::FootnoteRef { .. }) => true,
            (Self::Custom { kind: left, .. }, Self::Custom { kind: right, .. }) => left == right,
            _ => false,
        }
    }
}

/// Stored entry binding an [`InlineObject`] to its [`InlineObjectId`] and UTF-8 sentinel offset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InlineObjectEntry {
    pub id: InlineObjectId,
    /// UTF-8 byte offset of the corresponding `\u{FFFC}` in `InlineContent::text`.
    pub byte_offset: usize,
    pub object: InlineObject,
}

/// Contiguous UTF-8 byte range carrying an [`InlineStyle`] inside [`InlineContent`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StyleSpan {
    pub range: Range<usize>,
    pub style: InlineStyle,
}

/// Inline rich text stream for a single text-bearing block.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InlineContent {
    pub text: String,
    pub spans: Vec<StyleSpan>,
    pub objects: Vec<InlineObjectEntry>,
    pub utf16_len: usize,
    pub is_ascii: bool,
    next_object_id: u64,
}

impl Default for InlineContent {
    fn default() -> Self {
        Self::empty()
    }
}

mod editing;
impl InlineContent {
    pub fn empty() -> Self {
        Self {
            text: String::new(),
            spans: Vec::new(),
            objects: Vec::new(),
            utf16_len: 0,
            is_ascii: true,
            next_object_id: 1,
        }
    }

    pub fn plain(text: impl Into<String>) -> Self {
        let mut content = Self::empty();
        content.push_text(&text.into(), InlineStyle::default());
        content
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn push_text(&mut self, text: &str, style: InlineStyle) -> &mut Self {
        if text.is_empty() {
            return self;
        }
        let start = self.text.len();
        self.text.push_str(text);
        let end = self.text.len();
        self.utf16_len += text.encode_utf16().count();
        if !text.is_ascii() {
            self.is_ascii = false;
        }
        if let Some(last) = self.spans.last_mut()
            && last.range.end == start
            && last.style == style
        {
            last.range.end = end;
        } else {
            self.spans.push(StyleSpan {
                range: start..end,
                style,
            });
        }
        self
    }

    pub fn push_object(&mut self, object: InlineObject, style: InlineStyle) -> InlineObjectId {
        let id = InlineObjectId(self.next_object_id);
        self.next_object_id += 1;
        let byte_offset = self.text.len();
        let mut buf = [0u8; 4];
        let sentinel = OBJECT_REPLACEMENT_CHAR.encode_utf8(&mut buf);
        self.push_text(sentinel, style);
        self.objects.push(InlineObjectEntry {
            id,
            byte_offset,
            object,
        });
        id
    }

    pub fn object_at(&self, byte_offset: usize) -> Option<&InlineObjectEntry> {
        self.objects
            .binary_search_by_key(&byte_offset, |e| e.byte_offset)
            .ok()
            .map(|idx| &self.objects[idx])
    }

    /// Looks up an inline object entry by its [`InlineObjectId`].
    pub fn object_by_id(&self, id: InlineObjectId) -> Option<&InlineObjectEntry> {
        self.objects.iter().find(|entry| entry.id == id)
    }

    /// Replaces the payload of the inline object matching `id`, returning the previous payload.
    pub fn update_object(
        &mut self,
        id: InlineObjectId,
        object: InlineObject,
    ) -> Option<InlineObject> {
        let entry = self.objects.iter_mut().find(|entry| entry.id == id)?;
        Some(std::mem::replace(&mut entry.object, object))
    }

    /// Replaces the payload of the inline object matching `id` only when its kind matches `object`.
    pub fn update_object_checked(
        &mut self,
        id: InlineObjectId,
        object: InlineObject,
    ) -> Option<InlineObject> {
        let entry = self.objects.iter_mut().find(|entry| entry.id == id)?;
        if !entry.object.same_kind(&object) {
            return None;
        }
        Some(std::mem::replace(&mut entry.object, object))
    }

    /// Returns the inline style active at `byte_offset` (or the preceding style at `len()`).
    pub fn style_at(&self, byte_offset: usize) -> InlineStyle {
        if self.spans.is_empty() {
            return InlineStyle::default();
        }
        let query = byte_offset.min(self.text.len().saturating_sub(1));
        let idx = self.spans.partition_point(|span| span.range.end <= query);
        if let Some(span) = self.spans.get(idx)
            && span.range.contains(&query)
        {
            return span.style.clone();
        }
        self.spans
            .last()
            .map(|span| span.style.clone())
            .unwrap_or_default()
    }

    /// Returns the inherited inline style at a collapsed caret offset (matching `insert_text`).
    pub fn style_at_caret(&self, byte_offset: usize) -> InlineStyle {
        let clamped = byte_offset.min(self.text.len());
        if clamped > 0 {
            self.style_at(clamped - 1)
        } else {
            self.style_at(0)
        }
    }

    /// Returns the merged UTF-8 byte range and [`LinkTarget`] for the contiguous hyperlink run
    /// at `byte_offset`, optionally disambiguated by `expected_href` at span boundaries.
    pub fn link_range_at(
        &self,
        byte_offset: usize,
        expected_href: Option<&str>,
    ) -> Option<(Range<usize>, &LinkTarget)> {
        let matches_href =
            |link: &LinkTarget| expected_href.is_none_or(|expected| link.href.as_str() == expected);
        let index = self
            .spans
            .iter()
            .position(|span| {
                span.range.contains(&byte_offset)
                    && span.style.link.as_ref().is_some_and(matches_href)
            })
            .or_else(|| {
                self.spans.iter().position(|span| {
                    span.range.end == byte_offset
                        && !span.range.is_empty()
                        && span.style.link.as_ref().is_some_and(matches_href)
                })
            })?;
        let target = self.spans.get(index)?.style.link.as_ref()?;
        let mut start = self.spans[index].range.start;
        let mut end = self.spans[index].range.end;
        for span in self.spans[..index].iter().rev() {
            if span.style.link.as_ref() == Some(target) && span.range.end == start {
                start = span.range.start;
            } else {
                break;
            }
        }
        for span in self.spans.get(index + 1..).unwrap_or(&[]) {
            if span.style.link.as_ref() == Some(target) && span.range.start == end {
                end = span.range.end;
            } else {
                break;
            }
        }
        Some((start..end, target))
    }

    /// Builds a contiguous list of [`StyleSpan`]s covering `range` after applying `transform`
    /// to each intersecting span's style (suitable for `Step::RestoreSpans`).
    pub fn mapped_spans_in_range(
        &self,
        range: Range<usize>,
        mut transform: impl FnMut(&mut InlineStyle),
    ) -> Vec<StyleSpan> {
        let start = self.clamp_to_char_boundary(range.start);
        let end = self.clamp_to_char_boundary(range.end).max(start);
        if start >= end {
            return Vec::new();
        }
        let mut mapped: Vec<StyleSpan> = Vec::new();
        for span in &self.spans {
            if span.range.end <= start || span.range.start >= end {
                continue;
            }
            let overlap_start = span.range.start.max(start);
            let overlap_end = span.range.end.min(end);
            if overlap_start < overlap_end {
                let mut next_style = span.style.clone();
                transform(&mut next_style);
                if let Some(last) = mapped.last_mut()
                    && last.range.end == overlap_start
                    && last.style == next_style
                {
                    last.range.end = overlap_end;
                } else {
                    mapped.push(StyleSpan {
                        range: overlap_start..overlap_end,
                        style: next_style,
                    });
                }
            }
        }
        if mapped.is_empty() {
            let mut next_style = InlineStyle::default();
            transform(&mut next_style);
            mapped.push(StyleSpan {
                range: start..end,
                style: next_style,
            });
        }
        mapped
    }

    fn clamp_to_char_boundary(&self, byte_offset: usize) -> usize {
        let mut offset = byte_offset.min(self.text.len());
        while offset > 0 && !self.text.is_char_boundary(offset) {
            offset -= 1;
        }
        offset
    }

    /// Converts a UTF-8 byte offset within this block to a UTF-16 code unit offset.
    pub fn utf8_to_utf16(&self, byte_offset: usize) -> usize {
        let clamped = byte_offset.min(self.text.len());
        if self.is_ascii {
            return clamped;
        }
        debug_assert!(self.text.is_char_boundary(clamped));
        self.text[..clamped].encode_utf16().count()
    }

    /// Converts a UTF-16 code unit offset within this block to a valid UTF-8 byte offset.
    pub fn utf16_to_utf8(&self, utf16_offset: usize) -> usize {
        if self.is_ascii {
            return utf16_offset.min(self.text.len());
        }
        let mut units = 0usize;
        for (byte_idx, ch) in self.text.char_indices() {
            if units >= utf16_offset {
                return byte_idx;
            }
            units += ch.len_utf16();
        }
        self.text.len()
    }
}
#[cfg(test)]
mod tests;
