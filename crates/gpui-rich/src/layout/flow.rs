//! Non-paginated continuous [`FlowLayout`], Fenwick-tree [`HeightIndex`], and [`ScrollAnchor`].

use crate::layout::block::{
    BlockChromeMetrics, BlockLayout, BlockLayoutKind, LayoutCache, PlacedChildBlock,
    default_list_marker,
};
use crate::layout::geometry::{Point, Rect, Size, pt_to_px};
use crate::layout::line::{HitResult, LineFragment, ParagraphLayout};
use crate::layout::shaper::{GlyphBackend, TextShaper};
use crate::model::block::{BlockId, BlockKind, BlockNode, Document, ListId};
use crate::model::inline::{ImageAssetId, InlineObjectId};
use crate::model::selection::{Affinity, DocPos, DocumentSelection, PathSegment};
use crate::model::style::{
    BlockWidth, DocumentLayoutConfig, Edges, HorizontalLayout, PaperMinHeight, StyleSheet,
};
use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// Pure-Rust function signature estimating an off-screen custom leaf block's height in pixels.
pub type LeafHeightEstimatorFn = dyn Fn(&BlockNode, f32, f32) -> Option<f32>;

/// Pure-Rust callback estimating an off-screen custom leaf block's height in logical pixels
/// for a given `(block, max_width_px, zoom)`.
pub type LeafHeightEstimator = Rc<LeafHeightEstimatorFn>;

/// Fenwick tree (Binary Indexed Tree) storing per-block vertical slot heights.
/// Provides `O(log N)` prefix sum (`y_of`), `O(log N)` height updates, and `O(log N)` `index_at_y`.
#[derive(Clone, Debug, Default)]
pub struct HeightIndex {
    slots: Vec<f32>,
    tree: Vec<f32>,
}

impl HeightIndex {
    pub fn new(len: usize) -> Self {
        Self {
            slots: vec![0.0; len],
            tree: vec![0.0; len + 1],
        }
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn slot(&self, idx: usize) -> f32 {
        self.slots[idx]
    }

    pub fn set_slot(&mut self, idx: usize, new_val: f32) {
        let clamped = new_val.max(0.0);
        let delta = clamped - self.slots[idx];
        if delta.abs() < 1e-5 {
            return;
        }
        self.slots[idx] = clamped;
        let mut i = idx + 1;
        while i < self.tree.len() {
            self.tree[i] += delta;
            i += i.isolate_lowest_one();
        }
    }

    /// Returns the sum of slots `0..count` (the Y offset of block `count`).
    pub fn prefix_sum(&self, count: usize) -> f32 {
        let mut i = count.min(self.slots.len());
        let mut sum = 0.0f32;
        while i > 0 {
            sum += self.tree[i];
            i -= i.isolate_lowest_one();
        }
        sum
    }

    pub fn total_height(&self) -> f32 {
        self.prefix_sum(self.slots.len())
    }

    /// Returns the smallest index `idx` such that `prefix_sum(idx + 1) > y` (or `len - 1`).
    pub fn index_at_y(&self, y: f32) -> usize {
        if self.slots.is_empty() || y <= 0.0 {
            return 0;
        }
        let n = self.slots.len();
        let mut idx = 0usize;
        let mut acc = 0.0f32;
        let mut bit = 1usize << (usize::BITS - 1 - n.leading_zeros());
        while bit > 0 {
            let next = idx + bit;
            if next <= n && acc + self.tree[next] <= y {
                idx = next;
                acc += self.tree[next];
            }
            bit >>= 1;
        }
        idx.min(n - 1)
    }
}

/// Scroll position anchor tied to a [`BlockId`] and a local vertical offset inside that block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollAnchor {
    pub block_id: BlockId,
    pub local_y_offset: f32,
}

/// A top-level block positioned in canvas coordinates within the visible viewport window.
#[derive(Clone, Debug)]
pub struct VisibleBlock<B: GlyphBackend> {
    pub block_index: usize,
    pub id: BlockId,
    pub x: f32,
    pub y: f32,
    pub layout: Arc<BlockLayout<B>>,
}

