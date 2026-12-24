//! Layer A: unified anchored overlay system for caret menus, selection bubble toolbars,
//! hover previews, and inline-object popovers.
//!
//! Overlays resolve their anchor geometry inside [`crate::gpui::element::RichDocumentElement`]'s prepaint
//! pass for zero-lag scroll and zoom tracking, measure their intrinsic size via GPUI layout,
//! auto-flip and clamp to bounds, and paint in GPUI's deferred draw pass outside the document
//! viewport clip mask.

use crate::gpui::theme::RichTheme;
use crate::gpui::view::RichDocumentView;
use crate::model::block::BlockId;
use crate::model::inline::InlineObjectId;
use crate::model::selection::{Affinity, DocPos};
use crate::model::style::SharedStr;
use gpui_kit::{AnyElement, App, Bounds, Context, Entity, Pixels, Window};
use std::cell::RefCell;
use std::rc::Rc;

mod geometry;
pub(crate) mod zoom_viewer;
pub(super) use geometry::is_pointer_in_hover_bridge;
pub use geometry::{is_anchor_visible_in_viewport, resolve_overlay_origin};
pub use zoom_viewer::MEDIA_ZOOM_OVERLAY_ID;

/// Built-in overlay identifier for clicked smart-chip and dropdown popovers.
pub const SMART_CHIP_POPOVER_OVERLAY_ID: &str = "gpui_rich.smart_chip_popover";

/// Built-in overlay identifier for the Layer B completion and action menu.
pub const COMPLETION_MENU_OVERLAY_ID: &str = "gpui_rich.completion_menu";

/// Built-in overlay identifier for passive hover popups (such as link previews).
pub const HOVER_POPUP_OVERLAY_ID: &str = "gpui_rich.hover_popup";

/// Built-in overlay identifier for the code block language picker popover.
pub const CODE_BLOCK_LANGUAGE_PICKER_OVERLAY_ID: &str = "gpui_rich.code_block_language_picker";

/// Built-in overlay identifier for the hovered table column toolbar above a column.
pub const TABLE_COLUMN_TOOLBAR_OVERLAY_ID: &str = "gpui_rich.table_column_toolbar";

/// Built-in overlay identifier for the hovered table row pill handle beside a row.
pub const TABLE_ROW_HANDLE_OVERLAY_ID: &str = "gpui_rich.table_row_handle";

/// Built-in overlay identifier for the table row action menu.
pub const TABLE_ROW_MENU_OVERLAY_ID: &str = "gpui_rich.table_row_menu";

/// Built-in overlay identifier for the floating selection formatting bubble toolbar.
pub const SELECTION_TOOLBAR_OVERLAY_ID: &str = "gpui_rich.selection_toolbar";

/// Stable identifier for a registered anchored overlay on [`RichDocumentView`].
///
/// Updating an overlay with the same [`OverlayId`] replaces it in place without flicker.
/// Extensions should use dot-namespaced identifiers (for example, `"acme.math.editor"`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OverlayId(SharedStr);

impl OverlayId {
    /// Creates a namespaced overlay identifier.
    pub fn new(id: impl Into<SharedStr>) -> Self {
        Self(id.into())
    }

    /// Returns the underlying string identifier.
    pub fn as_str(&self) -> &str {
        self.0.as_ref()
    }
}

impl From<&'static str> for OverlayId {
    fn from(value: &'static str) -> Self {
        Self(SharedStr::from(value))
    }
}

impl From<String> for OverlayId {
    fn from(value: String) -> Self {
        Self(SharedStr::from(value))
    }
}

/// Stacking layer for anchored overlays painted above the document canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum OverlayZLayer {
    /// Passive popovers, hover cards, link previews, and inline smart-chip popovers.
    Passive,
    /// Floating interactive surfaces such as selection formatting toolbars.
    Interactive,
    /// Caret-anchored completion and action menus.
    Menu,
    /// Full-viewport modal and lightbox overlays painted above menus and popovers.
    Modal,
}

