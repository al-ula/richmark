//! Mouse/scroll pointer interactions, GPUI IME (`EntityInputHandler`), and boundary helpers.

use super::*;

mod pointer_drag;
impl RichDocumentView {
    fn commit_input_range(
        &mut self,
        block_id: BlockId,
        offsets: Range<usize>,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let (Some(start), Some(end)) = (
            self.document.doc_pos_for_block(block_id, offsets.start),
            self.document.doc_pos_for_block(block_id, offsets.end),
        ) else {
            cx.notify();
            return;
        };
        self.dispatch_command(
            RichCommand::ReplaceText {
                range: Box::new(start..end),
                text,
            },
            cx,
        );
        cx.notify();
    }

    pub(super) fn handle_context_menu(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.canvas_drag.is_some() || !self.last_viewport_bounds.contains(&event.position) {
            return;
        }
        self.dismiss_hover_popup(cx);
        self.dismiss_table_controls(cx);
        self.dismiss_selection_toolbar(cx);
        self.dismiss_overlays_where(|spec| spec.dismiss.on_outside_click, cx);
        cx.emit(RichDocumentEvent::ContextMenuRequested {
            position: event.position,
            target: self.query(HitTestPoint(event.position)),
        });
    }

    pub(super) fn update_canvas_hover(
        &mut self,
        position: Option<GpuiPoint<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        self.canvas_hover_position = position;
        let hit = position.and_then(|position| self.query(HitTestPoint(position)));
        let target = hit.as_ref().map(|hit| hit.kind.clone());
        if target != self.hover_target {
            if self.emit_hover_events {
                cx.emit(RichDocumentEvent::HoverChanged {
                    target: target.clone(),
                });
            }
            self.hover_target = target;
        }
        let popup_target = self.resolve_hover_popup_target(hit.as_ref());
        self.update_hover_popup(popup_target, cx);
    }

    pub(crate) fn report_canvas_viewport(&mut self, cx: &mut Context<Self>) {
        let current = self.canvas_viewport_state();
        if current == self.last_reported_viewport {
            return;
        }
        self.last_reported_viewport = current;
        if self.canvas_hover_position.is_some() {
            self.update_canvas_hover(self.canvas_hover_position, cx);
        }
        let (scroll_x, scroll_y, zoom) = current;
        cx.emit(RichDocumentEvent::ViewportChanged {
            scroll_x,
            scroll_y,
            zoom,
        });
    }

    pub(super) fn canvas_viewport_state(&self) -> (f32, f32, f32) {
        (self.scroll_x, self.scroll_y, self.zoom)
    }