/// Result of hit-testing a canvas point against [`FlowLayout`].
#[derive(Clone, Debug, PartialEq)]
pub struct CanvasHitResult {
    pub pos: DocPos,
    pub affinity: Affinity,
    pub hit: HitResult,
    pub toggled_heading: Option<BlockId>,
    pub toggled_checklist: Option<BlockId>,
    pub code_block_copy: Option<BlockId>,
    pub code_block_delete: Option<BlockId>,
    pub code_block_language: Option<BlockId>,
}

/// Hit-test metadata for dragging an internal vertical column border of a table.
#[derive(Clone, Debug, PartialEq)]
pub struct TableColumnDividerHit {
    pub table_id: BlockId,
    /// Visual column index to the left of the divider (`0..column_widths_px.len() - 1`).
    pub column_index: usize,
    /// Canvas X coordinate of the column border.
    pub divider_x: f32,
    /// Canvas Y top coordinate of the table.
    pub table_y: f32,
    /// Canvas height of the table.
    pub table_height: f32,
    /// Current resolved column widths in logical pixels.
    pub column_widths_px: Vec<f32>,
    /// Total table width in logical pixels.
    pub total_width_px: f32,
}

/// Hit-test result for the hover strip outside the top edge of a table column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableColumnHeaderHit {
    pub table_id: BlockId,
    pub col: usize,
}

/// Hit-test result for the hover strip outside the right edge of a table row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableRowHandleHit {
    pub table_id: BlockId,
    pub row: usize,
}

/// Resolved minimum-height strategy for [`PaperSheetGeometry`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ResolvedPaperMinHeight {
    /// Fits document content and page margins with no viewport-based minimum.
    Content,
    /// Starts smaller than the viewport by insetting top and bottom desk margins equally.
    Viewport,
    /// Enforces a fixed minimum sheet height in logical pixels.
    FixedPx(f32),
}

/// Canvas-space horizontal bounds of the continuous infinite-length paper sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaperSheetGeometry {
    pub x: f32,
    pub top_y: f32,
    pub width: f32,
    pub margin_left: f32,
    pub margin_right: f32,
    pub margin_top: f32,
    pub margin_bottom: f32,
    pub desk_margin: f32,
    pub min_height: ResolvedPaperMinHeight,
}

impl PaperSheetGeometry {
    /// Resolves the painted paper sheet height in logical pixels for the given canvas height
    /// and viewport height.
    pub fn resolve_height(&self, total_height: f32, viewport_height: f32) -> f32 {
        let content_sheet_height = (total_height - self.top_y - self.desk_margin).max(0.0);
        match self.min_height {
            ResolvedPaperMinHeight::Content => content_sheet_height,
            ResolvedPaperMinHeight::Viewport => {
                let viewport_sheet_height =
                    (viewport_height - self.top_y - self.desk_margin).max(0.0);
                content_sheet_height.max(viewport_sheet_height)
            }
            ResolvedPaperMinHeight::FixedPx(min_px) => content_sheet_height.max(min_px.max(0.0)),
        }
    }
}

/// Canvas-space geometry of discrete print pages in [`HorizontalLayout::Paged`] mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PagedSheetGeometry {
    pub x: f32,
    pub top_y: f32,
    pub width: f32,
    pub page_height: f32,
    pub margin_left: f32,
    pub margin_right: f32,
    pub margin_top: f32,
    pub margin_bottom: f32,
    pub page_gap: f32,
    pub desk_margin: f32,
}

impl PagedSheetGeometry {
    /// Vertical distance from the top of one page sheet to the top of the next.
    pub fn page_stride(&self) -> f32 {
        self.page_height + self.page_gap
    }

    /// Printable vertical content height inside a single page sheet.
    pub fn content_height(&self) -> f32 {
        (self.page_height - self.margin_top - self.margin_bottom).max(40.0)
    }

    /// Canvas Y coordinate of the top edge of `page_index` (0-based).
    pub fn page_top_y(&self, page_index: usize) -> f32 {
        self.top_y + (page_index as f32) * self.page_stride()
    }

    /// Resolves the number of discrete pages needed to cover `total_height`.
    pub fn page_count_for_height(&self, total_height: f32) -> usize {
        let stride = self.page_stride();
        if stride <= 0.0 {
            return 1;
        }
        let body = (total_height - self.top_y - self.desk_margin).max(0.0);
        if body <= self.page_height + 0.5 {
            1
        } else {
            ((body + self.page_gap) / stride).ceil().max(1.0) as usize
        }
    }
}

