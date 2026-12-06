//! Typography, paragraph, color, named [`StyleSheet`] definitions, and horizontal canvas
//! layout configuration ([`HorizontalLayout`], [`PaperSpec`], [`DocumentLayoutConfig`]).

use crate::model::command::MarkKind;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

mod inline_styles;
pub use inline_styles::{
    BaselineShift, CommentId, FontWeight, InlineStyle, LinkTarget, ResolvedTextStyle, RgbaColor,
    SharedStr, UnderlineKind,
};

/// Horizontal paragraph alignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

/// Base bidirectional text direction for a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TextDirection {
    #[default]
    Auto,
    Ltr,
    Rtl,
}

/// Vertical line-spacing specification for a paragraph.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum LineHeight {
    Multiplier(f32),
    ExactPt(f32),
}

impl Default for LineHeight {
    fn default() -> Self {
        Self::Multiplier(1.35)
    }
}

/// Alignment behavior applied at a [`TabStop`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TabStopAlign {
    Left,
    Center,
    Right,
    Decimal,
}

/// Explicit horizontal tab stop position in typographic points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TabStop {
    pub position_pt: f32,
    pub align: TabStopAlign,
}

/// Stable identifier referencing a [`NamedStyle`] entry in a [`StyleSheet`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StyleId(pub u32);

impl StyleId {
    pub const NORMAL: Self = Self(0);
    pub const TITLE: Self = Self(1);
    pub const SUBTITLE: Self = Self(2);
    pub const HEADING_1: Self = Self(11);
    pub const HEADING_2: Self = Self(12);
    pub const HEADING_3: Self = Self(13);
    pub const HEADING_4: Self = Self(14);
    pub const HEADING_5: Self = Self(15);
    pub const HEADING_6: Self = Self(16);
    pub const CODE_BLOCK: Self = Self(20);

    pub fn heading(level: u8) -> Self {
        match level {
            1 => Self::HEADING_1,
            2 => Self::HEADING_2,
            3 => Self::HEADING_3,
            4 => Self::HEADING_4,
            5 => Self::HEADING_5,
            _ => Self::HEADING_6,
        }
    }
}

/// Reusable named paragraph and text style definition stored in a [`StyleSheet`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NamedStyle {
    pub id: StyleId,
    pub name: String,
    pub text: InlineStyle,
    pub space_before_pt: f32,
    pub space_after_pt: f32,
    pub line_height: LineHeight,
    #[serde(default)]
    pub align: Option<TextAlign>,
}

impl NamedStyle {
    /// Returns a copy of this named style with an explicit default paragraph alignment.
    pub fn with_align(mut self, align: TextAlign) -> Self {
        self.align = Some(align);
        self
    }
}

/// Collection of [`NamedStyle`] definitions keyed by [`StyleId`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StyleSheet {
    pub styles: HashMap<StyleId, NamedStyle>,
}

impl Default for StyleSheet {
    fn default() -> Self {
        let mut styles = HashMap::new();
        let insert = |map: &mut HashMap<StyleId, NamedStyle>, s: NamedStyle| {
            map.insert(s.id, s);
        };

        insert(
            &mut styles,
            NamedStyle {
                id: StyleId::NORMAL,
                name: "Normal".into(),
                text: InlineStyle::default().with_font_size(11.0),
                space_before_pt: 0.0,
                space_after_pt: 8.0,
                line_height: LineHeight::Multiplier(1.38),
                align: None,
            },
        );
        insert(
            &mut styles,
            NamedStyle {
                id: StyleId::TITLE,
                name: "Title".into(),
                text: InlineStyle::default()
                    .with_font_size(26.0)
                    .with_weight(FontWeight::BOLD),
                space_before_pt: 0.0,
                space_after_pt: 4.0,
                line_height: LineHeight::Multiplier(1.2),
                align: None,
            },
        );
        insert(
            &mut styles,
            NamedStyle {
                id: StyleId::SUBTITLE,
                name: "Subtitle".into(),
                text: InlineStyle::default()
                    .with_font_size(14.0)
                    .with_color(RgbaColor::MUTED),
                space_before_pt: 0.0,
                space_after_pt: 14.0,
                line_height: LineHeight::Multiplier(1.3),
                align: None,
            },
        );
        for (level, size, before, after) in [
            (1u8, 20.0f32, 18.0f32, 6.0f32),
            (2, 16.0, 16.0, 5.0),
            (3, 13.5, 14.0, 4.0),
            (4, 12.0, 12.0, 4.0),
            (5, 11.0, 10.0, 4.0),
            (6, 10.5, 10.0, 4.0),
        ] {
            insert(
                &mut styles,
                NamedStyle {
                    id: StyleId::heading(level),
                    name: format!("Heading {level}"),
                    text: InlineStyle::default()
                        .with_font_size(size)
                        .with_weight(FontWeight::SEMIBOLD),
                    space_before_pt: before,
                    space_after_pt: after,
                    line_height: LineHeight::Multiplier(1.25),
                    align: None,
                },
            );
        }
        insert(
            &mut styles,
            NamedStyle {
                id: StyleId::CODE_BLOCK,
                name: "Code Block".into(),
                text: InlineStyle::default()
                    .with_font_family("monospace")
                    .with_font_size(10.0),
                space_before_pt: 8.0,
                space_after_pt: 10.0,
                line_height: LineHeight::Multiplier(1.45),
                align: None,
            },
        );

        Self { styles }
    }
}

