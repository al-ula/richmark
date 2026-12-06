use super::*;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct PaginationBlockFlags {
    pub(super) is_splittable: bool,
    pub(super) is_heading: bool,
}

impl PaginationBlockFlags {
    pub(super) fn from_block(block: &BlockNode) -> Self {
        Self {
            is_splittable: block.kind.is_paragraph() || block.kind.list_item_data().is_some(),
            is_heading: block.kind.heading_data().is_some(),
        }
    }
}

/// Shifts visual lines inside a splittable block (`Paragraph` or `ListItem`) across page
/// boundaries in [`HorizontalLayout::Paged`] mode.
///
/// Returns the original `Arc` untouched when no line crosses a page boundary.
pub(super) fn paginate_block_layout<B: GlyphBackend>(
    layout: &Arc<BlockLayout<B>>,
    start_rel_y: f32,
    page_stride: f32,
    content_height: f32,
) -> (Arc<BlockLayout<B>>, bool) {
    if page_stride <= 0.0 || content_height <= 0.0 {
        return (Arc::clone(layout), false);
    }

    let Some(paragraph) = splittable_paragraph(layout) else {
        return (Arc::clone(layout), false);
    };
    if paragraph.lines.is_empty() {
        return (Arc::clone(layout), false);
    }

    let mut shifts = Vec::with_capacity(paragraph.lines.len());
    let mut cumulative_shift = 0.0f32;
    let mut any_shift = false;

    for line in &paragraph.lines {
        let abs_y = start_rel_y + line.rect.y + cumulative_shift;
        let page = (abs_y / page_stride).floor().max(0.0);
        let pos_in_page = abs_y - page * page_stride;
        if pos_in_page > 0.5 && pos_in_page + line.rect.height > content_height + 0.5 {
            let next_page_top = (page + 1.0) * page_stride;
            let delta = (next_page_top - abs_y).max(0.0);
            if delta > 0.0 {
                cumulative_shift += delta;
                any_shift = true;
            }
        }
        shifts.push(cumulative_shift);
    }

    if !any_shift {
        return (Arc::clone(layout), false);
    }

    let mut cloned = (**layout).clone();
    if let Some(cloned_paragraph) = splittable_paragraph_mut(&mut cloned) {
        for (line, shift) in cloned_paragraph.lines.iter_mut().zip(shifts) {
            if shift > 0.0 {
                line.rect.y += shift;
                line.baseline_y += shift;
            }
        }
        if let Some(last) = cloned_paragraph.lines.last() {
            let new_height = last.rect.bottom().max(cloned_paragraph.height);
            cloned_paragraph.height = new_height;
            cloned.height = new_height;
        }
    }
    (Arc::new(cloned), true)
}

fn splittable_paragraph<B: GlyphBackend>(layout: &BlockLayout<B>) -> Option<&ParagraphLayout<B>> {
    match &layout.kind {
        BlockLayoutKind::Paragraph(paragraph) | BlockLayoutKind::ListItem { paragraph, .. } => {
            Some(paragraph)
        }
        _ => None,
    }
}

fn splittable_paragraph_mut<B: GlyphBackend>(
    layout: &mut BlockLayout<B>,
) -> Option<&mut ParagraphLayout<B>> {
    match &mut layout.kind {
        BlockLayoutKind::Paragraph(paragraph) | BlockLayoutKind::ListItem { paragraph, .. } => {
            Some(paragraph)
        }
        _ => None,
    }
}

impl<B: GlyphBackend> FlowLayout<B> {
    pub(super) fn effective_block_layout(
        &self,
        block_id: BlockId,
        base: Arc<BlockLayout<B>>,
    ) -> Arc<BlockLayout<B>> {
        if self.paged_sheet.is_some()
            && let Some((_, split)) = self.paginated_layouts.get(&block_id)
        {
            return Arc::clone(split);
        }
        base
    }

    pub(super) fn rebuild_paged_height_index(&mut self, sheet: PagedSheetGeometry) {
        let count = self.metrics.len();
        self.height_index = HeightIndex::new(count);
        self.paginated_layouts.clear();

        let page_stride = sheet.page_stride();
        let content_height = sheet.content_height();
        let mut cursor_y = 0.0f32;
        let mut last_content_end = 0.0f32;

        for idx in 0..count {
            if !self.is_visible(idx) {
                self.height_index.set_slot(idx, 0.0);
                continue;
            }

            let block_id = self.block_ids[idx];
            let flags = self.block_flags.get(idx).copied().unwrap_or_default();
            let metrics = self.metrics[idx];

            let mut effective_height = metrics.content_height;
            if flags.is_splittable
                && let Some(cached) = self.cache.get_latest(block_id)
            {
                let (paginated, did_split) =
                    paginate_block_layout(&cached, cursor_y, page_stride, content_height);
                effective_height = paginated.height;
                if did_split {
                    let y_q = (cursor_y * 4.0).round() as i32;
                    self.paginated_layouts.insert(block_id, (y_q, paginated));
                }
            }

            let block_end = cursor_y + effective_height;
            last_content_end = last_content_end.max(block_end);

            let next_y = if let Some(next_idx) = self.next_visible(idx) {
                let gap = metrics.space_after.max(self.metrics[next_idx].space_before);
                let candidate_y = block_end + gap;
                self.snap_next_block_y(candidate_y, next_idx, page_stride, content_height)
            } else {
                block_end
            };

            let slot = (next_y - cursor_y).max(0.0);
            self.height_index.set_slot(idx, slot);
            cursor_y = next_y;
        }

        let page_count = if last_content_end <= content_height + 0.5 {
            1usize
        } else {
            ((last_content_end / page_stride).floor() as usize + 1).max(1)
        };
        self.paged_total_height_px = sheet.top_y
            + (page_count as f32) * sheet.page_height
            + ((page_count.saturating_sub(1)) as f32) * sheet.page_gap
            + sheet.desk_margin;
    }

    fn snap_next_block_y(
        &self,
        candidate_y: f32,
        next_idx: usize,
        page_stride: f32,
        content_height: f32,
    ) -> f32 {
        let page = (candidate_y / page_stride).floor().max(0.0);
        let pos_in_page = candidate_y - page * page_stride;
        let next_page_top = (page + 1.0) * page_stride;

        if pos_in_page >= content_height - 0.5 {
            return next_page_top;
        }
        if pos_in_page <= 0.5 {
            return candidate_y;
        }

        let next_flags = self.block_flags.get(next_idx).copied().unwrap_or_default();
        let next_height = self.metrics[next_idx].content_height;

        if next_flags.is_heading {
            // Keep headings together with at least one line of following content.
            let keep_height = next_height + 24.0 * self.last_zoom;
            if pos_in_page + keep_height > content_height + 0.5 {
                return next_page_top;
            }
        } else if !next_flags.is_splittable {
            if next_height <= content_height && pos_in_page + next_height > content_height + 0.5 {
                return next_page_top;
            }
        } else {
            let first_line_height = self
                .block_ids
                .get(next_idx)
                .and_then(|id| self.cache.get_latest(*id))
                .and_then(|layout| {
                    splittable_paragraph(&layout)
                        .and_then(|p| p.lines.first())
                        .map(|l| l.rect.height)
                })
                .unwrap_or_else(|| (18.0 * self.last_zoom).min(next_height));
            if pos_in_page + first_line_height > content_height + 0.5 {
                return next_page_top;
            }
        }

        candidate_y
    }
}
