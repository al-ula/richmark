use super::*;

/// Interactive UI chrome tokens shared by floating popovers, menus, buttons, embedded cards,
/// inputs, and built-in extensions. Decoupled from document paper and code block tokens.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct UiTheme {
    /// UI chrome font family used for labels, badges, popovers, and buttons.
    pub font_family: SharedString,
    /// Monospace UI font family used for embedded source editors (such as Mermaid and LaTeX).
    pub mono_font_family: SharedString,
    /// Extra-small UI text size in pixels (captions, hints, badges, and compact control labels).
    pub text_xs: f32,
    /// Small UI text size in pixels (menu items, popover headings, and dialog labels).
    pub text_sm: f32,
    /// Extra-small UI spacing step in pixels (tight control gaps and compact padding).
    pub spacing_xs: f32,
    /// Small UI spacing step in pixels (default popover padding and item gaps).
    pub spacing_sm: f32,
    /// Medium UI spacing step in pixels (section padding and card separation).
    pub spacing_md: f32,
    /// Full pill corner radius in pixels for rounded badges and chips.
    pub pill_radius: f32,
    /// Background fill for floating popovers and menus.
    pub popover_background: Hsla,
    /// Border stroke color for floating popovers and menus.
    pub popover_border: Hsla,
    /// Corner radius for floating popovers and menus in pixels.
    pub popover_radius: f32,
    /// Elevation drop shadows for floating popovers and menus.
    pub popover_shadow: Vec<BoxShadow>,
    /// Subtle divider stroke separating sections inside popovers, menus, and cards.
    pub separator: Hsla,
    /// Background fill for hovered menu/list/grid items.
    pub item_hover_background: Hsla,
    /// Background fill for selected/active menu/list/grid items.
    pub item_selected_background: Hsla,
    /// Foreground color for selected/active menu/list/grid items.
    pub item_selected_foreground: Hsla,
    /// Background fill for secondary buttons, tabs, and header pills.
    pub control_background: Hsla,
    /// Hover background fill for secondary buttons, tabs, and header pills.
    pub control_hover_background: Hsla,
    /// Border stroke for secondary buttons, tabs, and header pills.
    pub control_border: Hsla,
    /// Foreground color for secondary buttons, tabs, and header pills.
    pub control_foreground: Hsla,
    /// Background fill for active/toggled secondary buttons and pills.
    pub control_active_background: Hsla,
    /// Border stroke for active/toggled secondary buttons and pills.
    pub control_active_border: Hsla,
    /// Foreground color for active/toggled secondary buttons and pills.
    pub control_active_foreground: Hsla,
    /// Corner radius for buttons, pills, and compact controls in pixels.
    pub control_radius: f32,
    /// Background fill for primary call-to-action buttons (such as Done).
    pub primary_background: Hsla,
    /// Foreground color for primary call-to-action buttons.
    pub primary_foreground: Hsla,
    /// Hover background fill for primary call-to-action buttons.
    pub primary_hover_background: Hsla,
    /// Background fill for embedded extension cards and detail previews.
    pub card_background: Hsla,
    /// Border stroke for embedded extension cards and detail previews.
    pub card_border: Hsla,
    /// Corner radius for embedded extension cards in pixels.
    pub card_radius: f32,
    /// Background fill for embedded text/code inputs inside popovers and cards.
    pub input_background: Hsla,
    /// Border stroke for embedded text/code inputs.
    pub input_border: Hsla,
    /// Border stroke for focused embedded inputs.
    pub input_focus_border: Hsla,
    /// Focus ring and active outline color for interactive editor controls.
    pub focus_ring: Hsla,
    /// Fill color for direct-manipulation handles (such as image resize handles).
    pub handle_background: Hsla,
    /// Border stroke for direct-manipulation handles.
    pub handle_border: Hsla,
    /// Foreground color for error messages and invalid states.
    pub danger_foreground: Hsla,
    /// Translucent background fill for error banners and panels.
    pub danger_background: Hsla,
    /// Border stroke for error banners and panels.
    pub danger_border: Hsla,
}