/// Resolved horizontal metrics separating viewport-filling reflow from continuous and paged paper layouts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HorizontalMetrics {
    pub canvas_width: f32,
    pub paper_sheet: Option<PaperSheetGeometry>,
    pub paged_sheet: Option<PagedSheetGeometry>,
    pub column_x: f32,
    pub column_width: f32,
}

/// Computes horizontal canvas geometry for `Fill`, `Paper`, or `Paged` mode.
pub fn resolve_horizontal_metrics(
    viewport_width: f32,
    config: &DocumentLayoutConfig,
    zoom: f32,
) -> HorizontalMetrics {
    match config.horizontal_layout {
        HorizontalLayout::Fill => {
            let mut margin_left = pt_to_px(config.fill_margins_pt.left.max(0.0), zoom);
            let mut margin_right = pt_to_px(config.fill_margins_pt.right.max(0.0), zoom);
            let max_horizontal = (viewport_width - 160.0).max(0.0);
            let total_horizontal = margin_left + margin_right;
            if total_horizontal > max_horizontal && total_horizontal > 0.0 {
                let scale = max_horizontal / total_horizontal;
                margin_left *= scale;
                margin_right *= scale;
            }
            let column_width = (viewport_width - margin_left - margin_right).max(160.0);
            HorizontalMetrics {
                canvas_width: viewport_width.max(column_width + margin_left + margin_right),
                paper_sheet: None,
                paged_sheet: None,
                column_x: margin_left,
                column_width,
            }
        }
        HorizontalLayout::Paper(spec) => {
            let desk_margin = pt_to_px(spec.desk_margin_pt.max(0.0), zoom);
            let paper_width = pt_to_px(spec.width_pt, zoom).max(200.0);
            let mut margin_left = pt_to_px(spec.margins_pt.left.max(0.0), zoom);
            let mut margin_right = pt_to_px(spec.margins_pt.right.max(0.0), zoom);
            let margin_top = pt_to_px(spec.margins_pt.top.max(0.0), zoom);
            let margin_bottom = pt_to_px(spec.margins_pt.bottom.max(0.0), zoom);
            let min_height = match spec.min_height {
                PaperMinHeight::Content => ResolvedPaperMinHeight::Content,
                PaperMinHeight::Viewport => ResolvedPaperMinHeight::Viewport,
                PaperMinHeight::FixedPt(height_pt) => {
                    ResolvedPaperMinHeight::FixedPx(pt_to_px(height_pt.max(0.0), zoom))
                }
            };
            let max_horizontal = (paper_width - 120.0).max(0.0);
            let total_horizontal = margin_left + margin_right;
            if total_horizontal > max_horizontal && total_horizontal > 0.0 {
                let scale = max_horizontal / total_horizontal;
                margin_left *= scale;
                margin_right *= scale;
            }
            let canvas_width = viewport_width.max(paper_width + 2.0 * desk_margin);
            let sheet_x = ((canvas_width - paper_width) * 0.5).max(desk_margin);
            let column_width = (paper_width - margin_left - margin_right).max(120.0);
            HorizontalMetrics {
                canvas_width,
                paper_sheet: Some(PaperSheetGeometry {
                    x: sheet_x,
                    top_y: desk_margin,
                    width: paper_width,
                    margin_left,
                    margin_right,
                    margin_top,
                    margin_bottom,
                    desk_margin,
                    min_height,
                }),
                paged_sheet: None,
                column_x: sheet_x + margin_left,
                column_width,
            }
        }
        HorizontalLayout::Paged(spec) => {
            let desk_margin = pt_to_px(spec.desk_margin_pt.max(0.0), zoom);
            let paper_width = pt_to_px(spec.width_pt, zoom).max(200.0);
            let page_height = pt_to_px(spec.height_pt, zoom).max(200.0);
            let page_gap = pt_to_px(spec.page_gap_pt.max(0.0), zoom);
            let mut margin_left = pt_to_px(spec.margins_pt.left.max(0.0), zoom);
            let mut margin_right = pt_to_px(spec.margins_pt.right.max(0.0), zoom);
            let mut margin_top = pt_to_px(spec.margins_pt.top.max(0.0), zoom);
            let mut margin_bottom = pt_to_px(spec.margins_pt.bottom.max(0.0), zoom);
            let max_horizontal = (paper_width - 120.0).max(0.0);
            let total_horizontal = margin_left + margin_right;
            if total_horizontal > max_horizontal && total_horizontal > 0.0 {
                let scale = max_horizontal / total_horizontal;
                margin_left *= scale;
                margin_right *= scale;
            }
            let max_vertical = (page_height - 80.0).max(0.0);
            let total_vertical = margin_top + margin_bottom;
            if total_vertical > max_vertical && total_vertical > 0.0 {
                let scale = max_vertical / total_vertical;
                margin_top *= scale;
                margin_bottom *= scale;
            }
            let canvas_width = viewport_width.max(paper_width + 2.0 * desk_margin);
            let sheet_x = ((canvas_width - paper_width) * 0.5).max(desk_margin);
            let column_width = (paper_width - margin_left - margin_right).max(120.0);
            HorizontalMetrics {
                canvas_width,
                paper_sheet: None,
                paged_sheet: Some(PagedSheetGeometry {
                    x: sheet_x,
                    top_y: desk_margin,
                    width: paper_width,
                    page_height,
                    margin_left,
                    margin_right,
                    margin_top,
                    margin_bottom,
                    page_gap,
                    desk_margin,
                }),
                column_x: sheet_x + margin_left,
                column_width,
            }
        }
    }
}

