use super::*;

impl SourceView {
    fn find_range(ranges: &[Range<usize>], line: usize) -> Option<&Range<usize>> {
        let index = ranges.partition_point(|range| range.end <= line);
        ranges.get(index).filter(|range| range.contains(&line))
    }

    pub(super) fn omitted_line_range(&self, line: usize) -> Option<&Range<usize>> {
        if self.reveal_all {
            return None;
        }
        Self::find_range(&self.hidden_lines, line)
            .or_else(|| Self::find_range(&self.active_protected_hidden_lines, line))
    }

    pub(super) fn is_active_protected_line(&self, line: usize) -> bool {
        !self.reveal_all && Self::find_range(&self.active_protected_hidden_lines, line).is_some()
    }

    pub(super) fn next_visible_line(&self, mut line: usize, backward: bool) -> Option<usize> {
        let line_count = self.buffer.lines().len();
        while line < line_count {
            let Some(range) = self.omitted_line_range(line) else {
                return Some(line);
            };
            if backward {
                line = range.start.checked_sub(1)?;
            } else {
                line = range.end;
            }
        }
        None
    }

    pub(super) fn resolve_visible_offset(&self, offset: usize, backward: bool) -> Option<usize> {
        let (line, _) = self.buffer.line_position(offset)?;
        if self.omitted_line_range(line).is_none() {
            return Some(offset);
        }
        let target = self.next_visible_line(line, backward)?;
        let range = self.buffer.lines().get(target)?;
        Some(if backward { range.end } else { range.start })
    }

    pub(super) fn skip_separator_lines(&self, offset: usize) -> usize {
        if self.reveal_all {
            return offset;
        }
        let Some((mut line, _)) = self.buffer.line_position(offset) else {
            return offset;
        };
        if Self::find_range(&self.hidden_lines, line).is_none() {
            return offset;
        }
        let line_count = self.buffer.lines().len();
        while line < line_count {
            let Some(range) = Self::find_range(&self.hidden_lines, line) else {
                return self
                    .buffer
                    .lines()
                    .get(line)
                    .map_or(offset, |range| range.start);
            };
            line = range.end;
        }
        offset
    }

    pub(super) fn resolve_delete_boundary(&self, boundary: usize, backward: bool) -> Option<usize> {
        if self.reveal_all {
            return Some(boundary);
        }
        let (mut line, _) = self.buffer.line_position(boundary)?;
        if self.is_active_protected_line(line) {
            return None;
        }
        if Self::find_range(&self.hidden_lines, line).is_none() {
            return Some(boundary);
        }
        let line_count = self.buffer.lines().len();
        while line < line_count {
            if self.is_active_protected_line(line) {
                return None;
            }
            let Some(range) = Self::find_range(&self.hidden_lines, line) else {
                let target = self.buffer.lines().get(line)?;
                return Some(if backward { target.end } else { target.start });
            };
            if backward {
                line = range.start.checked_sub(1)?;
            } else {
                line = range.end;
            }
        }
        None
    }

    pub(super) fn range_intersects_active_protected(&self, range: Range<usize>) -> bool {
        if self.reveal_all || self.active_protected_hidden_lines.is_empty() || range.is_empty() {
            return false;
        }
        let Some((start_line, _)) = self.buffer.line_position(range.start) else {
            return false;
        };
        let end_probe = range.end.saturating_sub(1).max(range.start);
        let Some((end_line, _)) = self.buffer.line_position(end_probe) else {
            return false;
        };
        let index = self
            .active_protected_hidden_lines
            .partition_point(|hidden| hidden.end <= start_line);
        self.active_protected_hidden_lines
            .get(index)
            .is_some_and(|hidden| hidden.start <= end_line)
    }
}

impl RichDocumentView {
    /// Switches between projected and raw presentation without creating an undo entry.
    pub fn reveal_source(&mut self, reveal: bool, cx: &mut Context<Self>) {
        let should_change = self
            .source
            .as_ref()
            .is_some_and(|source| source.reveal_all != reveal);
        if !should_change {
            return;
        }
        let saved_selection = self.current_source_selection();
        let needs_project = if let Some(source) = &mut self.source {
            source.reveal_all = reveal;
            !reveal && source.projection_stale
        } else {
            false
        };
        if needs_project {
            self.discard_source_previews();
            if let Some(source) = &mut self.source {
                source.project(None, &mut self.document);
            }
        }
        let scroll = self.flow.capture_anchor(self.scroll_y);
        self.sync_source_lines();
        self.refresh_source_previews();
        if let Some(selection) = saved_selection
            && let (Some(anchor), Some(focus)) = (
                self.source_doc_pos(selection.anchor),
                self.source_doc_pos(selection.focus),
            )
        {
            self.update_selection(
                Some(DocumentSelection::Text {
                    anchor,
                    focus,
                    affinity: selection.affinity,
                    goal_x: None,
                    stored_marks: None,
                }),
                cx,
            );
        }
        self.refresh_source_reveal();
        self.resync_layout_with_anchor(scroll);
        cx.notify();
    }

