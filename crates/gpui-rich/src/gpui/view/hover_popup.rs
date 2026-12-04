//! Extensible passive hover popup controller and default link preview UI.

use super::*;
use crate::gpui::overlay::{
    HOVER_POPUP_OVERLAY_ID, OverlayAnchor, OverlayDismissPolicy, OverlayOffscreenBehavior,
    OverlayPlacement, OverlayRenderContext, OverlayZLayer,
};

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
            _ => None,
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
                build_default_hover_popup(&context)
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
            hover_bridge: false,
        });
        self.set_overlay(spec, cx);
    }
}

fn build_default_hover_popup(context: &HoverPopupContext<'_>) -> AnyElement {
    let theme = context.theme;
    let viewport_width = f32::from(context.viewport_bounds.size.width);
    let max_width = (viewport_width - 16.0).clamp(1.0, DEFAULT_HOVER_POPUP_MAX_WIDTH_PX);
    let pad_x = (theme.ui.spacing_sm * 1.1).max(6.0);
    let pad_y = (theme.ui.spacing_xs * 1.25).max(4.0);

    match context.target {
        HoverPopupTarget::Link { target, .. } => {
            let title = target
                .title
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty());

            let container = div()
                .id("rich-hover-popup-link")
                .max_w(px(max_width))
                .px(px(pad_x))
                .py(px(pad_y))
                .font_family(theme.ui.font_family.clone())
                .rounded(px(theme.ui.popover_radius))
                .bg(theme.ui.popover_background)
                .border_1()
                .border_color(theme.ui.popover_border)
                .shadow(theme.ui.popover_shadow.clone())
                .flex()
                .flex_col()
                .gap(px((theme.ui.spacing_xs * 0.5).max(2.0)));

            if let Some(title) = title {
                container
                    .child(
                        div()
                            .w_full()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(px(theme.ui.text_sm))
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(theme.canvas.text)
                            .child(title.to_string()),
                    )
                    .child(
                        div()
                            .w_full()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(px(theme.ui.text_xs))
                            .text_color(theme.canvas.muted_text)
                            .child(target.href.clone()),
                    )
                    .into_any_element()
            } else {
                container
                    .child(
                        div()
                            .w_full()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(px(theme.ui.text_xs))
                            .text_color(theme.canvas.text)
                            .child(target.href.clone()),
                    )
                    .into_any_element()
            }
        }
    }
}
