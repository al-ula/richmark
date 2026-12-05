//! Shared full-viewport zoom and drag/grab popup overlay for diagrams and images.

use crate::gpui::overlay::{
    OverlayAnchor, OverlayDismissPolicy, OverlayId, OverlayKeyAction, OverlayKeyResult,
    OverlayPlacement, OverlayRenderContext, OverlaySpec, OverlayZLayer,
};
use crate::gpui::theme::RichTheme;
use crate::gpui::view::RichDocumentView;
use crate::layout::geometry::pt_to_px;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Bounds, Corners, CursorStyle, FontWeight, Hsla, InteractiveElement,
    IntoElement, MouseButton, MouseMoveEvent, ParentElement, Pixels, RenderImage, ScrollDelta,
    ScrollEvent, SharedString, Styled, Window, canvas, div, px,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

/// Built-in overlay identifier for the full-viewport diagram and image zoom viewer.
pub const MEDIA_ZOOM_OVERLAY_ID: &str = "gpui_rich.media_zoom_overlay";

pub(crate) const ZOOM_STOPS: &[f32] = &[0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];
pub(crate) const MIN_ZOOM_SCALE: f32 = 0.25;
pub(crate) const MAX_ZOOM_SCALE: f32 = 4.0;
pub(crate) const MAX_FIT_SCALE: f32 = 1.25;
const MODAL_INSET_PX: f32 = 24.0;
const MODAL_HEADER_HEIGHT_PX: f32 = 38.0;
const STAGE_FIT_PADDING_PX: f32 = 32.0;
const TOOLBAR_CLEARANCE_PX: f32 = 52.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum ZoomOverlayMode {
    #[default]
    Fit,
    Scale(f32),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ZoomPanDrag {
    pub(crate) start_x: f32,
    pub(crate) start_y: f32,
    pub(crate) start_pan_x: f32,
    pub(crate) start_pan_y: f32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ZoomOverlayState {
    pub(crate) mode: ZoomOverlayMode,
    pub(crate) pan_x: f32,
    pub(crate) pan_y: f32,
    pub(crate) drag: Option<ZoomPanDrag>,
}

impl ZoomOverlayState {
    pub(crate) fn compute_fit_scale(
        intrinsic_w: f32,
        intrinsic_h: f32,
        stage_w: f32,
        stage_h: f32,
    ) -> f32 {
        let safe_w = intrinsic_w.max(1.0);
        let safe_h = intrinsic_h.max(1.0);
        let avail_w = (stage_w - STAGE_FIT_PADDING_PX * 2.0).max(48.0);
        let avail_h = (stage_h - STAGE_FIT_PADDING_PX * 2.0 - TOOLBAR_CLEARANCE_PX).max(48.0);
        (avail_w / safe_w)
            .min(avail_h / safe_h)
            .min(MAX_FIT_SCALE)
            .clamp(MIN_ZOOM_SCALE, MAX_ZOOM_SCALE)
    }

    pub(crate) fn effective_scale(
        &self,
        intrinsic_w: f32,
        intrinsic_h: f32,
        stage_w: f32,
        stage_h: f32,
    ) -> f32 {
        match self.mode {
            ZoomOverlayMode::Fit => {
                Self::compute_fit_scale(intrinsic_w, intrinsic_h, stage_w, stage_h)
            }
            ZoomOverlayMode::Scale(scale) => scale.clamp(MIN_ZOOM_SCALE, MAX_ZOOM_SCALE),
        }
    }

    pub(crate) fn step_zoom(&mut self, direction: i8, current_effective: f32) {
        let next = if direction > 0 {
            ZOOM_STOPS
                .iter()
                .copied()
                .find(|stop| *stop > current_effective + 0.01)
                .unwrap_or(MAX_ZOOM_SCALE)
        } else {
            ZOOM_STOPS
                .iter()
                .rev()
                .copied()
                .find(|stop| *stop < current_effective - 0.01)
                .unwrap_or(MIN_ZOOM_SCALE)
        };
        self.mode = ZoomOverlayMode::Scale(next);
    }

    pub(crate) fn zoom_around(
        &mut self,
        next_scale: f32,
        prev_scale: f32,
        pointer_from_center_x: f32,
        pointer_from_center_y: f32,
    ) {
        let clamped = next_scale.clamp(MIN_ZOOM_SCALE, MAX_ZOOM_SCALE);
        let ratio = clamped / prev_scale.max(0.01);
        self.pan_x = pointer_from_center_x - (pointer_from_center_x - self.pan_x) * ratio;
        self.pan_y = pointer_from_center_y - (pointer_from_center_y - self.pan_y) * ratio;
        self.mode = ZoomOverlayMode::Scale(clamped);
    }

    pub(crate) fn reset_to_fit(&mut self) {
        self.mode = ZoomOverlayMode::Fit;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.drag = None;
    }

    pub(crate) fn toggle_fit_or_actual(&mut self) {
        match self.mode {
            ZoomOverlayMode::Scale(scale) if (scale - 1.0).abs() < 0.01 => self.reset_to_fit(),
            _ => {
                self.mode = ZoomOverlayMode::Scale(1.0);
                self.pan_x = 0.0;
                self.pan_y = 0.0;
            }
        }
    }
}

/// Computes stage `(width, height)` inside the modal card from the overlay viewport bounds.
pub(crate) fn overlay_stage_size(viewport_bounds: Bounds<Pixels>) -> (f32, f32) {
    let viewport_w: f32 = viewport_bounds.size.width.into();
    let viewport_h: f32 = viewport_bounds.size.height.into();
    let inset = MODAL_INSET_PX.min((viewport_w * 0.08).max(4.0));
    let stage_w = (viewport_w - inset * 2.0 - 2.0).max(64.0);
    let stage_h = (viewport_h - inset * 2.0 - MODAL_HEADER_HEIGHT_PX - 2.0).max(64.0);
    (stage_w, stage_h)
}

/// Builds the compact autohide bottom-right "Zoom" button shown on hovered diagrams and images.
pub(crate) fn build_zoom_trigger_button(
    id: (&'static str, u64),
    zoom: f32,
    theme: &RichTheme,
    on_open: impl Fn(&mut Window, &mut App) + 'static,
) -> gpui_kit::AnyElement {
    let hover_bg = theme.ui.control_hover_background;
    let hover_fg = theme.canvas.text;
    div()
        .id(id)
        .h(px(pt_to_px(18.0, zoom).max(20.0)))
        .px(px(pt_to_px(7.0, zoom).max(7.0)))
        .rounded(px(pt_to_px(theme.ui.control_radius, zoom).max(4.0)))
        .border_1()
        .border_color(theme.ui.popover_border)
        .bg(theme.ui.popover_background.alpha(0.94))
        .shadow(theme.ui.popover_shadow.clone())
        .flex()
        .items_center()
        .justify_center()
        .font_family(theme.ui.font_family.clone())
        .text_size(px(pt_to_px(8.5, zoom).max(10.0)))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.ui.control_foreground)
        .cursor_pointer()
        .hover(move |style| style.bg(hover_bg).text_color(hover_fg))
        .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
            on_open(window, cx);
            cx.stop_propagation();
        })
        .child("Zoom")
        .into_any_element()
}

