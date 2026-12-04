//! Visual theme tokens for [`crate::gpui::element::RichDocumentElement`] and built-in UI chrome,
//! organized by semantic domain with Light/Dark presets, typed extension theme storage,
//! and `gpui-kit` [`gpui_kit::base::Theme`] synchronization.

use crate::gpui::shaper::rgba_to_hsla;
use crate::model::block::TableBorderStyle;
use crate::model::inline::ChipKind;
use crate::model::style::RgbaColor;
use gpui_kit::{
    App, BoxShadow, Hsla, SharedString, base::Theme as GpuiBaseTheme, base::ThemeAppearance, point,
    px,
};
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

mod document_colors;
pub use document_colors::{BlockTheme, CanvasTheme, PaperTheme, SmartChipColors, SmartChipPalette};

mod ui_tokens;
pub use ui_tokens::UiTheme;

/// Controls when Layer 5 scrollbars paint inside [`crate::gpui::element::RichDocumentElement`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollbarVisibility {
    /// Paint scrollbars whenever content overflows the viewport.
    #[default]
    Auto,
    /// Always paint scrollbars (shows a full-length thumb when content fits).
    Always,
    /// Never paint built-in canvas scrollbars.
    Hidden,
}

/// Visual and layout tokens for Layer 5 canvas scrollbars.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ScrollbarTheme {
    pub visibility: ScrollbarVisibility,
    pub thumb: Hsla,
    pub track: Option<Hsla>,
    pub width: f32,
    pub radius: f32,
}

impl ScrollbarTheme {
    /// Default light scrollbar tokens.
    pub fn light() -> Self {
        Self {
            visibility: ScrollbarVisibility::Auto,
            thumb: rgba_to_hsla(RgbaColor::rgba(0x59, 0x63, 0x6e, 0x66)),
            track: None,
            width: 7.0,
            radius: 3.5,
        }
    }

    /// Default dark scrollbar tokens.
    pub fn dark() -> Self {
        Self {
            visibility: ScrollbarVisibility::Auto,
            thumb: rgba_to_hsla(RgbaColor::rgba(0x8b, 0x94, 0x9e, 0x66)),
            track: None,
            width: 7.0,
            radius: 3.5,
        }
    }
}

/// Debug overlay diagnostic colors.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct DebugTheme {
    /// Debug overlay line bounding-box outline color.
    pub line_outline: Hsla,
    /// Debug overlay baseline rule color.
    pub baseline: Hsla,
}

impl DebugTheme {
    /// Default light debug overlay tokens.
    pub fn light() -> Self {
        Self {
            line_outline: rgba_to_hsla(RgbaColor::rgba(0x09, 0x69, 0xda, 0x55)),
            baseline: rgba_to_hsla(RgbaColor::rgba(0xcf, 0x22, 0x2e, 0x77)),
        }
    }

    /// Default dark debug overlay tokens.
    pub fn dark() -> Self {
        Self {
            line_outline: rgba_to_hsla(RgbaColor::rgba(0x58, 0xa6, 0xff, 0x66)),
            baseline: rgba_to_hsla(RgbaColor::rgba(0xff, 0x7b, 0x72, 0x88)),
        }
    }
}

trait ErasedExtensionTheme: fmt::Debug {
    fn as_any(&self) -> &dyn Any;
    fn eq_erased(&self, other: &dyn ErasedExtensionTheme) -> bool;
}

impl<T: fmt::Debug + PartialEq + 'static> ErasedExtensionTheme for T {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn eq_erased(&self, other: &dyn ErasedExtensionTheme) -> bool {
        other
            .as_any()
            .downcast_ref::<T>()
            .is_some_and(|other_value| self == other_value)
    }
}

/// Typed storage for extension-specific themes attached to a [`RichTheme`].
#[derive(Clone, Default)]
struct ExtensionThemeMap {
    entries: HashMap<TypeId, Arc<dyn ErasedExtensionTheme>>,
}

impl fmt::Debug for ExtensionThemeMap {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug_list = formatter.debug_list();
        for entry in self.entries.values() {
            debug_list.entry(entry);
        }
        debug_list.finish()
    }
}

