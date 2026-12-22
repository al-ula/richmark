//! Off-screen block height estimation and precomputed dimension hint updates for [`FlowLayout`].

use super::*;

impl<B: GlyphBackend> FlowLayout<B> {
    /// Records precomputed intrinsic logical pixel dimensions (at 100% zoom) for an image asset.
    ///
    /// Returns `true` when the stored dimensions changed.
    pub fn set_image_dimensions(&mut self, asset_id: ImageAssetId, size: Size) -> bool {
        if !size.width.is_finite()
            || !size.height.is_finite()
            || size.width <= 0.0
            || size.height <= 0.0
        {
            return false;
        }
        if let Some(existing) = self.image_dimensions.get(&asset_id)
            && (existing.width - size.width).abs() < 0.05
            && (existing.height - size.height).abs() < 0.05
        {
            return false;
        }
        self.image_dimensions.insert(asset_id, size);
        self.sync_dirty = true;
        true
    }

    /// Removes any cached intrinsic dimensions for `asset_id`.
    pub fn remove_image_dimensions(&mut self, asset_id: &ImageAssetId) -> bool {
        let removed = self.image_dimensions.remove(asset_id).is_some();
        if removed {
            self.sync_dirty = true;
        }
        removed
    }

    /// Clears all precomputed image dimensions.
    pub fn clear_image_dimensions(&mut self) {
        if !self.image_dimensions.is_empty() {
            self.image_dimensions.clear();
            self.sync_dirty = true;
        }
    }

    /// Configures an optional off-screen height estimator for custom leaf blocks.
    pub fn set_leaf_height_estimator(&mut self, estimator: Option<LeafHeightEstimator>) {
        self.leaf_height_estimator = estimator;
        self.presentation_dirty = true;
    }

    /// Returns `true` when `block_id` (or its enclosing top-level block) currently has a
    /// measured layout height rather than an off-screen estimate.
    pub fn is_block_measured(&self, doc: &Document, block_id: BlockId) -> bool {
        let top_index = self.id_to_index.get(&block_id).copied().or_else(|| {
            doc.path_for_block(block_id)
                .and_then(|path| {
                    path.first().map(|segment| match *segment {
                        PathSegment::Block(id) | PathSegment::TableCell { table_id: id, .. } => id,
                    })
                })
                .and_then(|top_id| self.id_to_index.get(&top_id).copied())
        });
        top_index
            .and_then(|index| self.metrics.get(index))
            .is_some_and(|metric| metric.measured)
    }

    /// Re-estimates heights for unmeasured blocks matching `block_ids` and updates [`HeightIndex`]
    /// in place without laying out off-screen blocks.
    pub fn refresh_unmeasured_block_estimates(
        &mut self,
        doc: &Document,
        viewport_width: f32,
        zoom: f32,
        block_ids: &[BlockId],
    ) -> bool {
        if viewport_width <= 1.0 || block_ids.is_empty() || self.metrics.len() != doc.blocks.len() {
            return false;
        }
        let effective_sheet = self.effective_stylesheet(&doc.stylesheet);
        let chrome_metrics = self.cache.chrome_metrics();
        let mut updated_indices = Vec::new();
        for &block_id in block_ids {
            let Some(top_index) = self.id_to_index.get(&block_id).copied().or_else(|| {
                doc.blocks
                    .iter()
                    .position(|top_block| block_contains_id(top_block, block_id))
            }) else {
                continue;
            };
            if self
                .metrics
                .get(top_index)
                .is_none_or(|metric| metric.measured)
            {
                continue;
            }
            if updated_indices.contains(&top_index) {
                continue;
            }
            let Some(block) = doc.blocks.get(top_index) else {
                continue;
            };
            let (_, max_width) =
                resolve_block_horizontal_span(viewport_width, &doc.config, block.width_mode, zoom);
            let next = estimate_block_metrics(
                block,
                &effective_sheet,
                chrome_metrics,
                max_width,
                zoom,
                &self.image_dimensions,
                self.leaf_height_estimator.as_deref(),
            );
            let prev = self.metrics[top_index];
            if (prev.content_height - next.content_height).abs() > 0.05
                || (prev.space_before - next.space_before).abs() > 0.05
                || (prev.space_after - next.space_after).abs() > 0.05
            {
                self.metrics[top_index] = next;
                updated_indices.push(top_index);
            }
        }
        if updated_indices.is_empty() {
            return false;
        }
        if self.paged_sheet.is_some() {
            self.rebuild_height_index();
        } else {
            for index in updated_indices {
                self.update_slot_and_prev_neighbor(index);
            }
        }
        true
    }
}

