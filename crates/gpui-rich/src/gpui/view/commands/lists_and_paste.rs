use super::*;

impl RichDocumentView {
    pub(super) fn execute_toggle_list(
        &mut self,
        target_kind: ListKind,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        self.ime_preedit = None;
        self.history.break_coalescing();
        let steps = self.list_steps(target_kind, self.selected_leaf_block_ids());
        if steps.is_empty() {
            return CommandOutcome::NoOp;
        }
        let selection = self.selection.clone();
        self.commit_atomic(
            Transaction::new(steps).with_selections(selection.clone(), selection),
            cx,
        )
    }

    pub(super) fn list_steps(&self, target_kind: ListKind, block_ids: Vec<BlockId>) -> Vec<Step> {
        let convertible: Vec<BlockId> = block_ids
            .into_iter()
            .filter(|block_id| {
                self.document.find_block(*block_id).is_some_and(|block| {
                    block.kind.inline_content().is_some() && block.kind.code_block_data().is_none()
                })
            })
            .collect();
        if convertible.is_empty() {
            return Vec::new();
        }

        let all_already_target = convertible.iter().all(|block_id| {
            self.document.find_block(*block_id).is_some_and(|block| {
                block
                    .kind
                    .list_item_data()
                    .is_some_and(|item| item.kind == target_kind)
            })
        });

        let shared_list_id = if all_already_target {
            self.document.alloc_list_id()
        } else {
            self.adjacent_list_id_for(convertible[0], target_kind)
                .unwrap_or_else(|| self.document.alloc_list_id())
        };

        let mut steps = Vec::new();
        for block_id in convertible {
            let Some(block) = self.document.find_block(block_id) else {
                continue;
            };
            let align = block.style.align;
            let Some(content) = block.kind.inline_content().cloned() else {
                continue;
            };
            let (existing_indent, existing_checked) = block
                .kind
                .list_item_data()
                .map(|item| (item.indent_level, item.checked))
                .unwrap_or((0, None));

            let (next_kind, next_style) = if all_already_target {
                (
                    BlockKind::paragraph(content),
                    BlockStyle {
                        align,
                        ..BlockStyle::default()
                    },
                )
            } else {
                let indent = 24.0 * (f32::from(existing_indent) + 1.0);
                let mut style = BlockStyle::default().with_indent(indent, 0.0);
                style.align = align;
                style.space_after_pt = Some(4.0);
                let checked = match target_kind {
                    ListKind::Checklist => Some(existing_checked.unwrap_or(false)),
                    _ => None,
                };
                (
                    BlockKind::list_item(
                        shared_list_id,
                        target_kind,
                        existing_indent,
                        checked,
                        content,
                    ),
                    style,
                )
            };

            steps.push(Step::SetBlockKind {
                block_id,
                kind: next_kind,
            });
            steps.push(Step::SetBlockStyle {
                block_id,
                style: next_style,
            });
        }

        steps
    }

    pub(super) fn execute_paste_html(
        &mut self,
        html: &str,
        plain_fallback: Option<&str>,
        source: CommandSource,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let fragment = ClipboardFragment::from_html(html);
        self.execute_paste_fragment(fragment, plain_fallback, source, cx)
    }

    pub(super) fn execute_paste_fragment(
        &mut self,
        mut fragment: ClipboardFragment,
        plain_fallback: Option<&str>,
        source: CommandSource,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        self.ime_preedit = None;
        self.history.break_coalescing();

        if fragment.is_empty() {
            return match plain_fallback {
                Some(fallback) if !fallback.is_empty() => {
                    self.execute_paste_text(fallback, source, cx)
                }
                _ => CommandOutcome::NoOp,
            };
        }

        let component_step =
            clipboard::import_component_definitions(&self.document.components, &mut fragment)
                .map(|components| Step::SetComponents { components });
        let rectangle = matches!(self.selection, Some(DocumentSelection::TableCells { .. }));
        let in_table = rectangle
            || self
                .selection
                .as_ref()
                .is_some_and(|selection| match selection {
                    DocumentSelection::Text { focus, .. } => {
                        table_cell_of(focus).is_some()
                            && !focus
                                .leaf_block_id()
                                .is_some_and(|id| self.document.is_editable_slot(id))
                    }
                    _ => false,
                });
        let single_table = match fragment.blocks.as_slice() {
            [ClipboardBlock::Table(table)] | [ClipboardBlock::CustomGrid { table, .. }] => {
                Some(table)
            }
            _ => None,
        };
        if source == CommandSource::User
            && !self.policy.can_edit_grid()
            && (rectangle || (in_table && single_table.is_some()))
        {
            return CommandOutcome::RejectedByPolicy;
        }
        if in_table && let Some(table) = single_table {
            return self.execute_grid_paste(table, component_step, cx);
        }
        if rectangle {
            let plain = plain_fallback.map_or_else(|| fragment.to_plain_text(), ToOwned::to_owned);
            return self.execute_grid_command(
                &crate::model::edit::GridCommand::PasteTsv { text: plain },
                cx,
            );
        }

        let Some((anchor, focus, _)) = self.active_text_selection() else {
            return CommandOutcome::NoOp;
        };
        let selection_before = self.selection.clone();
        let Some((delete_steps, caret_pos)) = self.document.delete_selection_steps(&anchor, &focus)
        else {
            return CommandOutcome::NoOp;
        };
        let Some(first_block_id) = caret_pos.leaf_block_id() else {
            return CommandOutcome::NoOp;
        };

        // Inside a code block, paste normalized plain text to preserve raw code semantics.
        if self
            .document
            .find_block(first_block_id)
            .is_some_and(|block| block.kind.code_block_data().is_some())
        {
            let plain = plain_fallback
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| fragment.to_plain_text_with(&self.extensions));
            return self.execute_paste_text(&plain, source, cx);
        }

