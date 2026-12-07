use super::*;

impl RichDocumentView {
    pub(super) fn move_source_caret(
        &mut self,
        direction: MoveDirection,
        unit: MoveUnit,
        extend: bool,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(buffer) = self.source_buffer() else {
            return CommandOutcome::NoOp;
        };
        let text = buffer.text();
        let backward = matches!(direction, MoveDirection::Backward | MoveDirection::Up);
        let Some(current) = self.current_source_selection() else {
            let offset = if backward { text.len() } else { 0 };
            return self.select_source(offset, offset, cx);
        };
        let mut affinity = Affinity::Downstream;
        let mut goal_x = None;
        let next = match unit {
            MoveUnit::Grapheme if !extend && current.anchor != current.focus => {
                let range = current.range();
                Some(if backward { range.start } else { range.end })
            }
            MoveUnit::Grapheme | MoveUnit::Word => Some(
                self.mapped_text_boundary(current.focus, unit, backward)
                    .unwrap_or_else(|| match (unit, backward) {
                        (MoveUnit::Word, true) => previous_word_boundary(text, current.focus),
                        (MoveUnit::Word, false) => next_word_boundary(text, current.focus),
                        (_, true) => previous_grapheme_boundary(text, current.focus),
                        (_, false) => next_grapheme_boundary(text, current.focus),
                    }),
            ),
            MoveUnit::DocumentBoundary => self
                .source
                .as_ref()
                .and_then(|source| {
                    let line_count = buffer.lines().len();
                    let target_line = if backward {
                        source.next_visible_line(0, false)
                    } else {
                        line_count
                            .checked_sub(1)
                            .and_then(|last| source.next_visible_line(last, true))
                    };
                    target_line
                        .and_then(|line| buffer.lines().get(line))
                        .map(|range| if backward { range.start } else { range.end })
                })
                .or(Some(if backward { 0 } else { text.len() })),
            MoveUnit::Paragraph => buffer.line_position(current.focus).and_then(|(line, _)| {
                let source = self.source.as_ref()?;
                if let Some(preview) = source
                    .preview_at_line(line)
                    .filter(|preview| preview.active_text())
                    && let SourceBlockMapping::TextLeaves(maps) = &preview.mapping
                {
                    let index = maps.partition_point(|map| map.source.end < current.focus);
                    let adjacent = if backward {
                        index.checked_sub(1)
                    } else {
                        Some(index + 1)
                    };
                    if let Some(map) = adjacent.and_then(|index| maps.get(index)) {
                        return Some(map.source.start);
                    }
                }
                let paragraph = |line| {
                    source
                        .preview_at_line(line)
                        .filter(|preview| preview.active_text())
                };
                let current = paragraph(line);
                let adjacent = if backward {
                    current
                        .map_or(line, |preview| preview.lines.start)
                        .checked_sub(1)?
                } else {
                    current.map_or(line + 1, |preview| preview.lines.end)
                };
                let adjacent = source.next_visible_line(adjacent, backward)?;
                if backward
                    && let Some(preview) = paragraph(adjacent)
                    && let SourceBlockMapping::TextLeaves(maps) = &preview.mapping
                {
                    return maps.last().map(|map| map.source.start);
                }
                let start = paragraph(adjacent).map_or(adjacent, |preview| preview.lines.start);
                buffer.lines().get(start).map(|range| range.start)
            }),
            MoveUnit::LineBoundary => buffer.line_position(current.focus).and_then(|(line, _)| {
                let line = buffer.lines().get(line)?;
                let cached = self.source_doc_pos(current.focus).and_then(|mut pos| {
                    let (offset, edge_affinity) =
                        self.flow
                            .cached_line_boundary(&pos, current.affinity, !backward)?;
                    pos.offset = offset;
                    Some((self.source_offset(&pos)?, edge_affinity))
                });
                Some(if let Some((offset, edge_affinity)) = cached {
                    affinity = edge_affinity;
                    offset
                } else if backward {
                    line.start
                } else {
                    line.end
                })
            }),
            MoveUnit::Line => buffer
                .line_position(current.focus)
                .and_then(|(line, column)| {
                    let previous_goal = match &self.selection {
                        Some(DocumentSelection::Text { goal_x, .. }) => *goal_x,
                        _ => None,
                    };
                    let adjacent = if backward {
                        line.checked_sub(1)
                    } else {
                        Some(line + 1)
                    };
                    let adjacent = adjacent
                        .and_then(|line| self.source.as_ref()?.next_visible_line(line, backward));
                    let cached = self.source_doc_pos(current.focus).and_then(|pos| {
                        self.flow.cached_vertical_move(
                            &pos,
                            current.affinity,
                            previous_goal,
                            if backward { -1 } else { 1 },
                            &self.document,
                            f32::from(self.last_viewport_bounds.size.width).max(200.0),
                            self.zoom,
                        )
                    });
                    if let Some((pos, hit_affinity, hit_goal)) = cached {
                        goal_x = Some(hit_goal);
                        if let Some(offset) = self.source_offset(&pos)
                            && buffer.line_position(offset).is_some_and(|(hit_line, _)| {
                                hit_line == line
                                    || self
                                        .source
                                        .as_ref()
                                        .and_then(|source| source.preview_at_line(line))
                                        .is_some_and(|preview| {
                                            preview.active_text()
                                                && preview.lines.contains(&hit_line)
                                        })
                                    || (adjacent == Some(hit_line)
                                        && self.flow.is_visible(hit_line)
                                        && self.document.blocks[hit_line].kind.is_paragraph())
                            })
                        {
                            affinity = hit_affinity;
                            return Some(offset);
                        }
                    }
                    let target = buffer.lines().get(adjacent?)?;
                    Some(text.floor_char_boundary(target.start + column.min(target.len())))
                }),
        };
        let Some(next) = next.and_then(|offset| {
            let offset = self
                .source
                .as_ref()?
                .resolve_visible_offset(offset, backward)?;
            self.source_doc_pos(offset)
        }) else {
            return CommandOutcome::NoOp;
        };
        let anchor = if extend {
            self.source_doc_pos(current.anchor)
                .unwrap_or_else(|| next.clone())
        } else {
            next.clone()
        };
        self.ime_preedit = None;
        let changed = self.update_selection(
            Some(DocumentSelection::Text {
                anchor,
                focus: next,
                affinity,
                goal_x,
                stored_marks: None,
            }),
            cx,
        );
        if changed {
            self.pending_reveal = self.active_text_selection().map(|(_, focus, _)| focus);
            self.reset_caret_blink(cx);
            self.ensure_caret_visible();
            CommandOutcome::Executed
        } else {
            CommandOutcome::NoOp
        }
    }