impl PartialEq for ExtensionThemeMap {
    fn eq(&self, other: &Self) -> bool {
        if self.entries.len() != other.entries.len() {
            return false;
        }
        self.entries.iter().all(|(type_id, value)| {
            other
                .entries
                .get(type_id)
                .is_some_and(|other_value| value.eq_erased(other_value.as_ref()))
        })
    }
}

/// Complete visual token set controlling all painted surfaces, document blocks, UI chrome,
/// scrollbars, and typed extension themes in [`crate::gpui::element::RichDocumentElement`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct RichTheme {
    /// Document canvas, typography, highlights, and caret tokens.
    pub canvas: CanvasTheme,
    /// Continuous paper sheet border, radius, and shadow tokens.
    pub paper: PaperTheme,
    /// Built-in document block and inline content tokens.
    pub blocks: BlockTheme,
    /// Interactive UI chrome tokens shared by popovers, menus, controls, cards, and extensions.
    pub ui: UiTheme,
    /// Layer 5 canvas scrollbar tokens.
    pub scrollbar: ScrollbarTheme,
    /// Debug baseline and line-box overlay tokens.
    pub debug: DebugTheme,
    extensions: ExtensionThemeMap,
}

impl Default for RichTheme {
    fn default() -> Self {
        Self::light()
    }
}

impl RichTheme {
    /// Default light document and UI theme.
    pub fn light() -> Self {
        Self {
            canvas: CanvasTheme::light(),
            paper: PaperTheme::light(),
            blocks: BlockTheme::light(),
            ui: UiTheme::light(),
            scrollbar: ScrollbarTheme::light(),
            debug: DebugTheme::light(),
            extensions: ExtensionThemeMap::default(),
        }
    }

    /// High-contrast dark document and UI theme.
    pub fn dark() -> Self {
        Self {
            canvas: CanvasTheme::dark(),
            paper: PaperTheme::dark(),
            blocks: BlockTheme::dark(),
            ui: UiTheme::dark(),
            scrollbar: ScrollbarTheme::dark(),
            debug: DebugTheme::dark(),
            extensions: ExtensionThemeMap::default(),
        }
    }

