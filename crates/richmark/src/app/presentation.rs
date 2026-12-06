//! Layout mode, page size, margin, typography, and font presentation settings.

use gpui_kit::Context;
use gpui_rich::gpui::view::{ConfigChange, RichDocumentView, ViewConfigPatch};
use gpui_rich::layout::block::BlockChromeMetrics;
use gpui_rich::model::command::RichCommand;
use gpui_rich::model::style::{
    Edges, FontWeight, HorizontalLayout, InlineStyle, LineHeight, NamedStyle, PageSpec, PaperSpec,
    StyleId, StyleSheet, TextAlign,
};
use serde::{Deserialize, Serialize};

const SOURCE_GUTTER_WIDTH_PT: f32 = 40.0;
const SOURCE_PAPER_MARGINS_PT: Edges = Edges::new(16.0, 20.0, 20.0, 48.0);

pub const DEFAULT_LINE_SPACING: f32 = 1.38;
pub const DEFAULT_PARAGRAPH_SPACING_PT: f32 = 8.0;
pub const DEFAULT_PARAGRAPH_FONT_SIZE_PT: f32 = 11.0;
pub const DEFAULT_HEADING_SIZES_PT: [f32; 6] = [20.0, 16.0, 13.5, 12.0, 11.0, 10.5];
const DEFAULT_HEADING_SPACE_BEFORE_PT: [f32; 6] = [18.0, 16.0, 14.0, 12.0, 10.0, 10.0];
const DEFAULT_HEADING_SPACE_AFTER_PT: [f32; 6] = [6.0, 5.0, 4.0, 4.0, 4.0, 4.0];

pub const MIN_LINE_SPACING: f32 = 1.0;
pub const MAX_LINE_SPACING: f32 = 3.0;
pub const MIN_PARAGRAPH_SPACING_PT: f32 = 0.0;
pub const MAX_PARAGRAPH_SPACING_PT: f32 = 48.0;
pub const MIN_PARAGRAPH_FONT_SIZE_PT: f32 = 8.0;
pub const MAX_PARAGRAPH_FONT_SIZE_PT: f32 = 36.0;
pub const MIN_HEADING_FONT_SIZE_PT: f32 = 8.0;
pub const MAX_HEADING_FONT_SIZE_PT: f32 = 72.0;
pub const MIN_UI_FONT_SIZE_PX: f32 = 10.0;
pub const MAX_UI_FONT_SIZE_PX: f32 = 24.0;
pub const DEFAULT_UI_FONT_SIZE_PX: f32 = 14.0;

/// Document horizontal and pagination layout mode in Rich mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentLayoutMode {
    /// Edge-to-edge fluid canvas that reflows dynamically to the viewport width.
    Fill,
    /// Continuous infinite-length paper sheet centered in the viewport.
    #[default]
    PaperContinuous,
    /// Discrete print pages separated by vertical page gaps.
    PaperPaged,
}

impl DocumentLayoutMode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Fill => "Fill",
            Self::PaperContinuous => "Paper (Continuous)",
            Self::PaperPaged => "Paper (Paged)",
        }
    }
}

/// Standard print paper size preset for continuous and paged paper modes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageSizePreset {
    #[default]
    Letter,
    A4,
    Legal,
}

impl PageSizePreset {
    pub const ALL: [Self; 3] = [Self::Letter, Self::A4, Self::Legal];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Letter => "Letter",
            Self::A4 => "A4",
            Self::Legal => "Legal",
        }
    }

    pub const fn page_spec(self) -> PageSpec {
        match self {
            Self::Letter => PageSpec::LETTER,
            Self::A4 => PageSpec::A4,
            Self::Legal => PageSpec::LEGAL,
        }
    }

    pub const fn width_pt(self) -> f32 {
        self.page_spec().width_pt
    }
}

/// Named margin preset matching standard document edge spacings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarginPreset {
    Narrow,
    Moderate,
    Normal,
    Wide,
    Custom,
}

