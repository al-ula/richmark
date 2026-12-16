use super::*;

impl RichDocumentView {
    pub(super) fn sync_source_lines(&mut self) -> ChangeSet {
        self.restore_source_previews();
        let Some(source) = &mut self.source else {
            return ChangeSet::default();
        };
        let source_lines = source.buffer.lines();
        let text = source.buffer.text();
        let previous = &self.document.blocks;
        let same_line = |block: &BlockNode, line: &Range<usize>| {
            block
                .kind
                .inline_content()
                .is_some_and(|content| content.text == text[line.clone()])
        };
        let prefix = previous
            .iter()
            .zip(source_lines)
            .take_while(|(block, line)| same_line(block, line))
            .count();
        let suffix = previous[prefix..]
            .iter()
            .rev()
            .zip(source_lines[prefix..].iter().rev())
            .take_while(|(block, line)| same_line(block, line))
            .count();
        let old_end = previous.len() - suffix;
        let new_end = source_lines.len() - suffix;
        let reuse_end = old_end.min(new_end);
        let mut changes = ChangeSet {
            structure_changed: old_end != new_end,
            ..Default::default()
        };
        for (block, line) in self.document.blocks[prefix..reuse_end]
            .iter_mut()
            .zip(&source_lines[prefix..reuse_end])
        {
            let mut content = InlineContent::empty();
            content.push_text(&text[line.clone()], Default::default());
            block.kind = BlockKind::paragraph(content);
            block.bump_version();
            changes.dirty_blocks.push(block.id);
        }
        for block in &self.document.blocks[reuse_end..old_end] {
            self.flow
                .set_source_hidden_ranges(&self.document, block.id, &[]);
            self.flow.cache.invalidate_block(block.id);
        }
        if new_end > reuse_end {
            let added: Vec<_> = source_lines[reuse_end..new_end]
                .iter()
                .map(|line| {
                    let mut content = InlineContent::empty();
                    content.push_text(&text[line.clone()], Default::default());
                    let id = self.document.alloc_block_id();
                    changes.dirty_blocks.push(id);
                    BlockNode::new(id, BlockKind::paragraph(content), BlockStyle::default())
                })
                .collect();
            self.document.blocks.splice(reuse_end..old_end, added);
            self.document.invalidate_block_index();
        } else if old_end > reuse_end {
            self.document.blocks.drain(reuse_end..old_end);
            self.document.invalidate_block_index();
        }
        let mut entries = source.presentation.iter().peekable();
        let mut inline_styles = source.inline_styles.iter().peekable();
        for index in 0..self.document.blocks.len() {
            let presentation = entries.next_if(|entry| entry.line == index);
            let block = &mut self.document.blocks[index];
            let style = if source.reveal_all {
                BlockStyle::default()
            } else {
                presentation
                    .map(|entry| entry.style.clone())
                    .unwrap_or_default()
            };
            if block.style != style {
                block.style = style;
                block.bump_version();
            }
            let spans = inline_styles
                .next_if(|entry| entry.line == index)
                .filter(|_| !source.reveal_all)
                .map_or(&[][..], |entry| entry.spans.as_slice());
            let inline_style = InlineStyle::default();
            if let Some(content) = block.kind.inline_content_mut()
                && !content
                    .spans
                    .iter()
                    .filter(|span| span.style != inline_style)
                    .eq(spans.iter())
            {
                *content = source_inline(&content.text, spans);
                block.bump_version();
            }
            let id = block.id;
            let ranges = if source.reveal_all || source.revealed_by_focus == Some(id) {
                &[][..]
            } else {
                presentation.map_or(&[][..], |entry| entry.hidden.as_slice())
            };
            self.flow
                .set_source_hidden_ranges(&self.document, id, ranges);
        }
        changes
    }