    pub(super) fn handle_scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (raw_x, raw_y): (f32, f32) = match event.delta {
            ScrollDelta::Pixels(pixels) => (pixels.x.into(), pixels.y.into()),
            ScrollDelta::Lines(lines) => (lines.x * 36.0, lines.y * 36.0),
        };
        let (delta_x, delta_y) = if event.modifiers.shift && raw_x.abs() < 0.01 {
            (raw_y, 0.0)
        } else {
            (raw_x, raw_y)
        };
        self.dismiss_hover_popup(cx);
        self.dismiss_table_controls(cx);
        self.dismiss_selection_toolbar(cx);
        self.dismiss_overlays_where(|spec| spec.dismiss.on_scroll, cx);
        self.dispatch_command(RichCommand::ScrollBy { delta_x, delta_y }, cx);
    }

    pub(super) fn handle_pinch(
        &mut self,
        event: &gpui_kit::PinchEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.last_viewport_bounds.contains(&event.position) || event.delta == 0.0 {
            return;
        }
        self.dismiss_hover_popup(cx);
        self.dismiss_table_controls(cx);
        self.dismiss_selection_toolbar(cx);
        self.dismiss_overlays_where(|spec| spec.dismiss.on_scroll, cx);
        let local = event.position - self.last_viewport_bounds.origin;
        self.dispatch_command(
            RichCommand::AdjustZoomAt {
                delta: self.zoom * event.delta,
                viewport_x: local.x.into(),
                viewport_y: local.y.into(),
            },
            cx,
        );
        cx.stop_propagation();
    }

    pub(crate) fn can_follow_link(&self, modifiers: gpui_kit::Modifiers) -> bool {
        if !self.policy.can_open_links() {
            return false;
        }
        match self.link_activation {
            LinkActivation::SingleClick => true,
            LinkActivation::ModifierInEditor => {
                !self.policy.editing.enabled || modifiers.platform || modifiers.control
            }
        }
    }

    pub(super) fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.canvas_drag.is_some() {
            cx.stop_propagation();
            return;
        }
        window.focus(&self.focus_handle, cx);
        self.dismiss_hover_popup(cx);
        self.dismiss_table_controls(cx);
        self.dismiss_selection_toolbar(cx);
        self.dismiss_overlays_where(|spec| spec.dismiss.on_outside_click, cx);
        self.ime_preedit = None;
        self.history.break_coalescing();
        let canvas_point = self.window_point_to_canvas(event.position);
        let viewport_width: f32 = self.last_viewport_bounds.size.width.into();

        // 1. Check corner drag-resize handles on the currently selected inline image.
        if self.policy.can_resize_images()
            && let Some(selected_img) = self.selected_image
            && let Some(image_rect) = self.flow.inline_object_rect_cached(
                selected_img.block_id,
                selected_img.object_id,
                &self.document,
                viewport_width,
                self.zoom,
            )
            && let Some(corner) = hit_test_image_resize_handle(image_rect, canvas_point)
            && let Some(InlineObject::Image {
                width_pt,
                height_pt,
                ..
            }) = self
                .document
                .find_block(selected_img.block_id)
                .and_then(|block| block.kind.inline_content())
                .and_then(|inline| inline.object_by_id(selected_img.object_id))
                .map(|entry| &entry.object)
        {
            let px_per_pt = pt_to_px(1.0, self.zoom).max(0.01);
            let initial_width_pt = if *width_pt > 0.0 {
                *width_pt
            } else {
                (image_rect.width / px_per_pt).max(1.0)
            };
            let initial_height_pt = if *height_pt > 0.0 {
                *height_pt
            } else {
                (image_rect.height / px_per_pt).max(1.0)
            };
            self.active_chip_popover = None;
            self.image_resize_drag = Some(ImageResizeDrag {
                block_id: selected_img.block_id,
                object_id: selected_img.object_id,
                corner,
                start_canvas_point: canvas_point,
                initial_width_pt,
                initial_height_pt,
                current_width_pt: initial_width_pt,
                current_height_pt: initial_height_pt,
            });
            cx.notify();
            return;
        }

        // 2. Check interactive table column divider dragging.
        if self.source.is_none()
            && self.policy.can_resize_table_columns()
            && let Some(divider) = self.flow.hit_test_table_column_border(
                canvas_point,
                &self.document,
                viewport_width,
                self.zoom,
                5.0,
            )
        {
            self.active_chip_popover = None;
            self.selected_image = None;
            self.pinned_hover_target = None;
            self.table_column_drag = Some(TableColumnDrag {
                table_id: divider.table_id,
                column_index: divider.column_index,
                start_canvas_x: canvas_point.x,
                initial_divider_x: divider.divider_x,
                current_divider_x: divider.divider_x,
                table_y: divider.table_y,
                table_height: divider.table_height,
                initial_widths_px: divider.column_widths_px,
            });
            cx.notify();
            return;
        }

        let mut shaper = GpuiShaper::with_extensions(window, &self.extensions)
            .with_components(&self.document.components)
            .with_optional_font_resolver(self.font_resolver.as_deref())
            .with_ui_font_family(self.last_ui_font_family.clone())
            .with_image_assets(&self.asset_cache, self.asset_provider.is_some())
            .with_image_dimensions(&self.premeasurement.image_dimensions);
        let hit = self.flow.hit_test_canvas(
            canvas_point,
            &self.document,
            viewport_width,
            self.zoom,
            &mut shaper,
        );
        let Some(hit) = self.map_source_canvas_hit(canvas_point.y, hit) else {
            self.selected_image = None;
            self.pinned_hover_target = None;
            self.active_chip_popover = None;
            cx.notify();
            return;
        };

        if self.policy.can_collapse_headings()
            && let Some(heading_id) = hit.toggled_heading
        {
            self.active_chip_popover = None;
            self.selected_image = None;
            self.pinned_hover_target = None;
            self.dispatch_command(RichCommand::ToggleHeadingCollapsed(heading_id), cx);
            return;
        }

        if self.policy.can_toggle_checklists()
            && let Some(checklist_id) = hit.toggled_checklist
        {
            self.active_chip_popover = None;
            self.selected_image = None;
            self.pinned_hover_target = None;
            self.dispatch_command(RichCommand::ToggleChecklistItem(checklist_id), cx);
            return;
        }

        let code_copy_hit = if self.policy.editing.enabled {
            hit.code_block_copy
        } else {
            hit.code_block_delete
        };
        if self.policy.can_copy_code()
            && let Some(code_block_id) = code_copy_hit
        {
            self.active_chip_popover = None;
            self.selected_image = None;
            self.pinned_hover_target = Some(PinnedHoverTarget::Block(code_block_id));
            self.dispatch_command(RichCommand::CopyCodeBlock(code_block_id), cx);
            return;
        }
        if self.policy.editing.enabled
            && let Some(block_id) = hit.code_block_delete
        {
            self.active_chip_popover = None;
            self.selected_image = None;
            self.pinned_hover_target = None;
            self.hovered_code_block = None;
            self.hovered_code_copy = None;
            self.hovered_code_delete = None;
            self.dispatch_command(RichCommand::DeleteBlock { block_id }, cx);
            return;
        }
        if self.policy.can_format_blocks()
            && let Some(block_id) = hit.code_block_language
        {
            self.active_chip_popover = None;
            self.selected_image = None;
            self.pinned_hover_target = Some(PinnedHoverTarget::Block(block_id));
            self.dispatch_command(RichCommand::ActivateCodeBlockLanguage { block_id }, cx);
            return;
        }

        if self.policy.editing.enabled
            && let Some(block_id) = hit.pos.top_level_block_id()
            && self
                .document
                .find_block(block_id)
                .is_some_and(|block| block.kind.is_horizontal_rule())
        {
            self.active_chip_popover = None;
            self.selected_image = None;
            self.update_selection(None, cx);
            self.pinned_hover_target = Some(PinnedHoverTarget::Block(block_id));
            cx.notify();
            return;
        }

        // Inspect clicked inline atomic objects (images for resize handles, smart chips for popovers).
        let clicked_object = hit.hit.inline_object.and_then(|object_id| {
            let block_id = hit.pos.leaf_block_id()?;
            let entry = self
                .document
                .find_block(block_id)?
                .kind
                .inline_content()?
                .object_by_id(object_id)?;
            Some((block_id, object_id, entry.object.clone()))
        });

        self.pending_footnote = clicked_object
            .as_ref()
            .and_then(|(_, _, object)| crate::model::anchors::footnote_reference_id(object));
        self.pending_chip = None;
        match clicked_object {
            Some((block_id, object_id, InlineObject::Image { asset_id, .. })) => {
                if self.policy.editing.enabled
                    && self.policy.can_resize_images()
                    && !self.is_image_unavailable(&asset_id)
                {
                    self.selected_image = Some(SelectedInlineImage {
                        block_id,
                        object_id,
                    });
                } else {
                    self.selected_image = None;
                }
                self.active_chip_popover = None;
                let has_menu = self.policy.editing.enabled
                    || matches!(self.asset_cache.get(&asset_id), Some(LoadedAsset::Ready(_)));
                self.pinned_hover_target = has_menu.then_some(PinnedHoverTarget::InlineObject {
                    block_id,
                    object_id,
                });
            }
            Some((block_id, object_id, InlineObject::SmartChip { .. }))
                if self.policy.can_activate_smart_chips() =>
            {
                self.selected_image = None;
                self.pinned_hover_target = None;
                self.pending_chip = Some((block_id, object_id));
            }
            Some((block_id, object_id, InlineObject::Custom { kind, .. }))
                if self.policy.can_activate_smart_chips()
                    && kind.as_ref() == crate::model::components::DROPDOWN_KIND =>
            {
                self.selected_image = None;
                self.pinned_hover_target = None;
                self.pending_chip = Some((block_id, object_id));
            }
            _ => {
                self.selected_image = None;
                self.active_chip_popover = None;
                let clicked_code_block = (self.policy.can_copy_code()
                    || self.policy.editing.enabled)
                    .then(|| hit.pos.leaf_block_id())
                    .flatten()
                    .filter(|block_id| {
                        self.document
                            .find_block(*block_id)
                            .is_some_and(|block| block.kind.code_block_data().is_some())
                    });
                self.pinned_hover_target = clicked_code_block.map(PinnedHoverTarget::Block);
            }
        }

        if self.policy.can_select() && event.click_count >= 2 {
            self.pending_link = None;
            self.pending_chip = None;
            self.drag_origin = None;
            self.drag_moved = false;
            self.dragging = false;
            if self.dispatch_command(RichCommand::SelectWordAt(hit.pos.clone()), cx)
                == CommandOutcome::Executed
            {
                return;
            }
        }

        self.pending_link = if self.can_follow_link(event.modifiers) {
            hit.hit.link.map(|link| link.href)
        } else {
            None
        };
        self.drag_origin = Some(canvas_point);
        self.drag_moved = false;

        if !self.policy.can_select() {
            self.drag_anchor_pos = None;
            self.dragging = false;
            cx.notify();
            return;
        }

        let next_selection = if event.modifiers.shift
            && let Some(DocumentSelection::Text { anchor, .. }) = self.selection.clone()
        {
            self.drag_anchor_pos = Some(anchor.clone());
            selection_from_drag_positions(&self.document, anchor, hit.pos, hit.affinity)
        } else {
            self.drag_anchor_pos = Some(hit.pos.clone());
            DocumentSelection::caret(hit.pos, hit.affinity)
        };
        self.dragging = true;
        self.dispatch_command(
            RichCommand::SetSelection(Some(Box::new(next_selection))),
            cx,
        );
        cx.notify();
    }
}

mod platform_input;
pub(super) use platform_input::{
    next_grapheme_boundary, next_word_boundary, previous_grapheme_boundary, previous_word_boundary,
};

mod drag_geometry;
pub(crate) use drag_geometry::image_resize_handle_rects;
pub(super) use drag_geometry::{
    extract_clipboard_fragment, extract_clipboard_html, is_external_uri, last_text_pos_in_nodes,
    table_cell_of,
};
use drag_geometry::{hit_test_image_resize_handle, selection_from_drag_positions};