pub(super) fn estimate_block_metrics(
    block: &BlockNode,
    sheet: &crate::model::style::StyleSheet,
    chrome_metrics: crate::layout::block::BlockChromeMetrics,
    max_width: f32,
    zoom: f32,
    image_dimensions: &HashMap<ImageAssetId, Size>,
    leaf_height_estimator: Option<&LeafHeightEstimatorFn>,
) -> BlockMetrics {
    let mut space_before = pt_to_px(block.style.resolved_space_before(sheet), zoom);
    let mut space_after = pt_to_px(block.style.resolved_space_after(sheet), zoom);
    let base_line = pt_to_px(16.0, zoom);

    let est_height = match &block.kind {
        BlockKind::Text { content, .. } => {
            if let Some(heading) = block.kind.heading_data() {
                let scale = match heading.level {
                    1 => 2.0,
                    2 => 1.6,
                    3 => 1.35,
                    _ => 1.15,
                };
                let chars_per_line = (max_width / pt_to_px(6.5 * scale, zoom)).max(8.0);
                let lines = ((content.len().max(1) as f32) / chars_per_line)
                    .ceil()
                    .max(1.0);
                estimate_inline_media_height(
                    content,
                    lines * base_line * scale,
                    max_width,
                    zoom,
                    image_dimensions,
                )
            } else if block.kind.code_block_data().is_some() {
                let lines = content.text.lines().count().max(1) as f32;
                lines * pt_to_px(15.0, zoom) + pt_to_px(24.0, zoom)
            } else {
                let chars_per_line = (max_width / pt_to_px(6.5, zoom)).max(12.0);
                let lines = ((content.len().max(1) as f32) / chars_per_line)
                    .ceil()
                    .max(1.0);
                estimate_inline_media_height(
                    content,
                    lines * base_line,
                    max_width,
                    zoom,
                    image_dimensions,
                )
            }
        }
        BlockKind::Container { children, .. } => {
            if children.is_empty() {
                base_line * 1.4
            } else {
                let inner_width = (max_width - pt_to_px(20.0, zoom)).max(80.0);
                let mut total = 0.0f32;
                let mut prev_after = 0.0f32;
                for (index, child) in children.iter().enumerate() {
                    let child_metrics = estimate_block_metrics(
                        child,
                        sheet,
                        chrome_metrics,
                        inner_width,
                        zoom,
                        image_dimensions,
                        leaf_height_estimator,
                    );
                    if index > 0 {
                        total += prev_after.max(child_metrics.space_before);
                    }
                    total += child_metrics.content_height;
                    prev_after = child_metrics.space_after;
                }
                total.max(base_line)
            }
        }
        BlockKind::Grid { table, .. } => {
            space_before = space_before.max(pt_to_px(
                chrome_metrics.table_space_before_pt.max(0.0),
                zoom,
            ));
            space_after =
                space_after.max(pt_to_px(chrome_metrics.table_space_after_pt.max(0.0), zoom));
            let col_count = table.columns.len().max(1) as f32;
            let cell_width = (max_width / col_count - pt_to_px(12.0, zoom)).max(60.0);
            let min_row_height = pt_to_px(30.0, zoom);
            let cell_pad = pt_to_px(12.0, zoom);
            table
                .rows
                .iter()
                .map(|row| {
                    row.cells
                        .iter()
                        .map(|cell| {
                            cell.blocks
                                .iter()
                                .map(|child| {
                                    estimate_block_metrics(
                                        child,
                                        sheet,
                                        chrome_metrics,
                                        cell_width,
                                        zoom,
                                        image_dimensions,
                                        leaf_height_estimator,
                                    )
                                    .content_height
                                })
                                .sum::<f32>()
                                + cell_pad
                        })
                        .fold(min_row_height, f32::max)
                })
                .sum::<f32>()
                .max(min_row_height)
        }
        BlockKind::Leaf { .. } => {
            if block.kind.is_horizontal_rule() {
                pt_to_px(12.0, zoom)
            } else if let Some(estimated) = leaf_height_estimator
                .and_then(|estimator| estimator(block, max_width, zoom))
                .filter(|height| height.is_finite() && *height > 0.0)
            {
                estimated
            } else {
                pt_to_px(44.0, zoom)
            }
        }
    };

    BlockMetrics {
        content_height: est_height,
        space_before,
        space_after,
        measured: false,
    }
}

fn estimate_inline_media_height(
    content: &crate::model::inline::InlineContent,
    text_height: f32,
    max_width: f32,
    zoom: f32,
    image_dimensions: &HashMap<ImageAssetId, Size>,
) -> f32 {
    if content.objects.is_empty() {
        return text_height;
    }
    let mut has_image = false;
    let mut line_width = 0.0f32;
    let mut line_height = 0.0f32;
    let mut images_total_height = 0.0f32;

    for entry in &content.objects {
        let crate::model::inline::InlineObject::Image {
            asset_id,
            width_pt,
            height_pt,
            ..
        } = &entry.object
        else {
            continue;
        };
        has_image = true;
        let (mut width, mut height) = if *width_pt > 0.0 && *height_pt > 0.0 {
            (pt_to_px(*width_pt, zoom), pt_to_px(*height_pt, zoom))
        } else if *width_pt > 0.0 {
            let target_w = pt_to_px(*width_pt, zoom);
            let aspect = image_dimensions
                .get(asset_id)
                .filter(|size| size.width > 0.0 && size.height > 0.0)
                .map_or(150.0 / 240.0, |size| size.height / size.width);
            (target_w, (target_w * aspect).max(1.0))
        } else if let Some(size) = image_dimensions.get(asset_id) {
            (size.width * zoom, size.height * zoom)
        } else {
            (pt_to_px(240.0, zoom), pt_to_px(150.0, zoom))
        };
        if max_width > 0.0 && width > max_width {
            let scale = max_width / width;
            width = max_width;
            height = (height * scale).max(1.0);
        }
        if line_width > 0.0 && max_width > 0.0 && line_width + width > max_width {
            images_total_height += line_height;
            line_width = width;
            line_height = height;
        } else {
            line_width += width;
            line_height = line_height.max(height);
        }
    }
    if !has_image {
        return text_height;
    }
    images_total_height += line_height;

    let has_visible_text = content
        .text
        .chars()
        .any(|ch| ch != crate::model::inline::OBJECT_REPLACEMENT_CHAR && !ch.is_whitespace());
    if !has_visible_text {
        images_total_height.max(1.0)
    } else {
        text_height.max(images_total_height)
    }
}
