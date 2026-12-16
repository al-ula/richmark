use super::*;

impl<B: GlyphBackend> FlowLayout<B> {
    pub fn is_visible(&self, block_idx: usize) -> bool {
        self.visibility.get(block_idx).copied().unwrap_or(false)
    }

    pub(super) fn next_visible_from(&self, start_idx: usize) -> usize {
        self.next_visible
            .get(start_idx)
            .copied()
            .unwrap_or(self.visibility.len())
    }

    fn rebuild_next_visible(&mut self) {
        let len = self.visibility.len();
        self.next_visible.resize(len, len);
        let mut next = len;
        for idx in (0..len).rev() {
            if self.visibility[idx] {
                next = idx;
            }
            self.next_visible[idx] = next;
        }
    }

    /// Invalidates all cached block layouts without modifying [`Document`].
    pub fn invalidate_all(&mut self) {
        self.cache.invalidate_all_layouts();
        for metric in &mut self.metrics {
            metric.measured = false;
        }
        self.sync_dirty = true;
    }

    /// Invalidates cached layout for `block_id` (and any enclosing top-level block) without
    /// modifying [`Document`] or bumping block versions.
    pub fn invalidate_block(&mut self, doc: &Document, block_id: BlockId) {
        self.cache.invalidate_block(block_id);
        if let Some(index) = self.id_to_index.get(&block_id).copied() {
            if let Some(metric) = self.metrics.get_mut(index) {
                metric.measured = false;
            }
            self.sync_dirty = true;
            return;
        }
        if let Some(path) = doc.path_for_block(block_id)
            && let Some(top_id) = path.first().map(|segment| match *segment {
                PathSegment::Block(id) | PathSegment::TableCell { table_id: id, .. } => id,
            })
            && let Some(&index) = self.id_to_index.get(&top_id)
        {
            self.cache.invalidate_block(top_id);
            if let Some(metric) = self.metrics.get_mut(index) {
                metric.measured = false;
            }
            self.sync_dirty = true;
            return;
        }
        for (index, top_block) in doc.blocks.iter().enumerate() {
            if block_contains_id(top_block, block_id) {
                self.cache.invalidate_block(top_block.id);
                if let Some(metric) = self.metrics.get_mut(index) {
                    metric.measured = false;
                }
                self.sync_dirty = true;
                break;
            }
        }
    }

