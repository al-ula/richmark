use super::*;

impl<B: GlyphBackend> FlowLayout<B> {
    /// Returns the canvas-space rectangle of an inline object using cached layouts.
    pub fn inline_object_rect_cached(
        &self,
        block_id: BlockId,
        object_id: InlineObjectId,
        doc: &Document,
        viewport_width: f32,
        zoom: f32,
    ) -> Option<Rect> {
        let pos = doc.doc_pos_for_block(block_id, 0)?;
        let top_id = pos.top_level_block_id()?;
        let top_index = doc.top_level_index(top_id)?;
        let top_block = doc.blocks.get(top_index)?;
        let layout = self.effective_block_layout(top_id, self.cache.get_latest(top_id)?);
        let (block_x, _) =
            resolve_block_horizontal_span(viewport_width, &doc.config, top_block.width_mode, zoom);
        let block_y = self.block_y(top_index);

        let mut leaves = Vec::new();
        collect_leaf_paragraphs(&layout, block_x, block_y, &mut leaves);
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

    /// Computes canvas-space selection rectangles for the visible blocks.
    pub fn selection_rects_for_visible(
        &self,
        selection: &DocumentSelection,
        visible_blocks: &[VisibleBlock<B>],
    ) -> Vec<Rect> {
        let mut rects = Vec::new();
        match selection {
            DocumentSelection::Text { anchor, focus, .. } => {
                if anchor == focus {
                    return rects;
                }
                let Some(anchor_leaf_id) = anchor.leaf_block_id() else {
                    return rects;
                };
                let Some(focus_leaf_id) = focus.leaf_block_id() else {
                    return rects;
                };
                let Some(&anchor_order) = self.leaf_order.get(&anchor_leaf_id) else {
                    return rects;
                };
                let Some(&focus_order) = self.leaf_order.get(&focus_leaf_id) else {
                    return rects;
                };

                let ((start_order, start_offset), (end_order, end_offset)) =
                    if (anchor_order, anchor.offset) <= (focus_order, focus.offset) {
                        ((anchor_order, anchor.offset), (focus_order, focus.offset))
                    } else {
                        ((focus_order, focus.offset), (anchor_order, anchor.offset))
                    };

                let mut leaf_paragraphs = Vec::new();
                for visible in visible_blocks {
                    collect_leaf_paragraphs(
                        &visible.layout,
                        visible.x,
                        visible.y,
                        &mut leaf_paragraphs,
                    );
                }

                for leaf in leaf_paragraphs {
                    let Some(&leaf_order) = self.leaf_order.get(&leaf.block_id) else {
                        continue;
                    };
                    if leaf_order < start_order || leaf_order > end_order {
                        continue;
                    }
                    let block_len = leaf
                        .paragraph
                        .lines
                        .last()
                        .map(|line| line.doc_range.end)
                        .unwrap_or(0);
                    let range = if start_order == end_order {
                        start_offset..end_offset
                    } else if leaf_order == start_order {
                        start_offset..block_len
                    } else if leaf_order == end_order {
                        0..end_offset
                    } else {
                        0..block_len
                    };
                    let trailing = leaf_order < end_order;
                    for rect in leaf.paragraph.selection_rects(range, trailing) {
                        rects.push(rect.translate(leaf.origin_x, leaf.origin_y));
                    }
                }
            }
            DocumentSelection::TableCells {
                table_id,
                anchor_cell,
                focus_cell,
            } => {
                let row_min = anchor_cell.0.min(focus_cell.0);
                let row_max = anchor_cell.0.max(focus_cell.0);
                let col_min = anchor_cell.1.min(focus_cell.1);
                let col_max = anchor_cell.1.max(focus_cell.1);
                if let Some((table, origin)) = visible_blocks.iter().find_map(|visible| {
                    find_table_layout(&visible.layout, *table_id, Point::new(visible.x, visible.y))
                }) {
                    rects.extend(table_selection_rects(
                        table,
                        origin,
                        (row_min, row_max),
                        (col_min, col_max),
                    ));
                }
            }
        }
        rects
    }

    /// Computes canvas-space selection rectangles using the latest cached block layouts
    /// (without requiring a [`TextShaper`] or active `prepaint` visible list).
    pub fn cached_selection_rects(
        &self,
        selection: &DocumentSelection,
        doc: &Document,
        viewport_width: f32,
        zoom: f32,
    ) -> Vec<Rect> {
        let mut rects = Vec::new();
        match selection {
            DocumentSelection::Text { anchor, focus, .. } => {
                if anchor == focus {
                    return rects;
                }
                let Some(anchor_leaf_id) = anchor.leaf_block_id() else {
                    return rects;
                };
                let Some(focus_leaf_id) = focus.leaf_block_id() else {
                    return rects;
                };
                let Some(&anchor_order) = self.leaf_order.get(&anchor_leaf_id) else {
                    return rects;
                };
                let Some(&focus_order) = self.leaf_order.get(&focus_leaf_id) else {
                    return rects;
                };

                let ((start_order, start_offset), (end_order, end_offset)) =
                    if (anchor_order, anchor.offset) <= (focus_order, focus.offset) {
                        ((anchor_order, anchor.offset), (focus_order, focus.offset))
                    } else {
                        ((focus_order, focus.offset), (anchor_order, anchor.offset))
                    };

                for ((top_index, block), visible) in doc
                    .blocks
                    .iter()
                    .enumerate()
                    .zip(self.visibility.iter().copied())
                {
                    if !visible {
                        continue;
                    }
                    let Some(layout) = self.cache.get_latest(block.id) else {
                        continue;
                    };
                    let (block_x, _) = resolve_block_horizontal_span(
                        viewport_width,
                        &doc.config,
                        block.width_mode,
                        zoom,
                    );
                    let block_y = self.block_y(top_index);
                    let mut leaf_paragraphs = Vec::new();
                    collect_leaf_paragraphs(&layout, block_x, block_y, &mut leaf_paragraphs);

                    for leaf in leaf_paragraphs {
                        let Some(&leaf_order) = self.leaf_order.get(&leaf.block_id) else {
                            continue;
                        };
                        if leaf_order < start_order || leaf_order > end_order {
                            continue;
                        }
                        let block_len = leaf
                            .paragraph
                            .lines
                            .last()
                            .map(|line| line.doc_range.end)
                            .unwrap_or(0);
                        let range = if start_order == end_order {
                            start_offset..end_offset
                        } else if leaf_order == start_order {
                            start_offset..block_len
                        } else if leaf_order == end_order {
                            0..end_offset
                        } else {
                            0..block_len
                        };
                        let trailing = leaf_order < end_order;
                        for rect in leaf.paragraph.selection_rects(range, trailing) {
                            rects.push(rect.translate(leaf.origin_x, leaf.origin_y));
                        }
                    }
                }
            }
            DocumentSelection::TableCells {
                table_id,
                anchor_cell,
                focus_cell,
            } => {
                let Some(path) = doc.path_for_block(*table_id) else {
                    return rects;
                };
                let Some(top_id) = path.first().map(|segment| match *segment {
                    PathSegment::Block(id) => id,
                    PathSegment::TableCell { table_id, .. } => table_id,
                }) else {
                    return rects;
                };
                let Some(top_index) = doc.top_level_index(top_id) else {
                    return rects;
                };
                let Some(top_block) = doc.blocks.get(top_index) else {
                    return rects;
                };
                let Some(layout) = self.cache.get_latest(top_id) else {
                    return rects;
                };
                let (block_x, _) = resolve_block_horizontal_span(
                    viewport_width,
                    &doc.config,
                    top_block.width_mode,
                    zoom,
                );
                let block_y = self.block_y(top_index);
                if let Some((table, origin)) =
                    find_table_layout(&layout, *table_id, Point::new(block_x, block_y))
                {
                    let row_min = anchor_cell.0.min(focus_cell.0);
                    let row_max = anchor_cell.0.max(focus_cell.0);
                    let col_min = anchor_cell.1.min(focus_cell.1);
                    let col_max = anchor_cell.1.max(focus_cell.1);
                    rects.extend(table_selection_rects(
                        table,
                        origin,
                        (row_min, row_max),
                        (col_min, col_max),
                    ));
                }
            }
        }
        rects
    }

    pub fn caret_rect_in_visible(
        &self,
        pos: &DocPos,
        affinity: Affinity,
        visible_blocks: &[VisibleBlock<B>],
    ) -> Option<Rect> {
        let top_id = pos.top_level_block_id()?;
        let leaf_id = pos.leaf_block_id()?;
        let visible = visible_blocks.iter().find(|entry| entry.id == top_id)?;
        let mut leaf_paragraphs = Vec::new();
        collect_leaf_paragraphs(&visible.layout, visible.x, visible.y, &mut leaf_paragraphs);
        let target = leaf_paragraphs
            .into_iter()
            .find(|leaf| leaf.block_id == leaf_id)?;
        Some(
            target
                .paragraph
                .caret_rect(pos.offset, affinity)
                .translate(target.origin_x, target.origin_y),
        )
    }

    /// Returns the canvas-space caret rectangle for `pos` using the latest cached block layout
    /// (without requiring a [`TextShaper`]).
    pub fn cached_caret_rect(
        &self,
        pos: &DocPos,
        affinity: Affinity,
        doc: &Document,
        viewport_width: f32,
        zoom: f32,
    ) -> Option<Rect> {
        let top_id = pos.top_level_block_id()?;
        let leaf_id = pos.leaf_block_id()?;
        let top_index = doc.top_level_index(top_id)?;
        let top_block = doc.blocks.get(top_index)?;
        let layout = self.effective_block_layout(top_id, self.cache.get_latest(top_id)?);
        let (block_x, _) =
            resolve_block_horizontal_span(viewport_width, &doc.config, top_block.width_mode, zoom);
        let block_y = self.block_y(top_index);

        let mut leaf_paragraphs = Vec::new();
        collect_leaf_paragraphs(&layout, block_x, block_y, &mut leaf_paragraphs);
        let target = leaf_paragraphs
            .into_iter()
            .find(|leaf| leaf.block_id == leaf_id)?;
        Some(
            target
                .paragraph
                .caret_rect(pos.offset, affinity)
                .translate(target.origin_x, target.origin_y),
        )
    }

    /// Returns the visual line start or end byte offset and affinity for `pos` using cached layout.
    pub fn cached_line_boundary(
        &self,
        pos: &DocPos,
        affinity: Affinity,
        to_end: bool,
    ) -> Option<(usize, Affinity)> {
        let top_id = pos.top_level_block_id()?;
        let leaf_id = pos.leaf_block_id()?;
        let layout = self.effective_block_layout(top_id, self.cache.get_latest(top_id)?);
        let mut leaf_paragraphs = Vec::new();
        collect_leaf_paragraphs(&layout, 0.0, 0.0, &mut leaf_paragraphs);
        let target = leaf_paragraphs
            .into_iter()
            .find(|leaf| leaf.block_id == leaf_id)?;
        if target.paragraph.lines.is_empty() {
            return Some((0, Affinity::Downstream));
        }
        let line_index = target.paragraph.line_index_for_pos(pos.offset, affinity);
        let line = target.paragraph.lines.get(line_index)?;
        if to_end {
            let end_affinity = if line.soft_wrapped {
                Affinity::Upstream
            } else {
                Affinity::Downstream
            };
            Some((line.doc_range.end, end_affinity))
        } else {
            Some((line.doc_range.start, Affinity::Downstream))
        }
    }

    /// Moves the caret vertically by `delta_lines` (`-1` up, `+1` down), preserving `goal_x`
    /// across soft-wrapped lines and visible leaf block boundaries.
    #[allow(clippy::too_many_arguments)]
    pub fn cached_vertical_move(
        &self,
        pos: &DocPos,
        affinity: Affinity,
        goal_x: Option<f32>,
        delta_lines: isize,
        doc: &Document,
        viewport_width: f32,
        zoom: f32,
    ) -> Option<(DocPos, Affinity, f32)> {
        if delta_lines == 0 {
            return None;
        }
        let top_id = pos.top_level_block_id()?;
        let leaf_id = pos.leaf_block_id()?;
        let top_index = doc.top_level_index(top_id)?;
        let top_block = doc.blocks.get(top_index)?;
        let (block_x, _) =
            resolve_block_horizontal_span(viewport_width, &doc.config, top_block.width_mode, zoom);
        let block_y = self.block_y(top_index);

        let effective_goal_x = goal_x.unwrap_or_else(|| {
            self.cached_caret_rect(pos, affinity, doc, viewport_width, zoom)
                .map(|rect| rect.x)
                .unwrap_or(block_x)
        });

        // 1. Try moving inside the current leaf paragraph first.
        if let Some(layout) = self.cache.get_latest(top_id) {
            let mut leaf_paragraphs = Vec::new();
            collect_leaf_paragraphs(&layout, block_x, block_y, &mut leaf_paragraphs);
            if let Some(current_leaf) = leaf_paragraphs
                .into_iter()
                .find(|leaf| leaf.block_id == leaf_id)
                && let Some((next_offset, next_affinity)) = current_leaf.paragraph.vertical_step(
                    pos.offset,
                    affinity,
                    effective_goal_x - current_leaf.origin_x,
                    delta_lines,
                )
            {
                let mut next_pos = pos.clone();
                next_pos.offset = next_offset;
                return Some((next_pos, next_affinity, effective_goal_x));
            }
        }

        let parallel = (pos.path.len() > 1 && doc.is_editable_slot(leaf_id))
            .then(|| self.cache.get_latest(top_id))
            .flatten()
            .and_then(|layout| {
                parallel_slot_children(&layout, leaf_id, block_x)
                    .map(|(children, _)| children.len())
            });
        let visible_leaves = self.visible_leaf_blocks(doc);
        let current_leaf_index = visible_leaves
            .iter()
            .position(|block| block.id == leaf_id)?;
        let target_leaf_index = if let Some(count) = parallel {
            let (_, index) = doc.locate_block(leaf_id)?;
            let first = current_leaf_index.checked_sub(index)?;
            if delta_lines < 0 {
                first.checked_sub(1)?
            } else {
                first + count
            }
        } else if delta_lines < 0 {
            current_leaf_index.checked_sub(1)?
        } else {
            current_leaf_index + 1
        };
        let target_leaf = visible_leaves.get(target_leaf_index)?;
        let mut target_path = doc.path_for_block(target_leaf.id)?;
        let target_top_id = target_path.first().map(|segment| match *segment {
            PathSegment::Block(id) => id,
            PathSegment::TableCell { table_id, .. } => table_id,
        })?;
        let target_top_index = doc.top_level_index(target_top_id)?;
        let target_top_block = doc.blocks.get(target_top_index)?;
        let (target_block_x, _) = resolve_block_horizontal_span(
            viewport_width,
            &doc.config,
            target_top_block.width_mode,
            zoom,
        );
        let target_block_y = self.block_y(target_top_index);

        if let Some(target_layout) = self.cache.get_latest(target_top_id) {
            let mut target_id = target_leaf.id;
            if target_path.len() > 1
                && doc.is_editable_slot(target_id)
                && let Some((children, origin_x)) =
                    parallel_slot_children(&target_layout, target_id, target_block_x)
                && let Some(child) = nearest_slot(children, effective_goal_x - origin_x)
            {
                target_id = child.layout.id;
                target_path = doc.path_for_block(target_id)?;
            }
            let mut leaf_paragraphs = Vec::new();
            collect_leaf_paragraphs(
                &target_layout,
                target_block_x,
                target_block_y,
                &mut leaf_paragraphs,
            );
            if let Some(leaf_ref) = leaf_paragraphs
                .into_iter()
                .find(|leaf| leaf.block_id == target_id)
                && let Some(line) = if delta_lines < 0 {
                    leaf_ref.paragraph.lines.last()
                } else {
                    leaf_ref.paragraph.lines.first()
                }
            {
                let hit = leaf_ref.paragraph.hit_test(Point::new(
                    effective_goal_x - leaf_ref.origin_x,
                    line.rect.center().y,
                ));
                return Some((
                    DocPos {
                        path: target_path,
                        offset: hit.offset,
                    },
                    hit.affinity,
                    effective_goal_x,
                ));
            }
        }

        // Fallback when the adjacent block is off-screen and not yet laid out.
        let fallback_offset = if delta_lines < 0 {
            target_leaf
                .kind
                .inline_content()
                .map(|inline| inline.len())
                .unwrap_or(0)
        } else {
            0
        };
        Some((
            DocPos {
                path: target_path,
                offset: fallback_offset,
            },
            Affinity::Downstream,
            effective_goal_x,
        ))
    }
}
