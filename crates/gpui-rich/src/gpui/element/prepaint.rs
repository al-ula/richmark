mod overlays;

use self::overlays::{
    collect_pending_overlays, resolve_column_divider_guide, resolve_cursor_style,
    resolve_placeholder, resolve_preedit_overlay, resolve_selected_image_overlay,
};
use super::decorations::{VisibleDecorations, collect_visible_decorations};
use super::hosted_elements::{
    AnchoredOverlays, CanvasFrame, HorizontalRuleHoverTrigger, HoverTriggers, ImageHoverTrigger,
    PrepaintedCustomNodes,
};
use super::*;
use crate::gpui::view::{PinnedHoverTarget, SelectedInlineImage};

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
            image_hover_triggers,
            horizontal_rule_triggers,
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
            let contains_focus = focused || view.focus_handle.contains_focused(window, cx);
            view.sync_focus_state(focused, contains_focus, cx);
            view.refresh_source_reveal();
            view.ensure_background_premeasurement(cx);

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
                .with_ui_font_family(theme.ui.font_family.clone())
                .with_image_assets(&view.asset_cache, view.asset_provider.is_some())
                .with_image_dimensions(&view.premeasurement.image_dimensions);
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

            let selected_image_overlay = resolve_selected_image_overlay(view, &visible, &policy);
            let mut image_hover_triggers = Vec::new();
            if view.image_resize_drag.is_none() {
                let pinned_image = match view.pinned_hover_target {
                    Some(PinnedHoverTarget::InlineObject {
                        block_id,
                        object_id,
                    }) => Some(SelectedInlineImage {
                        block_id,
                        object_id,
                    }),
                    _ => None,
                };
                let mut candidates = Vec::new();
                if let Some(pinned) = pinned_image {
                    candidates.push((pinned, true));
                }
                if let Some(hovered) = view.hovered_image
                    && pinned_image != Some(hovered)
                {
                    candidates.push((hovered, false));
                }
                let can_edit =
                    policy.editing.enabled && view.hover_popup.image_edit_handler.is_some();
                let can_delete = policy.editing.enabled;
                for (target, is_pinned) in candidates {
                    let Some(rect) = view.flow.inline_object_rect_in_visible(
                        target.block_id,
                        target.object_id,
                        &visible,
                    ) else {
                        continue;
                    };
                    if !is_pinned && (rect.width < 56.0 || rect.height < 36.0) {
                        continue;
                    }
                    let Some(can_zoom) = view
                        .document
                        .find_block(target.block_id)
                        .and_then(|block| block.kind.inline_content())
                        .and_then(|inline| inline.object_by_id(target.object_id))
                        .and_then(|entry| match &entry.object {
                            InlineObject::Image { asset_id, .. } => Some(matches!(
                                view.asset_cache.get(asset_id),
                                Some(LoadedAsset::Ready(_))
                            )),
                            _ => None,
                        })
                    else {
                        continue;
                    };
                    if can_edit || can_zoom || can_delete {
                        image_hover_triggers.push(ImageHoverTrigger {
                            target,
                            rect,
                            can_edit,
                            can_zoom,
                            can_delete,
                        });
                    }
                }
            }
            let mut horizontal_rule_triggers = Vec::new();
            if policy.editing.enabled {
                let pinned_hr = match view.pinned_hover_target {
                    Some(PinnedHoverTarget::Block(block_id))
                        if view
                            .document
                            .find_block(block_id)
                            .is_some_and(|block| block.kind.is_horizontal_rule()) =>
                    {
                        Some(block_id)
                    }
                    _ => None,
                };
                let mut hr_ids = Vec::new();
                if let Some(block_id) = pinned_hr {
                    hr_ids.push(block_id);
                }
                if let Some(block_id) = view.hovered_horizontal_rule
                    && pinned_hr != Some(block_id)
                {
                    hr_ids.push(block_id);
                }
                for block_id in hr_ids {
                    if let Some(rect) = view.flow.block_rect_in_visible(block_id, &visible) {
                        horizontal_rule_triggers
                            .push(HorizontalRuleHoverTrigger { block_id, rect });
                    }
                }
            }
            let column_divider_guide = resolve_column_divider_guide(view);

            let pending_chip_popover = view.active_chip_popover.as_ref().and_then(|popover| {
                let anchor_rect = view.flow.inline_object_rect_in_visible(
                    popover.block_id,
                    popover.object_id,
                    &visible,
                )?;
                Some((popover.clone(), anchor_rect))
            });

            let preedit_overlay = resolve_preedit_overlay(view, &visible);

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

            let pending_overlays = collect_pending_overlays(
                view,
                &visible,
                caret_anchor_rect,
                selection_anchor_rect,
                viewport_width,
                viewport_height,
            );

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

            let cursor_style = resolve_cursor_style(view, &policy, window);
            let placeholder =
                resolve_placeholder(view, &visible, &block_decorations, preedit_overlay.as_ref());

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
                image_hover_triggers,
                horizontal_rule_triggers,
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
                    code_delete: policy.editing.enabled,
                    code_language: policy.can_format_blocks(),
                    hovered_code_block: view.hovered_code_block,
                    hovered_code_copy: view.hovered_code_copy,
                    hovered_code_delete: view.hovered_code_delete,
                    hovered_code_language: view.hovered_code_language,
                    active_code_language: view.active_code_language_picker_block,
                    pinned_block: match view.pinned_hover_target {
                        Some(PinnedHoverTarget::Block(block_id)) => Some(block_id),
                        _ => None,
                    },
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
            HoverTriggers {
                images: image_hover_triggers,
                horizontal_rules: horizontal_rule_triggers,
            },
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
