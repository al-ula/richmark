use super::*;

/// Color tokens for a single [`ChipKind`] smart chip pill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmartChipColors {
    pub background: Hsla,
    pub border: Hsla,
    pub text: Hsla,
}

/// Complete smart chip palette indexed by [`ChipKind`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmartChipPalette {
    pub person: SmartChipColors,
    pub date: SmartChipColors,
    pub document: SmartChipColors,
    pub tag: SmartChipColors,
}

impl SmartChipPalette {
    /// Default light-mode smart chip palette.
    pub fn light() -> Self {
        Self {
            person: SmartChipColors {
                background: rgba_to_hsla(RgbaColor::rgb(0xe8, 0xf0, 0xfe)),
                border: rgba_to_hsla(RgbaColor::rgb(0xae, 0xcb, 0xfa)),
                text: rgba_to_hsla(RgbaColor::rgb(0x17, 0x4e, 0xa6)),
            },
            date: SmartChipColors {
                background: rgba_to_hsla(RgbaColor::rgb(0xfe, 0xf3, 0xc7)),
                border: rgba_to_hsla(RgbaColor::rgb(0xfc, 0xd3, 0x4d)),
                text: rgba_to_hsla(RgbaColor::rgb(0x92, 0x40, 0x0e)),
            },
            document: SmartChipColors {
                background: rgba_to_hsla(RgbaColor::rgb(0xdc, 0xfc, 0xe7)),
                border: rgba_to_hsla(RgbaColor::rgb(0x86, 0xef, 0xac)),
                text: rgba_to_hsla(RgbaColor::rgb(0x16, 0x65, 0x34)),
            },
            tag: SmartChipColors {
                background: rgba_to_hsla(RgbaColor::rgb(0xf3, 0xe8, 0xff)),
                border: rgba_to_hsla(RgbaColor::rgb(0xd8, 0xb4, 0xfe)),
                text: rgba_to_hsla(RgbaColor::rgb(0x6b, 0x21, 0xa8)),
            },
        }
    }

    /// Default dark-mode smart chip palette.
    pub fn dark() -> Self {
        Self {
            person: SmartChipColors {
                background: rgba_to_hsla(RgbaColor::rgba(0x1f, 0x6f, 0xeb, 0x38)),
                border: rgba_to_hsla(RgbaColor::rgba(0x58, 0xa6, 0xff, 0x70)),
                text: rgba_to_hsla(RgbaColor::rgb(0xa5, 0xd6, 0xff)),
            },
            date: SmartChipColors {
                background: rgba_to_hsla(RgbaColor::rgba(0xd2, 0x99, 0x22, 0x38)),
                border: rgba_to_hsla(RgbaColor::rgba(0xe3, 0xb3, 0x41, 0x70)),
                text: rgba_to_hsla(RgbaColor::rgb(0xf8, 0xe3, 0xa1)),
            },
            document: SmartChipColors {
                background: rgba_to_hsla(RgbaColor::rgba(0x23, 0x86, 0x36, 0x38)),
                border: rgba_to_hsla(RgbaColor::rgba(0x3f, 0xb9, 0x50, 0x70)),
                text: rgba_to_hsla(RgbaColor::rgb(0x7e, 0xe7, 0x87)),
            },
            tag: SmartChipColors {
                background: rgba_to_hsla(RgbaColor::rgba(0x89, 0x57, 0xe5, 0x38)),
                border: rgba_to_hsla(RgbaColor::rgba(0xbc, 0x8c, 0xff, 0x70)),
                text: rgba_to_hsla(RgbaColor::rgb(0xd2, 0xa8, 0xff)),
            },
        }
    }

    /// Returns the chip color tokens for `kind`.
    pub fn for_kind(&self, kind: ChipKind) -> SmartChipColors {
        match kind {
            ChipKind::Person => self.person,
            ChipKind::Date => self.date,
            ChipKind::Document => self.document,
            ChipKind::Tag => self.tag,
        }
    }
}

