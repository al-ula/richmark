use super::*;

impl<B: GlyphBackend> FlowLayout<B> {
    /// Computes canvas-space bounding rectangle for UTF-8 byte `range` inside `block_id`
    /// (used to position platform IME candidate popups).
    #[allow(clippy::too_many_arguments)]
    pub fn range_bounds_in_block<S: TextShaper<Backend = B>>(
        &mut self,
        block_id: BlockId,
        range: std::ops::Range<usize>,
        doc: &Document,
        viewport_width: f32,
        zoom: f32,
        shaper: &mut S,
    ) -> Option<Rect> {
        let path = doc.path_for_block(block_id)?;
        let top_id = path.first().map(|segment| match *segment {
            PathSegment::Block(id) => id,
            PathSegment::TableCell { table_id, .. } => table_id,
        })?;
        let top_index = doc.top_level_index(top_id)?;
        let top_block = doc.blocks.get(top_index)?;
        let (block_x, max_width) =
            resolve_block_horizontal_span(viewport_width, &doc.config, top_block.width_mode, zoom);
        let block_y = self.block_y(top_index);
        let marker = self.list_markers.get(top_index).and_then(|m| m.as_deref());
        let effective_sheet = self.effective_stylesheet(&doc.stylesheet);
        let layout = self.cache.get_or_layout(
            top_block,
            marker,
            &effective_sheet,
            &doc.config,
            max_width,
            zoom,
            shaper,
        );

        let mut leaf_paragraphs = Vec::new();
        collect_leaf_paragraphs(&layout, block_x, block_y, &mut leaf_paragraphs);
        let leaf = leaf_paragraphs
            .into_iter()
            .find(|entry| entry.block_id == block_id)?;

        if range.is_empty() {
            return Some(
                leaf.paragraph
                    .caret_rect(range.start, Affinity::Downstream)
                    .translate(leaf.origin_x, leaf.origin_y),
            );
        }

        let rects = leaf.paragraph.selection_rects(range.clone(), false);
        if let Some(first) = rects.first() {
            let mut union = *first;
            for rect in rects.iter().skip(1) {
                let min_x = union.x.min(rect.x);
                let min_y = union.y.min(rect.y);
                let max_x = union.right().max(rect.right());
                let max_y = union.bottom().max(rect.bottom());
                union = Rect::new(min_x, min_y, max_x - min_x, max_y - min_y);
            }
            Some(union.translate(leaf.origin_x, leaf.origin_y))
        } else {
            Some(
                leaf.paragraph
                    .caret_rect(range.start, Affinity::Downstream)
                    .translate(leaf.origin_x, leaf.origin_y),
            )
        }
    }

    pub fn block_canvas_y(&self, pos: &DocPos, doc: &Document) -> Option<f32> {
        let top_id = pos.top_level_block_id()?;
        let top_index = doc.top_level_index(top_id)?;
        Some(self.block_y(top_index))
    }

