use super::*;

// ============================================================================
// Internal Itemization, Line Breaking & Baseline Composition
// ============================================================================

pub(super) enum ShapedItem<B: GlyphBackend> {
    Text {
        doc_range: Range<usize>,
        font_size_px: f32,
        baseline_shift_px: f32,
        bidi_level: u8,
        segment: ShapedSegment<B>,
        glyph_orders: SmallVec<[GlyphOrder; 4]>,
        decorations: Vec<DecorationSpan>,
    },
    InlineBox {
        doc_range: Range<usize>,
        object_id: InlineObjectId,
        object: InlineObject,
        metrics: InlineBoxMetrics,
        font_size_pt: f32,
        text_color: RgbaColor,
        link: Option<LinkTarget>,
    },
    Tab {
        doc_range: Range<usize>,
    },
    HardBreak {
        doc_range: Range<usize>,
    },
}

impl<B: GlyphBackend> ShapedItem<B> {
    pub(super) fn doc_range(&self) -> Range<usize> {
        match self {
            Self::Text { doc_range, .. }
            | Self::InlineBox { doc_range, .. }
            | Self::Tab { doc_range }
            | Self::HardBreak { doc_range } => doc_range.clone(),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum GlyphOrder {
    Ascending,
    Descending,
    Unordered,
}

impl GlyphOrder {
    pub(super) fn of<G>(glyphs: &[ShapedGlyph<G>]) -> Self {
        let ascending = glyphs
            .windows(2)
            .all(|pair| pair[0].byte_index <= pair[1].byte_index);
        if ascending {
            return Self::Ascending;
        }
        if glyphs
            .windows(2)
            .all(|pair| pair[0].byte_index >= pair[1].byte_index)
        {
            Self::Descending
        } else {
            Self::Unordered
        }
    }

    pub(super) fn candidates<G>(
        self,
        glyphs: &[ShapedGlyph<G>],
        range: Range<usize>,
    ) -> &[ShapedGlyph<G>] {
        let indices = match self {
            Self::Ascending => {
                let start = glyphs.partition_point(|glyph| glyph.byte_index < range.start);
                let end = glyphs.partition_point(|glyph| glyph.byte_index < range.end);
                start..end
            }
            Self::Descending => {
                let start = glyphs.partition_point(|glyph| glyph.byte_index >= range.end);
                let end = glyphs.partition_point(|glyph| glyph.byte_index >= range.start);
                start..end
            }
            Self::Unordered => return glyphs,
        };
        &glyphs[indices]
    }
}

pub(super) struct PendingRun {
    pub(super) doc_range: Range<usize>,
    pub(super) resolved: ResolvedTextStyle,
    pub(super) bidi_level: u8,
}

pub(super) fn quantize_tenth(v: f32) -> i32 {
    (v * 10.0).round() as i32
}

pub(super) struct ParagraphBidi {
    /// Per-UTF-8-byte UAX #9 embedding level (empty when fast-pathed to all-LTR).
    pub(super) byte_levels: Vec<u8>,
    /// True when the paragraph base embedding level is odd (RTL).
    pub(super) base_rtl: bool,
    /// True when any byte in the paragraph has an odd BiDi level or base is RTL.
    pub(super) has_rtl: bool,
}

impl ParagraphBidi {
    pub(super) fn analyze(text: &str, direction: TextDirection, is_ascii: bool) -> Self {
        if is_ascii && direction != TextDirection::Rtl {
            return Self {
                byte_levels: Vec::new(),
                base_rtl: false,
                has_rtl: false,
            };
        }
        let default_level = match direction {
            TextDirection::Auto => None,
            TextDirection::Ltr => Some(Level::ltr()),
            TextDirection::Rtl => Some(Level::rtl()),
        };
        let info = BidiInfo::new(text, default_level);
        let base_rtl = info
            .paragraphs
            .first()
            .map(|para| para.level.is_rtl())
            .unwrap_or(direction == TextDirection::Rtl);
        let mut has_rtl = base_rtl;
        let byte_levels: Vec<u8> = info
            .levels
            .iter()
            .map(|level| {
                let num = level.number();
                if num % 2 == 1 {
                    has_rtl = true;
                }
                num
            })
            .collect();
        Self {
            byte_levels,
            base_rtl,
            has_rtl,
        }
    }

    #[inline]
    pub(super) fn level_at(&self, byte_index: usize) -> u8 {
        self.byte_levels.get(byte_index).copied().unwrap_or(0)
    }

    #[inline]
    pub(super) fn base_level(&self) -> u8 {
        if self.base_rtl { 1 } else { 0 }
    }
}
