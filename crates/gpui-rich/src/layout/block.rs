//! Recursive block layout, incremental [`LayoutCache`], and view-only [`BlockChromeMetrics`].

use crate::layout::geometry::{Insets, Point, Rect, pt_to_px};
use crate::layout::line::{
    HitResult, ParagraphLayout, layout_paragraph_for_block, layout_source_paragraph,
};
use crate::layout::shaper::{
    GlyphBackend, TextShaper, is_valid_custom_insets, is_valid_custom_size,
};
use crate::model::block::{
    BlockId, BlockKind, BlockNode, BlockShapeKind, CellVAlign, ColumnSpec, Document,
    EditableSlotLayout, ListKind, NumberStyle, TableBlock, TableBorderStyle, block_kinds,
};
use crate::model::payload::CustomPayload;
use crate::model::style::{DocumentLayoutConfig, RgbaColor, SharedStr, StyleSheet};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// A child [`BlockLayout`] positioned relative to its parent container or table cell.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedChildBlock<B: GlyphBackend> {
    pub x: f32,
    pub y: f32,
    pub layout: Arc<BlockLayout<B>>,
}

/// Laid-out geometry and child blocks for a single table cell.
#[derive(Clone, Debug, PartialEq)]
pub struct TableCellLayout<B: GlyphBackend> {
    pub cell_id: BlockId,
    pub row: usize,
    /// Visual grid column index (accounting for preceding `colspan`/`rowspan`).
    pub col: usize,
    /// Storage index inside `TableRow::cells` (used for `PathSegment::TableCell`).
    pub cell_index: usize,
    pub colspan: u16,
    pub rowspan: u16,
    pub is_header: bool,
    pub rect: Rect,
    pub background: Option<RgbaColor>,
    pub children: Vec<PlacedChildBlock<B>>,
}

/// Laid-out grid metrics and cell geometries for a table block.
#[derive(Clone, Debug, PartialEq)]
pub struct TableLayout<B: GlyphBackend> {
    pub total_width: f32,
    pub total_height: f32,
    pub border_style: TableBorderStyle,
    pub column_widths: Vec<f32>,
    pub row_heights: Vec<f32>,
    pub cells: Vec<TableCellLayout<B>>,
}

/// Kind-specific laid-out geometry for a [`BlockLayout`].
#[derive(Clone, Debug, PartialEq)]
pub enum BlockLayoutKind<B: GlyphBackend> {
    Paragraph(ParagraphLayout<B>),
    Heading {
        level: u8,
        collapsed: bool,
        chevron_rect: Rect,
        paragraph: ParagraphLayout<B>,
    },
    ListItem {
        marker: String,
        checked: Option<bool>,
        marker_origin: Point,
        checkbox_rect: Option<Rect>,
        paragraph: ParagraphLayout<B>,
    },
    Blockquote {
        bar_rect: Rect,
        children: Vec<PlacedChildBlock<B>>,
    },
    FootnoteBody {
        label: SharedStr,
        show_divider: bool,
        divider_y: f32,
        children: Vec<PlacedChildBlock<B>>,
    },
    CodeBlock {
        language: Option<String>,
        frame_rect: Rect,
        copy_button_rect: Rect,
        delete_button_rect: Rect,
        language_rect: Rect,
        line_number_gutter_px: f32,
        /// Pairs of visual-line index and one-based source line number.
        line_numbers: Vec<(usize, usize)>,
        content_origin: Point,
        paragraph: ParagraphLayout<B>,
    },
    Table(TableLayout<B>),
    HorizontalRule {
        rule_y: f32,
    },
    CustomText {
        kind: SharedStr,
        data: CustomPayload,
        bounds: Rect,
        chrome: Insets,
        content_origin: Point,
        paragraph: ParagraphLayout<B>,
    },
    CustomContainer {
        kind: SharedStr,
        data: CustomPayload,
        bounds: Rect,
        chrome: Insets,
        children: Vec<PlacedChildBlock<B>>,
        side_by_side: bool,
    },
    CustomGrid {
        kind: SharedStr,
        data: CustomPayload,
        bounds: Rect,
        chrome: Insets,
        content_origin: Point,
        table: TableLayout<B>,
    },
    CustomLeaf {
        kind: SharedStr,
        data: CustomPayload,
        bounds: Rect,
    },
}