/// Resolves `(origin_x, max_width)` for a block within the active [`HorizontalLayout`].
pub fn resolve_block_horizontal_span(
    viewport_width: f32,
    config: &DocumentLayoutConfig,
    width_mode: BlockWidth,
    zoom: f32,
) -> (f32, f32) {
    let metrics = resolve_horizontal_metrics(viewport_width, config, zoom);
    let sheet_bounds = metrics
        .paper_sheet
        .map(|s| (s.x, s.width, s.margin_left, s.margin_right))
        .or_else(|| {
            metrics
                .paged_sheet
                .map(|s| (s.x, s.width, s.margin_left, s.margin_right))
        });
    match sheet_bounds {
        Some((sheet_x, sheet_width, margin_left, margin_right)) => match width_mode {
            BlockWidth::Column => (metrics.column_x, metrics.column_width),
            BlockWidth::Wide => {
                let left_inset = margin_left * 0.5;
                let right_inset = margin_right * 0.5;
                (
                    sheet_x + left_inset,
                    (sheet_width - left_inset - right_inset).max(120.0),
                )
            }
            BlockWidth::Full => {
                let left_inset = margin_left * 0.25;
                let right_inset = margin_right * 0.25;
                (
                    sheet_x + left_inset,
                    (sheet_width - left_inset - right_inset).max(120.0),
                )
            }
        },
        None => (metrics.column_x, metrics.column_width),
    }
}

/// Computes which top-level blocks are visible under collapsible heading rules.
pub fn compute_visibility_mask(doc: &Document) -> Vec<bool> {
    doc.top_level_visibility().collect()
}

fn effective_visibility_mask(doc: &Document, overrides: &HashMap<BlockId, bool>) -> Vec<bool> {
    doc.top_level_visibility_with(|block, default| {
        overrides.get(&block.id).copied().unwrap_or(default)
    })
    .collect()
}

/// Precomputes display markers (`•`, `1.`, `a.`, `☐`, `☑`) for top-level list items.
pub fn compute_list_markers(doc: &Document) -> Vec<Option<String>> {
    let mut markers = vec![None; doc.blocks.len()];
    let mut counters: HashMap<(ListId, u8), usize> = HashMap::new();

    for (idx, block) in doc.blocks.iter().enumerate() {
        if let Some(item) = block.kind.list_item_data() {
            // Reset deeper sub-list counters whenever a parent level increments.
            counters.retain(|&(lid, lvl), _| lid != item.list_id || lvl <= item.indent_level);
            let entry = counters
                .entry((item.list_id, item.indent_level))
                .or_insert(0);
            *entry += 1;
            markers[idx] = Some(default_list_marker(
                item.kind,
                item.indent_level,
                *entry,
                item.checked,
            ));
        }
    }
    markers
}

