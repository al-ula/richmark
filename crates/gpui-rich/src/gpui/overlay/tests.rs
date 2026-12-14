use super::*;
use crate::layout::geometry::{Point, Rect, Size};

#[test]
fn placement_flips_above_when_bottom_overflows() {
    let viewport = Rect::new(0.0, 0.0, 800.0, 400.0);
    let anchor = Rect::new(100.0, 340.0, 2.0, 20.0);
    let overlay = Size::new(240.0, 140.0);
    let origin = resolve_overlay_origin(anchor, overlay, viewport, OverlayPlacement::below_start());
    assert_eq!(origin.x, 100.0);
    assert_eq!(origin.y, 340.0 - 140.0 - 6.0);
}

#[test]
fn placement_flips_below_when_top_overflows_for_selection_toolbar() {
    let viewport = Rect::new(0.0, 0.0, 800.0, 400.0);
    let anchor = Rect::new(200.0, 14.0, 120.0, 20.0);
    let overlay = Size::new(180.0, 36.0);
    let origin =
        resolve_overlay_origin(anchor, overlay, viewport, OverlayPlacement::above_center());
    assert_eq!(origin.x, 170.0);
    assert_eq!(origin.y, 14.0 + 20.0 + 8.0);
}

#[test]
fn placement_clamps_horizontally_inside_bounds() {
    let viewport = Rect::new(20.0, 10.0, 400.0, 300.0);
    let anchor = Rect::new(390.0, 80.0, 2.0, 18.0);
    let overlay = Size::new(220.0, 100.0);
    let origin = resolve_overlay_origin(anchor, overlay, viewport, OverlayPlacement::below_start());
    assert_eq!(origin.x, 20.0 + 400.0 - 220.0 - 8.0);
    assert_eq!(origin.y, 80.0 + 18.0 + 6.0);
}

#[test]
fn placement_flips_to_left_and_clamps_perpendicular_axis() {
    let bounds = Rect::new(0.0, 0.0, 400.0, 300.0);
    let anchor = Rect::new(360.0, 120.0, 24.0, 30.0);
    let mut placement = OverlayPlacement::below_start();
    placement.preferred_side = OverlaySide::Right;
    placement.align = OverlayAlign::Center;
    let origin = resolve_overlay_origin(anchor, Size::new(100.0, 80.0), bounds, placement);
    assert_eq!(origin.x, 360.0 - 100.0 - placement.gap_px);
    assert_eq!(origin.y, 95.0);
}

#[test]
fn left_side_flips_right_when_anchor_is_at_left_edge() {
    let bounds = Rect::new(0.0, 0.0, 400.0, 300.0);
    let anchor = Rect::new(10.0, 80.0, 20.0, 40.0);
    let mut placement = OverlayPlacement::below_start();
    placement.preferred_side = OverlaySide::Left;
    let origin = resolve_overlay_origin(anchor, Size::new(90.0, 60.0), bounds, placement);
    assert_eq!(origin.x, 10.0 + 20.0 + placement.gap_px);
    assert_eq!(origin.y, 80.0);
}

#[test]
fn oversized_overlay_starts_inside_one_pixel_viewport() {
    let viewport = Rect::new(4.0, 9.0, 1.0, 1.0);
    for preferred_side in [
        OverlaySide::Above,
        OverlaySide::Below,
        OverlaySide::Left,
        OverlaySide::Right,
    ] {
        let origin = resolve_overlay_origin(
            viewport,
            Size::new(40.0, 20.0),
            viewport,
            OverlayPlacement {
                preferred_side,
                ..OverlayPlacement::default()
            },
        );
        assert_eq!(origin, Point::new(4.0, 9.0));
    }
}

#[test]
fn hover_bridge_tracks_interpolated_gap_not_bounding_box() {
    let anchor = Rect::new(0.0, 0.0, 100.0, 20.0);
    let popup = Rect::new(120.0, 50.0, 40.0, 40.0);
    assert!(is_pointer_in_hover_bridge(
        anchor,
        popup,
        Point::new(110.0, 35.0),
    ));
    assert!(!is_pointer_in_hover_bridge(
        anchor,
        popup,
        Point::new(110.0, 10.0),
    ));
}

#[test]
fn hover_bridge_keeps_diagonal_path_to_wider_popup_open() {
    let anchor = Rect::new(10.0, 10.0, 95.0, 18.0);
    let popup = Rect::new(10.0, 34.0, 255.0, 34.0);
    // Diagonal movement from link center toward right-side action buttons exits anchor.right()
    // slightly above anchor.bottom(), and must remain inside the corridor.
    assert!(is_pointer_in_hover_bridge(
        anchor,
        popup,
        Point::new(114.0, 27.0),
    ));
    // Moving straight down across the vertical gap stays inside.
    assert!(is_pointer_in_hover_bridge(
        anchor,
        popup,
        Point::new(50.0, 31.0),
    ));
    // Moving far to the right of the anchor above the diagonal corridor leaves the bridge.
    assert!(!is_pointer_in_hover_bridge(
        anchor,
        popup,
        Point::new(220.0, 15.0),
    ));
}