    pub(super) fn active_source_table_cell(&self) -> Option<(BlockId, usize, usize, Range<usize>)> {
        let source = self.source.as_ref()?;
        let DocumentSelection::Text { focus, .. } = self.selection.as_ref()? else {
            return None;
        };
        let PathSegment::TableCell { table_id, row, col } = *focus.path.first()? else {
            return None;
        };
        let index = self.document.top_level_index(table_id)?;
        let preview = source
            .previews
            .iter()
            .find(|preview| preview.projected && preview.lines.start == index)?;
        let SourceBlockMapping::Table { cells, .. } = &preview.mapping else {
            return None;
        };
        let range = cells.get(row)?.get(col)?.source.clone();
        Some((table_id, row, col, range))
    }

    pub(super) fn complete_source_code_block(
        &self,
        selection: SourceSelection,
    ) -> Option<(SourceEdit, usize)> {
        let source = self.source.as_ref()?;
        if source.reveal_all || selection.anchor != selection.focus {
            return None;
        }
        let (line, _) = source.buffer.line_position(selection.focus)?;
        let preview = source.preview_at_line(line)?;
        if preview.lines.start != line
            || !matches!(
                preview.mapping,
                SourceBlockMapping::CodeBlock {
                    closing_line: None,
                    ..
                }
            )
        {
            return None;
        }
        source
            .provider
            .as_ref()?
            .complete_code_block(&source.buffer, line)
    }

