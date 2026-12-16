use super::*;

impl RichDocumentView {
    pub(in super::super) fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let canvas_point = self.window_point_to_canvas(event.position);
        let viewport_width: f32 = self.last_viewport_bounds.size.width.into();
        if viewport_width <= 1.0 {
            return;
        }

        // Active image corner resize drag.
        if event.dragging()
            && let Some(drag) = self.image_resize_drag.as_mut()
        {
            let px_per_pt = pt_to_px(1.0, self.zoom).max(0.1);
            let dx_pt = (canvas_point.x - drag.start_canvas_point.x) / px_per_pt;
            let dy_pt = (canvas_point.y - drag.start_canvas_point.y) / px_per_pt;
            let raw_w = match drag.corner {
                ImageResizeCorner::TopLeft | ImageResizeCorner::BottomLeft => {
                    drag.initial_width_pt - dx_pt
                }
                ImageResizeCorner::TopRight | ImageResizeCorner::BottomRight => {
                    drag.initial_width_pt + dx_pt
                }
            };
            let raw_h = match drag.corner {
                ImageResizeCorner::TopLeft | ImageResizeCorner::TopRight => {
                    drag.initial_height_pt - dy_pt
                }
                ImageResizeCorner::BottomLeft | ImageResizeCorner::BottomRight => {
                    drag.initial_height_pt + dy_pt
                }
            };
            let horizontal =
                resolve_horizontal_metrics(viewport_width, &self.document.config, self.zoom);
            let max_width_pt = (horizontal.column_width / px_per_pt).max(60.0);
            let clamped_w = raw_w.clamp(24.0, max_width_pt);
            let (next_w, next_h) = if event.modifiers.shift {
                (clamped_w, raw_h.clamp(24.0, 1200.0))
            } else {
                let aspect = drag.initial_width_pt / drag.initial_height_pt.max(1.0);
                let locked_h = (clamped_w / aspect.max(0.05)).clamp(24.0, 1200.0);
                (locked_h * aspect, locked_h)
            };
            drag.current_width_pt = next_w.clamp(24.0, max_width_pt);
            drag.current_height_pt = next_h.clamp(24.0, 1200.0);
            cx.notify();
            return;
        }

        // Active table column border drag.
        if event.dragging()
            && let Some(drag) = self.table_column_drag.as_mut()
        {
            let col = drag.column_index;
            if let (Some(&left_w), Some(&right_w)) = (
                drag.initial_widths_px.get(col),
                drag.initial_widths_px.get(col + 1),
            ) {
                let min_col_px = pt_to_px(28.0, self.zoom);
                let min_delta = -(left_w - min_col_px).max(0.0);
                let max_delta = (right_w - min_col_px).max(0.0);
                let delta = (canvas_point.x - drag.start_canvas_x).clamp(min_delta, max_delta);
                drag.current_divider_x = drag.initial_divider_x + delta;
                cx.notify();
            }
            return;
        }

        let hit = if self.dragging && event.dragging() {
            let mut shaper = GpuiShaper::with_extensions(window, &self.extensions)
                .with_components(&self.document.components)
                .with_optional_font_resolver(self.font_resolver.as_deref())
                .with_ui_font_family(self.last_ui_font_family.clone())
                .with_image_assets(&self.asset_cache, self.asset_provider.is_some())
                .with_image_dimensions(&self.premeasurement.image_dimensions);
            self.flow.hit_test_canvas(
                canvas_point,
                &self.document,
                viewport_width,
                self.zoom,
                &mut shaper,
            )
        } else {
            // Visible blocks are already laid out in cache; avoid constructing GpuiShaper on hover.
            self.flow.hit_test_canvas_if_cached(
                canvas_point,
                &self.document,
                viewport_width,
                self.zoom,
            )
        };
        let hit = self.map_source_canvas_hit(canvas_point.y, hit);

        if let Some(origin) = self.drag_origin
            && event.dragging()
        {
            let delta_x = canvas_point.x - origin.x;
            let delta_y = canvas_point.y - origin.y;
            if delta_x * delta_x + delta_y * delta_y > 9.0 {
                self.drag_moved = true;
            }
        }

