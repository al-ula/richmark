use super::*;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RichScrollMetrics {
    pub viewport_bounds: Bounds<Pixels>,
    pub content_size: GpuiSize<Pixels>,
    pub scroll_x: f32,
    pub scroll_y: f32,
    pub pending_scroll: Option<(f32, f32)>,
}

#[derive(Clone, Default)]
pub(crate) struct RichScrollbarHandle(Rc<Cell<RichScrollMetrics>>);

impl RichScrollbarHandle {
    pub(super) fn sync_from_view(
        &self,
        viewport_bounds: Bounds<Pixels>,
        canvas_width: f32,
        total_height: f32,
        scroll_x: f32,
        scroll_y: f32,
    ) {
        let viewport_width = f32::from(viewport_bounds.size.width).max(0.0);
        let viewport_height = f32::from(viewport_bounds.size.height).max(0.0);
        // Avoid showing a scrollbar for sub-pixel layout rounding when content fits.
        let content_width = if canvas_width > viewport_width + 1.0 {
            canvas_width
        } else {
            viewport_width
        };
        let content_height = if total_height > viewport_height + 1.0 {
            total_height
        } else {
            viewport_height
        };
        let mut metrics = self.0.get();
        metrics.viewport_bounds = viewport_bounds;
        metrics.content_size = size(px(content_width), px(content_height));
        if metrics.pending_scroll.is_none() {
            metrics.scroll_x = scroll_x;
            metrics.scroll_y = scroll_y;
        }
        self.0.set(metrics);
    }

    pub(super) fn take_pending_scroll(&self) -> Option<(f32, f32)> {
        let mut metrics = self.0.get();
        let pending = metrics.pending_scroll.take()?;
        self.0.set(metrics);
        Some(pending)
    }
}

impl ScrollbarHandle for RichScrollbarHandle {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.0.get().viewport_bounds
    }

    fn offset(&self) -> GpuiPoint<Pixels> {
        let metrics = self.0.get();
        point(px(-metrics.scroll_x), px(-metrics.scroll_y))
    }

    fn set_offset(&self, offset: GpuiPoint<Pixels>) {
        let mut metrics = self.0.get();
        let max_x = (f32::from(metrics.content_size.width)
            - f32::from(metrics.viewport_bounds.size.width))
        .max(0.0);
        let max_y = (f32::from(metrics.content_size.height)
            - f32::from(metrics.viewport_bounds.size.height))
        .max(0.0);
        let next_x = (-f32::from(offset.x)).clamp(0.0, max_x);
        let next_y = (-f32::from(offset.y)).clamp(0.0, max_y);
        metrics.scroll_x = next_x;
        metrics.scroll_y = next_y;
        metrics.pending_scroll = Some((next_x, next_y));
        self.0.set(metrics);
    }

    fn content_size(&self) -> GpuiSize<Pixels> {
        self.0.get().content_size
    }
}

impl RichDocumentView {
    pub(super) fn apply_zoom(
        &mut self,
        target_zoom: f32,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        self.apply_zoom_at(target_zoom, None, cx)
    }

    pub(super) fn apply_zoom_at(
        &mut self,
        target_zoom: f32,
        viewport_point: Option<Point>,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        if !target_zoom.is_finite() {
            return CommandOutcome::NoOp;
        }
        let clamped = target_zoom.clamp(0.5, 2.0);
        if (clamped - self.zoom).abs() < 0.001 {
            return CommandOutcome::NoOp;
        }
        let ratio = clamped / self.zoom;
        let point = viewport_point.filter(|point| point.x.is_finite() && point.y.is_finite());
        let anchor = self
            .flow
            .capture_anchor(self.scroll_y + point.map_or(0.0, |point| point.y))
            .map(|mut anchor| {
                if let Some(point) = point {
                    anchor.local_y_offset = anchor.local_y_offset * ratio - point.y;
                }
                anchor
            });
        if let Some(point) = point {
            let width = self.last_viewport_bounds.size.width.into();
            let layout = &self.document.config;
            let before = resolve_horizontal_metrics(width, layout, self.zoom);
            let after = resolve_horizontal_metrics(width, layout, clamped);
            self.scroll_x =
                after.column_x + (self.scroll_x + point.x - before.column_x) * ratio - point.x;
        }
        self.zoom = clamped;
        self.resync_layout_with_anchor(anchor);
        cx.notify();
        CommandOutcome::Executed
    }

    pub(super) fn resync_layout_with_anchor(
        &mut self,
        anchor: Option<crate::layout::flow::ScrollAnchor>,
    ) {
        self.premeasurement.mark_dirty();
        let viewport_width: f32 = self.last_viewport_bounds.size.width.into();
        let viewport_height: f32 = self.last_viewport_bounds.size.height.into();
        if viewport_width <= 1.0 {
            return;
        }
        self.flow
            .sync_document(&self.document, viewport_width, self.zoom);
        if let Some(captured) = anchor {
            self.scroll_y = self.flow.restore_anchor(captured, viewport_height);
        }
        let horizontal =
            resolve_horizontal_metrics(viewport_width, &self.document.config, self.zoom);
        let max_scroll_x = (horizontal.canvas_width - viewport_width).max(0.0);
        self.scroll_x = self.scroll_x.clamp(0.0, max_scroll_x);
    }

    /// Returns the last painted window-space bounds of the document viewport, or `None` before
    /// the first layout pass.
    pub(in super::super) fn viewport_bounds(&self) -> Option<Bounds<Pixels>> {
        let width: f32 = self.last_viewport_bounds.size.width.into();
        let height: f32 = self.last_viewport_bounds.size.height.into();
        (width > 1.0 && height > 1.0).then_some(self.last_viewport_bounds)
    }