    /// Whether the view is showing the raw source instead of its projection.
    pub fn source_syntax_revealed(&self) -> Option<bool> {
        self.source.as_ref().map(|source| source.reveal_all)
    }

    /// Active source selection as ordered file byte offsets, including hidden bytes and separators.
    pub fn source_selection(&self) -> Option<Range<usize>> {
        self.current_source_selection().map(SourceSelection::range)
    }

    /// Places the native selection at file byte offsets without creating an undo entry.
    pub fn select_source(
        &mut self,
        anchor: usize,
        focus: usize,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let (Some(anchor), Some(focus)) = (self.source_doc_pos(anchor), self.source_doc_pos(focus))
        else {
            return CommandOutcome::NoOp;
        };
        self.dispatch_command(
            RichCommand::SetSelection(Some(Box::new(DocumentSelection::Text {
                anchor,
                focus,
                affinity: Affinity::Downstream,
                goal_x: None,
                stored_marks: None,
            }))),
            cx,
        )
    }

    /// Moves the caret to a file byte offset and scrolls the viewport to reveal it.
    pub fn jump_to_source(&mut self, offset: usize, cx: &mut Context<Self>) -> CommandOutcome {
        let Some(pos) = self.source_doc_pos(offset) else {
            return CommandOutcome::NoOp;
        };
        self.jump_to_position(&pos, cx)
    }

    /// Applies a batch of source edits as one undoable operation. A stale revision is rejected.
    /// Like programmatic rich transactions, this deliberately bypasses the user interaction policy.
    pub fn apply_source_edits(
        &mut self,
        revision: u64,
        edits: Vec<SourceEdit>,
        cx: &mut Context<Self>,
    ) -> Result<bool, SourceEditError> {
        self.edit_source(revision, edits, None, cx)
    }

    pub(super) fn source_offset(&self, position: &DocPos) -> Option<usize> {
        let source = self.source.as_ref()?;
        let buffer = &source.buffer;
        let leaf_id = position.leaf_block_id()?;
        let index = self
            .document
            .top_level_index(position.top_level_block_id()?)?;
        if let Some(preview) = source.preview_at_line(index)
            && preview.projected
            && preview.lines.start == index
            && matches!(preview.mapping, SourceBlockMapping::TextLeaves(_))
        {
            let offset = preview.leaf_map(leaf_id)?.source_offset(position.offset)?;
            return buffer.text().is_char_boundary(offset).then_some(offset);
        }
        if let Some(PathSegment::TableCell { table_id, row, col }) = position.path.first().copied()
        {
            let index = self.document.top_level_index(table_id)?;
            let preview = source
                .previews
                .iter()
                .find(|preview| preview.projected && preview.lines.start == index)?;
            if let SourceBlockMapping::Table { cells, .. } = &preview.mapping {
                let cell_map = cells.get(row)?.get(col)?;
                let offset = cell_map.source_offset(position.offset)?;
                return buffer.text().is_char_boundary(offset).then_some(offset);
            }
        }
        if position.top_level_block_id()? != leaf_id {
            return None;
        }
        if let Some(preview) = source.preview_at_line(index)
            && preview.projected
            && preview.lines.start == index
            && let SourceBlockMapping::Text(mapping) = &preview.mapping
        {
            let offset = mapping.source_offset(position.offset)?;
            return buffer.text().is_char_boundary(offset).then_some(offset);
        }
        if let Some(preview) = source
            .previews
            .iter()
            .find(|preview| preview.projected && preview.lines.start == index)
            && let SourceBlockMapping::CodeBlock {
                body_lines,
                closing_line,
                ..
            } = &preview.mapping
        {
            if body_lines.is_empty() {
                let offset = closing_line
                    .and_then(|line| buffer.lines().get(line).map(|range| range.start))
                    .or_else(|| {
                        buffer
                            .lines()
                            .get(preview.lines.start)
                            .map(|range| range.end)
                    })?;
                return buffer.text().is_char_boundary(offset).then_some(offset);
            }
            let mut local_cursor = 0usize;
            for (line_pos, line_range) in body_lines.iter().enumerate() {
                let line_len = line_range.len();
                if position.offset <= local_cursor + line_len {
                    let offset = line_range.start + (position.offset - local_cursor);
                    return buffer.text().is_char_boundary(offset).then_some(offset);
                }
                local_cursor += line_len + 1;
                if line_pos + 1 == body_lines.len() {
                    let offset = line_range.end;
                    return buffer.text().is_char_boundary(offset).then_some(offset);
                }
            }
        }
        let line = buffer.lines().get(index)?;
        let offset = line.start + position.offset.min(line.len());
        buffer.text().is_char_boundary(offset).then_some(offset)
    }