        if !self.dragging || !event.dragging() || !self.policy.can_select() {
            let next_image_handle = if self.policy.can_resize_images()
                && let Some(selected_img) = self.selected_image
                && let Some(image_rect) = self.flow.inline_object_rect_cached(
                    selected_img.block_id,
                    selected_img.object_id,
                    &self.document,
                    viewport_width,
                    self.zoom,
                ) {
                hit_test_image_resize_handle(image_rect, canvas_point)
            } else {
                None
            };

            let next_divider = if self.source.is_none()
                && self.policy.can_resize_table_columns()
                && next_image_handle.is_none()
            {
                self.flow.hit_test_table_column_border(
                    canvas_point,
                    &self.document,
                    viewport_width,
                    self.zoom,
                    5.0,
                )
            } else {
                None
            };

            let hovered_chip = hit.as_ref().is_some_and(|result| {
                if !self.policy.can_activate_smart_chips() {
                    return false;
                }
                let Some(object_id) = result.hit.inline_object else {
                    return false;
                };
                let Some(block_id) = result.pos.leaf_block_id() else {
                    return false;
                };
                self.document
                    .find_block(block_id)
                    .and_then(|block| block.kind.inline_content())
                    .and_then(|inline| inline.object_by_id(object_id))
                    .is_some_and(|entry| match &entry.object {
                        InlineObject::SmartChip { .. } => true,
                        InlineObject::Custom { kind, .. } => {
                            kind.as_ref() == crate::model::components::DROPDOWN_KIND
                        }
                        _ => false,
                    })
            });

            let hovered_image = hit.as_ref().and_then(|result| {
                let object_id = result.hit.inline_object?;
                let block_id = result.pos.leaf_block_id()?;
                let entry = self
                    .document
                    .find_block(block_id)
                    .and_then(|block| block.kind.inline_content())
                    .and_then(|inline| inline.object_by_id(object_id))?;
                match &entry.object {
                    InlineObject::Image { asset_id, .. }
                        if self.policy.editing.enabled
                            || matches!(
                                self.asset_cache.get(asset_id),
                                Some(LoadedAsset::Ready(_))
                            ) =>
                    {
                        Some(SelectedInlineImage {
                            block_id,
                            object_id,
                        })
                    }
                    _ => None,
                }
            });

            let hovered_code_copy = hit.as_ref().and_then(|result| {
                if self.policy.editing.enabled {
                    result.code_block_copy
                } else {
                    result.code_block_delete
                }
            });
            let hovered_code_delete = if self.policy.editing.enabled {
                hit.as_ref().and_then(|result| result.code_block_delete)
            } else {
                None
            };
            let pointer = hit.as_ref().is_some_and(|result| {
                (self.policy.can_collapse_headings() && result.toggled_heading.is_some())
                    || (self.policy.can_toggle_checklists() && result.toggled_checklist.is_some())
                    || (self.policy.can_format_blocks() && result.code_block_language.is_some())
            }) || (self.policy.can_copy_code() && hovered_code_copy.is_some())
                || hovered_code_delete.is_some()
                || hovered_chip;
            let hovered_link = hit.as_ref().is_some_and(|result| result.hit.link.is_some());
            let hovered_code_language = hit.as_ref().and_then(|result| result.code_block_language);
            let hovered_code_block = hit.as_ref().and_then(|result| {
                let block_id = result
                    .code_block_copy
                    .or(result.code_block_delete)
                    .or(result.code_block_language)
                    .or_else(|| result.pos.leaf_block_id())?;
                let is_code_block = self
                    .document
                    .find_block(block_id)
                    .is_some_and(|block| block.kind.code_block_data().is_some());
                if !is_code_block {
                    return None;
                }
                let rect = self.flow.block_rect_cached(
                    block_id,
                    &self.document,
                    viewport_width,
                    self.zoom,
                )?;
                rect.contains(canvas_point).then_some(block_id)
            });

            let hovered_horizontal_rule = if self.policy.editing.enabled {
                hit.as_ref().and_then(|result| {
                    let block_id = result.pos.top_level_block_id()?;
                    let is_hr = self
                        .document
                        .find_block(block_id)
                        .is_some_and(|block| block.kind.is_horizontal_rule());
                    if !is_hr {
                        return None;
                    }
                    let rect = self.flow.block_rect_cached(
                        block_id,
                        &self.document,
                        viewport_width,
                        self.zoom,
                    )?;
                    rect.contains(canvas_point).then_some(block_id)
                })
            } else {
                None
            };

            let hover_changed = next_image_handle != self.hovered_image_handle
                || hovered_image != self.hovered_image
                || next_divider != self.hovered_column_divider
                || pointer != self.hovered_pointer
                || hovered_link != self.hovered_link
                || hovered_code_block != self.hovered_code_block
                || hovered_code_copy != self.hovered_code_copy
                || hovered_code_delete != self.hovered_code_delete
                || hovered_code_language != self.hovered_code_language
                || hovered_horizontal_rule != self.hovered_horizontal_rule;
            if hover_changed {
                self.hovered_image_handle = next_image_handle;
                self.hovered_image = hovered_image;
                self.hovered_column_divider = next_divider;
                self.hovered_pointer = pointer;
                self.hovered_link = hovered_link;
                self.hovered_code_block = hovered_code_block;
                self.hovered_code_copy = hovered_code_copy;
                self.hovered_code_delete = hovered_code_delete;
                self.hovered_code_language = hovered_code_language;
                self.hovered_horizontal_rule = hovered_horizontal_rule;
                cx.notify();
            }
            if self.policy.editing.enabled {
                let col_strip_h = pt_to_px(4.5, self.zoom).max(5.0);
                let row_strip_w = pt_to_px(26.0, self.zoom).max(22.0);
                let col_hit = self.flow.hit_test_table_column_top(
                    canvas_point,
                    &self.document,
                    viewport_width,
                    self.zoom,
                    col_strip_h,
                );
                let row_hit = self.flow.hit_test_table_row_right(
                    canvas_point,
                    &self.document,
                    viewport_width,
                    self.zoom,
                    row_strip_w,
                );
                self.update_table_hover_controls(col_hit, row_hit, cx);
            }
            return;
        }