impl OverlayZLayer {
    /// Returns the GPUI deferred-draw priority for this stacking layer.
    pub const fn deferred_priority(self) -> usize {
        match self {
            Self::Passive => 10,
            Self::Interactive => 20,
            Self::Menu => 30,
            Self::Modal => 40,
        }
    }
}

/// Document geometry target that an anchored overlay tracks each frame.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OverlayAnchor {
    /// Tracks the active caret (or selection focus edge).
    Caret,
    /// Tracks a pinned document offset (such as a `/` or `@` trigger character).
    DocPos { pos: DocPos, affinity: Affinity },
    /// Tracks the bounding box of a UTF-8 byte range inside a text-bearing block.
    TextRange {
        block_id: BlockId,
        range: std::ops::Range<usize>,
    },
    /// Tracks the bounding box of the active non-collapsed selection.
    Selection,
    /// Tracks a specific inline atomic object inside a block.
    InlineObject {
        block_id: BlockId,
        object_id: InlineObjectId,
    },
    /// Tracks a block's full structural bounds.
    Block { block_id: BlockId },
    /// Tracks a code block's header language control.
    CodeBlockLanguage { block_id: BlockId },
    /// Tracks one table row.
    TableRow { table_id: BlockId, row: usize },
    /// Tracks one table column.
    TableColumn { table_id: BlockId, col: usize },
    /// Tracks one table cell.
    TableCell {
        table_id: BlockId,
        row: usize,
        col: usize,
    },
    /// Covers the full window or document viewport for modal and lightbox overlays.
    Viewport,
}

/// Preferred side relative to the anchor rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OverlaySide {
    Below,
    Above,
    Left,
    Right,
}

/// Alignment on the axis parallel to the anchor edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OverlayAlign {
    Start,
    Center,
    End,
}

/// Behavior when an overlay's anchor scrolls outside the visible document viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OverlayOffscreenBehavior {
    /// Hide while offscreen and reappear automatically when scrolled back into view.
    Hide,
    /// Dismiss permanently once the anchor leaves the visible viewport.
    Dismiss,
}

/// Positioning, flip, clamping, and offscreen rules for an anchored overlay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayPlacement {
    pub preferred_side: OverlaySide,
    pub align: OverlayAlign,
    pub gap_px: f32,
    pub edge_padding_px: f32,
    pub auto_flip: bool,
    pub clamp_to_window: bool,
    pub offscreen: OverlayOffscreenBehavior,
}

impl Default for OverlayPlacement {
    fn default() -> Self {
        Self::below_start()
    }
}

impl OverlayPlacement {
    /// Standard menu/popover placement: below the anchor, aligned to its leading edge.
    pub const fn below_start() -> Self {
        Self {
            preferred_side: OverlaySide::Below,
            align: OverlayAlign::Start,
            gap_px: 6.0,
            edge_padding_px: 8.0,
            auto_flip: true,
            clamp_to_window: true,
            offscreen: OverlayOffscreenBehavior::Hide,
        }
    }

    /// Standard selection bubble toolbar placement: centered above the active selection.
    pub const fn above_center() -> Self {
        Self {
            preferred_side: OverlaySide::Above,
            align: OverlayAlign::Center,
            gap_px: 8.0,
            edge_padding_px: 8.0,
            auto_flip: true,
            clamp_to_window: true,
            offscreen: OverlayOffscreenBehavior::Hide,
        }
    }

    /// Overrides the vertical gap between the anchor and overlay in pixels.
    pub const fn with_gap_px(mut self, gap_px: f32) -> Self {
        self.gap_px = gap_px;
        self
    }

    /// Controls whether the overlay clamps to the full window or stays inside the editor viewport.
    pub const fn with_clamp_to_window(mut self, clamp_to_window: bool) -> Self {
        self.clamp_to_window = clamp_to_window;
        self
    }