    /// Projects ranges out of a plain source paragraph while preserving source coordinates.
    #[cfg(feature = "gpui")]
    pub(crate) fn set_source_hidden_ranges(
        &mut self,
        doc: &Document,
        block_id: BlockId,
        ranges: &[std::ops::Range<usize>],
    ) {
        if self.cache.set_source_hidden_ranges(block_id, ranges) {
            self.invalidate_block(doc, block_id);
        }
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn set_source_hidden_blocks(&mut self, ranges: Vec<std::ops::Range<usize>>) {
        if self.source_hidden_blocks != ranges {
            self.source_hidden_blocks = ranges;
            self.sync_dirty = true;
        }
    }

    /// Synchronizes structural metadata and height estimates with `doc`.
    pub fn sync_document(&mut self, doc: &Document, viewport_width: f32, zoom: f32) {
        let viewport_width_bits = viewport_width.to_bits();
        let zoom_bits = zoom.to_bits();
        if !self.sync_dirty
            && !self.presentation_dirty
            && self.synced_doc_generation == doc.sync_generation.value()
            && self.synced_doc_len == doc.blocks.len()
            && self.synced_viewport_width_bits == viewport_width_bits
            && self.synced_zoom_bits == zoom_bits
            && self.synced_config == doc.config
            && self.synced_stylesheet == doc.stylesheet
        {
            return;
        }
        let horizontal = resolve_horizontal_metrics(viewport_width, &doc.config, zoom);
        self.paged_sheet = horizontal.paged_sheet;
        if let Some(sheet) = horizontal.paper_sheet {
            self.top_padding_px = sheet.top_y + sheet.margin_top;
            self.bottom_padding_px = sheet.margin_bottom + sheet.desk_margin;
            self.min_total_height_px = match sheet.min_height {
                ResolvedPaperMinHeight::FixedPx(height_px) => {
                    sheet.top_y + height_px + sheet.desk_margin
                }
                ResolvedPaperMinHeight::Content | ResolvedPaperMinHeight::Viewport => 0.0,
            };
        } else if let Some(paged) = horizontal.paged_sheet {
            self.top_padding_px = paged.top_y + paged.margin_top;
            self.bottom_padding_px = paged.margin_bottom + paged.desk_margin;
            self.min_total_height_px = paged.top_y + paged.page_height + paged.desk_margin;
        } else {
            self.top_padding_px = pt_to_px(doc.config.fill_margins_pt.top.max(0.0), zoom);
            self.bottom_padding_px = pt_to_px(doc.config.fill_margins_pt.bottom.max(0.0), zoom);
            self.min_total_height_px = 0.0;
        }

        let active_margins_pt = doc.config.active_margins_pt();
        let presentation_changed = std::mem::take(&mut self.presentation_dirty);
        let zoom_changed = (zoom - self.last_zoom).abs() > 0.001;
        let geometry_changed = presentation_changed
            || (horizontal.column_width - self.last_column_width).abs() > 0.5
            || zoom_changed
            || doc.config.horizontal_layout != self.last_horizontal_layout
            || active_margins_pt != self.last_margins_pt;
        self.last_column_width = horizontal.column_width;
        self.last_zoom = zoom;
        self.last_horizontal_layout = doc.config.horizontal_layout;
        self.last_margins_pt = active_margins_pt;

        let effective_sheet = self.effective_stylesheet(&doc.stylesheet);

        let prev_metrics: HashMap<BlockId, BlockMetrics> = self
            .block_ids
            .iter()
            .copied()
            .zip(self.metrics.iter().copied())
            .collect();

        self.visibility = effective_visibility_mask(doc, &self.heading_collapse_overrides);
        for range in &self.source_hidden_blocks {
            if let Some(covered) = self.visibility.get_mut(range.clone()) {
                covered.fill(false);
            }
        }
        self.rebuild_next_visible();
        self.cache.sync_ordered_markers(doc);
        self.list_markers.resize(doc.blocks.len(), None);
        self.block_ids = doc.blocks.iter().map(|b| b.id).collect();
        self.block_flags = doc
            .blocks
            .iter()
            .map(pagination::PaginationBlockFlags::from_block)
            .collect();
        self.id_to_index.clear();
        for (i, id) in self.block_ids.iter().copied().enumerate() {
            self.id_to_index.insert(id, i);
        }
        self.cache
            .prune_for_document(&self.id_to_index, doc, zoom_changed.then_some(zoom));
        self.leaf_order.clear();
        for (order_index, leaf_block) in doc.collect_leaf_blocks().into_iter().enumerate() {
            self.leaf_order.insert(leaf_block.id, order_index);
        }

        self.metrics.clear();
        self.metrics.reserve(doc.blocks.len());

        for block in &doc.blocks {
            let (_, max_w) =
                resolve_block_horizontal_span(viewport_width, &doc.config, block.width_mode, zoom);
            if let Some(cached) = self.cache.get_cached(block.id, block.version, max_w, zoom) {
                self.metrics.push(BlockMetrics {
                    content_height: cached.height,
                    space_before: cached.space_before_px,
                    space_after: cached.space_after_px,
                    measured: true,
                });
            } else if !geometry_changed && let Some(prev) = prev_metrics.get(&block.id) {
                self.metrics.push(*prev);
            } else {
                self.metrics.push(estimate_block_metrics(
                    block,
                    &effective_sheet,
                    self.cache.chrome_metrics(),
                    max_w,
                    zoom,
                    &self.image_dimensions,
                    self.leaf_height_estimator.as_deref(),
                ));
            }
        }

        self.rebuild_height_index();
        self.sync_dirty = false;
        self.synced_doc_generation = doc.sync_generation.value();
        self.synced_doc_len = doc.blocks.len();
        self.synced_viewport_width_bits = viewport_width_bits;
        self.synced_zoom_bits = zoom_bits;
        self.synced_config = doc.config.clone();
        self.synced_stylesheet = doc.stylesheet.clone();
    }

    #[cfg(any(feature = "gpui", test))]
    pub(crate) fn mark_text_edits(
        &mut self,
        doc: &Document,
        viewport_width: f32,
        zoom: f32,
        dirty_blocks: &[BlockId],
    ) -> bool {
        if viewport_width <= 1.0 || self.needs_geometry_sync(doc, viewport_width, zoom) {
            return false;
        }
        // Transactions also mark the ancestors dirty. Keep their last measured heights
        // until reflow so scroll anchors don't move on an estimate.
        for id in dirty_blocks {
            if let Some(&index) = self.id_to_index.get(id)
                && let Some(metric) = self.metrics.get_mut(index)
            {
                metric.measured = false;
            }
        }
        self.synced_doc_generation = doc.sync_generation.value();
        true
    }

    pub fn capture_anchor(&self, scroll_y: f32) -> Option<ScrollAnchor> {
        if self.block_ids.is_empty() {
            return None;
        }
        let content_y = (scroll_y - self.top_padding_px).max(0.0);
        let idx = self.next_visible_from(self.height_index.index_at_y(content_y));
        if idx >= self.block_ids.len() {
            return None;
        }
        let block_top = self.block_y(idx);
        Some(ScrollAnchor {
            block_id: self.block_ids[idx],
            local_y_offset: scroll_y - block_top,
        })
    }

    pub fn restore_anchor(&self, anchor: ScrollAnchor, viewport_height: f32) -> f32 {
        let max_scroll = (self.total_height() - viewport_height).max(0.0);
        if let Some(top) = self.block_y_by_id(anchor.block_id) {
            (top + anchor.local_y_offset).clamp(0.0, max_scroll)
        } else {
            0.0
        }
    }

    /// Ensures all blocks inside `[scroll_y - overscan, scroll_y + viewport_h + overscan]`
    /// are measured and returns them in visual top-to-bottom order.
    #[allow(clippy::too_many_arguments)]
    pub fn layout_visible_blocks<S: TextShaper<Backend = B>>(
        &mut self,
        doc: &Document,
        scroll_y: f32,
        viewport_width: f32,
        viewport_height: f32,
        overscan: f32,
        zoom: f32,
        shaper: &mut S,
    ) -> Vec<VisibleBlock<B>> {
        if doc.blocks.is_empty() {
            return Vec::new();
        }
        self.sync_geometry_if_needed(doc, viewport_width, zoom);

        let start_y = (scroll_y - overscan - self.top_padding_px).max(0.0);
        let end_y = (scroll_y + viewport_height + overscan - self.top_padding_px).max(0.0);

        let start_idx = self.height_index.index_at_y(start_y);
        let mut idx = self.next_visible_from(start_idx);
        let mut measured_indices = Vec::new();
        let effective_sheet = self.effective_stylesheet(&doc.stylesheet);

        let mut any_changed_for_pagination = false;
        while idx < doc.blocks.len() {
            let y_rel = self.height_index.prefix_sum(idx);
            if y_rel > end_y && !measured_indices.is_empty() {
                break;
            }
            let block = &doc.blocks[idx];
            let (x, max_w) =
                resolve_block_horizontal_span(viewport_width, &doc.config, block.width_mode, zoom);
            let marker = self.list_markers[idx].as_deref();
            let layout = self.cache.get_or_layout(
                block,
                marker,
                &effective_sheet,
                &doc.config,
                max_w,
                zoom,
                shaper,
            );
            let changed = !self.metrics[idx].measured
                || (self.metrics[idx].content_height - layout.height).abs() > 0.05;
            if changed {
                self.metrics[idx] = BlockMetrics {
                    content_height: layout.height,
                    space_before: layout.space_before_px,
                    space_after: layout.space_after_px,
                    measured: true,
                };
                if self.paged_sheet.is_some() {
                    any_changed_for_pagination = true;
                } else {
                    self.update_slot_and_prev_neighbor(idx);
                }
            }
            measured_indices.push((idx, x, layout));
            idx = self.next_visible_from(idx + 1);
        }

        if any_changed_for_pagination {
            self.rebuild_height_index();
        }

        measured_indices
            .into_iter()
            .map(|(block_index, x, layout)| {
                let id = doc.blocks[block_index].id;
                let effective_layout = self.effective_block_layout(id, layout);
                VisibleBlock {
                    block_index,
                    id,
                    x,
                    y: self.block_y(block_index),
                    layout: effective_layout,
                }
            })
            .collect()
    }

    pub(super) fn sync_geometry_if_needed(
        &mut self,
        doc: &Document,
        viewport_width: f32,
        zoom: f32,
    ) {
        if self.needs_geometry_sync(doc, viewport_width, zoom) {
            self.sync_document(doc, viewport_width, zoom);
        }
    }

    pub(super) fn needs_geometry_sync(
        &self,
        doc: &Document,
        viewport_width: f32,
        zoom: f32,
    ) -> bool {
        let horizontal = resolve_horizontal_metrics(viewport_width, &doc.config, zoom);
        self.presentation_dirty
            || self.block_ids.len() != doc.blocks.len()
            || (horizontal.column_width - self.last_column_width).abs() > 0.5
            || (zoom - self.last_zoom).abs() > 0.001
            || doc.config.horizontal_layout != self.last_horizontal_layout
            || doc.config.active_margins_pt() != self.last_margins_pt
    }

    /// Measures the top-level block containing `pos`, including off-screen nested table cells,
    /// and returns the resulting canvas-space caret rectangle.
    pub fn measure_caret_rect<S: TextShaper<Backend = B>>(
        &mut self,
        doc: &Document,
        pos: &DocPos,
        affinity: Affinity,
        viewport_width: f32,
        zoom: f32,
        shaper: &mut S,
    ) -> Option<Rect> {
        self.sync_geometry_if_needed(doc, viewport_width, zoom);
        let top_id = pos.top_level_block_id()?;
        let leaf_id = pos.leaf_block_id()?;
        let idx = *self.id_to_index.get(&top_id)?;
        if !self.is_visible(idx) {
            return None;
        }
        let block = doc.blocks.get(idx)?;
        let (block_x, max_w) =
            resolve_block_horizontal_span(viewport_width, &doc.config, block.width_mode, zoom);
        let marker = self.list_markers.get(idx).and_then(Option::as_deref);
        let effective_sheet = self.effective_stylesheet(&doc.stylesheet);
        let layout = self.cache.get_or_layout(
            block,
            marker,
            &effective_sheet,
            &doc.config,
            max_w,
            zoom,
            shaper,
        );
        self.metrics[idx] = BlockMetrics {
            content_height: layout.height,
            space_before: layout.space_before_px,
            space_after: layout.space_after_px,
            measured: true,
        };
        self.update_slot_and_prev_neighbor(idx);
        let layout = self.effective_block_layout(block.id, layout);
        let (paragraph, origin) =
            find_leaf_paragraph(&layout, leaf_id, Point::new(block_x, self.block_y(idx)))?;
        Some(
            paragraph
                .caret_rect(pos.offset, affinity)
                .translate(origin.x, origin.y),
        )
    }

    pub fn hit_test_canvas<S: TextShaper<Backend = B>>(
        &mut self,
        canvas_point: Point,
        doc: &Document,
        viewport_width: f32,
        zoom: f32,
        shaper: &mut S,
    ) -> Option<CanvasHitResult> {
        let idx = self.canvas_block_index(canvas_point.y, doc.blocks.len())?;

        let block = &doc.blocks[idx];
        let (bx, max_w) =
            resolve_block_horizontal_span(viewport_width, &doc.config, block.width_mode, zoom);
        let by = self.block_y(idx);
        let marker = self.list_markers[idx].as_deref();
        let effective_sheet = self.effective_stylesheet(&doc.stylesheet);
        let layout = self.cache.get_or_layout(
            block,
            marker,
            &effective_sheet,
            &doc.config,
            max_w,
            zoom,
            shaper,
        );
        let layout = self.effective_block_layout(block.id, layout);
        let local = Point::new(canvas_point.x - bx, canvas_point.y - by);

        // Check interactive block chrome hit targets (heading chevron, checklist box, code copy button).
        if let Some(chrome_hit) = hit_test_block_chrome(&layout, local, block.id, true) {
            return Some(chrome_hit);
        }

        if let Some(hit) = layout.hit_test_local(local) {
            return Some(CanvasHitResult {
                pos: DocPos::top_level(block.id, hit.offset),
                affinity: hit.affinity,
                hit,
                toggled_heading: None,
                toggled_checklist: None,
                code_block_copy: None,
                code_block_delete: None,
                code_block_language: None,
            });
        }

        let mut path_prefix = smallvec::SmallVec::new();
        hit_test_layout_recursive(&layout, local, &mut path_prefix)
    }

    /// Hit-tests `canvas_point` using only already-cached block layouts (zero shaper construction).
    pub fn hit_test_canvas_if_cached(
        &self,
        canvas_point: Point,
        doc: &Document,
        viewport_width: f32,
        zoom: f32,
    ) -> Option<CanvasHitResult> {
        let idx = self.canvas_block_index(canvas_point.y, doc.blocks.len())?;
        let block = &doc.blocks[idx];
        let (bx, max_w) =
            resolve_block_horizontal_span(viewport_width, &doc.config, block.width_mode, zoom);
        let by = self.block_y(idx);
        let layout = self
            .cache
            .get_cached(block.id, block.version, max_w, zoom)?;
        let layout = self.effective_block_layout(block.id, layout);
        let local = Point::new(canvas_point.x - bx, canvas_point.y - by);

        if let Some(chrome_hit) = hit_test_block_chrome(&layout, local, block.id, true) {
            return Some(chrome_hit);
        }
        if let Some(hit) = layout.hit_test_local(local) {
            return Some(CanvasHitResult {
                pos: DocPos::top_level(block.id, hit.offset),
                affinity: hit.affinity,
                hit,
                toggled_heading: None,
                toggled_checklist: None,
                code_block_copy: None,
                code_block_delete: None,
                code_block_language: None,
            });
        }
        let mut path_prefix = smallvec::SmallVec::new();
        hit_test_layout_recursive(&layout, local, &mut path_prefix)
    }

    pub(crate) fn canvas_block_index(&self, canvas_y: f32, block_count: usize) -> Option<usize> {
        if block_count == 0 {
            return None;
        }
        let content_y = (canvas_y - self.top_padding_px).max(0.0);
        let index = self.next_visible_from(self.height_index.index_at_y(content_y));
        if index < block_count {
            Some(index)
        } else {
            (0..block_count).rev().find(|&index| self.is_visible(index))
        }
    }

    /// Hit-tests internal vertical column dividers of cached top-level tables within `tolerance_px`.
    pub fn hit_test_table_column_border(
        &self,
        canvas_point: Point,
        doc: &Document,
        viewport_width: f32,
        zoom: f32,
        tolerance_px: f32,
    ) -> Option<TableColumnDividerHit> {
        if doc.blocks.is_empty() {
            return None;
        }
        let content_y = (canvas_point.y - self.top_padding_px).max(0.0);
        let idx = self.height_index.index_at_y(content_y);
        let block = doc.blocks.get(idx)?;
        if !self.is_visible(idx) || block.kind.table_block().is_none() {
            return None;
        }
        let layout = self.cache.get_latest(block.id)?;
        let table = layout.table_layout()?;
        if table.column_widths.len() < 2 {
            return None;
        }
        let content_origin = layout.content_origin();
        let (block_x, _) =
            resolve_block_horizontal_span(viewport_width, &doc.config, block.width_mode, zoom);
        let block_y = self.block_y(idx) + content_origin.y;
        if canvas_point.y < block_y || canvas_point.y > block_y + table.total_height {
            return None;
        }

        let mut acc_x = block_x + content_origin.x;
        for (column_index, &width) in table
            .column_widths
            .iter()
            .take(table.column_widths.len() - 1)
            .enumerate()
        {
            acc_x += width;
            if (canvas_point.x - acc_x).abs() <= tolerance_px {
                return Some(TableColumnDividerHit {
                    table_id: block.id,
                    column_index,
                    divider_x: acc_x,
                    table_y: block_y,
                    table_height: table.total_height,
                    column_widths_px: table.column_widths.clone(),
                    total_width_px: table.total_width,
                });
            }
        }
        None
    }

    /// Hit-tests the external hover strip directly above each column of cached top-level tables.
    pub fn hit_test_table_column_top(
        &self,
        canvas_point: Point,
        doc: &Document,
        viewport_width: f32,
        zoom: f32,
        strip_height_px: f32,
    ) -> Option<TableColumnHeaderHit> {
        if doc.blocks.is_empty() || strip_height_px <= 0.0 {
            return None;
        }
        let content_y = (canvas_point.y - self.top_padding_px).max(0.0);
        let mut cursor = self.next_visible_from(self.height_index.index_at_y(content_y));
        let mut checked_visible = 0usize;
        while cursor < doc.blocks.len() && checked_visible < 3 {
            let idx = cursor;
            cursor = self.next_visible_from(idx + 1);
            checked_visible += 1;
            let Some(block) = doc.blocks.get(idx) else {
                continue;
            };
            if block.kind.table_block().is_none() {
                continue;
            }
            let Some(layout) = self.cache.get_latest(block.id) else {
                continue;
            };
            let Some(table) = layout.table_layout() else {
                continue;
            };
            let content_origin = layout.content_origin();
            let (block_x, _) =
                resolve_block_horizontal_span(viewport_width, &doc.config, block.width_mode, zoom);
            let table_x = block_x + content_origin.x;
            let table_y = self.block_y(idx) + content_origin.y;
            let min_y = self
                .prev_visible(idx)
                .and_then(|prev_idx| {
                    self.metrics
                        .get(prev_idx)
                        .map(|metrics| self.block_y(prev_idx) + metrics.content_height)
                })
                .map_or(table_y - strip_height_px, |prev_bottom| {
                    (table_y - strip_height_px).max(prev_bottom)
                });
            if canvas_point.y < min_y || canvas_point.y > table_y + 4.0 {
                continue;
            }
            let mut acc_x = table_x;
            for (col, &width) in table.column_widths.iter().enumerate() {
                if canvas_point.x >= acc_x && canvas_point.x < acc_x + width {
                    return Some(TableColumnHeaderHit {
                        table_id: block.id,
                        col,
                    });
                }
                acc_x += width;
            }
        }
        None
    }

    /// Hit-tests the external hover strip directly to the right of each row of cached top-level tables.
    pub fn hit_test_table_row_right(
        &self,
        canvas_point: Point,
        doc: &Document,
        viewport_width: f32,
        zoom: f32,
        strip_width_px: f32,
    ) -> Option<TableRowHandleHit> {
        if doc.blocks.is_empty() || strip_width_px <= 0.0 {
            return None;
        }
        let content_y = (canvas_point.y - self.top_padding_px).max(0.0);
        let idx = self.next_visible_from(self.height_index.index_at_y(content_y));
        let block = doc.blocks.get(idx)?;
        block.kind.table_block()?;
        let layout = self.cache.get_latest(block.id)?;
        let table = layout.table_layout()?;
        let content_origin = layout.content_origin();
        let (block_x, _) =
            resolve_block_horizontal_span(viewport_width, &doc.config, block.width_mode, zoom);
        let table_right = block_x + content_origin.x + table.total_width;
        let table_y = self.block_y(idx) + content_origin.y;
        if canvas_point.x < table_right - 4.0 || canvas_point.x > table_right + strip_width_px {
            return None;
        }
        if canvas_point.y < table_y || canvas_point.y > table_y + table.total_height {
            return None;
        }
        let mut acc_y = table_y;
        for (row, &height) in table.row_heights.iter().enumerate() {
            if canvas_point.y >= acc_y && canvas_point.y < acc_y + height {
                return Some(TableRowHandleHit {
                    table_id: block.id,
                    row,
                });
            }
            acc_y += height;
        }
        None
    }

    /// Returns the canvas-space rectangle of an inline object inside the visible blocks.
    pub fn inline_object_rect_in_visible(
        &self,
        block_id: BlockId,
        object_id: InlineObjectId,
        visible_blocks: &[VisibleBlock<B>],
    ) -> Option<Rect> {
        let mut leaves = Vec::new();
        for visible in visible_blocks {
            collect_leaf_paragraphs(&visible.layout, visible.x, visible.y, &mut leaves);
        }
        let target = leaves.into_iter().find(|leaf| leaf.block_id == block_id)?;
        for line in &target.paragraph.lines {
            for fragment in &line.fragments {
                if let LineFragment::InlineBox(inline_box) = fragment
                    && inline_box.object_id == object_id
                {
                    return Some(
                        line.inline_box_rect(inline_box)
                            .translate(target.origin_x, target.origin_y),
                    );
                }
            }
        }
        None
    }
}