    pub(super) fn sync_preview_hidden_ranges(&mut self) {
        let Some(source) = &self.source else {
            return;
        };
        let mut updates: Vec<(BlockId, Vec<Range<usize>>)> = Vec::new();
        for preview in &source.previews {
            if !preview.projected {
                continue;
            }
            if let SourceBlockMapping::Text(mapping) = &preview.mapping {
                if let Some(block) = self.document.blocks.get(preview.lines.start) {
                    let ranges = if source.revealed_by_focus == Some(block.id) {
                        Vec::new()
                    } else {
                        mapping.hidden.clone()
                    };
                    updates.push((block.id, ranges));
                }
                continue;
            }
            if let SourceBlockMapping::TextLeaves(maps) = &preview.mapping {
                for (&id, mapping) in preview.text_leaf_ids.iter().zip(maps) {
                    let ranges = if source.revealed_by_focus == Some(id) {
                        Vec::new()
                    } else {
                        mapping.hidden.clone()
                    };
                    updates.push((id, ranges));
                }
                continue;
            }
            let SourceBlockMapping::Table { cells, .. } = &preview.mapping else {
                continue;
            };
            let Some(table) = self
                .document
                .blocks
                .get(preview.lines.start)
                .and_then(|block| block.kind.table_block())
            else {
                continue;
            };
            for (row_index, row) in table.rows.iter().enumerate() {
                for (col_index, cell) in row.cells.iter().enumerate() {
                    let Some(para) = cell.blocks.first() else {
                        continue;
                    };
                    let hidden = if source.reveal_all || source.revealed_by_focus == Some(para.id) {
                        Vec::new()
                    } else {
                        cells
                            .get(row_index)
                            .and_then(|row_cells| row_cells.get(col_index))
                            .map(|cell_map| cell_map.hidden.clone())
                            .unwrap_or_default()
                    };
                    updates.push((para.id, hidden));
                }
            }
        }
        for (block_id, ranges) in updates {
            self.flow
                .set_source_hidden_ranges(&self.document, block_id, &ranges);
        }
    }

    pub(super) fn lookup_source_hidden_ranges(
        &self,
        block_id: BlockId,
    ) -> Option<(usize, &[Range<usize>])> {
        let source = self.source.as_ref()?;
        if let Some(index) = self.document.top_level_index(block_id) {
            if let Some(preview) = source.preview_at_line(index)
                && preview.projected
                && preview.lines.start == index
                && let SourceBlockMapping::Text(mapping) = &preview.mapping
            {
                let content = self.document.blocks.get(index)?.kind.inline_content()?;
                return Some((content.len(), &mapping.hidden));
            }
            let line_len = source.buffer.lines().get(index)?.len();
            let hidden = source.line_presentation(index)?.hidden.as_slice();
            return Some((line_len, hidden));
        }
        for preview in &source.previews {
            if !preview.projected {
                continue;
            }
            if let Some(mapping) = preview.leaf_map(block_id) {
                let content = self.document.find_block(block_id)?.kind.inline_content()?;
                return Some((content.len(), &mapping.hidden));
            }
            let SourceBlockMapping::Table { cells, .. } = &preview.mapping else {
                continue;
            };
            let Some(table) = self
                .document
                .blocks
                .get(preview.lines.start)
                .and_then(|block| block.kind.table_block())
            else {
                continue;
            };
            for (row_index, row) in table.rows.iter().enumerate() {
                for (col_index, cell) in row.cells.iter().enumerate() {
                    if let Some(para) = cell.blocks.first().filter(|para| para.id == block_id) {
                        let cell_map = cells.get(row_index)?.get(col_index)?;
                        return Some((
                            para.kind.inline_content()?.len(),
                            cell_map.hidden.as_slice(),
                        ));
                    }
                }
            }
        }
        None
    }

    pub(super) fn refresh_source_previews(&mut self) {
        self.refresh_source_previews_inner(true, None);
    }