impl UiTheme {
    /// Default light UI chrome tokens.
    pub fn light() -> Self {
        let link = rgba_to_hsla(RgbaColor::LINK);
        Self {
            font_family: SharedString::from(".SystemUIFont"),
            mono_font_family: SharedString::from("monospace"),
            text_xs: 10.5,
            text_sm: 12.0,
            spacing_xs: 4.0,
            spacing_sm: 8.0,
            spacing_md: 12.0,
            pill_radius: 9999.0,
            popover_background: rgba_to_hsla(RgbaColor::WHITE),
            popover_border: rgba_to_hsla(RgbaColor::rgb(0xd0, 0xd7, 0xde)),
            popover_radius: 8.0,
            popover_shadow: vec![BoxShadow {
                color: rgba_to_hsla(RgbaColor::rgba(0x1f, 0x23, 0x28, 0x20)),
                offset: point(px(0.0), px(6.0)),
                blur_radius: px(16.0),
                spread_radius: px(0.0),
                inset: false,
            }],
            separator: rgba_to_hsla(RgbaColor::rgb(0xd8, 0xde, 0xe4)),
            item_hover_background: rgba_to_hsla(RgbaColor::rgb(0xf3, 0xf5, 0xf8)),
            item_selected_background: rgba_to_hsla(RgbaColor::rgba(0x0b, 0x57, 0xd0, 0x18)),
            item_selected_foreground: link,
            control_background: rgba_to_hsla(RgbaColor::WHITE),
            control_hover_background: rgba_to_hsla(RgbaColor::rgb(0xf3, 0xf5, 0xf8)),
            control_border: rgba_to_hsla(RgbaColor::rgb(0xd0, 0xd7, 0xde)),
            control_foreground: rgba_to_hsla(RgbaColor::BLACK),
            control_active_background: link.alpha(0.14),
            control_active_border: link,
            control_active_foreground: link,
            control_radius: 4.0,
            primary_background: link,
            primary_foreground: rgba_to_hsla(RgbaColor::WHITE),
            primary_hover_background: link.alpha(0.88),
            card_background: rgba_to_hsla(RgbaColor::rgb(0xf6, 0xf8, 0xfa)),
            card_border: rgba_to_hsla(RgbaColor::rgb(0xd0, 0xd7, 0xde)),
            card_radius: 6.0,
            input_background: rgba_to_hsla(RgbaColor::rgb(0xf6, 0xf8, 0xfa)),
            input_border: rgba_to_hsla(RgbaColor::rgb(0xd0, 0xd7, 0xde)),
            input_focus_border: link,
            focus_ring: link,
            handle_background: rgba_to_hsla(RgbaColor::WHITE),
            handle_border: link,
            danger_foreground: rgba_to_hsla(RgbaColor::rgb(0xcf, 0x22, 0x2e)),
            danger_background: rgba_to_hsla(RgbaColor::rgba(0xcf, 0x22, 0x2e, 0x14)),
            danger_border: rgba_to_hsla(RgbaColor::rgba(0xcf, 0x22, 0x2e, 0x4d)),
        }
    }

    /// Default dark UI chrome tokens.
    pub fn dark() -> Self {
        let accent = rgba_to_hsla(RgbaColor::rgb(0x58, 0xa6, 0xff));
        Self {
            font_family: SharedString::from(".SystemUIFont"),
            mono_font_family: SharedString::from("monospace"),
            text_xs: 10.5,
            text_sm: 12.0,
            spacing_xs: 4.0,
            spacing_sm: 8.0,
            spacing_md: 12.0,
            pill_radius: 9999.0,
            popover_background: rgba_to_hsla(RgbaColor::rgb(0x1c, 0x21, 0x28)),
            popover_border: rgba_to_hsla(RgbaColor::rgb(0x37, 0x3e, 0x47)),
            popover_radius: 8.0,
            popover_shadow: vec![BoxShadow {
                color: rgba_to_hsla(RgbaColor::rgba(0x00, 0x00, 0x00, 0x70)),
                offset: point(px(0.0), px(6.0)),
                blur_radius: px(16.0),
                spread_radius: px(0.0),
                inset: false,
            }],
            separator: rgba_to_hsla(RgbaColor::rgb(0x30, 0x36, 0x3d)),
            item_hover_background: rgba_to_hsla(RgbaColor::rgba(0x8b, 0x94, 0x9e, 0x1c)),
            item_selected_background: rgba_to_hsla(RgbaColor::rgba(0x38, 0x8b, 0xfd, 0x30)),
            item_selected_foreground: accent,
            control_background: rgba_to_hsla(RgbaColor::rgb(0x16, 0x1b, 0x22)),
            control_hover_background: rgba_to_hsla(RgbaColor::rgb(0x26, 0x2c, 0x36)),
            control_border: rgba_to_hsla(RgbaColor::rgb(0x37, 0x3e, 0x47)),
            control_foreground: rgba_to_hsla(RgbaColor::rgb(0xe6, 0xed, 0xf3)),
            control_active_background: accent.alpha(0.18),
            control_active_border: accent,
            control_active_foreground: accent,
            control_radius: 4.0,
            primary_background: accent,
            primary_foreground: rgba_to_hsla(RgbaColor::rgb(0x0d, 0x11, 0x17)),
            primary_hover_background: accent.alpha(0.88),
            card_background: rgba_to_hsla(RgbaColor::rgb(0x1f, 0x26, 0x30)),
            card_border: rgba_to_hsla(RgbaColor::rgb(0x30, 0x36, 0x3d)),
            card_radius: 6.0,
            input_background: rgba_to_hsla(RgbaColor::rgb(0x16, 0x1b, 0x22)),
            input_border: rgba_to_hsla(RgbaColor::rgb(0x30, 0x36, 0x3d)),
            input_focus_border: accent,
            focus_ring: accent,
            handle_background: rgba_to_hsla(RgbaColor::rgb(0x16, 0x1b, 0x22)),
            handle_border: accent,
            danger_foreground: rgba_to_hsla(RgbaColor::rgb(0xff, 0x7b, 0x72)),
            danger_background: rgba_to_hsla(RgbaColor::rgba(0xf8, 0x51, 0x49, 0x26)),
            danger_border: rgba_to_hsla(RgbaColor::rgba(0xf8, 0x51, 0x49, 0x66)),
        }
    }
}
