//! Mixed-baseline paragraph line composition, Unicode BiDi reordering, UAX #14 wrapping,
//! tab stops, justification, and caret hit-testing.

use crate::layout::geometry::{Point, Rect, pt_to_px};
use crate::layout::shaper::{
    GlyphBackend, InlineBoxMetrics, ShapedGlyph, ShapedGlyphRun, ShapedSegment, ShaperRunSpec,
    TextShaper,
};
use crate::model::block::BlockId;
use crate::model::inline::{
    InlineContent, InlineObject, InlineObjectId, InlineVAlign, OBJECT_REPLACEMENT_CHAR,
};
use crate::model::selection::Affinity;
use crate::model::style::{
    BlockStyle, DocumentLayoutConfig, LineHeight, LinkTarget, ResolvedTextStyle, RgbaColor,
    StyleSheet, TextAlign, TextDirection, UnderlineKind,
};
use smallvec::SmallVec;
use std::ops::Range;
use unicode_bidi::{BidiInfo, Level};
use unicode_linebreak::linebreaks;
use unicode_segmentation::UnicodeSegmentation;

/// Inline styling metadata covering a byte range within a [`TextFragment`].
#[derive(Clone, Debug, PartialEq)]
pub struct DecorationSpan {
    pub doc_range: Range<usize>,
    pub background: Option<RgbaColor>,
    pub underline: Option<UnderlineKind>,
    pub strikethrough: bool,
    pub inline_code: bool,
    pub link: Option<LinkTarget>,
}

/// A shaped horizontal text fragment placed on a [`VisualLine`].
#[derive(Clone, Debug, PartialEq)]
pub struct TextFragment<B: GlyphBackend> {
    pub doc_range: Range<usize>,
    pub x: f32,
    pub width: f32,
    pub font_size_px: f32,
    pub ascent: f32,
    pub descent: f32,
    /// Positive shifts upward (superscript), negative shifts downward (subscript).
    pub baseline_shift_px: f32,
    pub bidi_level: u8,
    /// Sorted `(doc_byte_offset, local_x)` pairs covering `doc_range.start..=doc_range.end`.
    pub x_for_byte: Vec<(usize, f32)>,
    pub runs: Vec<ShapedGlyphRun<B>>,
    pub decorations: Vec<DecorationSpan>,
}

impl<B: GlyphBackend> TextFragment<B> {
    /// Returns true when this fragment has an odd UAX #9 BiDi embedding level (RTL).
    pub const fn is_rtl(&self) -> bool {
        self.bidi_level % 2 == 1
    }

    pub fn local_x_for_byte(&self, doc_byte: usize) -> f32 {
        let clamped = doc_byte.clamp(self.doc_range.start, self.doc_range.end);
        match self.x_for_byte.binary_search_by_key(&clamped, |&(b, _)| b) {
            Ok(idx) => self.x_for_byte[idx].1,
            Err(0) => {
                if self.is_rtl() {
                    self.width
                } else {
                    0.0
                }
            }
            Err(idx) if idx >= self.x_for_byte.len() => {
                if self.is_rtl() {
                    0.0
                } else {
                    self.width
                }
            }
            Err(idx) => {
                let (b0, x0) = self.x_for_byte[idx - 1];
                let (b1, x1) = self.x_for_byte[idx];
                if b1 == b0 {
                    x0
                } else {
                    let t = (clamped - b0) as f32 / (b1 - b0) as f32;
                    x0 + (x1 - x0) * t
                }
            }
        }
    }

    pub fn byte_for_local_x(&self, local_x: f32) -> usize {
        if self.x_for_byte.len() < 2 {
            return self.doc_range.start;
        }
        if local_x <= 0.0 {
            return if self.is_rtl() {
                self.doc_range.end
            } else {
                self.doc_range.start
            };
        }
        if local_x >= self.width {
            return if self.is_rtl() {
                self.doc_range.start
            } else {
                self.doc_range.end
            };
        }
        for pair in self.x_for_byte.windows(2) {
            let (b0, x0) = pair[0];
            let (b1, x1) = pair[1];
            let low = x0.min(x1);
            let high = x0.max(x1);
            if local_x >= low && local_x <= high {
                let mid = (low + high) * 0.5;
                return if x0 <= x1 {
                    if local_x < mid { b0 } else { b1 }
                } else if local_x < mid {
                    b1
                } else {
                    b0
                };
            }
        }
        if self.is_rtl() {
            self.doc_range.start
        } else {
            self.doc_range.end
        }
    }