    fn refresh_source_previews_inner(
        &mut self,
        allow_resync: bool,
        preserved: Option<&std::collections::HashMap<BlockId, (u64, BlockKind, BlockStyle)>>,
    ) {
        let Some(source) = &mut self.source else {
            return;
        };
        let selection = match &self.selection {
            Some(DocumentSelection::Text { anchor, focus, .. }) => {
                anchor.top_level_block_id().zip(focus.top_level_block_id())
            }
            _ => None,
        };
        if !source.previews_dirty && source.preview_selection == selection {
            return;
        }
        source.preview_selection = selection;
        let selected_lines = selection.and_then(|(anchor, focus)| {
            let anchor = self.document.top_level_index(anchor)?;
            let focus = self.document.top_level_index(focus)?;
            Some(anchor.min(focus)..anchor.max(focus) + 1)
        });
        source.previews_dirty = false;
        let next_active_protected: Vec<Range<usize>> = if source.reveal_all {
            Vec::new()
        } else {
            source
                .protected_hidden_lines
                .iter()
                .filter(|range| {
                    !selected_lines.as_ref().is_some_and(|selection| {
                        selection.start < range.end && range.start < selection.end
                    })
                })
                .cloned()
                .collect()
        };
        let mut changed = source.active_protected_hidden_lines != next_active_protected;
        source.active_protected_hidden_lines = next_active_protected;
        let mut covered = if source.reveal_all {
            Vec::new()
        } else {
            let mut hidden = source.hidden_lines.clone();
            hidden.extend(source.active_protected_hidden_lines.iter().cloned());
            hidden
        };
        let mut invalidated_any = false;
        for preview in &mut source.previews {
            let project = !source.reveal_all
                && match preview.interaction {
                    SourceBlockInteraction::Interactive => true,
                    SourceBlockInteraction::CollapseOnFocus => {
                        !selected_lines.as_ref().is_some_and(|selection| {
                            selection.start < preview.lines.end
                                && preview.lines.start < selection.end
                        })
                    }
                };
            let block = &mut self.document.blocks[preview.lines.start];
            if project != preview.projected {
                let matches_preserved = project
                    && preserved.and_then(|map| map.get(&block.id)).is_some_and(
                        |(old_version, old_kind, old_style)| {
                            if &preview.block.kind == old_kind && &preview.block.style == old_style
                            {
                                swap_preview(block, preview);
                                block.version = *old_version;
                                true
                            } else {
                                false
                            }
                        },
                    );
                if !matches_preserved {
                    swap_preview(block, preview);
                    self.flow.cache.invalidate_block(block.id);
                    invalidated_any = true;
                }
                if !project && matches!(preview.mapping, SourceBlockMapping::Text(_)) {
                    let index = preview.lines.start;
                    let ranges = if source.reveal_all || source.revealed_by_focus == Some(block.id)
                    {
                        &[][..]
                    } else {
                        source
                            .presentation
                            .binary_search_by_key(&index, |entry| entry.line)
                            .ok()
                            .map_or(&[][..], |entry| {
                                source.presentation[entry].hidden.as_slice()
                            })
                    };
                    self.flow.cache.set_source_hidden_ranges(block.id, ranges);
                }
                changed = true;
            }
            if project && preview.lines.len() > 1 {
                covered.push(preview.lines.start + 1..preview.lines.end);
            }
        }
        if invalidated_any {
            self.document.invalidate_block_index();
        }
        self.flow.set_source_hidden_blocks(covered);
        self.sync_preview_hidden_ranges();
        if allow_resync && changed {
            let scroll = self.flow.capture_anchor(self.scroll_y);
            self.resync_layout_with_anchor(scroll);
        }
    }

    pub(crate) fn refresh_source_reveal(&mut self) {
        self.refresh_source_previews();
        let focus = match &self.selection {
            Some(DocumentSelection::Text { focus, .. }) => Some(focus.clone()),
            _ => None,
        };
        let next = self
            .ime_preedit
            .as_ref()
            .map(|preedit| preedit.block_id)
            .or_else(|| {
                let focus = focus.as_ref()?;
                let id = focus.leaf_block_id()?;
                let (line_len, hidden) = self.lookup_source_hidden_ranges(id)?;
                hidden
                    .iter()
                    .any(|range| {
                        if range.end == line_len && range.start != 0 {
                            range.start < focus.offset && focus.offset <= range.end
                        } else {
                            range.contains(&focus.offset) && (range.start != 0 || focus.offset != 0)
                        }
                    })
                    .then_some(id)
            });
        let (previous, reveal_all) = {
            let Some(source) = &mut self.source else {
                return;
            };
            (
                std::mem::replace(&mut source.revealed_by_focus, next),
                source.reveal_all,
            )
        };
        if previous == next || reveal_all {
            return;
        }
        if let Some(previous) = previous {
            let ranges = self
                .lookup_source_hidden_ranges(previous)
                .map(|(_, ranges)| ranges.to_vec())
                .unwrap_or_default();
            self.flow
                .set_source_hidden_ranges(&self.document, previous, &ranges);
        }
        if let Some(next) = next {
            self.flow
                .set_source_hidden_ranges(&self.document, next, &[]);
        }
    }