    /// Derives a [`RichTheme`] from a `gpui-kit` base [`gpui_kit::base::Theme`], mapping its
    /// semantic color, radius, typography, and shadow tokens across every domain.
    pub fn from_gpui_theme(theme: &GpuiBaseTheme) -> Self {
        let is_dark = theme.appearance == ThemeAppearance::Dark;
        let mut resolved = if is_dark { Self::dark() } else { Self::light() };
        let colors = &theme.tokens.colors;
        let radius = &theme.tokens.radius;
        let spacing = &theme.tokens.spacing;
        let typography = &theme.tokens.typography;
        let shadow = &theme.tokens.shadow;

        // Canvas & document text tokens
        resolved.canvas.surface_background = colors.surface;
        resolved.canvas.desk_background = if colors.background != colors.surface || is_dark {
            colors.background
        } else {
            colors.muted
        };
        resolved.canvas.text = colors.surface_foreground;
        resolved.canvas.inverse_text = colors.surface;
        resolved.canvas.muted_text = colors.muted_foreground;
        resolved.canvas.link = colors.ring;
        resolved.canvas.selection_background = colors.selection;
        resolved.canvas.search_match_background = colors.ring.alpha(0.25);
        resolved.canvas.search_active_match_background = colors.ring.alpha(0.55);
        resolved.canvas.caret_color = colors.primary;
        resolved.canvas.accent = colors.primary;
        resolved.canvas.accent_foreground = colors.primary_foreground;
        resolved.canvas.caret_radius = f32::from(radius.none);

        // Paper sheet chrome tokens
        resolved.paper.border = colors.border;
        resolved.paper.radius = f32::from(radius.sm);
        resolved.paper.shadow.clone_from(&shadow.sm);

        // Document block tokens
        resolved.blocks.blockquote_rail = colors.border;
        resolved.blocks.blockquote_rail_radius = f32::from(radius.sm);
        resolved.blocks.code_background = colors.muted;
        resolved.blocks.code_border = colors.border;
        resolved.blocks.code_radius = f32::from(radius.md);
        resolved.blocks.inline_code_background = colors.muted.alpha(0.65);
        resolved.blocks.inline_code_radius = f32::from(radius.sm);
        resolved.blocks.table_header_background = colors.muted;
        resolved.blocks.table_cell_background = colors.surface;
        resolved.blocks.table_border = colors.border;
        resolved.blocks.rule_color = colors.border;
        resolved.blocks.footnote_label = colors.ring;
        resolved.blocks.image_placeholder_background = colors.muted;
        resolved.blocks.image_placeholder_border = colors.border;
        resolved.blocks.image_radius = f32::from(radius.sm);
        resolved.blocks.checkbox_unchecked_background = colors.surface;
        resolved.blocks.checkbox_unchecked_border = colors.muted_foreground;
        resolved.blocks.checkbox_checked_background = colors.primary;
        resolved.blocks.checkbox_checked_foreground = colors.primary_foreground;
        resolved.blocks.checkbox_radius = f32::from(radius.sm);
        resolved.blocks.smart_chips = SmartChipPalette {
            person: SmartChipColors {
                background: colors.accent,
                border: colors.ring,
                text: colors.accent_foreground,
            },
            date: SmartChipColors {
                background: colors.secondary,
                border: colors.border,
                text: colors.secondary_foreground,
            },
            document: SmartChipColors {
                background: colors.muted,
                border: colors.border,
                text: colors.muted_foreground,
            },
            tag: SmartChipColors {
                background: colors.primary,
                border: colors.primary,
                text: colors.primary_foreground,
            },
        };

        // Interactive UI chrome tokens
        if !typography.sans.is_empty() {
            resolved.ui.font_family = typography.sans.clone();
        }
        if !typography.mono.is_empty() {
            resolved.ui.mono_font_family = typography.mono.clone();
        }
        resolved.ui.text_xs = f32::from(typography.xs.size).max(8.0);
        resolved.ui.text_sm = f32::from(typography.sm.size).max(9.0);
        resolved.ui.spacing_xs = f32::from(spacing.xs).max(2.0);
        resolved.ui.spacing_sm = f32::from(spacing.sm).max(4.0);
        resolved.ui.spacing_md = f32::from(spacing.md).max(6.0);
        resolved.ui.pill_radius = f32::from(radius.full).max(0.0);
        resolved.ui.popover_background = colors.surface;
        resolved.ui.popover_border = colors.border;
        resolved.ui.popover_radius = f32::from(radius.lg);
        resolved.ui.popover_shadow.clone_from(&shadow.md);
        resolved.ui.separator = colors.border;
        resolved.ui.item_hover_background = colors.accent;
        resolved.ui.item_selected_background = colors.primary.alpha(0.14);
        resolved.ui.item_selected_foreground = colors.primary;
        resolved.ui.control_background = colors.surface;
        resolved.ui.control_hover_background = colors.accent;
        resolved.ui.control_border = colors.border;
        resolved.ui.control_foreground = colors.muted_foreground;
        resolved.ui.control_active_background =
            colors.primary.alpha(if is_dark { 0.18 } else { 0.14 });
        resolved.ui.control_active_border = colors.primary;
        resolved.ui.control_active_foreground = colors.primary;
        resolved.ui.control_radius = f32::from(radius.sm);
        resolved.ui.primary_background = colors.primary;
        resolved.ui.primary_foreground = colors.primary_foreground;
        resolved.ui.primary_hover_background = colors.primary.alpha(0.88);
        resolved.ui.card_background = colors.muted;
        resolved.ui.card_border = colors.border;
        resolved.ui.card_radius = f32::from(radius.md);
        resolved.ui.input_background = colors.muted;
        resolved.ui.input_border = colors.input;
        resolved.ui.input_focus_border = colors.ring;
        resolved.ui.focus_ring = colors.ring;
        resolved.ui.handle_background = colors.surface;
        resolved.ui.handle_border = colors.primary;
        resolved.ui.danger_foreground = colors.destructive;
        resolved.ui.danger_background = colors.destructive.alpha(if is_dark { 0.18 } else { 0.10 });
        resolved.ui.danger_border = colors.destructive.alpha(if is_dark { 0.45 } else { 0.35 });

        // Scrollbar tokens
        resolved.scrollbar.thumb = colors.muted_foreground.alpha(0.4);
        resolved.scrollbar.radius = f32::from(radius.sm);
        resolved.debug.line_outline = colors.ring.alpha(0.4);
        resolved.debug.baseline = colors.destructive.alpha(0.55);
        resolved
    }