impl MarginPreset {
    pub const NAMED: [Self; 4] = [Self::Narrow, Self::Moderate, Self::Normal, Self::Wide];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Narrow => "Narrow",
            Self::Moderate => "Moderate",
            Self::Normal => "Normal",
            Self::Wide => "Wide",
            Self::Custom => "Custom",
        }
    }

    pub const fn edges_pt(self) -> Option<Edges> {
        match self {
            Self::Narrow => Some(Edges::MARGINS_NARROW),
            Self::Moderate => Some(Edges::MARGINS_MODERATE),
            Self::Normal => Some(Edges::MARGINS_NORMAL),
            Self::Wide => Some(Edges::MARGINS_WIDE),
            Self::Custom => None,
        }
    }

    pub fn from_edges(edges: Edges) -> Self {
        let eq = |a: Edges, b: Edges| {
            (a.top - b.top).abs() < 0.05
                && (a.right - b.right).abs() < 0.05
                && (a.bottom - b.bottom).abs() < 0.05
                && (a.left - b.left).abs() < 0.05
        };
        if eq(edges, Edges::MARGINS_NARROW) {
            Self::Narrow
        } else if eq(edges, Edges::MARGINS_MODERATE) {
            Self::Moderate
        } else if eq(edges, Edges::MARGINS_NORMAL) {
            Self::Normal
        } else if eq(edges, Edges::MARGINS_WIDE) {
            Self::Wide
        } else {
            Self::Custom
        }
    }
}

/// Persisted presentation preferences for document layout, typography, and UI/editor fonts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PresentationSettings {
    pub layout_mode: DocumentLayoutMode,
    pub page_size: PageSizePreset,
    pub margins_pt: Edges,
    pub line_spacing: f32,
    pub paragraph_spacing_pt: f32,
    pub paragraph_align: TextAlign,
    pub paragraph_font_size_pt: f32,
    pub heading_sizes_pt: [f32; 6],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editor_font_family: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ui_font_family: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ui_font_size_px: Option<f32>,
}

impl Default for PresentationSettings {
    fn default() -> Self {
        Self {
            layout_mode: DocumentLayoutMode::default(),
            page_size: PageSizePreset::default(),
            margins_pt: Edges::MARGINS_NORMAL,
            line_spacing: DEFAULT_LINE_SPACING,
            paragraph_spacing_pt: DEFAULT_PARAGRAPH_SPACING_PT,
            paragraph_align: TextAlign::Left,
            paragraph_font_size_pt: DEFAULT_PARAGRAPH_FONT_SIZE_PT,
            heading_sizes_pt: DEFAULT_HEADING_SIZES_PT,
            editor_font_family: None,
            ui_font_family: None,
            ui_font_size_px: None,
        }
    }
}

impl PresentationSettings {
    /// Clamps numeric presentation fields to safe, finite ranges.
    pub fn normalized(mut self) -> Self {
        self.margins_pt = self.margins_pt.clamped_non_negative();
        self.line_spacing = clamp_finite(
            self.line_spacing,
            MIN_LINE_SPACING,
            MAX_LINE_SPACING,
            DEFAULT_LINE_SPACING,
        );
        self.paragraph_spacing_pt = clamp_finite(
            self.paragraph_spacing_pt,
            MIN_PARAGRAPH_SPACING_PT,
            MAX_PARAGRAPH_SPACING_PT,
            DEFAULT_PARAGRAPH_SPACING_PT,
        );
        self.paragraph_font_size_pt = clamp_finite(
            self.paragraph_font_size_pt,
            MIN_PARAGRAPH_FONT_SIZE_PT,
            MAX_PARAGRAPH_FONT_SIZE_PT,
            DEFAULT_PARAGRAPH_FONT_SIZE_PT,
        );
        for (index, size) in self.heading_sizes_pt.iter_mut().enumerate() {
            *size = clamp_finite(
                *size,
                MIN_HEADING_FONT_SIZE_PT,
                MAX_HEADING_FONT_SIZE_PT,
                DEFAULT_HEADING_SIZES_PT[index],
            );
        }
        self.editor_font_family = normalize_font_name(self.editor_font_family);
        self.ui_font_family = normalize_font_name(self.ui_font_family);
        self.ui_font_size_px = self.ui_font_size_px.map(|size| {
            clamp_finite(
                size,
                MIN_UI_FONT_SIZE_PX,
                MAX_UI_FONT_SIZE_PX,
                DEFAULT_UI_FONT_SIZE_PX,
            )
        });
        self
    }

    /// Resolves the `gpui-rich` [`HorizontalLayout`] for Rich mode.
    pub fn horizontal_layout(&self) -> HorizontalLayout {
        let margins = self.margins_pt.clamped_non_negative();
        match self.layout_mode {
            DocumentLayoutMode::Fill => HorizontalLayout::Fill,
            DocumentLayoutMode::PaperContinuous => HorizontalLayout::Paper(PaperSpec {
                width_pt: self.page_size.width_pt(),
                margins_pt: margins,
                ..PaperSpec::LETTER
            }),
            DocumentLayoutMode::PaperPaged => {
                HorizontalLayout::Paged(self.page_size.page_spec().with_margins(margins))
            }
        }
    }