/// Registers a full-viewport modal zoom overlay on `view` using `MEDIA_ZOOM_OVERLAY_ID`.
pub(crate) fn register_media_zoom_overlay(
    view: &mut RichDocumentView,
    render: impl Fn(&OverlayRenderContext<'_>, &mut Window, &mut App) -> AnyElement + 'static,
    on_dismiss: Rc<dyn Fn()>,
    cx: &mut gpui_kit::Context<RichDocumentView>,
) {
    let dismiss_on_key = Rc::clone(&on_dismiss);
    let spec = OverlaySpec::new(MEDIA_ZOOM_OVERLAY_ID, OverlayAnchor::Viewport, render)
        .with_z_layer(OverlayZLayer::Modal)
        .with_placement(OverlayPlacement::default().with_clamp_to_window(true))
        .with_dismiss_policy(OverlayDismissPolicy::manual())
        .with_key_handler(move |action, view, _window, cx| match action {
            OverlayKeyAction::Escape => {
                dismiss_on_key();
                view.remove_overlay(&OverlayId::new(MEDIA_ZOOM_OVERLAY_ID), cx);
                OverlayKeyResult::Handled
            }
            _ => OverlayKeyResult::PassThrough,
        });
    view.set_overlay(spec, cx);
}

pub(crate) type OverlayCloseCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub(crate) type OverlayNotifyCallback = Rc<dyn Fn(&mut App)>;

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_zoom_overlay_element(
    title: SharedString,
    caption: Option<SharedString>,
    intrinsic_size: (f32, f32),
    image: Option<Arc<RenderImage>>,
    viewport_bounds: Bounds<Pixels>,
    theme: &RichTheme,
    state: Rc<RefCell<ZoomOverlayState>>,
    on_close: OverlayCloseCallback,
    on_notify: OverlayNotifyCallback,
) -> AnyElement {
    let viewport_w: f32 = viewport_bounds.size.width.into();
    let viewport_origin_x: f32 = viewport_bounds.origin.x.into();
    let viewport_origin_y: f32 = viewport_bounds.origin.y.into();
    let inset = MODAL_INSET_PX.min((viewport_w * 0.08).max(4.0));
    let (stage_w, stage_h) = overlay_stage_size(viewport_bounds);
    let stage_origin_x = viewport_origin_x + inset + 1.0;
    let stage_origin_y = viewport_origin_y + inset + MODAL_HEADER_HEIGHT_PX + 1.0;

    let (intrinsic_w, intrinsic_h) = (intrinsic_size.0.max(1.0), intrinsic_size.1.max(1.0));
    let (effective_scale, pan_x, pan_y, is_dragging) = {
        let current = state.borrow();
        let scale = current.effective_scale(intrinsic_w, intrinsic_h, stage_w, stage_h);
        (scale, current.pan_x, current.pan_y, current.drag.is_some())
    };
    let display_w = (intrinsic_w * effective_scale).max(16.0);
    let display_h = (intrinsic_h * effective_scale).max(16.0);
    let img_left = (stage_w - display_w) * 0.5 + pan_x;
    let img_top = (stage_h - display_h) * 0.5 + pan_y;

    let pct_label = format!("{}%", (effective_scale * 100.0).round() as i32);
    let can_zoom_out = effective_scale > MIN_ZOOM_SCALE + 0.005;
    let can_zoom_in = effective_scale < MAX_ZOOM_SCALE - 0.005;

    let scrim = Hsla::black().alpha(if theme.is_dark() { 0.62 } else { 0.42 });
    let stage_bg = if theme.canvas.surface_background.a > 0.0 {
        theme.canvas.surface_background.alpha(0.55)
    } else {
        theme.ui.card_background
    };

    let close_backdrop = Rc::clone(&on_close);
    let close_button_cb = Rc::clone(&on_close);

    // Zoom toolbar callbacks
    let out_state = Rc::clone(&state);
    let out_notify = Rc::clone(&on_notify);
    let reset_state = Rc::clone(&state);
    let reset_notify = Rc::clone(&on_notify);
    let in_state = Rc::clone(&state);
    let in_notify = Rc::clone(&on_notify);
    let fit_state = Rc::clone(&state);
    let fit_notify = Rc::clone(&on_notify);

    // Stage drag & scroll callbacks
    let drag_down_state = Rc::clone(&state);
    let drag_down_notify = Rc::clone(&on_notify);
    let drag_move_state = Rc::clone(&state);
    let drag_move_notify = Rc::clone(&on_notify);
    let drag_up_state = Rc::clone(&state);
    let drag_up_notify = Rc::clone(&on_notify);
    let drag_up_out_state = Rc::clone(&state);
    let drag_up_out_notify = Rc::clone(&on_notify);
    let scroll_state = Rc::clone(&state);
    let scroll_notify = Rc::clone(&on_notify);

    let hover_bg = theme.ui.control_hover_background;
    let fg = theme.ui.control_foreground;
    let fg_hover = theme.canvas.text;
    let radius = theme.ui.control_radius;

    let tool_button = |id: &'static str, enabled: bool, min_w: f32| {
        div()
            .id(id)
            .h(px(26.0))
            .min_w(px(min_w))
            .px(px(7.0))
            .rounded(px(radius))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(12.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if enabled { fg } else { fg.alpha(0.38) })
            .when(enabled, |btn| {
                btn.cursor_pointer()
                    .hover(move |style| style.bg(hover_bg).text_color(fg_hover))
            })
    };

    let toolbar = div()
        .on_mouse_down(MouseButton::Left, |_, _window, cx| cx.stop_propagation())
        .p(px(3.0))
        .rounded(px(radius + 2.0))
        .border_1()
        .border_color(theme.ui.popover_border)
        .bg(theme.ui.popover_background.alpha(0.95))
        .shadow(theme.ui.popover_shadow.clone())
        .flex()
        .items_center()
        .gap(px(2.0))
        .child(
            tool_button("media-zoom-out", can_zoom_out, 26.0)
                .when(can_zoom_out, |btn| {
                    btn.on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                        out_state.borrow_mut().step_zoom(-1, effective_scale);
                        out_notify(cx);
                        cx.stop_propagation();
                    })
                })
                .child("−"),
        )
        .child(
            tool_button("media-zoom-readout", true, 48.0)
                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                    reset_state.borrow_mut().toggle_fit_or_actual();
                    reset_notify(cx);
                    cx.stop_propagation();
                })
                .child(pct_label),
        )
        .child(
            tool_button("media-zoom-in", can_zoom_in, 26.0)
                .when(can_zoom_in, |btn| {
                    btn.on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                        in_state.borrow_mut().step_zoom(1, effective_scale);
                        in_notify(cx);
                        cx.stop_propagation();
                    })
                })
                .child("+"),
        )
        .child(
            div()
                .w(px(1.0))
                .h(px(14.0))
                .mx(px(2.0))
                .bg(theme.ui.separator),
        )
        .child(
            tool_button("media-zoom-fit", true, 32.0)
                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                    fit_state.borrow_mut().reset_to_fit();
                    fit_notify(cx);
                    cx.stop_propagation();
                })
                .child("Fit"),
        );

    let stage_content = if let Some(render_image) = image {
        canvas(
            |_bounds, _window, _cx| (),
            move |bounds, (), window, _cx| {
                if let Err(error) = window.paint_image(
                    bounds,
                    bounds,
                    Corners::all(px(0.0)),
                    Arc::clone(&render_image),
                    0,
                    false,
                ) {
                    eprintln!("rich-gpui: failed to paint zoom overlay image: {error}");
                }
            },
        )
        .absolute()
        .left(px(img_left))
        .top(px(img_top))
        .w(px(display_w))
        .h(px(display_h))
        .into_any_element()
    } else {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(12.0))
            .text_color(theme.canvas.muted_text)
            .child("Rendering…")
            .into_any_element()
    };

    let stage = div()
        .id("media-zoom-overlay-stage")
        .relative()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .overflow_hidden()
        .bg(stage_bg)
        .cursor(if is_dragging {
            CursorStyle::ClosedHand
        } else {
            CursorStyle::OpenHand
        })
        .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
            let mut st = drag_down_state.borrow_mut();
            if event.click_count >= 2 {
                st.reset_to_fit();
            } else {
                let start_x: f32 = event.position.x.into();
                let start_y: f32 = event.position.y.into();
                st.drag = Some(ZoomPanDrag {
                    start_x,
                    start_y,
                    start_pan_x: st.pan_x,
                    start_pan_y: st.pan_y,
                });
            }
            drop(st);
            drag_down_notify(cx);
            cx.stop_propagation();
        })
        .on_mouse_move(move |event: &MouseMoveEvent, _window, cx| {
            let mut st = drag_move_state.borrow_mut();
            let Some(drag) = st.drag else {
                return;
            };
            if event.pressed_button != Some(MouseButton::Left) {
                st.drag = None;
                drop(st);
                drag_move_notify(cx);
                return;
            }
            let current_x: f32 = event.position.x.into();
            let current_y: f32 = event.position.y.into();
            st.pan_x = drag.start_pan_x + (current_x - drag.start_x);
            st.pan_y = drag.start_pan_y + (current_y - drag.start_y);
            drop(st);
            drag_move_notify(cx);
        })
        .on_mouse_up(MouseButton::Left, move |_event, _window, cx| {
            let mut st = drag_up_state.borrow_mut();
            if st.drag.take().is_some() {
                drop(st);
                drag_up_notify(cx);
            }
        })
        .on_mouse_up_out(MouseButton::Left, move |_event, _window, cx| {
            let mut st = drag_up_out_state.borrow_mut();
            if st.drag.take().is_some() {
                drop(st);
                drag_up_out_notify(cx);
            }
        })
        .on_scroll(move |event: &ScrollEvent, _window, cx| {
            let delta_y: f32 = match event.delta {
                ScrollDelta::Pixels(pixels) => pixels.y.into(),
                ScrollDelta::Lines(lines) => lines.y * 36.0,
            };
            if delta_y.abs() < 0.01 {
                cx.stop_propagation();
                return;
            }
            let mut st = scroll_state.borrow_mut();
            let prev_scale = st.effective_scale(intrinsic_w, intrinsic_h, stage_w, stage_h);
            // Positive scroll delta_y zooms in on natural scroll up / wheel up.
            let factor = if delta_y > 0.0 { 1.12 } else { 1.0 / 1.12 };
            let next_scale = prev_scale * factor;
            let px_x: f32 = event.position.x.into();
            let px_y: f32 = event.position.y.into();
            let from_center_x = px_x - (stage_origin_x + stage_w * 0.5);
            let from_center_y = px_y - (stage_origin_y + stage_h * 0.5);
            st.zoom_around(next_scale, prev_scale, from_center_x, from_center_y);
            drop(st);
            scroll_notify(cx);
            cx.stop_propagation();
        })
        .child(stage_content)
        .child(
            div()
                .absolute()
                .left(px(0.0))
                .right(px(0.0))
                .bottom(px(12.0))
                .flex()
                .justify_center()
                .child(toolbar),
        );

    let header = div()
        .h(px(MODAL_HEADER_HEIGHT_PX))
        .w_full()
        .flex_none()
        .px(px(12.0))
        .border_b_1()
        .border_color(theme.ui.separator)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .min_w(px(0.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.canvas.text)
                        .child(title),
                )
                .when_some(caption, |row, text| {
                    row.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme.canvas.muted_text)
                            .child(text),
                    )
                }),
        )
        .child(
            div()
                .id("media-zoom-close")
                .w(px(26.0))
                .h(px(26.0))
                .rounded(px(radius))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(15.0))
                .text_color(fg)
                .cursor_pointer()
                .hover(move |style| style.bg(hover_bg).text_color(fg_hover))
                .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                    close_button_cb(window, cx);
                    cx.stop_propagation();
                })
                .child("×"),
        );

    let modal = div()
        .size_full()
        .rounded(px(theme.ui.popover_radius))
        .border_1()
        .border_color(theme.ui.popover_border)
        .bg(theme.ui.popover_background)
        .shadow(theme.ui.popover_shadow.clone())
        .overflow_hidden()
        .flex()
        .flex_col()
        .font_family(theme.ui.font_family.clone())
        .on_mouse_down(MouseButton::Left, |_, _window, cx| cx.stop_propagation())
        .child(header)
        .child(stage);

    div()
        .id("media-zoom-overlay-backdrop")
        .size_full()
        .p(px(inset))
        .bg(scrim)
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
            close_backdrop(window, cx);
            cx.stop_propagation();
        })
        .child(modal)
        .into_any_element()
}