#[derive(Clone, Copy, Debug)]
struct BlockMetrics {
    content_height: f32,
    space_before: f32,
    space_after: f32,
    measured: bool,
}

/// Non-paginated continuous document flow manager with virtualized layout and scroll anchoring.
pub struct FlowLayout<B: GlyphBackend> {
    pub cache: LayoutCache<B>,
    height_index: HeightIndex,
    metrics: Vec<BlockMetrics>,
    visibility: Vec<bool>,
    next_visible: Vec<usize>,
    heading_collapse_overrides: Arc<HashMap<BlockId, bool>>,
    source_hidden_blocks: Vec<std::ops::Range<usize>>,
    list_markers: Vec<Option<String>>,
    block_ids: Vec<BlockId>,
    id_to_index: HashMap<BlockId, usize>,
    leaf_order: HashMap<BlockId, usize>,
    top_padding_px: f32,
    bottom_padding_px: f32,
    min_total_height_px: f32,
    paged_sheet: Option<PagedSheetGeometry>,
    paged_total_height_px: f32,
    block_flags: Vec<pagination::PaginationBlockFlags>,
    paginated_layouts: HashMap<BlockId, (i32, Arc<BlockLayout<B>>)>,
    last_column_width: f32,
    last_zoom: f32,
    last_horizontal_layout: HorizontalLayout,
    last_margins_pt: Edges,
    style_override: Option<StyleSheet>,
    presentation_dirty: bool,
    sync_dirty: bool,
    synced_doc_generation: u64,
    synced_doc_len: usize,
    synced_viewport_width_bits: u32,
    synced_zoom_bits: u32,
    synced_config: DocumentLayoutConfig,
    synced_stylesheet: StyleSheet,
    image_dimensions: HashMap<ImageAssetId, Size>,
    leaf_height_estimator: Option<LeafHeightEstimator>,
}

impl<B: GlyphBackend> Default for FlowLayout<B> {
    fn default() -> Self {
        Self {
            cache: LayoutCache::default(),
            height_index: HeightIndex::default(),
            metrics: Vec::new(),
            visibility: Vec::new(),
            next_visible: Vec::new(),
            source_hidden_blocks: Vec::new(),
            list_markers: Vec::new(),
            block_ids: Vec::new(),
            id_to_index: HashMap::new(),
            leaf_order: HashMap::new(),
            top_padding_px: 0.0,
            bottom_padding_px: 0.0,
            min_total_height_px: 0.0,
            paged_sheet: None,
            paged_total_height_px: 0.0,
            block_flags: Vec::new(),
            paginated_layouts: HashMap::new(),
            last_column_width: 0.0,
            last_zoom: 1.0,
            last_horizontal_layout: HorizontalLayout::default(),
            last_margins_pt: DocumentLayoutConfig::default().active_margins_pt(),
            style_override: None,
            heading_collapse_overrides: Arc::default(),
            presentation_dirty: false,
            sync_dirty: true,
            synced_doc_generation: 0,
            synced_doc_len: 0,
            synced_viewport_width_bits: 0,
            synced_zoom_bits: 0,
            synced_config: DocumentLayoutConfig::default(),
            synced_stylesheet: StyleSheet::default(),
            image_dimensions: HashMap::new(),
            leaf_height_estimator: None,
        }
    }
}

mod estimates;
use estimates::estimate_block_metrics;
mod hit_targets;
pub use hit_targets::{
    HitTarget, HitTargetKind, HoverTarget, TableBoundaryKind, VisibleLeafParagraph,
    collect_visible_leaf_paragraphs, collect_visible_leaf_paragraphs_in_y_range,
};
mod pagination;
mod selection;
mod viewport;
impl<B: GlyphBackend> FlowLayout<B> {
    /// Returns the effective heading collapse state, using the document value as the default.
    pub fn heading_collapsed(&self, heading: &BlockNode) -> bool {
        self.heading_collapse_overrides
            .get(&heading.id)
            .copied()
            .or_else(|| heading.kind.heading_data().map(|data| data.collapsed))
            .unwrap_or(false)
    }

