use super::*;

impl RichDocumentView {
    pub(super) fn execute_delete(
        &mut self,
        direction: MoveDirection,
        unit: MoveUnit,
        source: CommandSource,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        if source == CommandSource::User
            && matches!(self.selection, Some(DocumentSelection::TableCells { .. }))
            && !self.policy.can_edit_grid()
        {
            return CommandOutcome::RejectedByPolicy;
        }
        self.ime_preedit = None;
        if matches!(self.selection, Some(DocumentSelection::TableCells { .. })) {
            return self.execute_grid_command(&crate::model::edit::GridCommand::ClearSelection, cx);
        }
        if source == CommandSource::User
            && direction == MoveDirection::Backward
            && unit == MoveUnit::Grapheme
            && self.try_undo_input_rule(cx)
        {
            return CommandOutcome::Executed;
        }
        let Some((anchor, focus, _)) = self.active_text_selection() else {
            return CommandOutcome::NoOp;
        };
        let selection_before = self.selection.clone();

        // Delete active non-collapsed range atomically.
        if anchor != focus {
            let Some((steps, caret_pos)) = self.document.delete_selection_steps(&anchor, &focus)
            else {
                return CommandOutcome::NoOp;
            };
            if steps.is_empty() {
                return CommandOutcome::NoOp;
            }
            let transaction = Transaction::new(steps).with_selections(
                selection_before,
                Some(DocumentSelection::caret(caret_pos, Affinity::Downstream)),
            );
            self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
            return CommandOutcome::Executed;
        }

        let Some(block_id) = focus.leaf_block_id() else {
            return CommandOutcome::NoOp;
        };
        let Some(inline) = self
            .document
            .find_block(block_id)
            .and_then(|block| block.kind.inline_content())
            .cloned()
        else {
            return CommandOutcome::NoOp;
        };
        let offset = focus.offset.min(inline.len());

        match direction {
            MoveDirection::Backward | MoveDirection::Up => {
                if offset == 0 {
                    let Some(outcome) = self
                        .document
                        .plan_backward_boundary_delete(&focus, selection_before)
                    else {
                        return CommandOutcome::NoOp;
                    };
                    return self.apply_boundary_delete_outcome(outcome, cx);
                }

                let start = match unit {
                    MoveUnit::Grapheme => previous_grapheme_boundary(&inline.text, offset),
                    MoveUnit::Word => previous_word_boundary(&inline.text, offset),
                    MoveUnit::LineBoundary => self
                        .flow
                        .cached_line_boundary(&focus, Affinity::Downstream, false)
                        .map(|(line_start, _)| line_start.min(offset))
                        .unwrap_or(0),
                    _ => previous_grapheme_boundary(&inline.text, offset),
                };
                if start >= offset {
                    return CommandOutcome::NoOp;
                }
                let mut next_pos = focus;
                next_pos.offset = start;
                let transaction = Transaction::new(vec![Step::DeleteRange {
                    block_id,
                    range: start..offset,
                }])
                .with_selections(
                    selection_before,
                    Some(DocumentSelection::caret(next_pos, Affinity::Downstream)),
                );
                let group = if unit == MoveUnit::Grapheme {
                    HistoryMergeGroup::Deleting { block_id }
                } else {
                    HistoryMergeGroup::Atomic
                };
                self.apply_transaction_grouped(transaction, Some(group), cx);
                CommandOutcome::Executed
            }
            MoveDirection::Forward | MoveDirection::Down => {
                if offset >= inline.len() {
                    let Some(outcome) = self
                        .document
                        .plan_forward_boundary_delete(&focus, selection_before)
                    else {
                        return CommandOutcome::NoOp;
                    };
                    return self.apply_boundary_delete_outcome(outcome, cx);
                }

                let end = match unit {
                    MoveUnit::Grapheme => next_grapheme_boundary(&inline.text, offset),
                    MoveUnit::Word => next_word_boundary(&inline.text, offset),
                    MoveUnit::LineBoundary => self
                        .flow
                        .cached_line_boundary(&focus, Affinity::Downstream, true)
                        .map(|(line_end, _)| line_end.max(offset).min(inline.len()))
                        .unwrap_or(inline.len()),
                    _ => next_grapheme_boundary(&inline.text, offset),
                };
                if end <= offset {
                    return CommandOutcome::NoOp;
                }
                let transaction = Transaction::new(vec![Step::DeleteRange {
                    block_id,
                    range: offset..end,
                }])
                .with_selections(
                    selection_before,
                    Some(DocumentSelection::caret(focus, Affinity::Downstream)),
                );
                let group = if unit == MoveUnit::Grapheme {
                    HistoryMergeGroup::Deleting { block_id }
                } else {
                    HistoryMergeGroup::Atomic
                };
                self.apply_transaction_grouped(transaction, Some(group), cx);
                CommandOutcome::Executed
            }
        }
    }