    pub(crate) fn block_layout_in_visible<'a>(
        &self,
        block_id: BlockId,
        visible: &'a [VisibleBlock<B>],
    ) -> Option<(&'a BlockLayout<B>, Point)> {
        visible.iter().find_map(|block| {
            Self::find_block_layout(&block.layout, block_id, Point::new(block.x, block.y))
        })
    }

    pub(super) fn find_block_layout(
        layout: &BlockLayout<B>,
        id: BlockId,
        origin: Point,
    ) -> Option<(&BlockLayout<B>, Point)> {
        if layout.id == id {
            return Some((layout, origin));
        }
        if let Some(children) = layout.children() {
            return children.iter().find_map(|child| {
                Self::find_block_layout(
                    &child.layout,
                    id,
                    Point::new(origin.x + child.x, origin.y + child.y),
                )
            });
        }
        let content = layout.content_origin();
        layout.table_layout()?.cells.iter().find_map(|cell| {
            cell.children.iter().find_map(|child| {
                Self::find_block_layout(
                    &child.layout,
                    id,
                    Point::new(
                        origin.x + content.x + cell.rect.x + child.x,
                        origin.y + content.y + cell.rect.y + child.y,
                    ),
                )
            })
        })
    }

    /// Returns a block's bounds, including container and table-cell descendants.
    pub fn block_rect_in_visible(
        &self,
        block_id: BlockId,
        visible: &[VisibleBlock<B>],
    ) -> Option<Rect> {
        let (layout, origin) = self.block_layout_in_visible(block_id, visible)?;
        Some(Rect::new(origin.x, origin.y, layout.width, layout.height))
    }

    /// Returns the canvas-space bounding rectangle of a visible code block's header language label.
    pub fn code_block_language_rect_in_visible(
        &self,
        block_id: BlockId,
        visible: &[VisibleBlock<B>],
    ) -> Option<Rect> {
        let (layout, origin) = self.block_layout_in_visible(block_id, visible)?;
        match &layout.kind {
            BlockLayoutKind::CodeBlock { language_rect, .. }
                if language_rect.width > 0.0 && language_rect.height > 0.0 =>
            {
                Some(language_rect.translate(origin.x, origin.y))
            }
            _ => None,
        }
    }

    /// Returns the canvas-space bounding rectangle of UTF-8 byte `range` inside a visible
    /// text-bearing block (including blockquote and table-cell descendants).
    pub fn text_range_rect_in_visible(
        &self,
        block_id: BlockId,
        range: std::ops::Range<usize>,
        visible: &[VisibleBlock<B>],
    ) -> Option<Rect> {
        let (layout, origin) = self.block_layout_in_visible(block_id, visible)?;
        let paragraph = layout.paragraph()?;
        let content_origin = layout.content_origin();
        let origin_x = origin.x + content_origin.x;
        let origin_y = origin.y + content_origin.y;
        if range.is_empty() {
            return Some(
                paragraph
                    .caret_rect(range.start, Affinity::Downstream)
                    .translate(origin_x, origin_y),
            );
        }
        let rects = paragraph.selection_rects(range.clone(), false);
        if let Some(first) = rects.first() {
            let mut union = *first;
            for rect in rects.iter().skip(1) {
                let min_x = union.x.min(rect.x);
                let min_y = union.y.min(rect.y);
                let max_x = union.right().max(rect.right());
                let max_y = union.bottom().max(rect.bottom());
                union = Rect::new(min_x, min_y, max_x - min_x, max_y - min_y);
            }
            Some(union.translate(origin_x, origin_y))
        } else {
            Some(
                paragraph
                    .caret_rect(range.start, Affinity::Downstream)
                    .translate(origin_x, origin_y),
            )
        }
    }

    /// Returns a table's cached layout and its canvas-space origin.
    pub fn table_rect_in_visible<'a>(
        &self,
        table_id: BlockId,
        visible: &'a [VisibleBlock<B>],
    ) -> Option<(&'a crate::layout::block::TableLayout<B>, Point)> {
        visible.iter().find_map(|block| {
            find_table_layout(&block.layout, table_id, Point::new(block.x, block.y))
        })
    }

    /// Returns cached canvas bounds for a nested block without measuring layout.
    pub fn block_rect_cached(
        &self,
        block_id: BlockId,
        doc: &Document,
        viewport_width: f32,
        zoom: f32,
    ) -> Option<Rect> {
        let index = self.cached_root_index(doc, block_id)?;
        let (layout, origin) = self.cached_layout_at(doc, index, viewport_width, zoom)?;
        let (layout, origin) = Self::find_block_layout(layout, block_id, origin)?;
        Some(Rect::new(origin.x, origin.y, layout.width, layout.height))
    }

    /// Returns cached visual grid geometry for a table and its canvas-space origin.
    pub fn table_layout_cached(
        &self,
        table_id: BlockId,
        doc: &Document,
        viewport_width: f32,
        zoom: f32,
    ) -> Option<(&crate::layout::block::TableLayout<B>, Point)> {
        let index = self.cached_root_index(doc, table_id)?;
        let (layout, origin) = self.cached_layout_at(doc, index, viewport_width, zoom)?;
        find_table_layout(layout, table_id, origin)
    }

    /// Hit-tests within laid-out content, without snapping across gaps or measuring a block.
    pub fn hit_test_cached_canvas(
        &self,
        point: Point,
        doc: &Document,
        viewport_width: f32,
        zoom: f32,
    ) -> Option<HitTarget> {
        let y = (point.y - self.top_padding_px).max(0.0);
        let index = self.height_index.index_at_y(y);
        let (layout, origin) = self.cached_layout_at(doc, index, viewport_width, zoom)?;
        Rect::new(origin.x, origin.y, layout.width, layout.height)
            .contains(point)
            .then_some(())?;
        hit_test_target_recursive(
            layout,
            Point::new(point.x - origin.x, point.y - origin.y),
            smallvec::SmallVec::new(),
        )
    }

    pub(super) fn cached_root_index(&self, doc: &Document, id: BlockId) -> Option<usize> {
        self.id_to_index.get(&id).copied().or_else(|| {
            let top_id = doc.doc_pos_for_block(id, 0)?.top_level_block_id()?;
            self.id_to_index.get(&top_id).copied()
        })
    }

    pub(super) fn cached_layout_at(
        &self,
        doc: &Document,
        index: usize,
        viewport_width: f32,
        zoom: f32,
    ) -> Option<(&BlockLayout<B>, Point)> {
        if !self.is_visible(index) || self.needs_geometry_sync(doc, viewport_width, zoom) {
            return None;
        }
        let block = doc.blocks.get(index)?;
        if self.block_ids.get(index) != Some(&block.id) {
            return None;
        }
        let (x, width) =
            resolve_block_horizontal_span(viewport_width, &doc.config, block.width_mode, zoom);
        let layout = self
            .cache
            .get_cached_ref(block.id, block.version, width, zoom)?;
        Some((layout, Point::new(x, self.block_y(index))))
    }
}