impl StyleSheet {
    /// Creates an empty [`StyleSheet`] suitable for building sparse view-level style overlays.
    pub fn empty() -> Self {
        Self {
            styles: HashMap::new(),
        }
    }

    /// Inserts or replaces `style` by its [`NamedStyle::id`] and returns `self`.
    pub fn with_style(mut self, style: NamedStyle) -> Self {
        self.styles.insert(style.id, style);
        self
    }

    pub fn get(&self, id: StyleId) -> Option<&NamedStyle> {
        self.styles.get(&id)
    }

    /// Returns a merged stylesheet containing all entries from `self` overridden by any matching
    /// [`StyleId`] present in `overlay`.
    pub fn merged_with(&self, overlay: &StyleSheet) -> StyleSheet {
        let mut merged = self.styles.clone();
        for (style_id, named_style) in &overlay.styles {
            merged.insert(*style_id, named_style.clone());
        }
        StyleSheet { styles: merged }
    }
}

/// Paragraph-level layout and typography attributes for a [`crate::model::block::BlockNode`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct BlockStyle {
    pub named_style: Option<StyleId>,
    #[serde(default)]
    pub align: Option<TextAlign>,
    pub direction: TextDirection,
    pub indent_start_pt: f32,
    pub indent_end_pt: f32,
    pub first_line_indent_pt: f32,
    pub line_height: Option<LineHeight>,
    pub space_before_pt: Option<f32>,
    pub space_after_pt: Option<f32>,
    pub tab_stops: Vec<TabStop>,
}

impl Default for BlockStyle {
    fn default() -> Self {
        Self {
            named_style: Some(StyleId::NORMAL),
            align: None,
            direction: TextDirection::Auto,
            indent_start_pt: 0.0,
            indent_end_pt: 0.0,
            first_line_indent_pt: 0.0,
            line_height: None,
            space_before_pt: None,
            space_after_pt: None,
            tab_stops: Vec::new(),
        }
    }
}

impl BlockStyle {
    pub fn named(id: StyleId) -> Self {
        Self {
            named_style: Some(id),
            ..Self::default()
        }
    }

    pub fn with_align(mut self, align: TextAlign) -> Self {
        self.align = Some(align);
        self
    }

    pub fn with_indent(mut self, start_pt: f32, first_line_pt: f32) -> Self {
        self.indent_start_pt = start_pt;
        self.first_line_indent_pt = first_line_pt;
        self
    }

    pub fn with_direction(mut self, direction: TextDirection) -> Self {
        self.direction = direction;
        self
    }

    pub fn with_line_height(mut self, line_height: LineHeight) -> Self {
        self.line_height = Some(line_height);
        self
    }

    pub fn with_spacing(mut self, before_pt: Option<f32>, after_pt: Option<f32>) -> Self {
        self.space_before_pt = before_pt;
        self.space_after_pt = after_pt;
        self
    }

    pub fn with_tab_stops(mut self, tab_stops: Vec<TabStop>) -> Self {
        self.tab_stops = tab_stops;
        self
    }

    pub fn resolved_align(&self, sheet: &StyleSheet) -> TextAlign {
        self.align.unwrap_or_else(|| {
            self.named_style
                .and_then(|id| sheet.get(id))
                .and_then(|s| s.align)
                .unwrap_or(TextAlign::Left)
        })
    }

    pub fn resolved_line_height(&self, sheet: &StyleSheet) -> LineHeight {
        self.line_height.unwrap_or_else(|| {
            self.named_style
                .and_then(|id| sheet.get(id))
                .map(|s| s.line_height)
                .unwrap_or_default()
        })
    }

    pub fn resolved_space_before(&self, sheet: &StyleSheet) -> f32 {
        self.space_before_pt.unwrap_or_else(|| {
            self.named_style
                .and_then(|id| sheet.get(id))
                .map(|s| s.space_before_pt)
                .unwrap_or(0.0)
        })
    }

    pub fn resolved_space_after(&self, sheet: &StyleSheet) -> f32 {
        self.space_after_pt.unwrap_or_else(|| {
            self.named_style
                .and_then(|id| sheet.get(id))
                .map(|s| s.space_after_pt)
                .unwrap_or(8.0)
        })
    }

    pub fn resolved_base_text(
        &self,
        sheet: &StyleSheet,
        doc_default: &ResolvedTextStyle,
    ) -> ResolvedTextStyle {
        if let Some(named) = self.named_style.and_then(|id| sheet.get(id)) {
            named.text.resolve(doc_default)
        } else {
            doc_default.clone()
        }
    }
}

mod paper_geometry;
pub use paper_geometry::{
    BlockWidth, DocumentLayoutConfig, Edges, HorizontalLayout, PageSpec, PaperMinHeight, PaperSpec,
};
