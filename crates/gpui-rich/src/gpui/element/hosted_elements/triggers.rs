use super::*;
use crate::gpui::icons::{paint_edit_icon, paint_trash_icon};
use crate::gpui::overlay::zoom_viewer::{build_media_trigger_button, build_zoom_trigger_button};
use crate::gpui::view::{ImageEditRequest, SelectedInlineImage};

pub(in super::super) struct ImageHoverTrigger {
    pub(in super::super) target: SelectedInlineImage,
    pub(in super::super) rect: Rect,
    pub(in super::super) can_edit: bool,
    pub(in super::super) can_zoom: bool,
    pub(in super::super) can_delete: bool,
}

pub(in super::super) struct HorizontalRuleHoverTrigger {
    pub(in super::super) block_id: BlockId,
    pub(in super::super) rect: Rect,
}

pub(in super::super) struct HoverTriggers {
    pub(in super::super) images: Vec<ImageHoverTrigger>,
    pub(in super::super) horizontal_rules: Vec<HorizontalRuleHoverTrigger>,
}

pub(super) fn prepaint_hover_triggers(
    view: &Entity<RichDocumentView>,
    triggers: HoverTriggers,
    frame: &CanvasFrame<'_>,
    hosted_custom_elements: &mut Vec<(Bounds<Pixels>, AnyElement)>,
    window: &mut Window,
    cx: &mut App,
) {
    let HoverTriggers {
        images: image_triggers,
        horizontal_rules: horizontal_rule_triggers,
    } = triggers;
    let neutral_hover_colors = (
        frame.theme.ui.control_hover_background,
        frame.theme.ui.popover_border,
        frame.theme.canvas.text,
    );
    let danger_hover_colors = (
        frame.theme.ui.danger_background,
        frame.theme.ui.danger_border,
        frame.theme.ui.danger_foreground,
    );

    for trigger in image_triggers {
        let hovered = trigger.target;
        let image_bounds = frame.rect_to_bounds(trigger.rect);
        let trigger_id = hovered
            .block_id
            .0
            .wrapping_mul(1024)
            .wrapping_add(hovered.object_id.0);
        let mut row = div()
            .flex()
            .items_center()
            .gap(px(pt_to_px(4.0, frame.zoom)));

        if trigger.can_edit {
            let edit_view = view.downgrade();
            row = row.child(build_media_trigger_button(
                ("image-edit", trigger_id),
                paint_edit_icon,
                neutral_hover_colors,
                frame.zoom,
                frame.theme,
                move |_window, cx| {
                    if let Some(view) = edit_view.upgrade() {
                        view.update(cx, |view, cx| {
                            let info = view
                                .document
                                .find_block(hovered.block_id)
                                .and_then(|block| block.kind.inline_content())
                                .and_then(|inline| inline.object_by_id(hovered.object_id))
                                .and_then(|entry| match &entry.object {
                                    InlineObject::Image { asset_id, alt, .. } => {
                                        Some(ImageEditRequest {
                                            block_id: hovered.block_id,
                                            object_id: hovered.object_id,
                                            source: asset_id.as_str().to_owned(),
                                            alt: alt.clone(),
                                        })
                                    }
                                    _ => None,
                                });
                            view.hovered_image = None;
                            view.clear_pinned_menu(cx);
                            if let (Some(request), Some(handler)) =
                                (info, view.hover_popup.image_edit_handler.clone())
                            {
                                handler(&request, view, cx);
                            }
                        });
                    }
                },
            ));
        }

        if trigger.can_zoom {
            let zoom_view = view.downgrade();
            row = row.child(build_zoom_trigger_button(
                ("image-zoom-open", trigger_id),
                frame.zoom,
                frame.theme,
                move |_window, cx| {
                    if let Some(view) = zoom_view.upgrade() {
                        view.update(cx, |view, cx| {
                            view.hovered_image = None;
                            view.open_image_zoom_overlay(hovered.block_id, hovered.object_id, cx);
                        });
                    }
                },
            ));
        }

        if trigger.can_delete {
            let delete_view = view.downgrade();
            row = row.child(build_media_trigger_button(
                ("image-delete", trigger_id),
                paint_trash_icon,
                danger_hover_colors,
                frame.zoom,
                frame.theme,
                move |_window, cx| {
                    if let Some(view) = delete_view.upgrade() {
                        view.update(cx, |view, cx| {
                            view.hovered_image = None;
                            view.dispatch_command(
                                crate::model::command::RichCommand::DeleteInlineObject {
                                    block_id: hovered.block_id,
                                    object_id: hovered.object_id,
                                },
                                cx,
                            );
                        });
                    }
                },
            ));
        }

        let mut button = row.into_any_element();
        let measured = button.layout_as_root(
            size(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
            window,
            cx,
        );
        let inset = pt_to_px(8.0, frame.zoom).max(6.0);
        let btn_w: f32 = measured.width.into();
        let btn_h: f32 = measured.height.into();
        let img_x: f32 = image_bounds.origin.x.into();
        let img_y: f32 = image_bounds.origin.y.into();
        let img_w: f32 = image_bounds.size.width.into();
        let img_h: f32 = image_bounds.size.height.into();
        let origin = if img_w >= btn_w + inset && img_h >= btn_h + inset {
            point(px(img_x + img_w - btn_w - inset), px(img_y + inset))
        } else {
            let vp_left: f32 = frame.bounds.origin.x.into();
            let vp_top: f32 = frame.bounds.origin.y.into();
            let vp_w: f32 = frame.bounds.size.width.into();
            let vp_h: f32 = frame.bounds.size.height.into();
            let min_x = vp_left + 4.0;
            let max_x = (vp_left + vp_w - btn_w - 4.0).max(min_x);
            let x = (img_x + (img_w - btn_w) * 0.5).clamp(min_x, max_x);
            let above_y = img_y - btn_h - 6.0;
            let y = if above_y >= vp_top + 4.0 {
                above_y
            } else {
                let min_y = vp_top + 4.0;
                let max_y = (vp_top + vp_h - btn_h - 4.0).max(min_y);
                (img_y + img_h + 6.0).clamp(min_y, max_y)
            };
            point(px(x), px(y))
        };
        let button_bounds = Bounds {
            origin,
            size: measured,
        };
        button.prepaint_as_root(
            origin,
            size(
                AvailableSpace::Definite(measured.width),
                AvailableSpace::Definite(measured.height),
            ),
            window,
            cx,
        );
        hosted_custom_elements.push((button_bounds, button));
    }

    for trigger in horizontal_rule_triggers {
        let block_id = trigger.block_id;
        let hr_bounds = frame.rect_to_bounds(trigger.rect);
        let delete_view = view.downgrade();
        let mut button = build_media_trigger_button(
            ("hr-delete", block_id.0),
            paint_trash_icon,
            danger_hover_colors,
            frame.zoom,
            frame.theme,
            move |_window, cx| {
                if let Some(view) = delete_view.upgrade() {
                    view.update(cx, |view, cx| {
                        view.hovered_horizontal_rule = None;
                        view.dispatch_command(
                            crate::model::command::RichCommand::DeleteBlock { block_id },
                            cx,
                        );
                    });
                }
            },
        );
        let measured = button.layout_as_root(
            size(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
            window,
            cx,
        );
        let btn_w: f32 = measured.width.into();
        let btn_h: f32 = measured.height.into();
        let hr_x: f32 = hr_bounds.origin.x.into();
        let hr_y: f32 = hr_bounds.origin.y.into();
        let hr_w: f32 = hr_bounds.size.width.into();
        let hr_h: f32 = hr_bounds.size.height.into();
        let right_inset = pt_to_px(2.0, frame.zoom);
        let origin = point(
            px((hr_x + hr_w - btn_w - right_inset).max(hr_x)),
            px(hr_y + (hr_h - btn_h) * 0.5),
        );
        let button_bounds = Bounds {
            origin,
            size: measured,
        };
        button.prepaint_as_root(
            origin,
            size(
                AvailableSpace::Definite(measured.width),
                AvailableSpace::Definite(measured.height),
            ),
            window,
            cx,
        );
        hosted_custom_elements.push((button_bounds, button));
    }
}