    /// Returns the window-space bounds of the active caret (or focus edge of a range selection)
    /// using the latest cached block layout, suitable for anchoring popovers or slash menus.
    pub(super) fn caret_bounds(&self) -> Option<Bounds<Pixels>> {
        let viewport = self.viewport_bounds()?;
        let viewport_width: f32 = viewport.size.width.into();
        let (focus, affinity) = match self.selection.as_ref()? {
            DocumentSelection::Text {
                focus, affinity, ..
            } => (focus.clone(), *affinity),
            DocumentSelection::TableCells {
                table_id,
                focus_cell,
                ..
            } => (
                self.first_pos_in_table_cell(*table_id, *focus_cell)?,
                Affinity::Downstream,
            ),
        };
        let canvas_rect = self.flow.cached_caret_rect(
            &focus,
            affinity,
            &self.document,
            viewport_width,
            self.zoom,
        )?;
        Some(self.canvas_rect_to_window(canvas_rect))
    }

    /// Returns window-space rectangles covering the active text or table-cell selection using
    /// the latest cached block layouts.
    pub(super) fn selection_rects(&self) -> Vec<Bounds<Pixels>> {
        let Some(viewport) = self.viewport_bounds() else {
            return Vec::new();
        };
        let Some(selection) = self.selection.as_ref() else {
            return Vec::new();
        };
        let viewport_width: f32 = viewport.size.width.into();
        self.flow
            .cached_selection_rects(selection, &self.document, viewport_width, self.zoom)
            .into_iter()
            .map(|rect| self.canvas_rect_to_window(rect))
            .collect()
    }

    /// Returns the window-space bounding box of the active selection (falling back to
    /// [`Self::caret_bounds`] when collapsed), suitable for anchoring floating toolbars.
    pub(super) fn selection_bounds(&self) -> Option<Bounds<Pixels>> {
        let rects = self.selection_rects();
        let Some(first) = rects.first() else {
            return self.caret_bounds();
        };
        let mut min_x: f32 = first.origin.x.into();
        let mut min_y: f32 = first.origin.y.into();
        let mut max_x: f32 = min_x + f32::from(first.size.width);
        let mut max_y: f32 = min_y + f32::from(first.size.height);
        for rect in rects.iter().skip(1) {
            let x: f32 = rect.origin.x.into();
            let y: f32 = rect.origin.y.into();
            let right = x + f32::from(rect.size.width);
            let bottom = y + f32::from(rect.size.height);
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(right);
            max_y = max_y.max(bottom);
        }
        Some(Bounds::new(
            point(px(min_x), px(min_y)),
            size(px((max_x - min_x).max(0.0)), px((max_y - min_y).max(0.0))),
        ))
    }

    pub(super) fn canvas_rect_to_window(&self, rect: Rect) -> Bounds<Pixels> {
        let origin_x: f32 = self.last_viewport_bounds.origin.x.into();
        let origin_y: f32 = self.last_viewport_bounds.origin.y.into();
        Bounds::new(
            point(
                px(origin_x + rect.x - self.scroll_x),
                px(origin_y + rect.y - self.scroll_y),
            ),
            size(px(rect.width), px(rect.height)),
        )
    }

    pub(super) fn handle_tab_action(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(context) = self.active_table_context() {
            let at_final_cell = forward
                && matches!(
                    self.document.next_table_cell_pos(
                        context.table_id,
                        context.row,
                        context.cell_index,
                        true,
                    ),
                    Some(crate::model::transaction::TableCellStep::AtBoundary)
                );
            if at_final_cell && self.policy.editing.enabled {
                self.dispatch_command(RichCommand::InsertTableRow { after: true }, cx);
            } else {
                self.dispatch_command(RichCommand::NavigateTableCell { forward }, cx);
            }
            return;
        }
        let command = if forward {
            RichCommand::Indent
        } else {
            RichCommand::Outdent
        };
        self.dispatch_command(command, cx);
    }

    pub(super) fn handle_page_scroll_action(&mut self, scroll_up: bool, cx: &mut Context<Self>) {
        let viewport_height: f32 = self.last_viewport_bounds.size.height.into();
        if viewport_height <= 0.0 {
            return;
        }
        self.dismiss_overlays_where(|spec| spec.dismiss.on_scroll, cx);
        let delta_y = if scroll_up {
            viewport_height
        } else {
            -viewport_height
        };
        self.dispatch_command(
            RichCommand::ScrollBy {
                delta_x: 0.0,
                delta_y,
            },
            cx,
        );
    }

    pub(super) fn window_point_to_canvas(&self, position: GpuiPoint<Pixels>) -> Point {
        let origin_x: f32 = self.last_viewport_bounds.origin.x.into();
        let origin_y: f32 = self.last_viewport_bounds.origin.y.into();
        let px_x: f32 = position.x.into();
        let px_y: f32 = position.y.into();
        Point::new(
            px_x - origin_x + self.scroll_x,
            px_y - origin_y + self.scroll_y,
        )
    }
}

impl Focusable for RichDocumentView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl RichDocumentView {
    pub(crate) fn apply_pending_scrollbar_scroll(&mut self) -> bool {
        let Some((scroll_x, scroll_y)) = self.scrollbar_handle.take_pending_scroll() else {
            return false;
        };
        self.scroll_x = scroll_x;
        self.scroll_y = scroll_y;
        true
    }

    pub(crate) fn sync_scrollbar_handle(
        &self,
        viewport_bounds: Bounds<Pixels>,
        canvas_width: f32,
        total_height: f32,
    ) {
        self.scrollbar_handle.sync_from_view(
            viewport_bounds,
            canvas_width,
            total_height,
            self.scroll_x,
            self.scroll_y,
        );
    }
}