    pub(super) fn apply_boundary_delete_outcome(
        &mut self,
        outcome: BoundaryDeleteOutcome,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        match outcome {
            BoundaryDeleteOutcome::Edit(transaction) => {
                self.apply_transaction_grouped(*transaction, Some(HistoryMergeGroup::Atomic), cx);
                CommandOutcome::Executed
            }
            BoundaryDeleteOutcome::MoveSelection(selection) => {
                if self.update_selection(Some(*selection), cx) {
                    self.reset_caret_blink(cx);
                    self.ensure_caret_visible();
                    CommandOutcome::Executed
                } else {
                    CommandOutcome::NoOp
                }
            }
        }
    }

    pub(super) fn execute_delete_then(
        &mut self,
        cx: &mut Context<Self>,
        build: impl FnOnce(&mut Document, &DocPos, Option<DocumentSelection>) -> Option<Transaction>,
    ) -> CommandOutcome {
        self.ime_preedit = None;
        self.history.break_coalescing();
        let Some((anchor, focus, _)) = self.active_text_selection() else {
            return CommandOutcome::NoOp;
        };
        let selection_before = self.selection.clone();

        if anchor == focus {
            let Some(transaction) = build(&mut self.document, &focus, selection_before) else {
                return CommandOutcome::NoOp;
            };
            self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
            return CommandOutcome::Executed;
        }

        let anchor_scroll = self.flow.capture_anchor(self.scroll_y);
        let Some((delete_steps, caret_pos)) = self.document.delete_selection_steps(&anchor, &focus)
        else {
            return CommandOutcome::NoOp;
        };
        let applied_del = self.document.apply(Transaction::new(delete_steps));
        let Some(follow_up_tx) = build(&mut self.document, &caret_pos, None) else {
            self.document.apply(applied_del.inverse);
            return CommandOutcome::NoOp;
        };
        let next_selection = follow_up_tx.selection_after.clone();
        let applied_follow_up = self.document.apply(follow_up_tx);

        let mut combined_inverse = applied_follow_up.inverse.steps;
        combined_inverse.extend(applied_del.inverse.steps);
        let mut combined_change_set = applied_del.change_set;
        combined_change_set.structure_changed |= applied_follow_up.change_set.structure_changed;
        for dirty in applied_follow_up.change_set.dirty_blocks {
            if !combined_change_set.dirty_blocks.contains(&dirty) {
                combined_change_set.dirty_blocks.push(dirty);
            }
        }

        self.history.push_inverse_grouped(
            Transaction {
                steps: combined_inverse,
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

    pub(super) fn execute_split_block(&mut self, cx: &mut Context<Self>) -> CommandOutcome {
        self.execute_delete_then(cx, |document, pos, selection_before| {
            document.build_split_block_transaction(pos, selection_before)
        })
    }

    pub(super) fn execute_exit_block(&mut self, cx: &mut Context<Self>) -> CommandOutcome {
        self.ime_preedit = None;
        self.history.break_coalescing();
        let Some((_, focus, _)) = self.active_text_selection() else {
            return CommandOutcome::NoOp;
        };
        let selection_before = self.selection.clone();
        let Some(outcome) = self.document.plan_exit_block(&focus, selection_before) else {
            return CommandOutcome::NoOp;
        };
        self.apply_boundary_delete_outcome(outcome, cx)
    }

    pub(super) fn execute_toggle_blockquote(&mut self, cx: &mut Context<Self>) -> CommandOutcome {
        self.ime_preedit = None;
        self.history.break_coalescing();
        let block_ids = self.selected_leaf_block_ids();
        let selection_before = self.selection.clone();
        let Some(transaction) = self
            .document
            .build_toggle_blockquote_transaction(&block_ids, selection_before)
        else {
            return CommandOutcome::NoOp;
        };
        self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
        CommandOutcome::Executed
    }

    pub(super) fn execute_toggle_code_block(&mut self, cx: &mut Context<Self>) -> CommandOutcome {
        self.ime_preedit = None;
        self.history.break_coalescing();
        let block_ids = self.selected_leaf_block_ids();
        let selection_before = self.selection.clone();
        let Some(transaction) = self
            .document
            .build_toggle_code_block_transaction(&block_ids, selection_before)
        else {
            return CommandOutcome::NoOp;
        };
        self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
        CommandOutcome::Executed
    }

    pub(super) fn execute_set_code_block_language(
        &mut self,
        language: Option<String>,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some((_, focus, _)) = self.active_text_selection() else {
            return CommandOutcome::NoOp;
        };
        let Some(block_id) = focus.leaf_block_id() else {
            return CommandOutcome::NoOp;
        };
        self.execute_set_code_block_language_for(block_id, language, cx)
    }

    pub(super) fn execute_set_code_block_language_for(
        &mut self,
        block_id: BlockId,
        language: Option<String>,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        self.ime_preedit = None;
        self.history.break_coalescing();
        let selection_before = self.selection.clone();
        let Some(transaction) = self.document.build_set_code_block_language_transaction(
            block_id,
            language,
            selection_before,
        ) else {
            return CommandOutcome::NoOp;
        };
        self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
        CommandOutcome::Executed
    }

    pub(super) fn execute_insert_horizontal_rule(
        &mut self,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        self.execute_delete_then(cx, |document, pos, selection_before| {
            document.build_insert_horizontal_rule_transaction(pos, selection_before)
        })
    }

    pub(super) fn execute_insert_table(
        &mut self,
        rows: usize,
        columns: usize,
        with_header: bool,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        self.execute_delete_then(cx, |document, pos, selection_before| {
            document.build_insert_table_transaction(
                pos,
                rows,
                columns,
                with_header,
                selection_before,
            )
        })
    }

    pub(super) fn execute_insert_soft_break(&mut self, cx: &mut Context<Self>) -> CommandOutcome {
        self.ime_preedit = None;
        self.history.break_coalescing();
        let Some((anchor, focus, stored_marks)) = self.active_text_selection() else {
            return CommandOutcome::NoOp;
        };
        let selection_before = self.selection.clone();
        let Some((mut steps, caret_pos)) = self.document.delete_selection_steps(&anchor, &focus)
        else {
            return CommandOutcome::NoOp;
        };
        let Some(block_id) = caret_pos.leaf_block_id() else {
            return CommandOutcome::NoOp;
        };
        steps.push(Step::InsertText {
            block_id,
            offset: caret_pos.offset,
            text: "\n".into(),
            style: stored_marks,
        });
        let mut next_pos = caret_pos;
        next_pos.offset += 1;
        let transaction = Transaction::new(steps).with_selections(
            selection_before,
            Some(DocumentSelection::caret(next_pos, Affinity::Downstream)),
        );
        self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
        CommandOutcome::Executed
    }

    pub(super) fn execute_indent(
        &mut self,
        source: CommandSource,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        self.ime_preedit = None;
        self.history.break_coalescing();
        let Some((_, focus, _)) = self.active_text_selection() else {
            return CommandOutcome::NoOp;
        };
        let Some(block_id) = focus.leaf_block_id() else {
            return CommandOutcome::NoOp;
        };
        let Some(block) = self.document.find_block(block_id).cloned() else {
            return CommandOutcome::NoOp;
        };
        let selection_before = self.selection.clone();

        if let Some(item) = block.kind.list_item_data()
            && let Some(content) = block.kind.inline_content().cloned()
        {
            if source == CommandSource::User && !self.policy.can_format_lists() {
                return CommandOutcome::RejectedByPolicy;
            }
            if item.indent_level >= MAX_LIST_INDENT_LEVEL {
                return CommandOutcome::NoOp;
            }
            let next_level = item.indent_level + 1;
            let mut next_style = block.style.clone();
            next_style.indent_start_pt = 24.0 * (next_level as f32 + 1.0);
            let Some(transaction) = self.document.build_convert_block_transaction(
                block_id,
                BlockKind::list_item(item.list_id, item.kind, next_level, item.checked, content),
                next_style,
                selection_before.clone(),
                selection_before,
            ) else {
                return CommandOutcome::NoOp;
            };
            self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
            return CommandOutcome::Executed;
        }
        if block.kind.code_block_data().is_some() {
            return self.execute_insert_text_inner("    ", cx);
        }
        if block.kind.inline_content().is_some() {
            return self.execute_insert_text_inner("\t", cx);
        }
        CommandOutcome::NoOp
    }
}