    /// Builds the view-only [`StyleSheet`] overlay for Rich mode.
    pub fn build_rich_style_override(&self) -> StyleSheet {
        let apply_editor_font = |style: InlineStyle| {
            if let Some(family) = self.editor_font_family.as_deref() {
                style.with_font_family(family)
            } else {
                style
            }
        };

        let mut sheet = StyleSheet::empty().with_style(NamedStyle {
            id: StyleId::NORMAL,
            name: "Normal".into(),
            text: apply_editor_font(
                InlineStyle::default().with_font_size(self.paragraph_font_size_pt),
            ),
            space_before_pt: 0.0,
            space_after_pt: self.paragraph_spacing_pt,
            line_height: LineHeight::Multiplier(self.line_spacing),
            align: Some(self.paragraph_align),
        });

        for level in 1u8..=6u8 {
            let index = usize::from(level - 1);
            sheet = sheet.with_style(NamedStyle {
                id: StyleId::heading(level),
                name: format!("Heading {level}"),
                text: apply_editor_font(
                    InlineStyle::default()
                        .with_font_size(self.heading_sizes_pt[index])
                        .with_weight(FontWeight::SEMIBOLD),
                ),
                space_before_pt: DEFAULT_HEADING_SPACE_BEFORE_PT[index],
                space_after_pt: DEFAULT_HEADING_SPACE_AFTER_PT[index],
                line_height: LineHeight::Multiplier(1.25),
                align: None,
            });
        }

        if let Some(family) = self.editor_font_family.as_deref() {
            sheet = sheet
                .with_style(NamedStyle {
                    id: StyleId::TITLE,
                    name: "Title".into(),
                    text: InlineStyle::default()
                        .with_font_family(family)
                        .with_font_size(26.0)
                        .with_weight(FontWeight::BOLD),
                    space_before_pt: 0.0,
                    space_after_pt: 4.0,
                    line_height: LineHeight::Multiplier(1.2),
                    align: None,
                })
                .with_style(NamedStyle {
                    id: StyleId::SUBTITLE,
                    name: "Subtitle".into(),
                    text: InlineStyle::default()
                        .with_font_family(family)
                        .with_font_size(14.0),
                    space_before_pt: 0.0,
                    space_after_pt: 14.0,
                    line_height: LineHeight::Multiplier(1.3),
                    align: None,
                });
        }

        sheet
    }
}

/// Applies either compact monospace source-code presentation or the active Rich-mode
/// layout and typography settings to `view` without mutating document content.
pub(crate) fn apply_editor_presentation(
    view: &mut RichDocumentView,
    presentation: &PresentationSettings,
    source_revealed: bool,
    context: &mut Context<RichDocumentView>,
) {
    let (layout, margins, style_override, chrome_metrics) = if source_revealed {
        let source_layout = match presentation.layout_mode {
            DocumentLayoutMode::Fill => HorizontalLayout::Fill,
            DocumentLayoutMode::PaperContinuous | DocumentLayoutMode::PaperPaged => {
                HorizontalLayout::Paper(PaperSpec {
                    width_pt: presentation.page_size.width_pt(),
                    margins_pt: SOURCE_PAPER_MARGINS_PT,
                    ..PaperSpec::LETTER
                })
            }
        };
        let style = StyleSheet::empty().with_style(NamedStyle {
            id: StyleId::NORMAL,
            name: "Source".into(),
            text: InlineStyle::default()
                .with_font_family("monospace")
                .with_font_size(10.0),
            space_before_pt: 0.0,
            space_after_pt: 0.0,
            line_height: LineHeight::Multiplier(1.5),
            align: Some(TextAlign::Left),
        });
        let mut metrics = BlockChromeMetrics::default();
        metrics.decoration_gutter_pt = SOURCE_GUTTER_WIDTH_PT;
        (
            source_layout,
            SOURCE_PAPER_MARGINS_PT,
            ConfigChange::Set(style),
            ConfigChange::Set(metrics),
        )
    } else {
        (
            presentation.horizontal_layout(),
            presentation.margins_pt.clamped_non_negative(),
            ConfigChange::Set(presentation.build_rich_style_override()),
            ConfigChange::Set(BlockChromeMetrics::default()),
        )
    };

    view.dispatch_programmatic_command(RichCommand::SetHorizontalLayout(layout), context);
    view.dispatch_programmatic_command(RichCommand::SetMargins(margins), context);
    view.configure(
        ViewConfigPatch::new()
            .with_style_override(style_override)
            .with_chrome_metrics(chrome_metrics),
        context,
    );
}

fn clamp_finite(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

fn normalize_font_name(name: Option<String>) -> Option<String> {
    name.and_then(|value| {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}