    /// Reads the active [`gpui_kit::base::Theme`] global from `cx` and adapts it into a [`RichTheme`].
    pub fn from_app(cx: &App) -> Self {
        let base_theme = GpuiBaseTheme::global(cx);
        Self::from_gpui_theme(&base_theme)
    }

    /// Builder method attaching a typed extension theme value to this [`RichTheme`].
    pub fn with_extension_theme<T: fmt::Debug + PartialEq + 'static>(mut self, theme: T) -> Self {
        self.set_extension_theme(theme);
        self
    }

    /// Inserts or replaces a typed extension theme value keyed by its concrete type `T`.
    pub fn set_extension_theme<T: fmt::Debug + PartialEq + 'static>(&mut self, theme: T) {
        self.extensions
            .entries
            .insert(TypeId::of::<T>(), Arc::new(theme));
    }

    /// Removes the typed extension theme of type `T`, returning true when an entry existed.
    pub fn remove_extension_theme<T: 'static>(&mut self) -> bool {
        self.extensions.entries.remove(&TypeId::of::<T>()).is_some()
    }

    /// Returns a reference to the attached extension theme of type `T`, if present.
    pub fn extension_theme<T: 'static>(&self) -> Option<&T> {
        self.extensions
            .entries
            .get(&TypeId::of::<T>())
            .and_then(|entry| entry.as_any().downcast_ref::<T>())
    }

    /// Returns true when the active document surface is dark.
    pub fn is_dark(&self) -> bool {
        if self.canvas.surface_background.a > 0.0 {
            self.canvas.surface_background.l < 0.5
        } else {
            self.ui.popover_background.l < 0.5
        }
    }

    /// Maps document text colors into the active theme as a display-only transform:
    /// semantic defaults (`BLACK`/`#000000`, `WHITE`/`#ffffff`, `MUTED`, `LINK`) resolve to theme
    /// tokens, grayscale tones invert across the dark surface ramp in dark mode, and low-lightness
    /// chromatic colors lift lightness while preserving hue.
    pub fn resolve_text_color(&self, color: RgbaColor) -> Hsla {
        if color == RgbaColor::BLACK || color == RgbaColor::rgb(0x00, 0x00, 0x00) {
            return self.canvas.text;
        }
        if color == RgbaColor::WHITE {
            return self.canvas.inverse_text;
        }
        if color == RgbaColor::MUTED {
            return self.canvas.muted_text;
        }
        if color == RgbaColor::LINK {
            return self.canvas.link;
        }

        let mut resolved = rgba_to_hsla(color);
        if self.is_dark() {
            if resolved.s <= 0.08 {
                resolved.l = self.canvas.text.l
                    + (self.canvas.inverse_text.l - self.canvas.text.l) * resolved.l;
            } else if resolved.l < 0.55 {
                resolved.l = (1.0 - resolved.l).clamp(0.58, 0.82);
            }
        }
        resolved
    }

    /// Maps the default inline-code background to [`BlockTheme::inline_code_background`] and caps
    /// inline highlight opacity at [`CanvasTheme::highlight_max_opacity`] so selection and themed
    /// text stay legible.
    pub fn resolve_inline_background(&self, background: RgbaColor, inline_code: bool) -> Hsla {
        if inline_code && background == RgbaColor::INLINE_CODE_BG {
            self.blocks.inline_code_background
        } else {
            let mut resolved = rgba_to_hsla(background);
            resolved.a = resolved.a.min(self.canvas.highlight_max_opacity);
            resolved
        }
    }

    /// Maps the default table border color to [`BlockTheme::table_border`] while preserving custom
    /// table borders.
    pub fn resolve_table_border(&self, border_color: RgbaColor) -> Hsla {
        if border_color == TableBorderStyle::default().color {
            self.blocks.table_border
        } else {
            rgba_to_hsla(border_color)
        }
    }
}

#[cfg(test)]
mod tests;
