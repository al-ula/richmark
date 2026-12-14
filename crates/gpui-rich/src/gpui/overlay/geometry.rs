//! Overlay placement, viewport visibility, and hover-bridge geometry helpers.

use super::{OverlayAlign, OverlayPlacement, OverlaySide};
use crate::layout::geometry::{Point, Rect, Size};

/// Returns true when `anchor` intersects `viewport`.
pub fn is_anchor_visible_in_viewport(anchor: Rect, viewport: Rect) -> bool {
    anchor.right() >= viewport.x
        && anchor.x <= viewport.right()
        && anchor.bottom() >= viewport.y
        && anchor.y <= viewport.bottom()
}

/// Computes the clamped window-space origin for an overlay, applying axis-agnostic alignment,
/// auto-flip, and edge padding.
pub fn resolve_overlay_origin(
    anchor: Rect,
    overlay_size: Size,
    clamp_bounds: Rect,
    placement: OverlayPlacement,
) -> Point {
    let padding = placement.edge_padding_px.max(0.0);
    let gap = placement.gap_px.max(0.0);
    let vertical = matches!(
        placement.preferred_side,
        OverlaySide::Above | OverlaySide::Below
    );
    let (along, across, overlay_along, overlay_across, clamp_along, clamp_across) = if vertical {
        (
            (anchor.x, anchor.right()),
            (anchor.y, anchor.bottom()),
            overlay_size.width,
            overlay_size.height,
            (clamp_bounds.x, clamp_bounds.right()),
            (clamp_bounds.y, clamp_bounds.bottom()),
        )
    } else {
        (
            (anchor.y, anchor.bottom()),
            (anchor.x, anchor.right()),
            overlay_size.height,
            overlay_size.width,
            (clamp_bounds.y, clamp_bounds.bottom()),
            (clamp_bounds.x, clamp_bounds.right()),
        )
    };
    let clamp_range = |(start, end): (f32, f32), extent: f32| {
        let room = (end - start - extent).max(0.0);
        let inset = padding.min(room * 0.5);
        (start + inset, (start + room - inset).max(start + inset))
    };
    let (along_min, along_max) = clamp_range(clamp_along, overlay_along);
    let (across_min, across_max) = clamp_range(clamp_across, overlay_across);
    let parallel = match placement.align {
        OverlayAlign::Start => along.0,
        OverlayAlign::Center => (along.0 + along.1 - overlay_along) * 0.5,
        OverlayAlign::End => along.1 - overlay_along,
    }
    .clamp(along_min, along_max);
    let before = across.0 - overlay_across - gap;
    let after = across.1 + gap;
    let before_fits = |value: f32| (across_min..=across_max).contains(&value);
    let (preferred, opposite) = if matches!(
        placement.preferred_side,
        OverlaySide::Above | OverlaySide::Left
    ) {
        (before, after)
    } else {
        (after, before)
    };
    let perpendicular =
        if placement.auto_flip && !before_fits(preferred) && before_fits(opposite) {
            opposite
        } else {
            preferred
        }
        .clamp(across_min, across_max);
    if vertical {
        Point::new(parallel, perpendicular)
    } else {
        Point::new(perpendicular, parallel)
    }
}

/// Returns whether the pointer lies on the anchor-to-popup hover bridge.
///
/// The bridge is limited to the anchor and popup rectangles plus a corridor whose
/// cross-axis bounds interpolate between their facing edges.
pub(crate) fn is_pointer_in_hover_bridge(anchor: Rect, popup: Rect, pointer: Point) -> bool {
    let contains = |rect: Rect| {
        pointer.x >= rect.x
            && pointer.x <= rect.right()
            && pointer.y >= rect.y
            && pointer.y <= rect.bottom()
    };
    if contains(anchor) || contains(popup) {
        return true;
    }

    let horizontal_gap = if popup.x > anchor.right() {
        Some((anchor.right(), popup.x - anchor.right(), anchor, popup))
    } else if anchor.x > popup.right() {
        Some((popup.right(), anchor.x - popup.right(), popup, anchor))
    } else {
        None
    };
    let vertical_gap = if popup.y > anchor.bottom() {
        Some((anchor.bottom(), popup.y - anchor.bottom(), anchor, popup))
    } else if anchor.y > popup.bottom() {
        Some((popup.bottom(), anchor.y - popup.bottom(), popup, anchor))
    } else {
        None
    };

    match (horizontal_gap, vertical_gap) {
        (Some(_), None) => {
            let (anchor_far, anchor_near, popup_face) = if popup.x > anchor.right() {
                (anchor.x, anchor.right(), popup.x)
            } else {
                (anchor.right(), anchor.x, popup.right())
            };
            in_facing_corridor(
                pointer.x,
                anchor_far,
                anchor_near,
                popup_face,
                (anchor.y, anchor.bottom()),
                (popup.y, popup.bottom()),
                pointer.y,
            )
        }
        (None, Some(_)) => {
            let (anchor_far, anchor_near, popup_face) = if popup.y > anchor.bottom() {
                (anchor.y, anchor.bottom(), popup.y)
            } else {
                (anchor.bottom(), anchor.y, popup.bottom())
            };
            in_facing_corridor(
                pointer.y,
                anchor_far,
                anchor_near,
                popup_face,
                (anchor.x, anchor.right()),
                (popup.x, popup.right()),
                pointer.x,
            )
        }
        (Some((start, gap, first, second)), Some((_, v_gap, _, _))) if gap <= v_gap => {
            let t = (pointer.x - start) / gap;
            if !(0.0..=1.0).contains(&t) {
                return false;
            }
            let top = first.y + (second.y - first.y) * t;
            let bottom = first.bottom() + (second.bottom() - first.bottom()) * t;
            pointer.y >= top.min(bottom) && pointer.y <= top.max(bottom)
        }
        (_, Some((start, gap, first, second))) => {
            let t = (pointer.y - start) / gap;
            if !(0.0..=1.0).contains(&t) {
                return false;
            }
            let left = first.x + (second.x - first.x) * t;
            let right = first.right() + (second.right() - first.right()) * t;
            pointer.x >= left.min(right) && pointer.x <= left.max(right)
        }
        _ => false,
    }
}

/// Checks whether `(axis_pos, cross_pos)` falls in the convex corridor from `anchor` to
/// `popup`'s facing edge so diagonal pointer paths to wider popup controls stay open.
fn in_facing_corridor(
    axis_pos: f32,
    anchor_far: f32,
    anchor_near: f32,
    popup_face: f32,
    anchor_cross: (f32, f32),
    popup_cross: (f32, f32),
    cross_pos: f32,
) -> bool {
    let min_axis = anchor_far.min(popup_face);
    let max_axis = anchor_far.max(popup_face);
    if axis_pos < min_axis || axis_pos > max_axis {
        return false;
    }
    let far_span = popup_face - anchor_far;
    let near_span = popup_face - anchor_near;
    let t_far = if far_span.abs() > f32::EPSILON {
        ((axis_pos - anchor_far) / far_span).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let t_near = if near_span.abs() > f32::EPSILON {
        ((axis_pos - anchor_near) / near_span).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let start_t = if popup_cross.0 < anchor_cross.0 {
        t_far
    } else {
        t_near
    };
    let end_t = if popup_cross.1 > anchor_cross.1 {
        t_far
    } else {
        t_near
    };
    let start = anchor_cross.0 + (popup_cross.0 - anchor_cross.0) * start_t;
    let end = anchor_cross.1 + (popup_cross.1 - anchor_cross.1) * end_t;
    cross_pos >= start && cross_pos <= end
}