/// Cached layout metrics and geometry for a single [`BlockNode`].
#[derive(Clone, Debug, PartialEq)]
pub struct BlockLayout<B: GlyphBackend> {
    pub id: BlockId,
    pub version: u64,
    pub width: f32,
    pub height: f32,
    pub space_before_px: f32,
    pub space_after_px: f32,
    pub kind: BlockLayoutKind<B>,
}

impl<B: GlyphBackend> BlockLayout<B> {
    pub fn paragraph(&self) -> Option<&ParagraphLayout<B>> {
        match &self.kind {
            BlockLayoutKind::Paragraph(p)
            | BlockLayoutKind::Heading { paragraph: p, .. }
            | BlockLayoutKind::ListItem { paragraph: p, .. }
            | BlockLayoutKind::CodeBlock { paragraph: p, .. }
            | BlockLayoutKind::CustomText { paragraph: p, .. } => Some(p),
            BlockLayoutKind::Blockquote { .. }
            | BlockLayoutKind::FootnoteBody { .. }
            | BlockLayoutKind::CustomContainer { .. }
            | BlockLayoutKind::Table(_)
            | BlockLayoutKind::CustomGrid { .. }
            | BlockLayoutKind::HorizontalRule { .. }
            | BlockLayoutKind::CustomLeaf { .. } => None,
        }
    }

    pub fn children(&self) -> Option<&[PlacedChildBlock<B>]> {
        match &self.kind {
            BlockLayoutKind::Blockquote { children, .. }
            | BlockLayoutKind::FootnoteBody { children, .. }
            | BlockLayoutKind::CustomContainer { children, .. } => Some(children),
            _ => None,
        }
    }

    pub fn table_layout(&self) -> Option<&TableLayout<B>> {
        match &self.kind {
            BlockLayoutKind::Table(table) | BlockLayoutKind::CustomGrid { table, .. } => {
                Some(table)
            }
            _ => None,
        }
    }

    pub fn content_origin(&self) -> Point {
        match &self.kind {
            BlockLayoutKind::CodeBlock { content_origin, .. }
            | BlockLayoutKind::CustomText { content_origin, .. }
            | BlockLayoutKind::CustomGrid { content_origin, .. } => *content_origin,
            _ => Point::new(0.0, 0.0),
        }
    }