/// Document canvas, typography, highlight, and caret tokens.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct CanvasTheme {
    /// Backdrop behind the infinite-length paper sheet in `HorizontalLayout::Paper` mode.
    /// Setting alpha to `0.0` skips painting the backdrop fill.
    pub desk_background: Hsla,
    /// Primary document surface (paper sheet fill in `Paper` mode, full canvas in `Fill` mode).
    /// Setting alpha to `0.0` in `Fill` mode skips painting the canvas fill.
    pub surface_background: Hsla,
    /// Primary body and heading text color (remaps semantic black text across light/dark themes).
    pub text: Hsla,
    /// Inverse text color (white in light themes, dark in dark themes).
    pub inverse_text: Hsla,
    /// Muted foreground color for subtitles, list markers, chevrons, code tags, and placeholders.
    pub muted_text: Hsla,
    /// Hyperlink and footnote reference color (remaps semantic [`RgbaColor::LINK`]).
    pub link: Hsla,
    /// Primary accent color for active guides, links, and focus indicators.
    pub accent: Hsla,
    /// Contrasting foreground painted on top of [`Self::accent`].
    pub accent_foreground: Hsla,
    /// Translucent text selection highlight painted on Layer 2.
    pub selection_background: Hsla,
    /// Highlight fill for inactive find-in-document search matches.
    pub search_match_background: Hsla,
    /// Highlight fill for the active find-in-document search match.
    pub search_active_match_background: Hsla,
    /// Maximum alpha applied to inline text highlight backgrounds so selection and text stay legible.
    pub highlight_max_opacity: f32,
    /// Caret indicator fill color painted on Layer 5.
    pub caret_color: Hsla,
    /// Caret width in pixels.
    pub caret_width: f32,
    /// Caret corner radius in pixels.
    pub caret_radius: f32,
}

impl CanvasTheme {
    /// Default light canvas tokens.
    pub fn light() -> Self {
        Self {
            desk_background: rgba_to_hsla(RgbaColor::rgb(0xee, 0xf2, 0xf6)),
            surface_background: rgba_to_hsla(RgbaColor::WHITE),
            text: rgba_to_hsla(RgbaColor::BLACK),
            inverse_text: rgba_to_hsla(RgbaColor::WHITE),
            muted_text: rgba_to_hsla(RgbaColor::MUTED),
            link: rgba_to_hsla(RgbaColor::LINK),
            accent: rgba_to_hsla(RgbaColor::LINK),
            accent_foreground: rgba_to_hsla(RgbaColor::WHITE),
            selection_background: rgba_to_hsla(RgbaColor::rgba(0x0b, 0x57, 0xd0, 0x38)),
            search_match_background: rgba_to_hsla(RgbaColor::rgba(0xff, 0xee, 0xa0, 0xa8)),
            search_active_match_background: rgba_to_hsla(RgbaColor::rgba(0xff, 0xc8, 0x3d, 0xd8)),
            highlight_max_opacity: 0.42,
            caret_color: rgba_to_hsla(RgbaColor::LINK),
            caret_width: 2.0,
            caret_radius: 0.0,
        }
    }

    /// Default dark canvas tokens.
    pub fn dark() -> Self {
        Self {
            desk_background: rgba_to_hsla(RgbaColor::rgb(0x0d, 0x11, 0x17)),
            surface_background: rgba_to_hsla(RgbaColor::rgb(0x16, 0x1b, 0x22)),
            text: rgba_to_hsla(RgbaColor::rgb(0xe6, 0xed, 0xf3)),
            inverse_text: rgba_to_hsla(RgbaColor::rgb(0x16, 0x1b, 0x22)),
            muted_text: rgba_to_hsla(RgbaColor::rgb(0x8b, 0x94, 0x9e)),
            link: rgba_to_hsla(RgbaColor::rgb(0x58, 0xa6, 0xff)),
            accent: rgba_to_hsla(RgbaColor::rgb(0x58, 0xa6, 0xff)),
            accent_foreground: rgba_to_hsla(RgbaColor::rgb(0x0d, 0x11, 0x17)),
            selection_background: rgba_to_hsla(RgbaColor::rgba(0x38, 0x8b, 0xfd, 0x48)),
            search_match_background: rgba_to_hsla(RgbaColor::rgba(0xd2, 0x99, 0x22, 0x5c)),
            search_active_match_background: rgba_to_hsla(RgbaColor::rgba(0xf0, 0xb4, 0x29, 0x99)),
            highlight_max_opacity: 0.32,
            caret_color: rgba_to_hsla(RgbaColor::rgb(0x58, 0xa6, 0xff)),
            caret_width: 2.0,
            caret_radius: 0.0,
        }
    }
}