    /// Sets the offscreen anchor behavior.
    pub const fn with_offscreen(mut self, offscreen: OverlayOffscreenBehavior) -> Self {
        self.offscreen = offscreen;
        self
    }
}

/// Lifecycle hooks describing which user interactions automatically dismiss an overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct OverlayDismissPolicy {
    pub on_outside_click: bool,
    pub on_blur: bool,
    pub on_scroll: bool,
    pub on_selection_change: bool,
    pub on_document_edit: bool,
    /// Keep a passive overlay open while the pointer travels from its anchor to its surface.
    pub hover_bridge: bool,
}

impl OverlayDismissPolicy {
    /// Dismisses on outside click, blur, selection change, and document edit.
    pub const fn popover() -> Self {
        Self {
            on_outside_click: true,
            on_blur: true,
            on_scroll: false,
            on_selection_change: true,
            on_document_edit: true,
            hover_bridge: false,
        }
    }

    /// Stays open across selection updates and formatting edits, dismissing on blur.
    pub const fn selection_toolbar() -> Self {
        Self {
            on_outside_click: false,
            on_blur: true,
            on_scroll: false,
            on_selection_change: false,
            on_document_edit: false,
            hover_bridge: false,
        }
    }

    /// Dismisses on outside click and blur while letting the menu controller manage edits.
    pub const fn menu() -> Self {
        Self {
            on_outside_click: true,
            on_blur: true,
            on_scroll: false,
            on_selection_change: false,
            on_document_edit: false,
            hover_bridge: false,
        }
    }

    /// Keeps the overlay open until explicitly closed (for modal/lightbox surfaces).
    pub const fn manual() -> Self {
        Self {
            on_outside_click: false,
            on_blur: false,
            on_scroll: false,
            on_selection_change: false,
            on_document_edit: false,
            hover_bridge: false,
        }
    }

    /// Enables the passive hover bridge lifecycle.
    pub const fn with_hover_bridge(mut self, enabled: bool) -> Self {
        self.hover_bridge = enabled;
        self
    }
}

/// Navigation and confirmation keys that a key-capturing overlay may intercept while focus
/// remains on [`RichDocumentView`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OverlayKeyAction {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Tab,
    ShiftTab,
    Enter,
    Escape,
    ZoomIn,
    ZoomOut,
    ZoomReset,
}

/// Result returned by an overlay key handler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayKeyResult {
    /// The overlay consumed the key; do not run the default document action.
    Handled,
    /// The overlay did not consume the key; continue with the default document action.
    PassThrough,
}

/// Read-only context supplied when rendering an anchored overlay element.
pub struct OverlayRenderContext<'render> {
    pub id: &'render OverlayId,
    pub view: Entity<RichDocumentView>,
    pub anchor_bounds: Bounds<Pixels>,
    pub viewport_bounds: Bounds<Pixels>,
    pub theme: &'render RichTheme,
    pub zoom: f32,
}