    pub fn hit_test_local(&self, local_point: Point) -> Option<HitResult> {
        let origin = self.content_origin();
        let para = self.paragraph()?;
        Some(para.hit_test(Point::new(
            local_point.x - origin.x,
            local_point.y - origin.y,
        )))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CacheKey {
    id: BlockId,
    version: u64,
    width_q: i32,
    zoom_q: i32,
}

/// Pure-Rust layout geometry constants (in typographic points) for built-in block chrome.
///
/// Adjust these metrics on [`crate::layout::flow::FlowLayout`] or `crate::gpui::view::RichDocumentView`
/// to customize block padding, indents, gutters, and rail widths without mutating [`Document`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct BlockChromeMetrics {
    pub heading_chevron_size_pt: f32,
    pub heading_chevron_gap_pt: f32,
    pub list_marker_gutter_pt: f32,
    pub checkbox_size_pt: f32,
    pub code_padding_x_pt: f32,
    pub code_padding_y_pt: f32,
    pub code_header_height_pt: f32,
    pub code_copy_button_width_pt: f32,
    pub code_copy_button_height_pt: f32,
    /// Width reserved inside code frames for line numbers. Zero disables them.
    pub code_line_number_gutter_pt: f32,
    /// Width available for passive decoration labels in the left margin of a block.
    pub decoration_gutter_pt: f32,
    pub blockquote_min_indent_pt: f32,
    pub blockquote_rail_width_pt: f32,
    pub horizontal_rule_height_pt: f32,
    pub table_min_row_height_pt: f32,
    /// Minimum vertical spacing reserved above table blocks.
    pub table_space_before_pt: f32,
    /// Minimum vertical spacing reserved below table blocks.
    pub table_space_after_pt: f32,
}

impl Default for BlockChromeMetrics {
    fn default() -> Self {
        Self {
            heading_chevron_size_pt: 16.0,
            heading_chevron_gap_pt: 4.0,
            list_marker_gutter_pt: 18.0,
            checkbox_size_pt: 10.5,
            code_padding_x_pt: 12.0,
            code_padding_y_pt: 10.0,
            code_header_height_pt: 24.0,
            code_copy_button_width_pt: 16.0,
            code_copy_button_height_pt: 16.0,
            code_line_number_gutter_pt: 0.0,
            decoration_gutter_pt: 0.0,
            blockquote_min_indent_pt: 14.0,
            blockquote_rail_width_pt: 3.0,
            horizontal_rule_height_pt: 12.0,
            table_min_row_height_pt: 24.0,
            table_space_before_pt: 18.0,
            table_space_after_pt: 18.0,
        }
    }
}

const DEFAULT_LAYOUT_CACHE_CAPACITY: usize = 2_048;

/// Incremental bounded LRU layout cache keyed by `(BlockId, version, quantized_width, quantized_zoom)`.
pub struct LayoutCache<B: GlyphBackend> {
    entries: crate::model::lru::LruCache<CacheKey, Arc<BlockLayout<B>>>,
    latest_by_id: HashMap<BlockId, CacheKey>,
    source_hidden_ranges: HashMap<BlockId, Vec<Range<usize>>>,
    ordered_markers: HashMap<BlockId, Arc<str>>,
    footnote_numbers: Arc<HashMap<crate::model::anchors::AnchorId, u32>>,
    footnote_body_meta: HashMap<BlockId, (SharedStr, bool)>,
    chrome_metrics: BlockChromeMetrics,
}

impl<B: GlyphBackend> Default for LayoutCache<B> {
    fn default() -> Self {
        Self {
            entries: crate::model::lru::LruCache::new(DEFAULT_LAYOUT_CACHE_CAPACITY),
            latest_by_id: HashMap::new(),
            source_hidden_ranges: HashMap::new(),
            ordered_markers: HashMap::new(),
            footnote_numbers: Arc::default(),
            footnote_body_meta: HashMap::new(),
            chrome_metrics: BlockChromeMetrics::default(),
        }
    }
}

impl<B: GlyphBackend> LayoutCache<B> {
    /// Returns the active pure-Rust [`BlockChromeMetrics`] used when laying out built-in blocks.
    pub const fn chrome_metrics(&self) -> BlockChromeMetrics {
        self.chrome_metrics
    }

    /// Updates [`BlockChromeMetrics`] and clears cached block layouts when values change.
    pub fn set_chrome_metrics(&mut self, metrics: BlockChromeMetrics) -> bool {
        if self.chrome_metrics == metrics {
            return false;
        }
        self.chrome_metrics = metrics;
        self.entries.clear();
        self.latest_by_id.clear();
        true
    }

