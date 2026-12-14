//! Background dimension pre-measurement for off-screen images and custom leaf blocks.

use super::*;
use crate::gpui::asset::{ImageDimensions, probe_bundled_image_dimensions};
use crate::layout::geometry::Size;
use crate::model::block::{BlockKind, BlockNode};
use crate::model::inline::{ImageAssetId, ImageAssetSource, InlineContent, InlineObject};
use std::collections::{HashMap, HashSet, VecDeque};

const MAX_CONCURRENT_IMAGE_PROBES: usize = 4;

#[derive(Default)]
pub(crate) struct PremeasurementState {
    pub(crate) image_dimensions: HashMap<ImageAssetId, ImageDimensions>,
    probed_or_queued: HashSet<ImageAssetId>,
    image_queue: VecDeque<ImageAssetId>,
    active_image_workers: usize,
    image_worker_tasks: Vec<Task<()>>,
    dirty: bool,
}

impl PremeasurementState {
    pub(crate) fn new() -> Self {
        Self {
            dirty: true,
            ..Self::default()
        }
    }

    pub(crate) fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub(crate) fn clear_image_probes(&mut self) {
        self.image_dimensions.clear();
        self.probed_or_queued.clear();
        self.image_queue.clear();
        self.active_image_workers = 0;
        self.image_worker_tasks.clear();
        self.dirty = true;
    }

    pub(crate) fn invalidate_image(&mut self, asset_id: &ImageAssetId) {
        self.image_dimensions.remove(asset_id);
        self.probed_or_queued.remove(asset_id);
        self.image_queue.retain(|queued| queued != asset_id);
        self.dirty = true;
    }

    pub(crate) fn record_image_dimensions(
        &mut self,
        asset_id: ImageAssetId,
        dimensions: ImageDimensions,
    ) -> bool {
        self.probed_or_queued.insert(asset_id.clone());
        if let Some(existing) = self.image_dimensions.get(&asset_id)
            && (existing.width - dimensions.width).abs() < 0.05
            && (existing.height - dimensions.height).abs() < 0.05
        {
            return false;
        }
        self.image_dimensions.insert(asset_id, dimensions);
        true
    }
}

impl RichDocumentView {
    /// Returns precomputed or decoded intrinsic logical pixel dimensions for `asset_id`, if known.
    pub fn image_dimensions(&self, asset_id: &ImageAssetId) -> Option<ImageDimensions> {
        self.premeasurement.image_dimensions.get(asset_id).copied()
    }

    pub(crate) fn sync_flow_leaf_height_estimator(&mut self) {
        self.flow
            .set_leaf_height_estimator(self.extensions.leaf_height_estimator());
    }

    /// Updates off-screen height estimates and invalidates any already-measured layouts for
    /// `block_ids` while preserving the current scroll anchor.
    pub fn refresh_estimated_block_heights(
        &mut self,
        block_ids: &[BlockId],
        cx: &mut Context<Self>,
    ) {
        if block_ids.is_empty() {
            return;
        }
        let anchor = self.flow.capture_anchor(self.scroll_y);
        let viewport_width: f32 = self.last_viewport_bounds.size.width.into();
        let viewport_height: f32 = self.last_viewport_bounds.size.height.into();
        let mut unmeasured = Vec::new();
        let mut changed = false;

        for &block_id in block_ids {
            if self.flow.is_block_measured(&self.document, block_id) {
                self.flow.invalidate_block(&self.document, block_id);
                changed = true;
            } else {
                unmeasured.push(block_id);
            }
        }

        if !unmeasured.is_empty() {
            changed |= self.flow.refresh_unmeasured_block_estimates(
                &self.document,
                viewport_width,
                self.zoom,
                &unmeasured,
            );
        }

        if changed {
            if let Some(captured) = anchor
                && viewport_width > 1.0
            {
                self.scroll_y = self.flow.restore_anchor(captured, viewport_height);
            }
            cx.notify();
        }
    }

    pub(crate) fn ensure_background_premeasurement(&mut self, cx: &mut Context<Self>) {
        if self.premeasurement.dirty {
            self.schedule_background_premeasurement(cx);
        }
    }