    pub(super) fn active_empty_code_block_line_break(&self) -> Option<String> {
        let source = self.source.as_ref()?;
        let DocumentSelection::Text { focus, .. } = self.selection.as_ref()? else {
            return None;
        };
        let leaf_id = focus.leaf_block_id()?;
        let index = self.document.top_level_index(leaf_id)?;
        let preview = source
            .previews
            .iter()
            .find(|preview| preview.projected && preview.lines.start == index)?;
        let SourceBlockMapping::CodeBlock {
            body_lines,
            closing_line: Some(_),
            ..
        } = &preview.mapping
        else {
            return None;
        };
        if !body_lines.is_empty() {
            return None;
        }
        Some(source.buffer.line_break_at(preview.lines.start).to_owned())
    }

    pub(super) fn active_source_code_block_bounds(&self) -> Option<Range<usize>> {
        let source = self.source.as_ref()?;
        let DocumentSelection::Text { focus, .. } = self.selection.as_ref()? else {
            return None;
        };
        let leaf_id = focus.leaf_block_id()?;
        let index = self.document.top_level_index(leaf_id)?;
        let preview = source
            .previews
            .iter()
            .find(|preview| preview.projected && preview.lines.start == index)?;
        let SourceBlockMapping::CodeBlock { body_lines, .. } = &preview.mapping else {
            return None;
        };
        let first = body_lines.first()?;
        let last = body_lines.last()?;
        Some(first.start..last.end)
    }

    /// Covers every source line a top-level block projects from, plus one adjoining line break.
    pub(super) fn source_block_delete_range(&self, block_id: BlockId) -> Option<Range<usize>> {
        let source = self.source.as_ref()?;
        let line = self.document.top_level_index(block_id)?;
        let block_lines = source
            .preview_at_line(line)
            .filter(|preview| preview.lines.start == line)
            .map_or(line..line + 1, |preview| preview.lines.clone());
        let lines = source.buffer.lines();
        let first = lines.get(block_lines.start)?;
        let last = lines.get(block_lines.end.checked_sub(1)?)?;
        let is_blank = |index: usize| {
            lines
                .get(index)
                .and_then(|range| source.buffer.text().get(range.clone()))
                .is_some_and(|text| text.trim().is_empty())
        };
        let previous = block_lines.start.checked_sub(1);
        Some(match (lines.get(block_lines.end), previous) {
            // Between two blank separators, drop one of them so a single gap remains.
            (Some(next), Some(previous)) if is_blank(previous) && is_blank(block_lines.end) => {
                lines.get(previous)?.start..next.start
            }
            (Some(next), _) => first.start..next.start,
            (None, Some(previous)) => lines.get(previous)?.end..last.end,
            (None, None) => first.start..last.end,
        })
    }

