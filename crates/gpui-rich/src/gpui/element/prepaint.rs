use super::decorations::{VisibleDecorations, collect_visible_decorations};
use super::hosted_elements::{AnchoredOverlays, CanvasFrame, PrepaintedCustomNodes};
use super::*;

impl RichDocumentElement {
    pub(super) fn prepaint_canvas(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> RichPrepaintState {
        let viewport_width: f32 = bounds.size.width.into();
        let viewport_height: f32 = bounds.size.height.into();

        let (
            visible_blocks,
            table_paint_cells,
            accessibility_nodes,
            selection_rects,
            search_match_highlights,
            decoration_highlights,
            block_decorations,
            block_inline_decorations,
            decoration_overlays,
            image_assets,
            selected_image_overlay,
            column_divider_guide,
            reorder_guide,
            file_drop_caret,
            pending_chip_popover,
            smart_chip_popover_renderer,
            dropdown_menu_renderer,
            pending_overlays,
            pending_custom_blocks,
            pending_custom_inlines,
            placeholder,
            caret_rect,
            preedit_overlay,
            scroll_x,
            scroll_y,
            total_height,
            horizontal,
            zoom,
            debug_overlay,
            chrome_controls,
            editable,
            focused,
            focus_handle,
            theme,
            cursor_style,
        ) = self.view.update(cx, |view, cx| {
            let policy = view.policy();
            view.last_viewport_bounds = bounds;
            let scrollbar_scrolled = view.apply_pending_scrollbar_scroll();
            let focused = view.focus_handle.is_focused(window);
            view.sync_focus_state(focused, cx);
            view.refresh_source_reveal();

            let horizontal =
                resolve_horizontal_metrics(viewport_width, &view.document.config, view.zoom);
            let max_scroll_x = (horizontal.canvas_width - viewport_width).max(0.0);
            view.scroll_x = view.scroll_x.clamp(0.0, max_scroll_x);

            let pending_reveal = view.pending_reveal.take();
            let anchor = if pending_reveal.is_none() && !scrollbar_scrolled {
                view.flow.capture_anchor(view.scroll_y)
            } else {
                None
            };
            let theme = view.active_theme(cx);
            if view.last_ui_font_family != theme.ui.font_family {
                view.last_ui_font_family = theme.ui.font_family.clone();
                view.flow.invalidate_all();
            }
            let mut shaper = GpuiShaper::with_extensions(window, &view.extensions)
                .with_components(&view.document.components)
                .with_optional_font_resolver(view.font_resolver.as_deref())
                .with_ui_font_family(theme.ui.font_family.clone());
            let mut visible = Vec::new();
            let reveal_pos = match pending_reveal {
                Some(pos) if viewport_width <= 1.0 || viewport_height <= 1.0 => {
                    view.pending_reveal = Some(pos);
                    None
                }
                other => other,
            };
            // Converge scroll_y as unmeasured blocks near the jump target expand.
            for _ in 0..4 {
                let adjusted = reveal_pos.as_ref().is_some_and(|pos| {
                    view.flow
                        .measure_caret_rect(
                            &view.document,
                            pos,
                            Affinity::Downstream,
                            viewport_width,
                            view.zoom,
                            &mut shaper,
                        )
                        .is_some_and(|rect| {
                            crate::gpui::view::reveal_scroll_for_rect(
                                rect,
                                &mut view.scroll_x,
                                &mut view.scroll_y,
                                viewport_width,
                                viewport_height,
                                max_scroll_x,
                                (view.flow.total_height() - viewport_height).max(0.0),
                            )
                        })
                });
                visible = view.flow.layout_visible_blocks(
                    &view.document,
                    view.scroll_y,
                    viewport_width,
                    viewport_height,
                    OVERSCAN_PX,
                    view.zoom,
                    &mut shaper,
                );
                if reveal_pos.is_none() || !adjusted {
                    break;
                }
            }

            if let Some(captured) = anchor {
                view.scroll_y = view.flow.restore_anchor(captured, viewport_height);
            } else {
                let max_scroll_y = (view.flow.total_height() - viewport_height).max(0.0);
                view.scroll_y = view.scroll_y.clamp(0.0, max_scroll_y);
            }
            view.sync_scrollbar_handle(bounds, horizontal.canvas_width, view.flow.total_height());

            let selection_rects = view
                .selection
                .as_ref()
                .map(|selection| view.flow.selection_rects_for_visible(selection, &visible))
                .unwrap_or_default();
            let mut pending_custom_blocks = Vec::new();
            let mut pending_custom_inlines = Vec::new();
            let mut visible_image_ids: HashSet<ImageAssetId> = HashSet::new();
            let mut table_viewport = TablePaintViewport {
                cache: &mut view.table_paint_cache,
                cells: TablePaintCells::default(),
                min_y: view.scroll_y - OVERSCAN_PX,
                max_y: view.scroll_y + viewport_height + OVERSCAN_PX,
                zoom: view.zoom,
            };
            for entry in &visible {
                collect_pending_custom_nodes(
                    &entry.layout,
                    entry.x,
                    entry.y,
                    &view.extensions,
                    &mut pending_custom_blocks,
                    &mut pending_custom_inlines,
                    &mut visible_image_ids,
                    &mut table_viewport,
                );
            }
            let table_paint_cells = table_viewport.finish();
            let accessibility_nodes = if window.is_a11y_active() {
                let clipped = bounds.intersect(&window.content_mask().bounds);
                accessibility::collect_visible_nodes(
                    &view.document,
                    &visible,
                    &table_paint_cells,
                    view.flow.heading_collapse_overrides(),
                    clipped,
                    crate::layout::geometry::Point::new(
                        view.scroll_x + f32::from(clipped.origin.x - bounds.origin.x),
                        view.scroll_y + f32::from(clipped.origin.y - bounds.origin.y),
                    ),
                    window.scale_factor(),
                )
            } else {
                Vec::new()
            };

            let VisibleDecorations {
                search_match_highlights,
                decoration_highlights,
                block_decorations,
                block_inline_decorations,
                decoration_overlays,
            } = collect_visible_decorations(
                view,
                &visible,
                &table_paint_cells,
                viewport_height,
                &theme,
            );

            let mut image_assets = HashMap::new();
            for asset_id in visible_image_ids {
                if let Some(loaded) = view.resolve_or_request_image(&asset_id, cx) {
                    image_assets.insert(asset_id, loaded);
                }
            }

            let selected_image_overlay = if policy.can_resize_images() {
                view.selected_image.and_then(|selected| {
                    let canvas_rect = view.flow.inline_object_rect_in_visible(
                        selected.block_id,
                        selected.object_id,
                        &visible,
                    )?;
                    let (preview_rect, preview_label) = match view.image_resize_drag.as_ref() {
                        Some(drag)
                            if drag.block_id == selected.block_id
                                && drag.object_id == selected.object_id =>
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
                                ImageResizeCorner::TopRight => Rect::new(
                                    canvas_rect.x,
                                    canvas_rect.bottom() - new_h,
                                    new_w,
                                    new_h,
                                ),
                                ImageResizeCorner::BottomLeft => Rect::new(
                                    canvas_rect.right() - new_w,
                                    canvas_rect.y,
                                    new_w,
                                    new_h,
                                ),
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
            } else {
                None
            };

            let column_divider_guide = if let Some(drag) = view.table_column_drag.as_ref() {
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
            };

            let pending_chip_popover = view.active_chip_popover.as_ref().and_then(|popover| {
                let anchor_rect = view.flow.inline_object_rect_in_visible(
                    popover.block_id,
                    popover.object_id,
                    &visible,
                )?;
                Some((popover.clone(), anchor_rect))
            });

            let preedit_overlay = view.ime_preedit.as_ref().and_then(|preedit| {
                let anchor_pos = view
                    .document
                    .doc_pos_for_block(preedit.block_id, preedit.replace_range.start)?;
                let anchor_rect =
                    view.flow
                        .caret_rect_in_visible(&anchor_pos, Affinity::Downstream, &visible)?;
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
            });

            let caret_anchor_rect = match &view.selection {
                Some(DocumentSelection::Text {
                    focus, affinity, ..
                }) => view.flow.caret_rect_in_visible(focus, *affinity, &visible),
                _ => None,
            };

            let selection_anchor_rect = if let Some(first) = selection_rects.first() {
                let mut min_x = first.x;
                let mut min_y = first.y;
                let mut max_x = first.right();
                let mut max_y = first.bottom();
                for rect in selection_rects.iter().skip(1) {
                    min_x = min_x.min(rect.x);
                    min_y = min_y.min(rect.y);
                    max_x = max_x.max(rect.right());
                    max_y = max_y.max(rect.bottom());
                }
                Some(Rect::new(
                    min_x,
                    min_y,
                    (max_x - min_x).max(0.0),
                    (max_y - min_y).max(0.0),
                ))
            } else {
                None
            };

            let mut pending_overlays = Vec::new();
            let mut offscreen_dismiss_ids = Vec::new();
            if !view.overlays.is_empty() {
                let viewport_canvas = Rect::new(
                    view.scroll_x,
                    view.scroll_y,
                    viewport_width,
                    viewport_height,
                );
                for spec in view.overlays.sorted_specs() {
                    let resolved_anchor = match &spec.anchor {
                        OverlayAnchor::Caret => caret_anchor_rect,
                        OverlayAnchor::DocPos { pos, affinity } => {
                            view.flow.caret_rect_in_visible(pos, *affinity, &visible)
                        }
                        OverlayAnchor::TextRange { block_id, range } => view
                            .flow
                            .text_range_rect_in_visible(*block_id, range.clone(), &visible),
                        OverlayAnchor::Selection => selection_anchor_rect,
                        OverlayAnchor::InlineObject {
                            block_id,
                            object_id,
                        } => view
                            .flow
                            .inline_object_rect_in_visible(*block_id, *object_id, &visible),
                        OverlayAnchor::Block { block_id } => {
                            view.flow.block_rect_in_visible(*block_id, &visible)
                        }
                        OverlayAnchor::CodeBlockLanguage { block_id } => view
                            .flow
                            .code_block_language_rect_in_visible(*block_id, &visible),
                        OverlayAnchor::TableRow { table_id, row } => view
                            .flow
                            .table_rect_in_visible(*table_id, &visible)
                            .and_then(|(table, origin)| table_row_rect(table, origin, *row)),
                        OverlayAnchor::TableColumn { table_id, col } => view
                            .flow
                            .table_rect_in_visible(*table_id, &visible)
                            .and_then(|(table, origin)| table_column_rect(table, origin, *col)),
                        OverlayAnchor::TableCell { table_id, row, col } => view
                            .flow
                            .table_rect_in_visible(*table_id, &visible)
                            .and_then(|(table, origin)| table_cell_rect(table, origin, *row, *col)),
                    };
                    match resolved_anchor {
                        Some(anchor_rect)
                            if is_anchor_visible_in_viewport(anchor_rect, viewport_canvas) =>
                        {
                            pending_overlays.push(PendingAnchoredOverlay {
                                id: spec.id,
                                z_layer: spec.z_layer,
                                anchor_rect,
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
            }

            let caret_rect = if focused
                && policy.should_show_caret()
                && view.caret_visible
                && preedit_overlay.is_none()
            {
                match &view.selection {
                    Some(DocumentSelection::Text { anchor, focus, .. }) if anchor == focus => {
                        caret_anchor_rect
                    }
                    _ => None,
                }
            } else {
                None
            };

            let active_handle = view
                .image_resize_drag
                .as_ref()
                .map(|drag| drag.corner)
                .or(view.hovered_image_handle);
            let cursor_style = if let Some(corner) = active_handle {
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
            };

            let placeholder = if preedit_overlay.is_none()
                && let Some(placeholder_text) =
                    view.placeholder.as_ref().filter(|text| !text.is_empty())
                && view.document.blocks.len() == 1
                && let Some(first_block) = view.document.blocks.first()
                && first_block.kind.is_paragraph()
                && first_block
                    .kind
                    .inline_content()
                    .is_some_and(|content| content.text.is_empty())
                && let Some(first_visible) = visible.first()
                && first_visible.id == first_block.id
                && !block_decorations.iter().any(|decoration| {
                    decoration.block_id == first_block.id && decoration.placeholder.is_some()
                }) {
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
            } else {
                None
            };

            let focus_handle = view.focus_handle.clone();
            let smart_chip_popover_renderer: Option<SmartChipPopoverRenderer> =
                view.smart_chip_popover_renderer.clone();
            let dropdown_menu_renderer: Option<DropdownMenuRenderer> =
                view.dropdown_menu_renderer.clone();
            let (reorder_guide, file_drop_caret) = view.prepare_canvas_guides(&visible, window, cx);
            view.report_canvas_viewport(cx);

            (
                visible,
                table_paint_cells,
                accessibility_nodes,
                selection_rects,
                search_match_highlights,
                decoration_highlights,
                block_decorations,
                block_inline_decorations,
                decoration_overlays,
                image_assets,
                selected_image_overlay,
                column_divider_guide,
                reorder_guide,
                file_drop_caret,
                pending_chip_popover,
                smart_chip_popover_renderer,
                dropdown_menu_renderer,
                pending_overlays,
                pending_custom_blocks,
                pending_custom_inlines,
                placeholder,
                caret_rect,
                preedit_overlay,
                view.scroll_x,
                view.scroll_y,
                view.flow.total_height(),
                horizontal,
                view.zoom,
                view.debug_overlay,
                BlockChromeControls {
                    heading_chevrons: policy.can_collapse_headings(),
                    heading_collapse_overrides: Arc::clone(view.flow.heading_collapse_overrides()),
                    code_copy: policy.can_copy_code(),
                    code_language: policy.can_format_blocks(),
                    hovered_code_language: view.hovered_code_language,
                    active_code_language: view.active_code_language_picker_block,
                    copied_code_block: view.copied_code_block,
                },
                policy.editing.enabled,
                focused,
                focus_handle,
                theme,
                cursor_style,
            )
        });

        let frame = CanvasFrame {
            bounds,
            scroll_x,
            scroll_y,
            zoom,
            theme: &theme,
        };
        let PrepaintedCustomNodes {
            hitbox,
            handled_custom_blocks,
            handled_custom_inlines,
            chrome_custom_nodes,
            hosted_custom_elements,
            direct_custom_paints,
        } = self.prepaint_custom_nodes(
            pending_custom_blocks,
            pending_custom_inlines,
            &frame,
            window,
            cx,
        );
        let hover_bridges = self.prepaint_overlays(
            AnchoredOverlays {
                pending_chip_popover,
                smart_chip_popover_renderer,
                dropdown_menu_renderer,
                pending_overlays,
            },
            &frame,
            window,
            cx,
        );

        RichPrepaintState {
            visible_blocks,
            table_paint_cells,
            accessibility_nodes,
            selection_rects,
            search_match_highlights,
            decoration_highlights,
            block_decorations,
            block_inline_decorations,
            decoration_overlays,
            image_assets,
            selected_image_overlay,
            column_divider_guide,
            reorder_guide,
            file_drop_caret,
            handled_custom_blocks,
            handled_custom_inlines,
            chrome_custom_nodes,
            hosted_custom_elements,
            direct_custom_paints,
            placeholder,
            caret_rect,
            preedit_overlay,
            scroll_x,
            scroll_y,
            total_height,
            horizontal,
            zoom,
            debug_overlay,
            chrome_controls,
            hover_bridges,
            editable,
            focused,
            focus_handle,
            theme,
            cursor_style,
            hitbox,
        }
    }
}