/// Structured spatial hit information for an already-laid-out point.
#[derive(Clone, Debug, PartialEq)]
pub struct HitTarget {
    pub pos: Option<DocPos>,
    pub kind: HitTargetKind,
}

/// The most specific structural or inline target at a point.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HitTargetKind {
    Block(BlockId),
    TableCell {
        table_id: BlockId,
        row: usize,
        col: usize,
        cell_id: BlockId,
    },
    Link {
        block_id: BlockId,
        url: String,
    },
    TableBoundary {
        table_id: BlockId,
        boundary: TableBoundaryKind,
        /// Visual insertion boundary for rows and columns; zero for the outer border.
        index: usize,
    },
}

/// Which grid boundary was hit. The outer border takes precedence at table edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TableBoundaryKind {
    Row,
    Column,
    Table,
}

/// The hit identity independent of the caret position, for deduplicating hover signals.
pub type HoverTarget = HitTargetKind;

fn hit_test_target_recursive<B: GlyphBackend>(
    layout: &BlockLayout<B>,
    local: Point,
    mut path: smallvec::SmallVec<[PathSegment; 4]>,
) -> Option<HitTarget> {
    if !Rect::new(0.0, 0.0, layout.width, layout.height).contains(local) {
        return None;
    }
    if let Some(children) = layout.children()
        && let Some(child) = children.iter().find(|child| {
            Rect::new(child.x, child.y, child.layout.width, child.layout.height).contains(local)
        })
    {
        path.push(PathSegment::Block(layout.id));
        return hit_test_target_recursive(
            &child.layout,
            Point::new(local.x - child.x, local.y - child.y),
            path,
        );
    }
    if let Some(table) = layout.table_layout() {
        let content = layout.content_origin();
        let table_point = Point::new(local.x - content.x, local.y - content.y);
        let boundary = |boundary, index| HitTarget {
            pos: None,
            kind: HitTargetKind::TableBoundary {
                table_id: layout.id,
                boundary,
                index,
            },
        };
        const BORDER_SLOP: f32 = 4.0;
        if Rect::new(0.0, 0.0, table.total_width, table.total_height).contains(table_point)
            && (table_point.x <= BORDER_SLOP
                || table.total_width - table_point.x <= BORDER_SLOP
                || table_point.y <= BORDER_SLOP
                || table.total_height - table_point.y <= BORDER_SLOP)
        {
            return Some(boundary(TableBoundaryKind::Table, 0));
        }
        if let Some(cell) = table
            .cells
            .iter()
            .find(|cell| cell.rect.contains(table_point))
        {
            let cell_point = Point::new(table_point.x - cell.rect.x, table_point.y - cell.rect.y);
            if cell_point.x <= BORDER_SLOP {
                return Some(boundary(TableBoundaryKind::Column, cell.col));
            }
            if cell.rect.width - cell_point.x <= BORDER_SLOP {
                return Some(boundary(
                    TableBoundaryKind::Column,
                    cell.col + usize::from(cell.colspan),
                ));
            }
            if cell_point.y <= BORDER_SLOP {
                return Some(boundary(TableBoundaryKind::Row, cell.row));
            }
            if cell.rect.height - cell_point.y <= BORDER_SLOP {
                return Some(boundary(
                    TableBoundaryKind::Row,
                    cell.row + usize::from(cell.rowspan),
                ));
            }
            let mut target = HitTarget {
                pos: None,
                kind: HitTargetKind::TableCell {
                    table_id: layout.id,
                    row: cell.row,
                    col: cell.col,
                    cell_id: cell.cell_id,
                },
            };
            if let Some(child) = cell.children.iter().find(|child| {
                Rect::new(child.x, child.y, child.layout.width, child.layout.height)
                    .contains(cell_point)
            }) {
                path.push(PathSegment::TableCell {
                    table_id: layout.id,
                    row: cell.row,
                    col: cell.cell_index,
                });
                if let Some(child_hit) = hit_test_target_recursive(
                    &child.layout,
                    Point::new(cell_point.x - child.x, cell_point.y - child.y),
                    path,
                ) {
                    match child_hit.kind {
                        HitTargetKind::Block(_) => target.pos = child_hit.pos,
                        _ => return Some(child_hit),
                    }
                }
            }
            return Some(target);
        }
    }
    let mut kind = HitTargetKind::Block(layout.id);
    let pos = layout.hit_test_local(local).map(|hit| {
        if let Some(link) = hit.link {
            kind = HitTargetKind::Link {
                block_id: layout.id,
                url: link.href,
            };
        }
        path.push(PathSegment::Block(layout.id));
        DocPos {
            path,
            offset: hit.offset,
        }
    });
    Some(HitTarget { pos, kind })
}