    pub fn byte_containing_local_x(&self, local_x: f32) -> Option<usize> {
        if self.x_for_byte.len() < 2 || local_x < 0.0 || local_x > self.width {
            return None;
        }
        for pair in self.x_for_byte.windows(2) {
            let (b0, x0) = pair[0];
            let (_, x1) = pair[1];
            let low = x0.min(x1);
            let high = x0.max(x1);
            if (high - low) <= f32::EPSILON {
                continue;
            }
            if local_x >= low && local_x <= high {
                return Some(b0);
            }
        }
        None
    }

    pub fn link_at(&self, doc_byte: usize) -> Option<&LinkTarget> {
        self.decorations
            .iter()
            .find(|d| d.doc_range.contains(&doc_byte))
            .and_then(|d| d.link.as_ref())
    }
}

/// A measured atomic inline object placed on a [`VisualLine`].
#[derive(Clone, Debug, PartialEq)]
pub struct InlineBoxFragment {
    pub doc_range: Range<usize>,
    pub object_id: InlineObjectId,
    pub object: InlineObject,
    pub x: f32,
    pub width: f32,
    pub height: f32,
    /// Distance in pixels from the mathematical baseline to the bottom of the box (used with
    /// [`InlineVAlign::Baseline`]).
    pub depth: f32,
    pub valign: InlineVAlign,
    pub font_size_pt: f32,
    pub text_color: RgbaColor,
    pub link: Option<LinkTarget>,
}

/// A tab-stop advance placed on a [`VisualLine`].
#[derive(Clone, Debug, PartialEq)]
pub struct TabFragment {
    pub doc_range: Range<usize>,
    pub x: f32,
    pub width: f32,
}

/// A single positioned element (text, inline box, or tab advance) on a [`VisualLine`].
#[derive(Clone, Debug, PartialEq)]
pub enum LineFragment<B: GlyphBackend> {
    Text(TextFragment<B>),
    InlineBox(InlineBoxFragment),
    Tab(TabFragment),
}

impl<B: GlyphBackend> LineFragment<B> {
    pub fn doc_range(&self) -> Range<usize> {
        match self {
            Self::Text(t) => t.doc_range.clone(),
            Self::InlineBox(b) => b.doc_range.clone(),
            Self::Tab(t) => t.doc_range.clone(),
        }
    }

    pub fn x(&self) -> f32 {
        match self {
            Self::Text(t) => t.x,
            Self::InlineBox(b) => b.x,
            Self::Tab(t) => t.x,
        }
    }

    pub fn width(&self) -> f32 {
        match self {
            Self::Text(t) => t.width,
            Self::InlineBox(b) => b.width,
            Self::Tab(t) => t.width,
        }
    }

    pub fn set_x(&mut self, new_x: f32) {
        match self {
            Self::Text(t) => t.x = new_x,
            Self::InlineBox(b) => b.x = new_x,
            Self::Tab(t) => t.x = new_x,
        }
    }
}

/// A single wrapped visual line inside a [`ParagraphLayout`].
#[derive(Clone, Debug, PartialEq)]
pub struct VisualLine<B: GlyphBackend> {
    pub doc_range: Range<usize>,
    pub rect: Rect,
    pub baseline_y: f32,
    pub ascent: f32,
    pub descent: f32,
    pub soft_wrapped: bool,
    pub base_direction_rtl: bool,
    pub fragments: Vec<LineFragment<B>>,
}

impl<B: GlyphBackend> VisualLine<B> {
    /// Computes the vertical rect of an inline box relative to the block origin.
    pub fn inline_box_rect(&self, bx: &InlineBoxFragment) -> Rect {
        let top = match bx.valign {
            InlineVAlign::Baseline => {
                let clamped_depth = bx.depth.clamp(0.0, bx.height);
                self.baseline_y - (bx.height - clamped_depth)
            }
            InlineVAlign::Middle => {
                let mid = self.baseline_y - self.ascent * 0.35;
                mid - bx.height * 0.5
            }
            InlineVAlign::Bottom => self.baseline_y + self.descent - bx.height,
        };
        Rect::new(bx.x, top, bx.width, bx.height)
    }