/// Render callback constructing the GPUI element for an anchored overlay.
pub type OverlayRenderFn =
    Rc<dyn Fn(&OverlayRenderContext<'_>, &mut Window, &mut App) -> AnyElement>;

/// Key-intercept callback invoked for the top-most key-capturing overlay when no IME preedit is active.
pub type OverlayKeyHandler = Rc<
    RefCell<
        dyn FnMut(
            OverlayKeyAction,
            &mut RichDocumentView,
            &mut Window,
            &mut Context<RichDocumentView>,
        ) -> OverlayKeyResult,
    >,
>;

/// Full registration descriptor for an anchored overlay on [`RichDocumentView`].
#[derive(Clone)]
pub struct OverlaySpec {
    pub id: OverlayId,
    pub anchor: OverlayAnchor,
    pub placement: OverlayPlacement,
    pub z_layer: OverlayZLayer,
    pub dismiss: OverlayDismissPolicy,
    pub render: OverlayRenderFn,
    pub key_handler: Option<OverlayKeyHandler>,
}

impl OverlaySpec {
    /// Creates an anchored overlay specification with default placement, passive z-layer,
    /// popover dismiss policy, and no key interception.
    pub fn new(
        id: impl Into<OverlayId>,
        anchor: OverlayAnchor,
        render: impl Fn(&OverlayRenderContext<'_>, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            anchor,
            placement: OverlayPlacement::default(),
            z_layer: OverlayZLayer::Passive,
            dismiss: OverlayDismissPolicy::popover(),
            render: Rc::new(render),
            key_handler: None,
        }
    }

    /// Sets the overlay placement strategy.
    pub const fn with_placement(mut self, placement: OverlayPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// Sets the stacking layer for paint order and key-capture priority.
    pub const fn with_z_layer(mut self, z_layer: OverlayZLayer) -> Self {
        self.z_layer = z_layer;
        self
    }

    /// Sets the automatic dismissal rules.
    pub const fn with_dismiss_policy(mut self, dismiss: OverlayDismissPolicy) -> Self {
        self.dismiss = dismiss;
        self
    }

    /// Attaches a focus-preserving key-intercept handler to this overlay.
    pub fn with_key_handler(
        mut self,
        handler: impl FnMut(
            OverlayKeyAction,
            &mut RichDocumentView,
            &mut Window,
            &mut Context<RichDocumentView>,
        ) -> OverlayKeyResult
        + 'static,
    ) -> Self {
        self.key_handler = Some(Rc::new(RefCell::new(handler)));
        self
    }
}

/// Stores active keyed overlays in deterministic z-layer and insertion order.
#[derive(Default)]
pub(crate) struct OverlayRegistry {
    entries: Vec<(u64, OverlaySpec)>,
    next_order: u64,
}

impl OverlayRegistry {
    pub(crate) fn set(&mut self, spec: OverlaySpec) {
        if let Some((_, existing)) = self
            .entries
            .iter_mut()
            .find(|(_, entry)| entry.id == spec.id)
        {
            *existing = spec;
            return;
        }
        let order = self.next_order;
        self.next_order = self.next_order.saturating_add(1);
        self.entries.push((order, spec));
    }

    pub(crate) fn remove(&mut self, id: &OverlayId) -> bool {
        let before = self.entries.len();
        self.entries.retain(|(_, entry)| &entry.id != id);
        self.entries.len() != before
    }

    pub(crate) fn contains(&self, id: &OverlayId) -> bool {
        self.entries.iter().any(|(_, entry)| &entry.id == id)
    }

    pub(crate) fn clear(&mut self) -> bool {
        if self.entries.is_empty() {
            return false;
        }
        self.entries.clear();
        true
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns overlays sorted from lowest to highest z-layer (then insertion order).
    pub(crate) fn sorted_specs(&self) -> Vec<OverlaySpec> {
        let mut ordered: Vec<(OverlayZLayer, u64, OverlaySpec)> = self
            .entries
            .iter()
            .map(|(order, spec)| (spec.z_layer, *order, spec.clone()))
            .collect();
        ordered.sort_by_key(|(z_layer, order, _)| (*z_layer, *order));
        ordered.into_iter().map(|(_, _, spec)| spec).collect()
    }

    /// Returns the top-most registered key-capturing handler (highest z-layer, latest inserted).
    pub(crate) fn top_key_handler(&self) -> Option<OverlayKeyHandler> {
        self.entries
            .iter()
            .filter_map(|(order, spec)| {
                spec.key_handler
                    .as_ref()
                    .map(|handler| (spec.z_layer, *order, Rc::clone(handler)))
            })
            .max_by_key(|(z_layer, order, _)| (*z_layer, *order))
            .map(|(_, _, handler)| handler)
    }

    pub(crate) fn retain(&mut self, mut predicate: impl FnMut(&OverlaySpec) -> bool) -> bool {
        let before = self.entries.len();
        self.entries.retain(|(_, entry)| predicate(entry));
        self.entries.len() != before
    }
}

#[cfg(test)]
mod tests;
