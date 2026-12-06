use super::*;

/// Minimum height strategy for the continuous paper sheet in [`HorizontalLayout::Paper`] mode.
#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub enum PaperMinHeight {
    /// Fits document content and page margins with no viewport-based minimum.
    Content,
    /// Starts smaller than the viewport by insetting top and bottom desk margins equally,
    /// growing as document content expands.
    #[default]
    Viewport,
    /// Enforces a fixed minimum sheet height in typographic points (scaled by zoom),
    /// growing as document content expands.
    FixedPt(f32),
}

/// Physical geometry of a continuous, infinite-length paper sheet in typographic points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PaperSpec {
    pub width_pt: f32,
    pub margins_pt: Edges,
    pub desk_margin_pt: f32,
    #[serde(default)]
    pub min_height: PaperMinHeight,
}

impl PaperSpec {
    /// US Letter width (8.5 in = 612pt) with standard 1 in (72pt) margins.
    pub const LETTER: Self = Self {
        width_pt: 612.0,
        margins_pt: Edges::MARGINS_NORMAL,
        desk_margin_pt: 24.0,
        min_height: PaperMinHeight::Viewport,
    };

    /// Compact reading sheet (520pt) with 0.5 in (36pt) margins.
    pub const NARROW: Self = Self {
        width_pt: 520.0,
        margins_pt: Edges::MARGINS_NARROW,
        desk_margin_pt: 24.0,
        min_height: PaperMinHeight::Viewport,
    };

    /// Wide sheet (760pt) with 0.75 in (54pt) margins.
    pub const WIDE: Self = Self {
        width_pt: 760.0,
        margins_pt: Edges::MARGINS_MODERATE,
        desk_margin_pt: 24.0,
        min_height: PaperMinHeight::Viewport,
    };

    /// Returns a copy of this paper specification with updated page `margins_pt`.
    pub const fn with_margins(mut self, margins_pt: Edges) -> Self {
        self.margins_pt = margins_pt;
        self
    }

    /// Returns a copy of this paper specification with updated desk spacing in typographic points.
    pub const fn with_desk_margin(mut self, desk_margin_pt: f32) -> Self {
        self.desk_margin_pt = desk_margin_pt;
        self
    }

    /// Returns a copy of this paper specification with an updated minimum sheet height strategy.
    pub const fn with_min_height(mut self, min_height: PaperMinHeight) -> Self {
        self.min_height = min_height;
        self
    }
}

/// Physical geometry of a discrete print page in [`HorizontalLayout::Paged`] mode (in typographic points).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageSpec {
    pub width_pt: f32,
    pub height_pt: f32,
    pub margins_pt: Edges,
    pub page_gap_pt: f32,
    pub desk_margin_pt: f32,
}

impl PageSpec {
    /// US Letter (8.5 × 11 in = 612 × 792 pt) with standard 1 in margins.
    pub const LETTER: Self = Self {
        width_pt: 612.0,
        height_pt: 792.0,
        margins_pt: Edges::MARGINS_NORMAL,
        page_gap_pt: 20.0,
        desk_margin_pt: 24.0,
    };

    /// ISO A4 (210 × 297 mm ≈ 595.28 × 841.89 pt) with standard 1 in margins.
    pub const A4: Self = Self {
        width_pt: 595.28,
        height_pt: 841.89,
        margins_pt: Edges::MARGINS_NORMAL,
        page_gap_pt: 20.0,
        desk_margin_pt: 24.0,
    };

    /// US Legal (8.5 × 14 in = 612 × 1008 pt) with standard 1 in margins.
    pub const LEGAL: Self = Self {
        width_pt: 612.0,
        height_pt: 1008.0,
        margins_pt: Edges::MARGINS_NORMAL,
        page_gap_pt: 20.0,
        desk_margin_pt: 24.0,
    };

    /// Returns a copy of this page specification with updated page `margins_pt`.
    pub const fn with_margins(mut self, margins_pt: Edges) -> Self {
        self.margins_pt = margins_pt;
        self
    }

    /// Returns a copy of this page specification with updated vertical gap between pages.
    pub const fn with_page_gap(mut self, page_gap_pt: f32) -> Self {
        self.page_gap_pt = page_gap_pt;
        self
    }

