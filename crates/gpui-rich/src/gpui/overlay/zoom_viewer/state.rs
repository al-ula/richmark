//! Pure state and viewport zoom/pan math for the media zoom overlay.

pub(crate) const ZOOM_STOPS: &[f32] = &[0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];
pub(crate) const MIN_ZOOM_SCALE: f32 = 0.25;
pub(crate) const MAX_ZOOM_SCALE: f32 = 4.0;
pub(crate) const MAX_FIT_SCALE: f32 = 1.25;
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
    pub(crate) last_effective_scale: f32,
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

    pub(crate) fn zoom_by_factor_at(
        &mut self,
        factor: f32,
        intrinsic: (f32, f32),
        stage_origin: (f32, f32),
        stage_size: (f32, f32),
        pointer: (f32, f32),
    ) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let prev_scale = self.effective_scale(intrinsic.0, intrinsic.1, stage_size.0, stage_size.1);
        let from_center_x = pointer.0 - (stage_origin.0 + stage_size.0 * 0.5);
        let from_center_y = pointer.1 - (stage_origin.1 + stage_size.1 * 0.5);
        self.zoom_around(
            prev_scale * factor,
            prev_scale,
            from_center_x,
            from_center_y,
        );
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