    pub(crate) fn visible_leaf_blocks<'document>(
        &self,
        doc: &'document Document,
    ) -> Vec<&'document BlockNode> {
        let hidden = &self.source_hidden_blocks;
        doc.collect_visible_leaf_blocks_with(|block, _| self.heading_collapsed(block))
            .into_iter()
            .filter(|leaf| {
                if hidden.is_empty() {
                    return true;
                }
                let Some(top_index) = self
                    .id_to_index
                    .get(&leaf.id)
                    .copied()
                    .or_else(|| doc.top_level_index(leaf.id))
                else {
                    return true;
                };
                !hidden.iter().any(|range| range.contains(&top_index))
            })
            .collect()
    }

    /// Sets a per-view heading collapse override without mutating document state.
    pub fn set_heading_collapsed_override(&mut self, block_id: BlockId, collapsed: bool) {
        Arc::make_mut(&mut self.heading_collapse_overrides).insert(block_id, collapsed);
        self.sync_dirty = true;
    }

    /// Clears all per-view heading collapse overrides.
    pub fn clear_heading_collapsed_overrides(&mut self) {
        if !self.heading_collapse_overrides.is_empty() {
            self.heading_collapse_overrides = Arc::default();
            self.sync_dirty = true;
        }
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn heading_collapse_overrides(&self) -> &Arc<HashMap<BlockId, bool>> {
        &self.heading_collapse_overrides
    }

    /// Returns the view-level [`StyleSheet`] overlay applied on top of [`Document::stylesheet`].
    pub fn style_override(&self) -> Option<&StyleSheet> {
        self.style_override.as_ref()
    }

    /// Replaces or clears the view-level [`StyleSheet`] overlay without mutating [`Document`].
    pub fn set_style_override(&mut self, overlay: Option<StyleSheet>) -> bool {
        self.configure_presentation(Some(overlay), None, false)
    }

    /// Resolves the effective [`StyleSheet`] by merging any view-level overlay onto `base`.
    pub fn effective_stylesheet<'a>(&self, base: &'a StyleSheet) -> Cow<'a, StyleSheet> {
        match &self.style_override {
            Some(overlay) if !overlay.styles.is_empty() => Cow::Owned(base.merged_with(overlay)),
            _ => Cow::Borrowed(base),
        }
    }

    /// Returns the active pure-Rust [`BlockChromeMetrics`] used for built-in block chrome.
    pub const fn chrome_metrics(&self) -> BlockChromeMetrics {
        self.cache.chrome_metrics()
    }

    /// Updates [`BlockChromeMetrics`] and invalidates cached block layouts when values change.
    pub fn set_chrome_metrics(&mut self, metrics: BlockChromeMetrics) -> bool {
        self.configure_presentation(None, Some(metrics), false)
    }

    pub(crate) fn configure_presentation(
        &mut self,
        stylesheet: Option<Option<StyleSheet>>,
        metrics: Option<BlockChromeMetrics>,
        font_changed: bool,
    ) -> bool {
        let style_changed =
            if let Some(stylesheet) = stylesheet.filter(|value| *value != self.style_override) {
                self.style_override = stylesheet;
                true
            } else {
                false
            };
        let metrics_changed = metrics.is_some_and(|metrics| self.cache.set_chrome_metrics(metrics));
        if (style_changed || font_changed) && !metrics_changed {
            self.cache.invalidate_all_layouts();
        }
        let changed = style_changed || metrics_changed || font_changed;
        self.presentation_dirty |= changed;
        changed
    }

    pub fn total_height(&self) -> f32 {
        if self.paged_sheet.is_some() {
            return self.paged_total_height_px;
        }
        (self.top_padding_px + self.height_index.total_height() + self.bottom_padding_px)
            .max(self.min_total_height_px)
    }

    pub fn block_y(&self, block_idx: usize) -> f32 {
        self.top_padding_px + self.height_index.prefix_sum(block_idx)
    }

    pub fn block_y_by_id(&self, id: BlockId) -> Option<f32> {
        let &idx = self.id_to_index.get(&id)?;
        Some(self.block_y(idx))
    }
}

mod traversal;
use traversal::{
    block_contains_id, collect_leaf_paragraphs, collect_leaf_paragraphs_in_y_range,
    find_leaf_paragraph, find_table_layout, hit_test_block_chrome, hit_test_layout_recursive,
    nearest_slot, parallel_slot_children, table_selection_rects,
};

#[cfg(test)]
mod presentation_tests;

#[cfg(test)]
mod tests;