    pub(super) fn source_doc_pos(&self, offset: usize) -> Option<DocPos> {
        let source = self.source.as_ref()?;
        let buffer = &source.buffer;
        if !buffer.text().is_char_boundary(offset) {
            return None;
        }
        let offset = source.skip_separator_lines(offset);
        let (index, local) = buffer.line_position(offset)?;
        if let Some(preview) = source
            .preview_at_line(index)
            .filter(|preview| preview.projected)
        {
            match &preview.mapping {
                SourceBlockMapping::Table {
                    cells, row_lines, ..
                } => {
                    if let Ok(row_index) = row_lines.binary_search(&index) {
                        let row_cells = cells.get(row_index)?;
                        for (col_index, cell_map) in row_cells.iter().enumerate() {
                            let mapped_offset = if col_index + 1 == row_cells.len() {
                                offset.min(cell_map.source.end)
                            } else {
                                offset
                            };
                            if let Some(local) = cell_map.projected_offset(mapped_offset) {
                                let table_block = self.document.blocks.get(preview.lines.start)?;
                                let table = table_block.kind.table_block()?;
                                let para_id = table
                                    .rows
                                    .get(row_index)?
                                    .cells
                                    .get(col_index)?
                                    .blocks
                                    .first()?
                                    .id;
                                return Some(DocPos {
                                    path: smallvec![
                                        PathSegment::TableCell {
                                            table_id: table_block.id,
                                            row: row_index,
                                            col: col_index,
                                        },
                                        PathSegment::Block(para_id),
                                    ],
                                    offset: local,
                                });
                            }
                        }
                    }
                }
                SourceBlockMapping::Text(mapping) => {
                    let id = self.document.blocks.get(preview.lines.start)?.id;
                    let local = mapping.projected_offset(offset.max(mapping.source.start))?;
                    return Some(DocPos::top_level(id, local));
                }
                SourceBlockMapping::TextLeaves(_) => {
                    let (id, mapping) = preview.leaf_at_offset(offset)?;
                    let local = mapping.projected_offset(offset.max(mapping.source.start))?;
                    return self.document.doc_pos_for_block(id, local);
                }
                SourceBlockMapping::CodeBlock {
                    body_lines,
                    closing_line,
                    ..
                } => {
                    let block_id = self.document.blocks.get(preview.lines.start)?.id;
                    if body_lines.is_empty() {
                        let empty_offset = closing_line
                            .and_then(|line| buffer.lines().get(line).map(|range| range.start))
                            .or_else(|| {
                                buffer
                                    .lines()
                                    .get(preview.lines.start)
                                    .map(|range| range.end)
                            });
                        if empty_offset == Some(offset) {
                            return Some(DocPos::top_level(block_id, 0));
                        }
                    } else {
                        let mut local_cursor = 0usize;
                        for line_range in body_lines {
                            if line_range.start <= offset && offset <= line_range.end {
                                return Some(DocPos::top_level(
                                    block_id,
                                    local_cursor + (offset - line_range.start),
                                ));
                            }
                            local_cursor += line_range.len() + 1;
                        }
                    }
                }
                SourceBlockMapping::Opaque => {}
            }
        }
        Some(DocPos::top_level(
            self.document.blocks.get(index)?.id,
            local,
        ))
    }