    pub(super) fn finish_source_edit(
        &mut self,
        change: SourceChangeSet,
        selection: Option<SourceSelection>,
        cx: &mut Context<Self>,
    ) {
        let scroll = self.flow.capture_anchor(self.scroll_y);
        self.ime_preedit = None;
        let previous_block_count = self.document.blocks.len();
        let revealed_all = self.source.as_ref().is_some_and(|source| source.reveal_all);

        let mut preserved_previews = std::collections::HashMap::new();
        if !revealed_all && let Some(source) = &self.source {
            for preview in &source.previews {
                if preview.projected
                    && let Some(block) = self.document.blocks.get(preview.lines.start)
                {
                    preserved_previews.insert(
                        block.id,
                        (block.version, block.kind.clone(), block.style.clone()),
                    );
                }
            }
        }

        if !revealed_all {
            self.discard_source_previews();
        }
        if let Some(source) = &mut self.source {
            source.project(Some(&change), &mut self.document);
        }
        let changes = self.sync_source_lines();
        if !revealed_all {
            self.refresh_source_previews_inner(false, Some(&preserved_previews));
        }
        let selection = selection.and_then(|selection| {
            Some(DocumentSelection::Text {
                anchor: self.source_doc_pos(selection.anchor)?,
                focus: self.source_doc_pos(selection.focus)?,
                affinity: selection.affinity,
                goal_x: None,
                stored_marks: None,
            })
        });
        self.update_selection(selection, cx);
        if !revealed_all {
            self.refresh_source_reveal();
        }
        let fast_synced = revealed_all
            && self.document.blocks.len() == previous_block_count
            && !changes.dirty_blocks.is_empty()
            && self.flow.mark_text_edits(
                &self.document,
                self.last_viewport_bounds.size.width.into(),
                self.zoom,
                &changes.dirty_blocks,
            );
        if !fast_synced {
            self.resync_layout_with_anchor(scroll);
        }
        self.pending_reveal = self.active_text_selection().map(|(_, focus, _)| focus);
        self.notify_transaction_applied(changes, cx);
        self.reset_caret_blink(cx);
        cx.emit(RichDocumentEvent::SourceEdited { change });
        cx.notify();
    }

    pub(super) fn edit_source(
        &mut self,
        revision: u64,
        edits: Vec<SourceEdit>,
        caret_after: Option<usize>,
        cx: &mut Context<Self>,
    ) -> Result<bool, SourceEditError> {
        let previous = self.current_source_selection();
        let source = self
            .source
            .as_mut()
            .ok_or(SourceEditError::NotSourceBacked)?;
        let Some(applied) = source.buffer.apply(revision, edits)? else {
            return Ok(false);
        };
        let next = caret_after
            .map(SourceSelection::caret)
            .or_else(|| previous.map(|selection| selection.mapped(&applied.changes)));
        source.undo.push(HistoryEntry {
            edits: applied.inverse,
            selection: previous,
        });
        source.redo.clear();
        self.finish_source_edit(applied.changes, next, cx);
        Ok(true)
    }

    pub(super) fn source_history(&mut self, redo: bool, cx: &mut Context<Self>) -> CommandOutcome {
        let previous = self.current_source_selection();
        let Some(source) = &mut self.source else {
            return CommandOutcome::NoOp;
        };
        let (from, to) = if redo {
            (&mut source.redo, &mut source.undo)
        } else {
            (&mut source.undo, &mut source.redo)
        };
        let Some(entry) = from.pop() else {
            return CommandOutcome::NoOp;
        };
        match source.buffer.apply(source.buffer.revision(), entry.edits) {
            Ok(Some(applied)) => {
                to.push(HistoryEntry {
                    edits: applied.inverse,
                    selection: previous,
                });
                self.finish_source_edit(applied.changes, entry.selection, cx);
                CommandOutcome::Executed
            }
            Ok(None) => CommandOutcome::NoOp,
            Err(error) => {
                eprintln!("gpui-rich source history: {error}");
                CommandOutcome::NoOp
            }
        }
    }

    pub(super) fn source_replace(
        &mut self,
        revision: u64,
        range: Range<usize>,
        text: String,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let caret = range.start + text.len();
        let replaced_selection = !range.is_empty();
        match self.edit_source(revision, vec![SourceEdit { range, text }], Some(caret), cx) {
            Ok(true) => CommandOutcome::Executed,
            Ok(false) if replaced_selection => self.select_source(caret, caret, cx),
            Ok(false) => CommandOutcome::NoOp,
            Err(error) => {
                eprintln!("gpui-rich source edit: {error}");
                CommandOutcome::NoOp
            }
        }
    }
}