    /// Returns a copy of this page specification with updated desk spacing in typographic points.
    pub const fn with_desk_margin(mut self, desk_margin_pt: f32) -> Self {
        self.desk_margin_pt = desk_margin_pt;
        self
    }
}

/// Separates fluid viewport-filling layout from continuous paper and discrete paged print layouts.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum HorizontalLayout {
    /// Edge-to-edge fluid canvas that reflows dynamically to the viewport width.
    Fill,
    /// Continuous infinite-length paper sheet with fixed typographic width.
    /// Centers inside wider viewports and scrolls horizontally when narrower or zoomed in.
    Paper(PaperSpec),
    /// Discrete print pages with fixed width and height separated by vertical page gaps.
    Paged(PageSpec),
}

impl Default for HorizontalLayout {
    fn default() -> Self {
        Self::Paper(PaperSpec::LETTER)
    }
}

/// Horizontal width tier for wide or full-bleed blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BlockWidth {
    #[default]
    Column,
    Wide,
    Full,
}

/// Document-wide layout configuration including horizontal mode, margins, tab stops, and default text style.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct DocumentLayoutConfig {
    pub horizontal_layout: HorizontalLayout,
    /// Document margins in typographic points used when [`HorizontalLayout::Fill`] is active.
    pub fill_margins_pt: Edges,
    pub default_tab_interval_pt: f32,
    pub default_style: ResolvedTextStyle,
}

impl Default for DocumentLayoutConfig {
    fn default() -> Self {
        Self {
            horizontal_layout: HorizontalLayout::default(),
            fill_margins_pt: Edges::xy(36.0, 28.0),
            default_tab_interval_pt: 36.0,
            default_style: ResolvedTextStyle::default(),
        }
    }
}

impl DocumentLayoutConfig {
    /// Returns the active document margins in typographic points for the current layout mode.
    pub fn active_margins_pt(&self) -> Edges {
        match self.horizontal_layout {
            HorizontalLayout::Fill => self.fill_margins_pt,
            HorizontalLayout::Paper(spec) => spec.margins_pt,
            HorizontalLayout::Paged(spec) => spec.margins_pt,
        }
    }

    /// Updates the active document margins in typographic points for the current layout mode.
    pub fn set_active_margins_pt(&mut self, margins_pt: Edges) {
        let clamped = margins_pt.clamped_non_negative();
        match &mut self.horizontal_layout {
            HorizontalLayout::Fill => self.fill_margins_pt = clamped,
            HorizontalLayout::Paper(spec) => spec.margins_pt = clamped,
            HorizontalLayout::Paged(spec) => spec.margins_pt = clamped,
        }
    }
}

/// Four-sided edge spacing in typographic points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Edges {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Edges {
    /// Narrow document margins (0.5 in = 36pt on all sides).
    pub const MARGINS_NARROW: Self = Self::all(36.0);
    /// Moderate document margins (0.75 in = 54pt on all sides).
    pub const MARGINS_MODERATE: Self = Self::all(54.0);
    /// Standard normal margins (1.0 in = 72pt on all sides).
    pub const MARGINS_NORMAL: Self = Self::all(72.0);
    /// Wide document margins (1.5 in = 108pt left/right, 1.0 in = 72pt top/bottom).
    pub const MARGINS_WIDE: Self = Self::xy(108.0, 72.0);

    pub const fn all(v: f32) -> Self {
        Self {
            top: v,
            right: v,
            bottom: v,
            left: v,
        }
    }

    pub const fn xy(horizontal: f32, vertical: f32) -> Self {
        Self {
            top: vertical,
            right: horizontal,
            bottom: vertical,
            left: horizontal,
        }
    }

    pub const fn new(top: f32, right: f32, bottom: f32, left: f32) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }

    /// Clamps every edge to a finite value in `0.0..=288.0` pt (0 to 4 inches).
    pub fn clamped_non_negative(self) -> Self {
        let clamp = |value: f32| {
            if value.is_finite() {
                value.clamp(0.0, 288.0)
            } else {
                0.0
            }
        };
        Self {
            top: clamp(self.top),
            right: clamp(self.right),
            bottom: clamp(self.bottom),
            left: clamp(self.left),
        }
    }
}