    /// Clears cached block layouts while preserving source hidden ranges, ordered list markers,
    /// footnote numbers, and [`BlockChromeMetrics`].
    pub fn invalidate_all_layouts(&mut self) {
        self.entries.clear();
        self.latest_by_id.clear();
    }
    pub fn invalidate_block(&mut self, id: BlockId) {
        if let Some(old_key) = self.latest_by_id.remove(&id) {
            self.entries.remove(&old_key);
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.source_hidden_ranges.clear();
        self.latest_by_id.clear();
        self.ordered_markers.clear();
        self.footnote_numbers = Arc::default();
        self.footnote_body_meta.clear();
    }

    pub(crate) fn prune_for_document(
        &mut self,
        live_top_ids: &HashMap<BlockId, usize>,
        doc: &Document,
        active_zoom: Option<f32>,
    ) {
        if let Some(zoom) = active_zoom {
            let zoom_q = (zoom * 100.0).round() as i32;
            self.entries.retain(|key, _| key.zoom_q == zoom_q);
            self.latest_by_id.retain(|_, key| key.zoom_q == zoom_q);
        }
        if self.latest_by_id.len() > live_top_ids.len().saturating_add(64) {
            self.entries.retain(|key, _| {
                live_top_ids.contains_key(&key.id) || doc.find_block(key.id).is_some()
            });
            self.latest_by_id
                .retain(|id, _| live_top_ids.contains_key(id) || doc.find_block(*id).is_some());
        }
        if self.source_hidden_ranges.len() > live_top_ids.len().saturating_add(64) {
            self.source_hidden_ranges
                .retain(|id, _| live_top_ids.contains_key(id) || doc.find_block(*id).is_some());
        }
    }

    #[cfg(feature = "gpui")]
    pub(crate) fn set_source_hidden_ranges(
        &mut self,
        id: BlockId,
        ranges: &[Range<usize>],
    ) -> bool {
        if self
            .source_hidden_ranges
            .get(&id)
            .map_or(&[][..], Vec::as_slice)
            == ranges
        {
            return false;
        }
        if ranges.is_empty() {
            self.source_hidden_ranges.remove(&id);
        } else {
            self.source_hidden_ranges.insert(id, ranges.to_vec());
        }
        true
    }

    pub(crate) fn sync_ordered_markers(&mut self, document: &Document) {
        let next = crate::model::edit::ordered_list_markers(document);
        let has_footnotes = document.anchors.footnotes().next().is_some();
        let next_notes = if has_footnotes {
            document.anchors.footnote_number_map(document)
        } else {
            HashMap::new()
        };
        let changed_notes = (next_notes != *self.footnote_numbers).then_some(&next_notes);
        let mut next_body_meta: HashMap<BlockId, (SharedStr, bool)> = HashMap::new();
        if has_footnotes
            || document
                .blocks
                .iter()
                .any(crate::model::anchors::is_footnote_body)
        {
            let footnote_id_by_block: HashMap<BlockId, crate::model::anchors::AnchorId> = document
                .anchors
                .footnotes()
                .map(|entry| (entry.block_id, entry.id))
                .collect();
            let mut previous_was_footnote = false;
            let mut fallback_index = 1u32;
            for block in &document.blocks {
                if crate::model::anchors::is_footnote_body(block) {
                    let number = footnote_id_by_block
                        .get(&block.id)
                        .and_then(|id| next_notes.get(id).copied())
                        .unwrap_or_else(|| {
                            let current = fallback_index;
                            fallback_index += 1;
                            current
                        });
                    next_body_meta.insert(
                        block.id,
                        (
                            SharedStr::from(format!("{number}.")),
                            !previous_was_footnote,
                        ),
                    );
                    previous_was_footnote = true;
                } else {
                    previous_was_footnote = false;
                }
            }
        }
        if next.is_empty()
            && self.ordered_markers.is_empty()
            && changed_notes.is_none()
            && next_body_meta.is_empty()
            && self.footnote_body_meta.is_empty()
        {
            return;
        }
        fn invalidate_changed<B: GlyphBackend>(
            cache: &mut LayoutCache<B>,
            next: &HashMap<BlockId, String>,
            changed_notes: Option<&HashMap<crate::model::anchors::AnchorId, u32>>,
            next_body_meta: &HashMap<BlockId, (SharedStr, bool)>,
            block: &BlockNode,
        ) -> bool {
            let mut changed = cache.ordered_markers.get(&block.id).map(AsRef::as_ref)
                != next.get(&block.id).map(String::as_str);
            if cache.footnote_body_meta.get(&block.id) != next_body_meta.get(&block.id) {
                changed = true;
            }
            if let Some(numbers) = changed_notes
                && let Some(inline) = block.kind.inline_content()
            {
                changed |= inline.objects.iter().any(|entry| {
                    crate::model::anchors::footnote_reference_id(&entry.object)
                        .is_some_and(|id| cache.footnote_numbers.get(&id) != numbers.get(&id))
                });
            }
            match &block.kind {
                BlockKind::Container { children, .. } => {
                    for child in children {
                        changed |=
                            invalidate_changed(cache, next, changed_notes, next_body_meta, child);
                    }
                }
                BlockKind::Grid { table, .. } => {
                    for child in table
                        .rows
                        .iter()
                        .flat_map(|row| &row.cells)
                        .flat_map(|cell| &cell.blocks)
                    {
                        changed |=
                            invalidate_changed(cache, next, changed_notes, next_body_meta, child);
                    }
                }
                _ => {}
            }
            if changed {
                cache.invalidate_block(block.id);
            }
            changed
        }
        for block in &document.blocks {
            invalidate_changed(self, &next, changed_notes, &next_body_meta, block);
        }
        if changed_notes.is_some() {
            self.footnote_numbers = Arc::new(next_notes);
        }
        self.footnote_body_meta = next_body_meta;
        self.ordered_markers = next
            .into_iter()
            .map(|(id, marker)| {
                let marker = self
                    .ordered_markers
                    .remove(&id)
                    .filter(|previous| previous.as_ref() == marker)
                    .unwrap_or_else(|| Arc::from(marker));
                (id, marker)
            })
            .collect();
    }

    pub fn get_cached(
        &self,
        id: BlockId,
        version: u64,
        max_width: f32,
        zoom: f32,
    ) -> Option<Arc<BlockLayout<B>>> {
        self.get_cached_ref(id, version, max_width, zoom).cloned()
    }

    pub(crate) fn get_cached_ref(
        &self,
        id: BlockId,
        version: u64,
        max_width: f32,
        zoom: f32,
    ) -> Option<&Arc<BlockLayout<B>>> {
        let key = CacheKey {
            id,
            version,
            width_q: (max_width * 4.0).round() as i32,
            zoom_q: (zoom * 100.0).round() as i32,
        };
        self.entries.peek(&key)
    }

    /// Returns the most recently cached layout for `id`, regardless of current viewport/zoom key.
    pub fn get_latest(&self, id: BlockId) -> Option<Arc<BlockLayout<B>>> {
        let key = self.latest_by_id.get(&id)?;
        self.entries.peek(key).cloned()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn get_or_layout<S: TextShaper<Backend = B>>(
        &mut self,
        block: &BlockNode,
        list_marker: Option<&str>,
        sheet: &StyleSheet,
        config: &DocumentLayoutConfig,
        max_width: f32,
        zoom: f32,
        shaper: &mut S,
    ) -> Arc<BlockLayout<B>> {
        let key = CacheKey {
            id: block.id,
            version: block.version,
            width_q: (max_width * 4.0).round() as i32,
            zoom_q: (zoom * 100.0).round() as i32,
        };
        if let Some(cached) = self.entries.get(&key) {
            return Arc::clone(cached);
        }

        shaper.set_footnote_numbers(&self.footnote_numbers);
        let ordered_marker = self.ordered_markers.get(&block.id).cloned();
        let layout = Arc::new(layout_block(
            block,
            ordered_marker.as_deref().or(list_marker),
            sheet,
            config,
            max_width,
            zoom,
            self,
            shaper,
        ));

        if let Some(prev_key) = self.latest_by_id.insert(block.id, key)
            && prev_key != key
        {
            self.entries.remove(&prev_key);
        }
        if let Some((evicted_key, _)) = self.entries.insert(key, Arc::clone(&layout))
            && self.latest_by_id.get(&evicted_key.id) == Some(&evicted_key)
        {
            self.latest_by_id.remove(&evicted_key.id);
        }
        layout
    }
}

mod nodes;
pub use nodes::layout_block;

mod tables;
pub use tables::default_list_marker;
use tables::layout_table;
