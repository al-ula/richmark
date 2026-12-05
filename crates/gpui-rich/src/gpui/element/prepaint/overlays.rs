use super::super::*;
use crate::model::command::InteractionPolicy;

pub(super) fn resolve_selected_image_overlay(
    view: &RichDocumentView,
    visible: &[VisibleBlock<GpuiGlyphBackend>],
    policy: &InteractionPolicy,
) -> Option<SelectedImageOverlay> {
    if !policy.can_resize_images() {
        return None;
    }
    view.selected_image.and_then(|selected| {
        let is_unavailable = view
            .document
            .find_block(selected.block_id)
            .and_then(|block| block.kind.inline_content())
            .and_then(|inline| inline.object_by_id(selected.object_id))
            .is_some_and(|entry| {
                matches!(
                    &entry.object,
                    InlineObject::Image { asset_id, .. } if view.is_image_unavailable(asset_id)
                )
            });
        if is_unavailable {
            return None;
        }
        let canvas_rect = view.flow.inline_object_rect_in_visible(
            selected.block_id,
            selected.object_id,
            visible,
        )?;
        let (preview_rect, preview_label) = match view.image_resize_drag.as_ref() {
            Some(drag)
                if drag.block_id == selected.block_id && drag.object_id == selected.object_id =>
            {
                let new_w = pt_to_px(drag.current_width_pt, view.zoom);
                let new_h = pt_to_px(drag.current_height_pt, view.zoom);
                let rect = match drag.corner {
                    ImageResizeCorner::TopLeft => Rect::new(
                        canvas_rect.right() - new_w,
                        canvas_rect.bottom() - new_h,
                        new_w,
                        new_h,
                    ),
                    ImageResizeCorner::TopRight => {
                        Rect::new(canvas_rect.x, canvas_rect.bottom() - new_h, new_w, new_h)
                    }
                    ImageResizeCorner::BottomLeft => {
                        Rect::new(canvas_rect.right() - new_w, canvas_rect.y, new_w, new_h)
                    }
                    ImageResizeCorner::BottomRight => {
                        Rect::new(canvas_rect.x, canvas_rect.y, new_w, new_h)
                    }
                };
                let label = format!(
                    "{} × {} pt",
                    drag.current_width_pt.round() as i32,
                    drag.current_height_pt.round() as i32
                );
                (Some(rect), Some(label))
            }
            _ => (None, None),
        };
        Some(SelectedImageOverlay {
            canvas_rect,
            preview_rect,
            preview_label,
        })
    })
}

pub(super) fn resolve_column_divider_guide(view: &RichDocumentView) -> Option<ColumnDividerGuide> {
    if let Some(drag) = view.table_column_drag.as_ref() {
        Some(ColumnDividerGuide {
            canvas_x: drag.current_divider_x,
            table_y: drag.table_y,
            table_height: drag.table_height,
            dragging: true,
        })
    } else {
        view.hovered_column_divider
            .as_ref()
            .map(|hit| ColumnDividerGuide {
                canvas_x: hit.divider_x,
                table_y: hit.table_y,
                table_height: hit.table_height,
                dragging: false,
            })
    }
}

pub(super) fn resolve_preedit_overlay(
    view: &RichDocumentView,
    visible: &[VisibleBlock<GpuiGlyphBackend>],
) -> Option<PrepaintPreedit> {
    view.ime_preedit.as_ref().and_then(|preedit| {
        let anchor_pos = view
            .document
            .doc_pos_for_block(preedit.block_id, preedit.replace_range.start)?;
        let anchor_rect =
            view.flow
                .caret_rect_in_visible(&anchor_pos, Affinity::Downstream, visible)?;
        let block_font_pt = view
            .document
            .find_block(preedit.block_id)
            .map(|block| {
                block
                    .style
                    .resolved_base_text(
                        &view.effective_stylesheet(),
                        &view.document.config.default_style,
                    )
                    .font_size_pt
            })
            .unwrap_or(view.document.config.default_style.font_size_pt);
        Some(PrepaintPreedit {
            preedit: preedit.clone(),
            anchor_rect,
            font_size_px: pt_to_px(block_font_pt, view.zoom).max(10.0),
        })
    })
}