    pub(super) fn encode_source_table_cell_text<'a>(
        &self,
        text: &'a str,
    ) -> std::borrow::Cow<'a, str> {
        self.source
            .as_ref()
            .and_then(|source| source.provider.as_ref())
            .map_or_else(
                || std::borrow::Cow::Borrowed(text),
                |provider| provider.encode_table_cell_text(text),
            )
    }

    pub(in super::super) fn execute_source_completion_edit(
        &mut self,
        command: &RichCommand,
        range: &Range<DocPos>,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(trigger) = self
            .source_offset(&range.start)
            .zip(self.source_offset(&range.end))
            .filter(|(start, end)| start < end)
            .map(|(start, end)| start..end)
        else {
            return CommandOutcome::NoOp;
        };
        let Some(source) = self.source.as_mut() else {
            return CommandOutcome::Unsupported;
        };
        let revision = source.buffer.revision();
        let Some(mut edits) = source
            .provider
            .as_mut()
            .and_then(|provider| provider.plan_edit(&source.buffer, trigger.clone(), command))
        else {
            return CommandOutcome::RejectedByPolicy;
        };

        // Insertions can replace the trigger themselves. Formatting plans leave it intact and
        // may insert a closing delimiter at its end; keep the caret inside that delimiter.
        let caret = if edits
            .iter()
            .any(|edit| edit.range.start <= trigger.start && edit.range.end >= trigger.end)
        {
            None
        } else {
            let mut caret = trigger.start;
            for edit in &edits {
                if edit.range.end <= trigger.start {
                    caret = caret.saturating_sub(edit.range.len()) + edit.text.len();
                } else if edit.range.start < trigger.end {
                    return CommandOutcome::Unsupported;
                }
            }
            edits.push(SourceEdit {
                range: trigger,
                text: String::new(),
            });
            Some(caret)
        };
        match self.edit_source(revision, edits, caret, cx) {
            Ok(true) => CommandOutcome::Executed,
            Ok(false) => CommandOutcome::NoOp,
            Err(error) => {
                eprintln!("gpui-rich source completion edit: {error}");
                CommandOutcome::NoOp
            }
        }
    }

    pub(super) fn execute_source_extension_edit(
        &mut self,
        revision: u64,
        invocation: &ExtensionInvocation,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let CommandExecutionResult::Edit {
            transaction: Some(transaction),
            ..
        } = self.extensions.execute_extension_command(
            invocation,
            &self.document,
            self.selection.as_ref(),
        )
        else {
            return CommandOutcome::NoOp;
        };
        if transaction.steps.is_empty() {
            return CommandOutcome::NoOp;
        }
        let mut simulated = self.document.clone();
        let applied = simulated.apply(*transaction);
        if !applied.change_set.document_changed() {
            return CommandOutcome::NoOp;
        }
        let edits = {
            let Some(source) = &mut self.source else {
                return CommandOutcome::NoOp;
            };
            let Some(provider) = source.provider.as_mut() else {
                return CommandOutcome::RejectedByPolicy;
            };
            let mut collected = Vec::new();
            for preview in &source.previews {
                if !preview.projected {
                    continue;
                }
                let Some(before) = self.document.blocks.get(preview.lines.start) else {
                    continue;
                };
                let Some(after) = simulated.blocks.get(preview.lines.start) else {
                    continue;
                };
                if before.version != after.version
                    && let Some(block_edits) =
                        provider.serialize_block(&source.buffer, preview.lines.clone(), after)
                {
                    collected.extend(block_edits);
                }
            }
            collected
        };
        if edits.is_empty() {
            return CommandOutcome::RejectedByPolicy;
        }
        match self.apply_source_edits(revision, edits, cx) {
            Ok(true) => CommandOutcome::Executed,
            Ok(false) => CommandOutcome::NoOp,
            Err(error) => {
                eprintln!("gpui-rich source extension serialize: {error}");
                CommandOutcome::NoOp
            }
        }
    }

    pub(super) fn plan_source_text_edit(
        &mut self,
        range: Range<usize>,
        command: &RichCommand,
    ) -> Option<Vec<SourceEdit>> {
        let source = self.source.as_mut()?;
        let (line, _) = source.buffer.line_position(range.start)?;
        if source.reveal_all
            || source.preview_at_line(line).is_some_and(|preview| {
                !matches!(
                    preview.mapping,
                    SourceBlockMapping::Text(_) | SourceBlockMapping::TextLeaves(_)
                )
            })
        {
            return None;
        }
        source
            .provider
            .as_mut()?
            .plan_edit(&source.buffer, range, command)
    }

    pub(super) fn apply_planned_source_text_edit(
        &mut self,
        revision: u64,
        range: Range<usize>,
        edits: Vec<SourceEdit>,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let caret = match edits.as_slice() {
            [edit] if edit.range.start <= range.start && edit.range.end >= range.end => {
                Some(edit.range.start + edit.text.len())
            }
            _ => None,
        };
        match self.edit_source(revision, edits, caret, cx) {
            Ok(true) => CommandOutcome::Executed,
            Ok(false) => CommandOutcome::NoOp,
            Err(error) => {
                eprintln!("gpui-rich source edit: {error}");
                CommandOutcome::NoOp
            }
        }
    }
}