/// Visual tokens exclusively controlling the continuous paper sheet chrome in `Paper` layout mode.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PaperTheme {
    /// Border stroke around the continuous paper sheet.
    pub border: Hsla,
    /// Border stroke width in pixels.
    pub border_width: f32,
    /// Corner radius of the continuous paper sheet in pixels.
    pub radius: f32,
    /// Drop shadows painted beneath the continuous paper sheet.
    pub shadow: Vec<BoxShadow>,
}

impl PaperTheme {
    /// Default light paper sheet chrome.
    pub fn light() -> Self {
        Self {
            border: rgba_to_hsla(RgbaColor::rgb(0xd8, 0xde, 0xe4)),
            border_width: 1.0,
            radius: 3.0,
            shadow: vec![BoxShadow {
                color: rgba_to_hsla(RgbaColor::rgba(0x1f, 0x23, 0x28, 0x1c)),
                offset: point(px(0.0), px(2.0)),
                blur_radius: px(10.0),
                spread_radius: px(0.0),
                inset: false,
            }],
        }
    }

    /// Default dark paper sheet chrome.
    pub fn dark() -> Self {
        Self {
            border: rgba_to_hsla(RgbaColor::rgb(0x30, 0x36, 0x3d)),
            border_width: 1.0,
            radius: 3.0,
            shadow: vec![BoxShadow {
                color: rgba_to_hsla(RgbaColor::rgba(0x00, 0x00, 0x00, 0x66)),
                offset: point(px(0.0), px(2.0)),
                blur_radius: px(10.0),
                spread_radius: px(0.0),
                inset: false,
            }],
        }
    }
}

/// Visual tokens exclusively controlling built-in document blocks and inline content.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct BlockTheme {
    /// Vertical accent rail painted for blockquotes.
    pub blockquote_rail: Hsla,
    /// Corner radius for blockquote accent rails in pixels.
    pub blockquote_rail_radius: f32,
    /// Code block frame fill color.
    pub code_background: Hsla,
    /// Code block frame border color.
    pub code_border: Hsla,
    /// Code block frame corner radius in points (scaled by zoom).
    pub code_radius: f32,
    /// Inline code pill background color.
    pub inline_code_background: Hsla,
    /// Inline code pill corner radius in points (scaled by zoom).
    pub inline_code_radius: f32,
    /// Table header cell default background fill.
    pub table_header_background: Hsla,
    /// Table body cell default background fill.
    pub table_cell_background: Hsla,
    /// Default table border color when a table uses [`TableBorderStyle::default`].
    pub table_border: Hsla,
    /// Horizontal rule stroke color.
    pub rule_color: Hsla,
    /// Horizontal rule stroke thickness in pixels.
    pub rule_thickness: f32,
    /// Hanging gutter label color for footnote body blocks.
    pub footnote_label: Hsla,
    /// Inline image placeholder background fill.
    pub image_placeholder_background: Hsla,
    /// Inline image placeholder border color.
    pub image_placeholder_border: Hsla,
    /// Inline image corner radius in points (scaled by zoom).
    pub image_radius: f32,
    /// Unchecked checklist box background fill.
    pub checkbox_unchecked_background: Hsla,
    /// Unchecked checklist box border color.
    pub checkbox_unchecked_border: Hsla,
    /// Checked checklist box fill and border color.
    pub checkbox_checked_background: Hsla,
    /// Contrasting indicator painted inside checked checklist boxes.
    pub checkbox_checked_foreground: Hsla,
    /// Checklist box corner radius in points (scaled by zoom).
    pub checkbox_radius: f32,
    /// Smart chip color palettes.
    pub smart_chips: SmartChipPalette,
}