    pub(crate) fn schedule_background_premeasurement(&mut self, cx: &mut Context<Self>) {
        self.premeasurement.dirty = false;
        self.extensions.premeasure_leaf_blocks(&self.document, cx);

        let mut unsized_images = Vec::new();
        let mut seen_in_doc = HashSet::new();
        for block in &self.document.blocks {
            collect_unsized_images_in_block(block, &mut seen_in_doc, &mut unsized_images);
        }

        let has_provider = self.asset_provider.is_some();
        for asset_id in unsized_images {
            if self.premeasurement.probed_or_queued.contains(&asset_id)
                || self.asset_cache.contains_key(&asset_id)
            {
                continue;
            }
            if matches!(asset_id.source(), ImageAssetSource::Linked(_)) && !has_provider {
                continue;
            }
            self.premeasurement
                .probed_or_queued
                .insert(asset_id.clone());
            self.premeasurement.image_queue.push_back(asset_id);
        }

        while !self.premeasurement.image_queue.is_empty()
            && self.premeasurement.active_image_workers < MAX_CONCURRENT_IMAGE_PROBES
        {
            self.premeasurement.active_image_workers += 1;
            let task = cx.spawn(async move |weak_view, cx| {
                loop {
                    let next_job = weak_view.update(cx, |view, _cx| {
                        while let Some(asset_id) = view.premeasurement.image_queue.pop_front() {
                            if view.premeasurement.image_dimensions.contains_key(&asset_id)
                                || view.asset_cache.contains_key(&asset_id)
                            {
                                continue;
                            }
                            let provider = match asset_id.source() {
                                ImageAssetSource::Linked(_) => {
                                    let Some(provider) = view.asset_provider.clone() else {
                                        view.premeasurement.probed_or_queued.remove(&asset_id);
                                        continue;
                                    };
                                    Some(provider)
                                }
                                ImageAssetSource::Bundled(_) => None,
                            };
                            return Some((asset_id, provider));
                        }
                        view.premeasurement.active_image_workers =
                            view.premeasurement.active_image_workers.saturating_sub(1);
                        None
                    });

                    let Ok(Some((asset_id, provider))) = next_job else {
                        break;
                    };

                    let asset_for_probe = asset_id.clone();
                    let probe_result = cx
                        .background_executor()
                        .spawn(async move {
                            match provider {
                                Some(provider) => {
                                    provider.probe_image_dimensions(&asset_for_probe).await
                                }
                                None => probe_bundled_image_dimensions(&asset_for_probe),
                            }
                        })
                        .await;

                    let applied = weak_view.update(cx, |view, cx| {
                        if let Ok(Some(dimensions)) = probe_result {
                            view.apply_probed_image_dimensions(asset_id, dimensions, cx);
                        }
                    });
                    if applied.is_err() {
                        break;
                    }
                }
            });
            self.premeasurement.image_worker_tasks.push(task);
        }

        if self.premeasurement.active_image_workers == 0
            && !self.premeasurement.image_worker_tasks.is_empty()
        {
            self.premeasurement.image_worker_tasks.clear();
        }
    }

    pub(crate) fn apply_probed_image_dimensions(
        &mut self,
        asset_id: ImageAssetId,
        dimensions: ImageDimensions,
        cx: &mut Context<Self>,
    ) {
        let changed = self
            .premeasurement
            .record_image_dimensions(asset_id.clone(), dimensions);
        let flow_changed = self.flow.set_image_dimensions(
            asset_id.clone(),
            Size::new(dimensions.width, dimensions.height),
        );
        if changed || flow_changed {
            let affected = self.blocks_referencing_unsized_image(&asset_id);
            if !affected.is_empty() {
                self.refresh_estimated_block_heights(&affected, cx);
            }
        }
    }

    pub(crate) fn apply_decoded_image(
        &mut self,
        asset_id: ImageAssetId,
        image: Arc<gpui_kit::RenderImage>,
        cx: &mut Context<Self>,
    ) {
        let native = image.size(0);
        let dimensions = ImageDimensions::new(native.width.0 as f32, native.height.0 as f32);
        let dims_changed = dimensions.is_some_and(|dims| {
            let recorded = self
                .premeasurement
                .record_image_dimensions(asset_id.clone(), dims);
            let flow_updated = self
                .flow
                .set_image_dimensions(asset_id.clone(), Size::new(dims.width, dims.height));
            recorded || flow_updated
        });
        self.asset_cache
            .insert(asset_id.clone(), LoadedAsset::Ready(image));
        if dims_changed {
            let affected = self.blocks_referencing_unsized_image(&asset_id);
            if !affected.is_empty() {
                self.refresh_estimated_block_heights(&affected, cx);
            }
        }
    }

    pub(crate) fn blocks_referencing_unsized_image(&self, target: &ImageAssetId) -> Vec<BlockId> {
        let mut affected = Vec::new();
        for block in &self.document.blocks {
            if block_references_unsized_image(block, target) {
                affected.push(block.id);
            }
        }
        affected
    }
}

fn collect_unsized_images_in_block(
    block: &BlockNode,
    seen: &mut HashSet<ImageAssetId>,
    output: &mut Vec<ImageAssetId>,
) {
    match &block.kind {
        BlockKind::Text { content, .. } => {
            collect_unsized_images_in_inline(content, seen, output);
        }
        BlockKind::Container { children, .. } => {
            for child in children {
                collect_unsized_images_in_block(child, seen, output);
            }
        }
        BlockKind::Grid { table, .. } => {
            for row in &table.rows {
                for cell in &row.cells {
                    for child in &cell.blocks {
                        collect_unsized_images_in_block(child, seen, output);
                    }
                }
            }
        }
        BlockKind::Leaf { .. } => {}
    }
}

fn collect_unsized_images_in_inline(
    content: &InlineContent,
    seen: &mut HashSet<ImageAssetId>,
    output: &mut Vec<ImageAssetId>,
) {
    for entry in &content.objects {
        if let InlineObject::Image {
            asset_id,
            width_pt,
            height_pt,
            ..
        } = &entry.object
            && (*width_pt <= 0.0 || *height_pt <= 0.0)
            && seen.insert(asset_id.clone())
        {
            output.push(asset_id.clone());
        }
    }
}

fn block_references_unsized_image(block: &BlockNode, target: &ImageAssetId) -> bool {
    match &block.kind {
        BlockKind::Text { content, .. } => content.objects.iter().any(|entry| {
            matches!(
                &entry.object,
                InlineObject::Image {
                    asset_id,
                    width_pt,
                    height_pt,
                    ..
                } if asset_id == target && (*width_pt <= 0.0 || *height_pt <= 0.0)
            )
        }),
        BlockKind::Container { children, .. } => children
            .iter()
            .any(|child| block_references_unsized_image(child, target)),
        BlockKind::Grid { table, .. } => table.rows.iter().any(|row| {
            row.cells.iter().any(|cell| {
                cell.blocks
                    .iter()
                    .any(|child| block_references_unsized_image(child, target))
            })
        }),
        BlockKind::Leaf { .. } => false,
    }
}