        let Some(hit) = hit else {
            return;
        };

        if let Some(anchor) = self.drag_anchor_pos.clone() {
            let next_selection =
                selection_from_drag_positions(&self.document, anchor, hit.pos, hit.affinity);
            if self.selection.as_ref() != Some(&next_selection) {
                self.dispatch_command(
                    RichCommand::SetSelection(Some(Box::new(next_selection))),
                    cx,
                );
            }
        }
    }

    pub(in super::super) fn handle_mouse_up(
        &mut self,
        _event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(drag) = self.image_resize_drag.take() {
            self.dispatch_command(
                RichCommand::ResizeInlineImage {
                    block_id: drag.block_id,
                    object_id: drag.object_id,
                    width_pt: drag.current_width_pt,
                    height_pt: drag.current_height_pt,
                },
                cx,
            );
            cx.notify();
            return;
        }

        if let Some(drag) = self.table_column_drag.take() {
            let delta = drag.current_divider_x - drag.initial_divider_x;
            if delta.abs() >= 1.0 && drag.column_index + 1 < drag.initial_widths_px.len() {
                let mut next_widths = drag.initial_widths_px;
                next_widths[drag.column_index] += delta;
                next_widths[drag.column_index + 1] -= delta;
                let total: f32 = next_widths.iter().sum::<f32>().max(1.0);
                let col_count = next_widths.len() as f32;
                let columns: Vec<ColumnSpec> = next_widths
                    .into_iter()
                    .map(|width| ColumnSpec::Ratio(((width / total) * col_count).max(0.05)))
                    .collect();
                self.dispatch_command(
                    RichCommand::SetTableColumns {
                        table_id: drag.table_id,
                        columns,
                    },
                    cx,
                );
            }
            cx.notify();
            return;
        }

        self.dragging = false;
        self.drag_origin = None;
        self.drag_anchor_pos = None;
        self.sync_selection_toolbar(cx);
        if !self.drag_moved
            && let Some((block_id, object_id)) = self.pending_chip.take()
        {
            self.dispatch_command(
                RichCommand::ActivateSmartChip {
                    block_id,
                    object_id,
                },
                cx,
            );
        } else {
            self.pending_chip = None;
        }

        if !self.drag_moved
            && let Some(href) = self.pending_link.take()
        {
            self.dispatch_command(RichCommand::OpenLink(href), cx);
        } else {
            self.pending_link = None;
        }
        if let Some(id) = self.pending_footnote.take()
            && !self.drag_moved
        {
            self.dispatch_command(
                RichCommand::Anchor(crate::model::anchors::AnchorCommand::RevealFootnote { id }),
                cx,
            );
        }
        self.drag_moved = false;
    }

    pub(in super::super) fn abort_canvas_selection(
        &mut self,
        _: &MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dragging = false;
        self.drag_origin = None;
        self.drag_anchor_pos = None;
        self.sync_selection_toolbar(cx);
        self.drag_moved = false;
        self.pending_chip = None;
        self.pending_link = None;
        self.pending_footnote = None;
        let resizing_image = self.image_resize_drag.take().is_some();
        let resizing_column = self.table_column_drag.take().is_some();
        if resizing_image || resizing_column {
            cx.notify();
        }
    }

    pub(in super::super) fn word_bounds_at(&self, pos: &DocPos) -> Option<(usize, usize)> {
        let text = if self.source.is_some() {
            self.source_line_text(pos)?
        } else {
            let block_id = pos.leaf_block_id()?;
            &self
                .document
                .find_block(block_id)?
                .kind
                .inline_content()?
                .text
        };
        for (start, word) in text.split_word_bound_indices() {
            let end = start + word.len();
            if pos.offset >= start && pos.offset <= end {
                return Some((start, end));
            }
        }
        None
    }

    /// Returns `(active_block_id, committed_text, active_effective_text)` for active-block IME scoping.
    pub(super) fn ime_active_block_text(&self) -> Option<(BlockId, String, String)> {
        let block_id = self
            .ime_preedit
            .as_ref()
            .map(|preedit| preedit.block_id)
            .or_else(|| {
                self.active_text_selection()
                    .and_then(|(_, focus, _)| focus.leaf_block_id())
            })?;
        let committed = self
            .document
            .find_block(block_id)?
            .kind
            .inline_content()?
            .text
            .clone();
        let effective = match self.ime_preedit.as_ref() {
            Some(preedit) if preedit.block_id == block_id => {
                let start = preedit.replace_range.start.min(committed.len());
                let end = preedit.replace_range.end.min(committed.len()).max(start);
                let mut combined =
                    String::with_capacity(committed.len() - (end - start) + preedit.text.len());
                combined.push_str(committed.get(..start).unwrap_or(""));
                combined.push_str(&preedit.text);
                combined.push_str(committed.get(end..).unwrap_or(""));
                combined
            }
            _ => committed.clone(),
        };
        Some((block_id, committed, effective))
    }

    pub(super) fn map_effective_range_to_committed(
        effective_range: Range<usize>,
        preedit: Option<&ImePreedit>,
        committed_len: usize,
    ) -> Range<usize> {
        let Some(preedit) = preedit else {
            let start = effective_range.start.min(committed_len);
            let end = effective_range.end.min(committed_len).max(start);
            return start..end;
        };
        let preedit_start = preedit.replace_range.start.min(committed_len);
        let preedit_end_committed = preedit
            .replace_range
            .end
            .min(committed_len)
            .max(preedit_start);
        let preedit_end_effective = preedit_start + preedit.text.len();

        let map_point = |offset: usize, is_end: bool| -> usize {
            if offset <= preedit_start {
                offset
            } else if offset >= preedit_end_effective {
                (preedit_end_committed + (offset - preedit_end_effective)).min(committed_len)
            } else if is_end {
                preedit_end_committed
            } else {
                preedit_start
            }
        };

        let start = map_point(effective_range.start, false);
        let end = map_point(effective_range.end, true).max(start);
        start..end
    }
}