impl BlockTheme {
    /// Default light document block and inline tokens.
    pub fn light() -> Self {
        Self {
            blockquote_rail: rgba_to_hsla(RgbaColor::rgb(0xd0, 0xd7, 0xde)),
            blockquote_rail_radius: 1.5,
            code_background: rgba_to_hsla(RgbaColor::rgb(0xf6, 0xf8, 0xfa)),
            code_border: rgba_to_hsla(RgbaColor::rgb(0xd0, 0xd7, 0xde)),
            code_radius: 5.0,
            inline_code_background: rgba_to_hsla(RgbaColor::INLINE_CODE_BG),
            inline_code_radius: 3.0,
            table_header_background: rgba_to_hsla(RgbaColor::rgb(0xf6, 0xf8, 0xfa)),
            table_cell_background: rgba_to_hsla(RgbaColor::WHITE),
            table_border: rgba_to_hsla(TableBorderStyle::default().color),
            rule_color: rgba_to_hsla(RgbaColor::rgb(0xd8, 0xde, 0xe4)),
            rule_thickness: 1.0,
            footnote_label: rgba_to_hsla(RgbaColor::LINK),
            image_placeholder_background: rgba_to_hsla(RgbaColor::rgb(0xee, 0xf2, 0xf6)),
            image_placeholder_border: rgba_to_hsla(RgbaColor::rgb(0xbd, 0xc8, 0xd4)),
            image_radius: 4.0,
            checkbox_unchecked_background: rgba_to_hsla(RgbaColor::WHITE),
            checkbox_unchecked_border: rgba_to_hsla(RgbaColor::MUTED),
            checkbox_checked_background: rgba_to_hsla(RgbaColor::LINK),
            checkbox_checked_foreground: rgba_to_hsla(RgbaColor::WHITE),
            checkbox_radius: 2.0,
            smart_chips: SmartChipPalette::light(),
        }
    }

    /// Default dark document block and inline tokens.
    pub fn dark() -> Self {
        Self {
            blockquote_rail: rgba_to_hsla(RgbaColor::rgb(0x3b, 0x43, 0x4b)),
            blockquote_rail_radius: 1.5,
            code_background: rgba_to_hsla(RgbaColor::rgb(0x1f, 0x26, 0x30)),
            code_border: rgba_to_hsla(RgbaColor::rgb(0x30, 0x36, 0x3d)),
            code_radius: 5.0,
            inline_code_background: rgba_to_hsla(RgbaColor::rgba(0x6e, 0x76, 0x81, 0x55)),
            inline_code_radius: 3.0,
            table_header_background: rgba_to_hsla(RgbaColor::rgb(0x1c, 0x22, 0x2b)),
            table_cell_background: rgba_to_hsla(RgbaColor::rgb(0x16, 0x1b, 0x22)),
            table_border: rgba_to_hsla(RgbaColor::rgb(0x30, 0x36, 0x3d)),
            rule_color: rgba_to_hsla(RgbaColor::rgb(0x30, 0x36, 0x3d)),
            rule_thickness: 1.0,
            footnote_label: rgba_to_hsla(RgbaColor::rgb(0x58, 0xa6, 0xff)),
            image_placeholder_background: rgba_to_hsla(RgbaColor::rgb(0x1f, 0x26, 0x30)),
            image_placeholder_border: rgba_to_hsla(RgbaColor::rgb(0x3b, 0x43, 0x4b)),
            image_radius: 4.0,
            checkbox_unchecked_background: rgba_to_hsla(RgbaColor::rgb(0x16, 0x1b, 0x22)),
            checkbox_unchecked_border: rgba_to_hsla(RgbaColor::rgb(0x8b, 0x94, 0x9e)),
            checkbox_checked_background: rgba_to_hsla(RgbaColor::rgb(0x58, 0xa6, 0xff)),
            checkbox_checked_foreground: rgba_to_hsla(RgbaColor::rgb(0x0d, 0x11, 0x17)),
            checkbox_radius: 2.0,
            smart_chips: SmartChipPalette::dark(),
        }
    }
}
