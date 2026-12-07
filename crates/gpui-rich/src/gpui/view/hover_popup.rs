//! Extensible passive hover popup controller and default link preview UI.

mod render;

use self::render::{
    build_default_hover_popup, build_horizontal_rule_action_pill, build_image_action_bar,
};
use super::*;
use crate::gpui::overlay::{
    HORIZONTAL_RULE_ACTION_OVERLAY_ID, HOVER_POPUP_OVERLAY_ID, IMAGE_ACTION_BAR_OVERLAY_ID,
    OverlayAlign, OverlayAnchor, OverlayDismissPolicy, OverlayOffscreenBehavior, OverlayPlacement,
    OverlayRenderContext, OverlaySide, OverlayZLayer,
};

/// Payload passed to a host [`LinkEditHandler`] when editing an existing link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkEditRequest {
    pub block_id: BlockId,
    pub range: Range<usize>,
    pub text: String,
    pub target: LinkTarget,
}

/// Host callback invoked when the user clicks Edit on a link hover popup.
pub type LinkEditHandler =
    Rc<dyn Fn(&LinkEditRequest, &mut RichDocumentView, &mut Context<RichDocumentView>)>;

/// Payload passed to a host [`ImageEditHandler`] when editing an existing inline image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageEditRequest {
    pub block_id: BlockId,
    pub object_id: InlineObjectId,
    pub source: String,
    pub alt: String,
}

/// Host callback invoked when the user clicks Edit on a selected inline image.
pub type ImageEditHandler =
    Rc<dyn Fn(&ImageEditRequest, &mut RichDocumentView, &mut Context<RichDocumentView>)>;

const DEFAULT_HOVER_POPUP_DELAY: Duration = Duration::from_millis(300);
const DEFAULT_HOVER_POPUP_MAX_WIDTH_PX: f32 = 360.0;

/// Semantic target that triggered a hover popup.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HoverPopupTarget {
    /// A hyperlink span inside a text-bearing block.
    Link {
        block_id: BlockId,
        range: Range<usize>,
        target: LinkTarget,
    },
    /// An inline footnote reference chip.
    FootnoteRef {
        block_id: BlockId,
        object_id: InlineObjectId,
        anchor_id: crate::model::anchors::AnchorId,
        number: u32,
        preview: String,
    },
    /// An end-of-document footnote body container.
    FootnoteBody {
        block_id: BlockId,
        anchor_id: crate::model::anchors::AnchorId,
    },
}

impl HoverPopupTarget {
    /// Resolves the document geometry anchor for this hover target.
    pub fn anchor(&self) -> OverlayAnchor {
        match self {
            Self::Link {
                block_id, range, ..
            } => OverlayAnchor::TextRange {
                block_id: *block_id,
                range: range.clone(),
            },
            Self::FootnoteRef {
                block_id,
                object_id,
                ..
            } => OverlayAnchor::InlineObject {
                block_id: *block_id,
                object_id: *object_id,
            },
            Self::FootnoteBody { block_id, .. } => OverlayAnchor::Block {
                block_id: *block_id,
            },
        }
    }
}

/// Configuration for built-in hover popups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HoverPopupConfig {
    /// Whether built-in hover popups are enabled.
    pub enabled: bool,
    /// Delay before showing a hover popup after the pointer rests on a target.
    pub show_delay: Duration,
}

impl Default for HoverPopupConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            show_delay: DEFAULT_HOVER_POPUP_DELAY,
        }
    }
}

impl HoverPopupConfig {
    /// Enables or disables built-in hover popups.
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Sets the delay before showing a hover popup.
    pub const fn with_show_delay(mut self, show_delay: Duration) -> Self {
        self.show_delay = show_delay;
        self
    }
}

/// Read-only context supplied to a custom [`HoverPopupRenderer`].
pub struct HoverPopupContext<'render> {
    pub(crate) target: &'render HoverPopupTarget,
    pub(crate) view: Entity<RichDocumentView>,
    pub(crate) anchor_bounds: Bounds<Pixels>,
    pub(crate) viewport_bounds: Bounds<Pixels>,
    pub(crate) theme: &'render RichTheme,
    pub(crate) zoom: f32,
}