    pub fn x_for_offset(&self, offset: usize) -> f32 {
        if self.fragments.is_empty() {
            return if self.base_direction_rtl {
                self.rect.right()
            } else {
                self.rect.x
            };
        }

        // Fragments are in visual order (which can differ from logical order in BiDi lines),
        // so prefer an interior match before boundary matches.
        let mut boundary_match: Option<f32> = None;
        for frag in &self.fragments {
            let range = frag.doc_range();
            if offset >= range.start && offset <= range.end {
                let x = match frag {
                    LineFragment::Text(t) => t.x + t.local_x_for_byte(offset),
                    LineFragment::InlineBox(b) => {
                        if offset <= b.doc_range.start {
                            b.x
                        } else {
                            b.x + b.width
                        }
                    }
                    LineFragment::Tab(t) => {
                        if offset <= t.doc_range.start {
                            t.x
                        } else {
                            t.x + t.width
                        }
                    }
                };
                if offset > range.start && offset < range.end {
                    return x;
                }
                if boundary_match.is_none() {
                    boundary_match = Some(x);
                }
            }
        }
        if let Some(x) = boundary_match {
            return x;
        }

        // Fall back to logical start/end edges.
        if offset <= self.doc_range.start {
            if self.base_direction_rtl {
                self.fragments
                    .last()
                    .map(|last| last.x() + last.width())
                    .unwrap_or(self.rect.right())
            } else {
                self.fragments
                    .first()
                    .map(|first| first.x())
                    .unwrap_or(self.rect.x)
            }
        } else if self.base_direction_rtl {
            self.fragments
                .first()
                .map(|first| first.x())
                .unwrap_or(self.rect.x)
        } else {
            self.fragments
                .last()
                .map(|last| last.x() + last.width())
                .unwrap_or(self.rect.x)
        }
    }

    /// Returns `(top_y, height)` for a caret sized to the local fragment at `offset`.
    pub fn caret_vertical_metrics(&self, offset: usize) -> (f32, f32) {
        for frag in &self.fragments {
            let range = frag.doc_range();
            if offset >= range.start && offset <= range.end {
                return match frag {
                    LineFragment::Text(t) => {
                        let base = self.baseline_y - t.baseline_shift_px;
                        let top = base - t.ascent;
                        (top, (t.ascent + t.descent).max(1.0))
                    }
                    LineFragment::InlineBox(b) => {
                        let r = self.inline_box_rect(b);
                        (r.y, r.height.max(1.0))
                    }
                    LineFragment::Tab(_) => (
                        self.baseline_y - self.ascent,
                        (self.ascent + self.descent).max(1.0),
                    ),
                };
            }
        }
        (
            self.baseline_y - self.ascent,
            (self.ascent + self.descent).max(1.0),
        )
    }
}

/// Result of hit-testing a point inside a [`ParagraphLayout`].
#[derive(Clone, Debug, PartialEq)]
pub struct HitResult {
    pub offset: usize,
    pub affinity: Affinity,
    pub inline_object: Option<InlineObjectId>,
    pub link: Option<LinkTarget>,
}

/// Laid-out visual lines and bounding dimensions for an [`InlineContent`] paragraph.
#[derive(Clone, Debug, PartialEq)]
pub struct ParagraphLayout<B: GlyphBackend> {
    pub width: f32,
    pub height: f32,
    pub lines: Vec<VisualLine<B>>,
    hidden_ranges: Vec<Range<usize>>,
}

mod paragraph_geometry;

mod item_types;
use item_types::{GlyphOrder, ParagraphBidi, PendingRun, ShapedItem, quantize_tenth};

mod composition;
pub use composition::layout_paragraph;
pub(crate) use composition::{layout_paragraph_for_block, layout_source_paragraph};

mod shaped_items;
use shaped_items::{
    append_positioned_fragments, itemize_and_shape, measure_items_range_width,
    reorder_visual_line_fragments, slice_items_range,
};

mod justification;
use justification::{apply_justification, compute_visible_line_width};

#[cfg(test)]
mod tests;