        if fragment.is_open_inline()
            && let Some(ClipboardBlock::Paragraph { content, .. }) = fragment.blocks.first()
        {
            let inserted_len = content.len();
            let mut steps = delete_steps;
            steps.extend(component_step);
            if inserted_len > 0 {
                steps.push(Step::InsertContent {
                    block_id: first_block_id,
                    offset: caret_pos.offset,
                    content: content.clone(),
                });
            }
            if steps.is_empty() {
                return CommandOutcome::NoOp;
            }
            let mut next_pos = caret_pos;
            next_pos.offset += inserted_len;
            let transaction = Transaction::new(steps).with_selections(
                selection_before,
                Some(DocumentSelection::caret(next_pos, Affinity::Downstream)),
            );
            self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
            return CommandOutcome::Executed;
        }

        if self.document.is_editable_slot(first_block_id) {
            let plain = plain_fallback.map_or_else(
                || fragment.to_plain_text_with(&self.extensions),
                ToOwned::to_owned,
            );
            return self.execute_paste_text(&plain, source, cx);
        }

        let Some((target, start_index)) = self.document.locate_block(first_block_id) else {
            return CommandOutcome::NoOp;
        };

        let anchor_scroll = self.flow.capture_anchor(self.scroll_y);
        let mut combined_inverse_steps = Vec::new();
        let mut combined_change_set = ChangeSet::default();

        if !delete_steps.is_empty() {
            let applied_del = self.document.apply(Transaction::new(delete_steps));
            combined_inverse_steps.extend(applied_del.inverse.steps);
            combined_change_set.structure_changed |= applied_del.change_set.structure_changed;
            for dirty in applied_del.change_set.dirty_blocks {
                if !combined_change_set.dirty_blocks.contains(&dirty) {
                    combined_change_set.dirty_blocks.push(dirty);
                }
            }
        }

        let current_inline = self
            .document
            .find_block(first_block_id)
            .and_then(|block| block.kind.inline_content())
            .cloned()
            .unwrap_or_default();
        let split_offset = caret_pos.offset.min(current_inline.len());
        let trailing_after_caret = current_inline.slice(split_offset..current_inline.len());

        let mut pasted_nodes = fragment.to_block_nodes(&mut self.document);
        if pasted_nodes.is_empty() {
            return CommandOutcome::NoOp;
        }

        let mut steps: Vec<_> = component_step.into_iter().collect();
        let mut caret_block_id = first_block_id;
        let mut caret_offset = split_offset;

        let merge_first_into_current = fragment.start_open
            && pasted_nodes
                .first()
                .and_then(|node| node.kind.inline_content())
                .is_some();