impl<'render> HoverPopupContext<'render> {
    /// Borrows the hovered semantic target.
    pub const fn target(&self) -> &'render HoverPopupTarget {
        self.target
    }

    /// Borrows the owning [`RichDocumentView`] entity handle.
    pub const fn view(&self) -> &Entity<RichDocumentView> {
        &self.view
    }

    /// Returns the window-space bounds of the hovered anchor.
    pub const fn anchor_bounds(&self) -> Bounds<Pixels> {
        self.anchor_bounds
    }

    /// Returns the window-space bounds of the document viewport.
    pub const fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.viewport_bounds
    }

    /// Borrows the active [`RichTheme`].
    pub const fn theme(&self) -> &'render RichTheme {
        self.theme
    }

    /// Returns the current document zoom factor.
    pub const fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Dismisses the active hover popup.
    pub fn dismiss(&self, cx: &mut App) {
        self.view.update(cx, |view, cx| {
            view.dismiss_hover_popup(cx);
        });
    }
}

/// Optional host callback overriding hover popup rendering for one or more [`HoverPopupTarget`]s.
///
/// Returning `Some(element)` renders the custom popup; returning `None` falls back to the
/// built-in renderer for that target.
pub type HoverPopupRenderer =
    Rc<dyn Fn(&HoverPopupContext<'_>, &mut Window, &mut App) -> Option<AnyElement>>;

pub(crate) struct HoverPopupState {
    pub(crate) config: HoverPopupConfig,
    pub(crate) renderer: Option<HoverPopupRenderer>,
    pub(crate) link_edit_handler: Option<LinkEditHandler>,
    pub(crate) image_edit_handler: Option<ImageEditHandler>,
    pending_target: Option<HoverPopupTarget>,
    active_target: Option<HoverPopupTarget>,
    generation: u64,
    _delay_task: Task<()>,
}

impl Default for HoverPopupState {
    fn default() -> Self {
        Self {
            config: HoverPopupConfig::default(),
            renderer: None,
            link_edit_handler: None,
            image_edit_handler: None,
            pending_target: None,
            active_target: None,
            generation: 0,
            _delay_task: Task::ready(()),
        }
    }
}

impl HoverPopupState {
    pub(crate) fn clear_state(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self._delay_task = Task::ready(());
        self.pending_target = None;
        self.active_target = None;
    }
}

impl RichDocumentView {
    /// Registers a host callback invoked when the user clicks Edit on a link popup.
    pub fn set_link_edit_handler(&mut self, handler: Option<LinkEditHandler>) {
        self.hover_popup.link_edit_handler = handler;
    }

    /// Registers a host callback invoked when the user clicks Edit on a selected image bar.
    pub fn set_image_edit_handler(&mut self, handler: Option<ImageEditHandler>) {
        self.hover_popup.image_edit_handler = handler;
    }

    /// Shows the compact icon action bar above a selected inline image.
    pub(crate) fn show_image_action_bar(
        &mut self,
        block_id: BlockId,
        object_id: InlineObjectId,
        cx: &mut Context<Self>,
    ) {
        if !self.policy.editing.enabled {
            return;
        }
        let has_edit_handler = self.hover_popup.image_edit_handler.is_some();
        let spec = OverlaySpec::new(
            IMAGE_ACTION_BAR_OVERLAY_ID,
            OverlayAnchor::InlineObject {
                block_id,
                object_id,
            },
            move |overlay: &OverlayRenderContext<'_>, _window: &mut Window, _cx: &mut App| {
                build_image_action_bar(
                    block_id,
                    object_id,
                    has_edit_handler,
                    overlay.view.clone(),
                    overlay.theme,
                )
            },
        )
        .with_placement(
            OverlayPlacement::above_center()
                .with_gap_px(6.0)
                .with_offscreen(OverlayOffscreenBehavior::Dismiss),
        )
        .with_z_layer(OverlayZLayer::Interactive)
        .with_dismiss_policy(OverlayDismissPolicy {
            on_outside_click: true,
            on_blur: true,
            on_scroll: true,
            on_selection_change: false,
            on_document_edit: true,
            hover_bridge: false,
        });
        self.set_overlay(spec, cx);
    }

    /// Dismisses the selected image action bar if visible.
    pub(crate) fn dismiss_image_action_bar(&mut self, cx: &mut Context<Self>) {
        if self
            .overlays
            .remove(&OverlayId::from(IMAGE_ACTION_BAR_OVERLAY_ID))
        {
            cx.notify();
        }
    }

    /// Shows the compact delete action pill above a clicked horizontal rule leaf block.
    pub(crate) fn show_horizontal_rule_action(
        &mut self,
        block_id: BlockId,
        cx: &mut Context<Self>,
    ) {
        if !self.policy.editing.enabled {
            return;
        }
        let spec = OverlaySpec::new(
            HORIZONTAL_RULE_ACTION_OVERLAY_ID,
            OverlayAnchor::Block { block_id },
            move |overlay: &OverlayRenderContext<'_>, _window: &mut Window, _cx: &mut App| {
                build_horizontal_rule_action_pill(block_id, overlay.view.clone(), overlay.theme)
            },
        )
        .with_placement(OverlayPlacement {
            preferred_side: OverlaySide::Above,
            align: OverlayAlign::End,
            gap_px: 4.0,
            offscreen: OverlayOffscreenBehavior::Dismiss,
            ..OverlayPlacement::below_start()
        })
        .with_z_layer(OverlayZLayer::Interactive)
        .with_dismiss_policy(OverlayDismissPolicy {
            on_outside_click: true,
            on_blur: true,
            on_scroll: true,
            on_selection_change: false,
            on_document_edit: true,
            hover_bridge: false,
        });
        self.set_overlay(spec, cx);
    }

    /// Returns the currently displayed hover popup target, if any.
    pub fn active_hover_popup(&self) -> Option<&HoverPopupTarget> {
        self.hover_popup.active_target.as_ref()
    }

    /// Dismisses any active or pending hover popup.
    pub fn dismiss_hover_popup(&mut self, cx: &mut Context<Self>) {
        self.hover_popup.clear_state();
        let id = OverlayId::from(HOVER_POPUP_OVERLAY_ID);
        if self.overlays.remove(&id) {
            cx.notify();
        }
    }

    pub(super) fn configure_hover_popup(
        &mut self,
        config: Option<HoverPopupConfig>,
        renderer: Option<Option<HoverPopupRenderer>>,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut changed = false;
        if let Some(config) = config
            && config != self.hover_popup.config
        {
            self.hover_popup.config = config;
            changed = true;
            if !config.enabled {
                self.dismiss_hover_popup(cx);
            }
        }
        if let Some(renderer) = renderer {
            let had_renderer = self.hover_popup.renderer.is_some();
            let has_renderer = renderer.is_some();
            self.hover_popup.renderer = renderer;
            if had_renderer || has_renderer {
                changed = true;
                if let Some(active) = self.hover_popup.active_target.clone() {
                    self.show_hover_popup(active, cx);
                }
            }
        }
        changed
    }

    pub(super) fn resolve_hover_popup_target(
        &self,
        hit: Option<&HitTarget>,
    ) -> Option<HoverPopupTarget> {
        let hit = hit?;
        match &hit.kind {
            HitTargetKind::Link { block_id, url } => {
                let offset = hit.pos.as_ref()?.offset;
                let inline = self.document.find_block(*block_id)?.kind.inline_content()?;
                let (range, target) = inline.link_range_at(offset, Some(url.as_str()))?;
                Some(HoverPopupTarget::Link {
                    block_id: *block_id,
                    range,
                    target: target.clone(),
                })
            }
            _ => {
                let pos = hit.pos.as_ref()?;
                if let Some(block_id) = pos.leaf_block_id()
                    && let Some(inline) = self
                        .document
                        .find_block(block_id)
                        .and_then(|block| block.kind.inline_content())
                    && let Some(entry) = inline.objects.iter().find(|entry| {
                        entry.byte_offset == pos.offset
                            || entry.byte_offset + crate::model::inline::OBJECT_REPLACEMENT_UTF8_LEN
                                == pos.offset
                    })
                    && let Some(anchor_id) =
                        crate::model::anchors::footnote_reference_id(&entry.object)
                {
                    let number = self
                        .document
                        .anchors
                        .footnotes()
                        .position(|note| note.id == anchor_id)
                        .map(|index| (index + 1) as u32)
                        .unwrap_or(1);
                    let preview = self
                        .document
                        .anchors
                        .footnote(anchor_id)
                        .and_then(|note| self.document.find_block(note.block_id))
                        .and_then(|block| block.kind.children())
                        .map(|children| {
                            children
                                .iter()
                                .filter_map(|child| {
                                    child
                                        .kind
                                        .inline_content()
                                        .map(|content| content.text.trim())
                                })
                                .filter(|text| !text.is_empty())
                                .collect::<Vec<_>>()
                                .join(" ")
                        })
                        .unwrap_or_default();
                    return Some(HoverPopupTarget::FootnoteRef {
                        block_id,
                        object_id: entry.id,
                        anchor_id,
                        number,
                        preview,
                    });
                }
                let top_id = pos.top_level_block_id()?;
                let note = self
                    .document
                    .anchors
                    .footnotes()
                    .find(|note| note.block_id == top_id)?;
                Some(HoverPopupTarget::FootnoteBody {
                    block_id: top_id,
                    anchor_id: note.id,
                })
            }
        }
    }

    fn hover_popup_suppressed(&self) -> bool {
        !self.hover_popup.config.enabled
            || self.dragging
            || self.canvas_drag.is_some()
            || self.image_resize_drag.is_some()
            || self.table_column_drag.is_some()
            || self.completion.active_session.is_some()
            || self.active_chip_popover.is_some()
    }

    pub(super) fn update_hover_popup(
        &mut self,
        next_target: Option<HoverPopupTarget>,
        cx: &mut Context<Self>,
    ) {
        if self.hover_popup_suppressed() {
            self.dismiss_hover_popup(cx);
            return;
        }
        let Some(target) = next_target else {
            self.dismiss_hover_popup(cx);
            return;
        };

        let overlay_id = OverlayId::from(HOVER_POPUP_OVERLAY_ID);
        if self.hover_popup.active_target.as_ref() == Some(&target)
            && self.overlays.contains(&overlay_id)
        {
            return;
        }
        if self.hover_popup.pending_target.as_ref() == Some(&target) {
            return;
        }

        // Switching to a different hover target dismisses the previous popup first.
        if self.hover_popup.active_target.take().is_some() && self.overlays.remove(&overlay_id) {
            cx.notify();
        }

        self.hover_popup.generation = self.hover_popup.generation.wrapping_add(1);
        let expected_generation = self.hover_popup.generation;
        self.hover_popup.pending_target = Some(target.clone());

        let delay = self.hover_popup.config.show_delay;
        if delay.is_zero() {
            self.hover_popup.pending_target = None;
            self.hover_popup._delay_task = Task::ready(());
            self.show_hover_popup(target, cx);
            return;
        }

        self.hover_popup._delay_task = cx.spawn(async move |weak_view, cx| {
            cx.background_executor().timer(delay).await;
            if weak_view
                .update(cx, |view, cx| {
                    if view.hover_popup.generation != expected_generation {
                        return;
                    }
                    if let Some(target) = view.hover_popup.pending_target.take() {
                        view.show_hover_popup(target, cx);
                    }
                })
                .is_err()
            {
                // View dropped before hover popup delay elapsed.
            }
        });
    }

    pub(super) fn show_hover_popup(&mut self, target: HoverPopupTarget, cx: &mut Context<Self>) {
        if self.hover_popup_suppressed() {
            self.dismiss_hover_popup(cx);
            return;
        }
        self.hover_popup.active_target = Some(target.clone());
        let anchor = target.anchor();
        let custom_renderer = self.hover_popup.renderer.clone();
        let editing_enabled = self.policy.editing.enabled;
        let has_link_edit_handler = self.hover_popup.link_edit_handler.is_some();
        let spec = OverlaySpec::new(
            HOVER_POPUP_OVERLAY_ID,
            anchor,
            move |overlay_context: &OverlayRenderContext<'_>, window: &mut Window, cx: &mut App| {
                let context = HoverPopupContext {
                    target: &target,
                    view: overlay_context.view.clone(),
                    anchor_bounds: overlay_context.anchor_bounds,
                    viewport_bounds: overlay_context.viewport_bounds,
                    theme: overlay_context.theme,
                    zoom: overlay_context.zoom,
                };
                if let Some(renderer) = custom_renderer.as_ref()
                    && let Some(element) = renderer(&context, window, cx)
                {
                    return element;
                }
                build_default_hover_popup(&context, editing_enabled, has_link_edit_handler)
            },
        )
        .with_placement(
            OverlayPlacement::below_start().with_offscreen(OverlayOffscreenBehavior::Dismiss),
        )
        .with_z_layer(OverlayZLayer::Passive)
        .with_dismiss_policy(OverlayDismissPolicy {
            on_outside_click: true,
            on_blur: true,
            on_scroll: true,
            on_selection_change: false,
            on_document_edit: true,
            hover_bridge: true,
        });
        self.set_overlay(spec, cx);
    }
}
