use super::*;

impl RichDocumentView {
    pub(in super::super) fn execute_source_command(
        &mut self,
        command: &RichCommand,
        cx: &mut Context<Self>,
    ) -> Option<CommandOutcome> {
        let source = self.source_buffer()?;
        let selection = self.current_source_selection();
        let revision = source.revision();
        let selection_range = || selection.map(SourceSelection::range).unwrap_or(0..0);
        let edit_range = if let RichCommand::Extension(invocation) = command
            && let Some((block_id, object_id)) = invocation.source_inline_target()
        {
            let inline = self.document.find_block(block_id)?.kind.inline_content()?;
            let entry = inline.object_by_id(object_id)?;
            let start = self
                .document
                .doc_pos_for_block(block_id, entry.byte_offset)?;
            let mut end = start.clone();
            end.offset += crate::model::inline::OBJECT_REPLACEMENT_CHAR.len_utf8();
            self.source_offset(&start)?..self.source_offset(&end)?
        } else if let RichCommand::UpdateInlineImage {
            block_id,
            object_id,
            ..
        }
        | RichCommand::DeleteInlineObject {
            block_id,
            object_id,
        } = command
        {
            let inline = self.document.find_block(*block_id)?.kind.inline_content()?;
            let entry = inline.object_by_id(*object_id)?;
            let start = self
                .document
                .doc_pos_for_block(*block_id, entry.byte_offset)?;
            let mut end = start.clone();
            end.offset += crate::model::inline::OBJECT_REPLACEMENT_CHAR.len_utf8();
            self.source_offset(&start)?..self.source_offset(&end)?
        } else if let RichCommand::UpdateLinkRange {
            block_id, range, ..
        } = command
        {
            let start = self.document.doc_pos_for_block(*block_id, range.start)?;
            let end = self.document.doc_pos_for_block(*block_id, range.end)?;
            self.source_offset(&start)?..self.source_offset(&end)?
        } else if let RichCommand::ToggleChecklistItem(block_id) = command {
            let line = self.document.top_level_index(*block_id)?;
            let offset = source.lines().get(line)?.start;
            offset..offset
        } else if let RichCommand::SetCodeBlockLanguageFor { block_id, .. } = command {
            let offset = self
                .document
                .doc_pos_for_block(*block_id, 0)
                .and_then(|pos| self.source_offset(&pos))
                .or_else(|| {
                    let line = self.document.top_level_index(*block_id)?;
                    Some(source.lines().get(line)?.start)
                })?;
            offset..offset
        } else if let RichCommand::Grid(grid_command) = command
            && let Some(table_id) = grid_command.explicit_table_id()
        {
            let offset = self
                .document
                .find_block(table_id)
                .and_then(|block| block.kind.table_block())
                .and_then(|table| table.rows.first())
                .and_then(|row| row.cells.first())
                .and_then(|cell| cell.blocks.first())
                .and_then(|block| self.document.doc_pos_for_block(block.id, 0))
                .and_then(|pos| self.source_offset(&pos))
                .or_else(|| {
                    let line = self.document.top_level_index(table_id)?;
                    Some(source.lines().get(line)?.start)
                })?;
            offset..offset
        } else {
            selection_range()
        };
        let in_table_cell = self.active_source_table_cell();
        let in_code_block = self.active_source_code_block_bounds();
        let has_collapse_previews = self.source.as_ref().is_some_and(|source| {
            source
                .previews
                .iter()
                .any(|preview| preview.interaction == SourceBlockInteraction::CollapseOnFocus)
        });
        if matches!(
            command,
            RichCommand::PasteText(_)
                | RichCommand::PasteHtml { .. }
                | RichCommand::PasteFragment { .. }
        ) && let Some(edits) = self.plan_source_text_edit(edit_range.clone(), command)
        {
            return Some(self.apply_planned_source_text_edit(revision, edit_range, edits, cx));
        }
        let source = self.source_buffer()?;
        let outcome = match command {
            RichCommand::SelectAll => {
                let anchor = self.source_doc_pos(0)?;
                let focus = self.source_doc_pos(source.text().len())?;
                self.ime_preedit = None;
                if self.update_selection(
                    Some(DocumentSelection::Text {
                        anchor,
                        focus,
                        affinity: Affinity::Downstream,
                        goal_x: None,
                        stored_marks: None,
                    }),
                    cx,
                ) {
                    CommandOutcome::Executed
                } else {
                    CommandOutcome::NoOp
                }
            }
            RichCommand::MoveCaret {
                direction,
                unit,
                extend_selection,
            } if has_collapse_previews
                || (*unit == MoveUnit::Paragraph
                    && self.source.as_ref().is_some_and(|source| {
                        source.previews.iter().any(SourcePreview::active_text)
                    })) =>
            {
                self.move_source_caret(*direction, *unit, *extend_selection, cx)
            }
            RichCommand::Undo => self.source_history(false, cx),
            RichCommand::Redo => self.source_history(true, cx),
            RichCommand::InsertText(text) | RichCommand::PasteText(text) => {
                if let Some(line_break) = self.active_empty_code_block_line_break() {
                    let range = selection_range();
                    let caret = range.start + text.len();
                    let edit_text = format!("{text}{line_break}");
                    match self.edit_source(
                        revision,
                        vec![SourceEdit {
                            range,
                            text: edit_text,
                        }],
                        Some(caret),
                        cx,
                    ) {
                        Ok(true) => CommandOutcome::Executed,
                        Ok(false) => CommandOutcome::NoOp,
                        Err(error) => {
                            eprintln!("gpui-rich source edit: {error}");
                            CommandOutcome::NoOp
                        }
                    }
                } else {
                    let inserted = if in_table_cell.is_some() {
                        self.encode_source_table_cell_text(text).into_owned()
                    } else {
                        text.clone()
                    };
                    self.source_replace(revision, selection_range(), inserted, cx)
                }
            }
            RichCommand::ReplaceText { range, text } => {
                let Some(start) = self.source_offset(&range.start) else {
                    return Some(CommandOutcome::NoOp);
                };
                let Some(end) = self.source_offset(&range.end) else {
                    return Some(CommandOutcome::NoOp);
                };
                let inserted = if in_table_cell.is_some() {
                    self.encode_source_table_cell_text(text).into_owned()
                } else {
                    text.clone()
                };
                self.source_replace(revision, start.min(end)..start.max(end), inserted, cx)
            }
            RichCommand::PasteHtml { html, plain_text } => {
                let raw = plain_text
                    .clone()
                    .unwrap_or_else(|| ClipboardFragment::from_html(html).to_plain_text());
                let text = if in_table_cell.is_some() {
                    self.encode_source_table_cell_text(&raw).into_owned()
                } else {
                    raw
                };
                self.source_replace(revision, selection_range(), text, cx)
            }
            RichCommand::PasteFragment {
                fragment,
                plain_text,
                ..
            } => {
                let raw = plain_text
                    .clone()
                    .unwrap_or_else(|| fragment.to_plain_text());
                let text = if in_table_cell.is_some() {
                    self.encode_source_table_cell_text(&raw).into_owned()
                } else {
                    raw
                };
                self.source_replace(revision, selection_range(), text, cx)
            }
            RichCommand::InsertSoftBreak if in_table_cell.is_some() => {
                let text = self.encode_source_table_cell_text("\n").into_owned();
                self.source_replace(revision, selection_range(), text, cx)
            }
            RichCommand::SplitBlock if in_table_cell.is_some() => {
                let Some((table_id, row, col, _)) = in_table_cell else {
                    return Some(CommandOutcome::NoOp);
                };
                let next_pos = self
                    .document
                    .find_block(table_id)
                    .and_then(|block| block.kind.table_block())
                    .and_then(|table| {
                        let next_row = table.rows.get(row + 1)?;
                        let cell = next_row.cells.get(col)?;
                        let para = cell.blocks.first()?;
                        Some(DocPos {
                            path: smallvec![
                                PathSegment::TableCell {
                                    table_id,
                                    row: row + 1,
                                    col,
                                },
                                PathSegment::Block(para.id),
                            ],
                            offset: 0,
                        })
                    });
                if let Some(pos) = next_pos {
                    let next_selection = DocumentSelection::caret(pos, Affinity::Downstream);
                    self.update_selection(Some(next_selection), cx);
                    self.reset_caret_blink(cx);
                    self.ensure_caret_visible();
                    CommandOutcome::Executed
                } else {
                    CommandOutcome::NoOp
                }
            }
            RichCommand::SplitBlock
                if let Some((edit, caret)) =
                    selection.and_then(|selection| self.complete_source_code_block(selection)) =>
            {
                match self.edit_source(revision, vec![edit], Some(caret), cx) {
                    Ok(true) => CommandOutcome::Executed,
                    Ok(false) => CommandOutcome::NoOp,
                    Err(error) => {
                        eprintln!("gpui-rich source block completion: {error}");
                        CommandOutcome::NoOp
                    }
                }
            }
            RichCommand::SplitBlock | RichCommand::InsertSoftBreak => {
                let range = selection_range();
                let line = source
                    .line_position(range.start)
                    .map_or(0, |(line, _)| line);
                if let Some(edits) = self.plan_source_text_edit(range.clone(), command) {
                    self.apply_planned_source_text_edit(revision, range, edits, cx)
                } else {
                    let separator = self.source.as_ref()?.buffer.line_break_at(line).to_owned();
                    self.source_replace(revision, range, separator, cx)
                }
            }
            RichCommand::Delete { direction, unit } => {
                let Some(selection) = selection else {
                    return Some(CommandOutcome::NoOp);
                };
                let mut range = selection.range();
                if range.is_empty() {
                    let offset = range.start;
                    let text = source.text();
                    use input::{
                        next_grapheme_boundary, next_word_boundary, previous_grapheme_boundary,
                        previous_word_boundary,
                    };
                    let backward = matches!(direction, MoveDirection::Backward | MoveDirection::Up);
                    let mapped = self.mapped_text_boundary(offset, *unit, backward);
                    let mut boundary = match (unit, backward) {
                        _ if mapped.is_some() => mapped.unwrap_or(offset),
                        (MoveUnit::Word, true) => previous_word_boundary(text, offset),
                        (MoveUnit::Word, false) => next_word_boundary(text, offset),
                        (MoveUnit::LineBoundary, _) => self
                            .source_doc_pos(offset)
                            .and_then(|mut pos| {
                                let (local, _) = self.flow.cached_line_boundary(
                                    &pos,
                                    selection.affinity,
                                    !backward,
                                )?;
                                pos.offset = local;
                                self.source_offset(&pos)
                            })
                            .unwrap_or(offset),
                        (MoveUnit::DocumentBoundary, true) => 0,
                        (MoveUnit::DocumentBoundary, false) => text.len(),
                        (_, true) => previous_grapheme_boundary(text, offset),
                        (_, false) => next_grapheme_boundary(text, offset),
                    };
                    if let Some(source) = &self.source {
                        let Some(resolved) = source.resolve_delete_boundary(boundary, backward)
                        else {
                            return Some(CommandOutcome::NoOp);
                        };
                        boundary = resolved;
                    }
                    if let Some((_, _, _, cell_bounds)) = &in_table_cell {
                        boundary = boundary.clamp(cell_bounds.start, cell_bounds.end);
                    } else if let Some(code_bounds) = &in_code_block {
                        boundary = boundary.clamp(code_bounds.start, code_bounds.end);
                    }
                    range = boundary.min(offset)..boundary.max(offset);
                    if self.source.as_ref().is_some_and(|source| {
                        source.range_intersects_active_protected(range.clone())
                    }) {
                        return Some(CommandOutcome::NoOp);
                    }
                }
                self.source_replace(revision, range, String::new(), cx)
            }
            RichCommand::Indent if in_table_cell.is_none() => {
                self.source_replace(revision, selection_range(), "\t".into(), cx)
            }
            RichCommand::Indent | RichCommand::Outdent if in_table_cell.is_some() => {
                return None;
            }
            RichCommand::Extension(invocation) if command.is_document_mutation() => {
                let planned = {
                    let source = self.source.as_mut()?;
                    source.provider.as_mut().and_then(|provider| {
                        provider.plan_edit(&source.buffer, edit_range, command)
                    })
                };
                if let Some(edits) = planned {
                    match self.apply_source_edits(revision, edits, cx) {
                        Ok(true) => CommandOutcome::Executed,
                        Ok(false) => CommandOutcome::NoOp,
                        Err(error) => {
                            eprintln!("gpui-rich source extension edit: {error}");
                            CommandOutcome::NoOp
                        }
                    }
                } else {
                    self.execute_source_extension_edit(revision, invocation, cx)
                }
            }
            RichCommand::DeleteBlock { block_id } => {
                let Some(range) = self.source_block_delete_range(*block_id) else {
                    return Some(CommandOutcome::NoOp);
                };
                self.hovered_code_block = None;
                self.hovered_code_copy = None;
                self.hovered_code_delete = None;
                self.hovered_code_language = None;
                self.hovered_horizontal_rule = None;
                if self.is_block_menu_pinned(*block_id) {
                    self.pinned_hover_target = None;
                }
                self.source_replace(revision, range, String::new(), cx)
            }
            RichCommand::SetHorizontalLayout(_) | RichCommand::SetMargins(_) => return None,
            command if command.is_document_mutation() => {
                let source = self.source.as_mut()?;
                let Some(edits) = source
                    .provider
                    .as_mut()
                    .and_then(|provider| provider.plan_edit(&source.buffer, edit_range, command))
                else {
                    return Some(CommandOutcome::RejectedByPolicy);
                };
                match self.apply_source_edits(revision, edits, cx) {
                    Ok(true) => {
                        if matches!(command, RichCommand::ToggleChecklistItem(_)) {
                            self.pending_reveal = None;
                        }
                        if matches!(command, RichCommand::DeleteInlineObject { .. }) {
                            self.selected_image = None;
                            self.hovered_image = None;
                            if matches!(
                                self.pinned_hover_target,
                                Some(PinnedHoverTarget::InlineObject { .. })
                            ) {
                                self.pinned_hover_target = None;
                            }
                        }
                        CommandOutcome::Executed
                    }
                    Ok(false) => CommandOutcome::NoOp,
                    Err(error) => {
                        eprintln!("gpui-rich source extension edit: {error}");
                        CommandOutcome::NoOp
                    }
                }
            }
            _ => return None,
        };
        Some(outcome)
    }
}