        if merge_first_into_current {
            let first_pasted = pasted_nodes.remove(0);
            if split_offset < current_inline.len() {
                steps.push(Step::DeleteRange {
                    block_id: first_block_id,
                    range: split_offset..current_inline.len(),
                });
            }
            let first_inline = first_pasted
                .kind
                .inline_content()
                .cloned()
                .unwrap_or_default();
            let first_len = first_inline.len();
            if !first_inline.is_empty() {
                steps.push(Step::InsertContent {
                    block_id: first_block_id,
                    offset: split_offset,
                    content: first_inline,
                });
            }
            caret_block_id = first_block_id;
            caret_offset = split_offset + first_len;

            if pasted_nodes.is_empty() {
                if fragment.end_open {
                    if !trailing_after_caret.is_empty() {
                        steps.push(Step::RestoreInlineContent {
                            block_id: first_block_id,
                            offset: caret_offset,
                            content: trailing_after_caret,
                        });
                    }
                } else {
                    let tail_id = self.document.alloc_block_id();
                    steps.push(Step::InsertBlockIn {
                        target,
                        index: start_index + 1,
                        block: BlockNode::new(
                            tail_id,
                            BlockKind::paragraph(trailing_after_caret),
                            BlockStyle::default(),
                        ),
                    });
                    caret_block_id = tail_id;
                    caret_offset = 0;
                }
            } else {
                let mut trailing_attached = false;
                if fragment.end_open
                    && let Some(last_node) = pasted_nodes.last_mut()
                    && let Some(last_inline) = last_node.kind.inline_content_mut()
                {
                    caret_block_id = last_node.id;
                    caret_offset = last_inline.len();
                    if !trailing_after_caret.is_empty() {
                        last_inline.insert_content(caret_offset, &trailing_after_caret);
                    }
                    trailing_attached = true;
                }
                if !trailing_attached && (!trailing_after_caret.is_empty() || !fragment.end_open) {
                    let tail_id = self.document.alloc_block_id();
                    pasted_nodes.push(BlockNode::new(
                        tail_id,
                        BlockKind::paragraph(trailing_after_caret),
                        BlockStyle::default(),
                    ));
                    caret_block_id = tail_id;
                    caret_offset = 0;
                } else if !trailing_attached
                    && let Some((fallback_id, fallback_offset)) =
                        last_text_pos_in_nodes(&pasted_nodes)
                {
                    caret_block_id = fallback_id;
                    caret_offset = fallback_offset;
                }

                for (offset_index, node) in pasted_nodes.into_iter().enumerate() {
                    steps.push(Step::InsertBlockIn {
                        target,
                        index: start_index + 1 + offset_index,
                        block: node,
                    });
                }
            }
        } else {
            // Caret at offset 0 (or first pasted block is non-inline such as a Table/HR/Custom):
            // split prefix/suffix cleanly around the pasted block sequence.
            let mut insert_index = start_index;
            if split_offset > 0 && split_offset < current_inline.len() {
                steps.push(Step::DeleteRange {
                    block_id: first_block_id,
                    range: split_offset..current_inline.len(),
                });
                insert_index = start_index + 1;
            } else if split_offset > 0 {
                insert_index = start_index + 1;
            }

            let replace_current_block = split_offset == 0;
            let mut trailing_attached = false;
            if fragment.end_open
                && let Some(last_node) = pasted_nodes.last_mut()
                && let Some(last_inline) = last_node.kind.inline_content_mut()
            {
                caret_block_id = last_node.id;
                caret_offset = last_inline.len();
                if !trailing_after_caret.is_empty() {
                    last_inline.insert_content(caret_offset, &trailing_after_caret);
                }
                trailing_attached = true;
            } else if !replace_current_block && !trailing_after_caret.is_empty() {
                let tail_id = self.document.alloc_block_id();
                pasted_nodes.push(BlockNode::new(
                    tail_id,
                    BlockKind::paragraph(trailing_after_caret.clone()),
                    BlockStyle::default(),
                ));
                caret_block_id = tail_id;
                caret_offset = 0;
                trailing_attached = true;
            } else if replace_current_block && !fragment.end_open {
                caret_block_id = first_block_id;
                caret_offset = 0;
            } else if let Some((fallback_id, fallback_offset)) =
                last_text_pos_in_nodes(&pasted_nodes)
            {
                caret_block_id = fallback_id;
                caret_offset = fallback_offset;
            }

            let pasted_count = pasted_nodes.len();
            for (offset_index, node) in pasted_nodes.into_iter().enumerate() {
                steps.push(Step::InsertBlockIn {
                    target,
                    index: insert_index + offset_index,
                    block: node,
                });
            }
            if replace_current_block && trailing_attached {
                steps.push(Step::RemoveBlockIn {
                    target,
                    index: insert_index + pasted_count,
                });
            }
        }

        let applied_paste = self.document.apply(Transaction::new(steps));
        let mut merged_inverse = applied_paste.inverse.steps;
        merged_inverse.extend(combined_inverse_steps);
        combined_change_set.structure_changed |= applied_paste.change_set.structure_changed;
        for dirty in applied_paste.change_set.dirty_blocks {
            if !combined_change_set.dirty_blocks.contains(&dirty) {
                combined_change_set.dirty_blocks.push(dirty);
            }
        }

        let next_selection = self
            .document
            .doc_pos_for_block(caret_block_id, caret_offset)
            .map(|pos| DocumentSelection::caret(pos, Affinity::Downstream));

        self.history.push_inverse_grouped(
            Transaction {
                steps: merged_inverse,
                selection_before: next_selection.clone(),
                selection_after: selection_before,
            },
            HistoryMergeGroup::Atomic,
        );
        if let Some(selection) = next_selection {
            self.update_selection(Some(selection), cx);
        }
        self.resync_layout_with_anchor(anchor_scroll);
        self.notify_transaction_applied(combined_change_set, cx);
        self.reset_caret_blink(cx);
        self.ensure_caret_visible();
        cx.notify();
        CommandOutcome::Executed
    }
}