    pub(super) fn mapped_text_boundary(
        &self,
        offset: usize,
        unit: MoveUnit,
        backward: bool,
    ) -> Option<usize> {
        let source = self.source.as_ref()?;
        let (line, _) = source.buffer.line_position(offset)?;
        let preview = source
            .preview_at_line(line)
            .filter(|preview| preview.projected)?;
        let (mapping, block) = match &preview.mapping {
            SourceBlockMapping::Text(mapping) => {
                (mapping, self.document.blocks.get(preview.lines.start)?)
            }
            SourceBlockMapping::TextLeaves(_) => {
                let (id, mapping) = preview.leaf_at_offset(offset)?;
                (mapping, self.document.find_block(id)?)
            }
            SourceBlockMapping::Table { cells, .. } => {
                let (table_id, row, col, range) = self.active_source_table_cell()?;
                if !(range.start..=range.end).contains(&offset) {
                    return None;
                }
                let block = self
                    .document
                    .find_block(table_id)?
                    .kind
                    .table_block()?
                    .rows
                    .get(row)?
                    .cells
                    .get(col)?
                    .blocks
                    .first()?;
                (cells.get(row)?.get(col)?, block)
            }
            _ => return None,
        };
        let local = mapping.projected_offset(offset)?;
        let text = &block.kind.inline_content()?.text;
        let boundary = match (unit, backward) {
            (MoveUnit::Grapheme, true) => previous_grapheme_boundary(text, local),
            (MoveUnit::Grapheme, false) => next_grapheme_boundary(text, local),
            (MoveUnit::Word, true) => previous_word_boundary(text, local),
            (MoveUnit::Word, false) => next_word_boundary(text, local),
            _ => return None,
        };
        if boundary == local {
            return None;
        }
        mapping
            .source_offset(boundary)
            .filter(|&mapped| mapped != offset)
    }

    pub(in super::super) fn source_line_text(&self, pos: &DocPos) -> Option<&str> {
        let leaf_id = pos.leaf_block_id()?;
        if let Some(index) = self.document.top_level_index(leaf_id) {
            if self.source.as_ref().is_some_and(|source| {
                source
                    .previews
                    .iter()
                    .any(|preview| preview.projected && preview.lines.start == index)
            }) {
                return self
                    .document
                    .blocks
                    .get(index)?
                    .kind
                    .inline_content()
                    .map(|content| content.text.as_str());
            }
            let source = self.source_buffer()?;
            return source.text().get(source.lines().get(index)?.clone());
        }
        self.document
            .find_block(leaf_id)?
            .kind
            .inline_content()
            .map(|content| content.text.as_str())
    }

    pub(in super::super) fn map_source_canvas_hit(
        &self,
        canvas_y: f32,
        hit: Option<crate::layout::flow::CanvasHitResult>,
    ) -> Option<crate::layout::flow::CanvasHitResult> {
        let Some(source) = self
            .source
            .as_ref()
            .filter(|source| !source.previews.is_empty())
        else {
            return hit;
        };
        let Some(index) = self
            .flow
            .canvas_block_index(canvas_y, self.document.blocks.len())
        else {
            return hit;
        };
        let Ok(preview_index) = source
            .previews
            .binary_search_by_key(&index, |preview| preview.lines.start)
        else {
            return hit;
        };
        let preview = &source.previews[preview_index];
        if !preview.projected || preview.interaction == SourceBlockInteraction::Interactive {
            return hit;
        }
        if hit
            .as_ref()
            .is_some_and(|hit| hit.code_block_copy.is_some() || hit.code_block_delete.is_some())
        {
            return hit;
        }
        Some(crate::layout::flow::CanvasHitResult {
            pos: DocPos::top_level(self.document.blocks[index].id, 0),
            affinity: Affinity::Downstream,
            hit: crate::layout::line::HitResult {
                offset: 0,
                affinity: Affinity::Downstream,
                inline_object: None,
                link: None,
            },
            toggled_heading: None,
            toggled_checklist: None,
            code_block_copy: None,
            code_block_delete: None,
            code_block_language: None,
        })
    }

    pub(super) fn current_source_selection(&self) -> Option<SourceSelection> {
        let DocumentSelection::Text {
            anchor,
            focus,
            affinity,
            ..
        } = self.selection.as_ref()?
        else {
            return None;
        };
        Some(SourceSelection {
            anchor: self.source_offset(anchor)?,
            focus: self.source_offset(focus)?,
            affinity: *affinity,
        })
    }

    pub(super) fn restore_source_previews(&mut self) {
        let Some(source) = &mut self.source else {
            return;
        };
        for preview in &mut source.previews {
            if preview.projected {
                swap_preview(&mut self.document.blocks[preview.lines.start], preview);
            }
        }
        self.document.invalidate_block_index();
        source.previews_dirty = true;
        self.flow.set_source_hidden_blocks(Vec::new());
    }

    pub(super) fn discard_source_previews(&mut self) {
        self.restore_source_previews();
        if let Some(source) = &mut self.source {
            for preview in &mut source.previews {
                visit_preview_children(&mut preview.block, &mut |id| {
                    self.flow.cache.set_source_hidden_ranges(*id, &[]);
                    self.flow.cache.invalidate_block(*id);
                });
            }
        }
    }
}