pub(super) fn collect_pending_overlays(
    view: &mut RichDocumentView,
    visible: &[VisibleBlock<GpuiGlyphBackend>],
    caret_anchor_rect: Option<Rect>,
    selection_anchor_rect: Option<Rect>,
    viewport_width: f32,
    viewport_height: f32,
) -> Vec<PendingAnchoredOverlay> {
    let mut pending_overlays = Vec::new();
    let mut offscreen_dismiss_ids = Vec::new();
    if view.overlays.is_empty() {
        return pending_overlays;
    }

    let viewport_canvas = Rect::new(
        view.scroll_x,
        view.scroll_y,
        viewport_width,
        viewport_height,
    );
    for spec in view.overlays.sorted_specs() {
        let full_viewport = matches!(spec.anchor, OverlayAnchor::Viewport);
        let resolved_anchor = match &spec.anchor {
            OverlayAnchor::Caret => caret_anchor_rect,
            OverlayAnchor::DocPos { pos, affinity } => {
                view.flow.caret_rect_in_visible(pos, *affinity, visible)
            }
            OverlayAnchor::TextRange { block_id, range } => {
                view.flow
                    .text_range_rect_in_visible(*block_id, range.clone(), visible)
            }
            OverlayAnchor::Selection => selection_anchor_rect,
            OverlayAnchor::InlineObject {
                block_id,
                object_id,
            } => view
                .flow
                .inline_object_rect_in_visible(*block_id, *object_id, visible),
            OverlayAnchor::Block { block_id } => {
                view.flow.block_rect_in_visible(*block_id, visible)
            }
            OverlayAnchor::CodeBlockLanguage { block_id } => view
                .flow
                .code_block_language_rect_in_visible(*block_id, visible),
            OverlayAnchor::TableRow { table_id, row } => view
                .flow
                .table_rect_in_visible(*table_id, visible)
                .and_then(|(table, origin)| table_row_rect(table, origin, *row)),
            OverlayAnchor::TableColumn { table_id, col } => view
                .flow
                .table_rect_in_visible(*table_id, visible)
                .and_then(|(table, origin)| table_column_rect(table, origin, *col)),
            OverlayAnchor::TableCell { table_id, row, col } => view
                .flow
                .table_rect_in_visible(*table_id, visible)
                .and_then(|(table, origin)| table_cell_rect(table, origin, *row, *col)),
            OverlayAnchor::Viewport => Some(viewport_canvas),
        };
        match resolved_anchor {
            Some(anchor_rect)
                if full_viewport || is_anchor_visible_in_viewport(anchor_rect, viewport_canvas) =>
            {
                pending_overlays.push(PendingAnchoredOverlay {
                    id: spec.id,
                    z_layer: spec.z_layer,
                    anchor_rect,
                    full_viewport,
                    placement: spec.placement,
                    hover_bridge: spec.dismiss.hover_bridge,
                    render: spec.render,
                });
            }
            _ => {
                if spec.dismiss.hover_bridge
                    || spec.placement.offscreen == OverlayOffscreenBehavior::Dismiss
                {
                    offscreen_dismiss_ids.push(spec.id);
                }
            }
        }
    }
    for dismissed_id in offscreen_dismiss_ids {
        if dismissed_id.as_str() == crate::gpui::overlay::HOVER_POPUP_OVERLAY_ID {
            view.hover_popup.clear_state();
        }
        view.overlays.remove(&dismissed_id);
    }
    pending_overlays
}

pub(super) fn resolve_cursor_style(
    view: &RichDocumentView,
    policy: &InteractionPolicy,
    window: &Window,
) -> CursorStyle {
    let active_handle = view
        .image_resize_drag
        .as_ref()
        .map(|drag| drag.corner)
        .or(view.hovered_image_handle);
    if let Some(corner) = active_handle {
        match corner {
            ImageResizeCorner::TopLeft | ImageResizeCorner::BottomRight => {
                CursorStyle::ResizeUpRightDownLeft
            }
            ImageResizeCorner::TopRight | ImageResizeCorner::BottomLeft => {
                CursorStyle::ResizeUpLeftDownRight
            }
        }
    } else if view.table_column_drag.is_some() || view.hovered_column_divider.is_some() {
        CursorStyle::ResizeColumn
    } else if view.hovered_pointer
        || (view.hovered_link && view.can_follow_link(window.modifiers()))
    {
        CursorStyle::PointingHand
    } else if policy.can_select() || policy.editing.enabled {
        CursorStyle::IBeam
    } else {
        CursorStyle::Arrow
    }
}

pub(super) fn resolve_placeholder(
    view: &RichDocumentView,
    visible: &[VisibleBlock<GpuiGlyphBackend>],
    block_decorations: &[PrepaintBlockDecoration],
    preedit_overlay: Option<&PrepaintPreedit>,
) -> Option<PrepaintPlaceholder> {
    if preedit_overlay.is_some() {
        return None;
    }
    let placeholder_text = view.placeholder.as_ref().filter(|text| !text.is_empty())?;
    if view.document.blocks.len() != 1 {
        return None;
    }
    let first_block = view.document.blocks.first()?;
    if !first_block.kind.is_paragraph()
        || !first_block
            .kind
            .inline_content()
            .is_some_and(|content| content.text.is_empty())
    {
        return None;
    }
    let first_visible = visible.first()?;
    if first_visible.id != first_block.id
        || block_decorations.iter().any(|decoration| {
            decoration.block_id == first_block.id && decoration.placeholder.is_some()
        })
    {
        return None;
    }
    let first_line = first_visible
        .layout
        .paragraph()
        .and_then(|paragraph| paragraph.lines.first());
    let block_font_pt = first_block
        .style
        .resolved_base_text(
            &view.effective_stylesheet(),
            &view.document.config.default_style,
        )
        .font_size_pt;
    let (origin_x, origin_y) = first_line
        .map(|line| (first_visible.x + line.rect.x, first_visible.y + line.rect.y))
        .unwrap_or((first_visible.x, first_visible.y));
    Some(PrepaintPlaceholder {
        text: placeholder_text.clone(),
        x: origin_x,
        y: origin_y,
        font_size_px: pt_to_px(block_font_pt, view.zoom).max(10.0),
    })
}