impl<B: GlyphBackend> FlowLayout<B> {
    pub(super) fn rebuild_height_index(&mut self) {
        if let Some(sheet) = self.paged_sheet {
            self.rebuild_paged_height_index(sheet);
            return;
        }
        self.paginated_layouts.clear();
        self.height_index = HeightIndex::new(self.metrics.len());
        for i in 0..self.metrics.len() {
            let slot = self.compute_slot_height(i);
            self.height_index.set_slot(i, slot);
        }
    }

    pub(super) fn update_slot_and_prev_neighbor(&mut self, idx: usize) {
        if let Some(sheet) = self.paged_sheet {
            self.rebuild_paged_height_index(sheet);
            return;
        }
        let slot = self.compute_slot_height(idx);
        self.height_index.set_slot(idx, slot);
        if let Some(prev) = self.prev_visible(idx) {
            let prev_slot = self.compute_slot_height(prev);
            self.height_index.set_slot(prev, prev_slot);
        }
    }

    pub(super) fn compute_slot_height(&self, idx: usize) -> f32 {
        if !self.is_visible(idx) {
            return 0.0;
        }
        let m = self.metrics[idx];
        let gap = if let Some(next) = self.next_visible(idx) {
            m.space_after.max(self.metrics[next].space_before)
        } else {
            0.0
        };
        m.content_height + gap
    }

    pub(super) fn next_visible(&self, idx: usize) -> Option<usize> {
        let next = self.next_visible_from(idx + 1);
        (next < self.visibility.len()).then_some(next)
    }

    pub(super) fn prev_visible(&self, idx: usize) -> Option<usize> {
        (0..idx).rev().find(|&i| self.visibility[i])
    }
}

/// Canvas-space placement of a visible text-bearing leaf paragraph (top-level or nested).
pub struct VisibleLeafParagraph<'layout, B: GlyphBackend> {
    pub block_id: BlockId,
    pub origin_x: f32,
    pub origin_y: f32,
    pub paragraph: &'layout crate::layout::line::ParagraphLayout<B>,
}

/// Collects all visible text-bearing leaf paragraphs (including blockquote and table cell children)
/// with their canvas-space content origins.
pub fn collect_visible_leaf_paragraphs<'layout, B: GlyphBackend>(
    visible_blocks: &'layout [VisibleBlock<B>],
) -> Vec<VisibleLeafParagraph<'layout, B>> {
    let mut leaves = Vec::new();
    for visible in visible_blocks {
        collect_leaf_paragraphs(&visible.layout, visible.x, visible.y, &mut leaves);
    }
    leaves
}

/// Collects text-bearing leaf paragraphs whose canvas-space vertical bounds intersect `[min_y, max_y]`,
/// culling off-screen container children and table cells (including rows of large tables).
pub fn collect_visible_leaf_paragraphs_in_y_range<'layout, B: GlyphBackend>(
    visible_blocks: &'layout [VisibleBlock<B>],
    min_y: f32,
    max_y: f32,
) -> Vec<VisibleLeafParagraph<'layout, B>> {
    let mut leaves = Vec::new();
    for visible in visible_blocks {
        if visible.y + visible.layout.height < min_y || visible.y > max_y {
            continue;
        }
        collect_leaf_paragraphs_in_y_range(
            &visible.layout,
            visible.x,
            visible.y,
            min_y,
            max_y,
            &mut leaves,
        );
    }
    leaves
}
