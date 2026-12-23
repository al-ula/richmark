//! Command dispatch, transaction application, text/formatting edits, paste, and style queries.

use super::*;

mod deletion_and_structure;
mod extensions_and_formatting;
mod lists_and_paste;
mod routing;
mod selection_updates;
mod text_and_block_formatting;
mod text_entry;
impl RichDocumentView {
    /// Dispatches a user-initiated [`RichCommand`] through middleware, policy checks, and events.
    pub fn dispatch_command(
        &mut self,
        command: RichCommand,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        self.dispatch_command_using(command, CommandSource::User, cx, Self::execute_command)
    }

    /// Dispatches a programmatic [`RichCommand`] bypassing user-only [`InteractionPolicy`] gates
    /// while still executing middleware, transactions, layout sync, and host events.
    pub fn dispatch_programmatic_command(
        &mut self,
        command: RichCommand,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        self.dispatch_command_using(
            command,
            CommandSource::Programmatic,
            cx,
            Self::execute_command,
        )
    }

    fn dispatch_command_using(
        &mut self,
        command: RichCommand,
        source: CommandSource,
        cx: &mut Context<Self>,
        execute: impl FnOnce(
            &mut Self,
            &RichCommand,
            CommandSource,
            &mut Context<Self>,
        ) -> CommandOutcome,
    ) -> CommandOutcome {
        let mut current_command = command;
        let mut resolution = self.extensions.resolve_command(&current_command);

        for (_, middleware) in &mut self.middleware {
            let resolved = ResolvedCommand::new(&current_command, resolution);
            let middleware_context = MiddlewareContext {
                source,
                document: &self.document,
                selection: self.selection.as_ref(),
                policy: &self.policy,
            };
            match middleware.before_command(&resolved, &middleware_context) {
                CommandDecision::Continue => {}
                CommandDecision::Cancel => {
                    cx.emit(RichDocumentEvent::CommandExecuted {
                        command_id: current_command.command_id(),
                        effect: current_command.effect(),
                        resolution,
                        command: current_command,
                        source,
                        outcome: CommandOutcome::Cancelled,
                    });
                    return CommandOutcome::Cancelled;
                }
                CommandDecision::Replace(replacement) => {
                    current_command = *replacement;
                    resolution = self.extensions.resolve_command(&current_command);
                }
            }
        }

        match resolution {
            CommandResolution::UnregisteredExtension => {
                let outcome = CommandOutcome::UnregisteredCommand;
                cx.emit(RichDocumentEvent::CommandExecuted {
                    command_id: current_command.command_id(),
                    effect: current_command.effect(),
                    resolution,
                    command: current_command,
                    source,
                    outcome,
                });
                return outcome;
            }
            CommandResolution::MismatchedExtension => {
                let outcome = CommandOutcome::MismatchedCommandType;
                cx.emit(RichDocumentEvent::CommandExecuted {
                    command_id: current_command.command_id(),
                    effect: current_command.effect(),
                    resolution,
                    command: current_command,
                    source,
                    outcome,
                });
                return outcome;
            }
            CommandResolution::BuiltIn | CommandResolution::RegisteredExtension => {}
        }

        if source == CommandSource::User && self.is_command_disabled(current_command.command_id()) {
            let outcome = CommandOutcome::RejectedByPolicy;
            cx.emit(RichDocumentEvent::CommandExecuted {
                command_id: current_command.command_id(),
                effect: current_command.effect(),
                resolution,
                command: current_command,
                source,
                outcome,
            });
            return outcome;
        }

        if let Some(rejection) = self.policy.check_command(&current_command, source) {
            cx.emit(RichDocumentEvent::CommandExecuted {
                command_id: current_command.command_id(),
                effect: current_command.effect(),
                resolution,
                command: current_command,
                source,
                outcome: rejection,
            });
            return rejection;
        }

        if source != CommandSource::User
            || !matches!(
                current_command,
                RichCommand::Delete {
                    direction: MoveDirection::Backward,
                    unit: MoveUnit::Grapheme
                }
            )
        {
            self.pending_input_rule_undo = None;
        }
        let outcome = execute(self, &current_command, source, cx);
        if source == CommandSource::User {
            match &current_command {
                RichCommand::InsertText(_)
                | RichCommand::ReplaceText { .. }
                | RichCommand::ReplaceWithInlineObject { .. }
                | RichCommand::Delete {
                    direction: MoveDirection::Backward,
                    unit: MoveUnit::Grapheme,
                } => {
                    self.refresh_completion_after_edit(cx);
                }
                RichCommand::SetSelection(_)
                | RichCommand::MoveCaret { .. }
                | RichCommand::Undo
                | RichCommand::Redo
                | RichCommand::PasteText(_)
                | RichCommand::PasteHtml { .. }
                | RichCommand::PasteFragment { .. }
                | RichCommand::SplitBlock
                | RichCommand::Delete { .. } => {
                    self.reconcile_completion_with_selection(cx);
                }
                _ => {}
            }
        }
        cx.emit(RichDocumentEvent::CommandExecuted {
            command_id: current_command.command_id(),
            effect: current_command.effect(),
            resolution,
            command: current_command,
            source,
            outcome,
        });
        outcome
    }

    /// Applies a trusted host transaction directly. This bypasses user command policy and
    /// `before_command`; it still synchronizes layout, runs `after_transaction`, and emits events.
    pub fn apply_transaction(
        &mut self,
        transaction: Transaction,
        record_history: bool,
        cx: &mut Context<Self>,
    ) -> ChangeSet {
        self.apply_transaction_grouped(
            transaction,
            if record_history {
                Some(HistoryMergeGroup::Atomic)
            } else {
                None
            },
            cx,
        )
    }

    /// Applies `transaction` with an optional [`HistoryMergeGroup`] for typing/deletion coalescing.
    pub(super) fn apply_transaction_grouped(
        &mut self,
        transaction: Transaction,
        history_group: Option<HistoryMergeGroup>,
        cx: &mut Context<Self>,
    ) -> ChangeSet {
        self.apply_transaction_inner(transaction, history_group, None, cx)
    }

    pub(super) fn apply_transaction_inner(
        &mut self,
        transaction: Transaction,
        history_group: Option<HistoryMergeGroup>,
        capture_inverse: Option<&mut Transaction>,
        cx: &mut Context<Self>,
    ) -> ChangeSet {
        if self.source.is_some() {
            return ChangeSet::default();
        }
        let text_only = transaction.steps.iter().all(|step| match step {
            Step::InsertText { .. } => true,
            // Deleting a footnote reference can renumber later references.
            Step::DeleteRange { .. } => self.document.anchors.footnotes().next().is_none(),
            _ => false,
        });
        let anchor = self.flow.capture_anchor(self.scroll_y);
        let next_selection = transaction.selection_after.clone();
        let applied = self.document.apply(transaction);
        if !applied.change_set.document_changed() {
            return applied.change_set;
        }

        self.pending_input_rule_undo = None;
        if let Some(inverse) = capture_inverse {
            *inverse = applied.inverse.clone();
        }
        if let Some(group) = history_group {
            self.history.push_inverse_grouped(applied.inverse, group);
        }
        let had_next_selection = next_selection.is_some();
        if let Some(selection) = next_selection {
            self.update_selection(Some(selection), cx);
        }

        if !text_only
            || applied.change_set.structure_changed
            || applied.change_set.layout_changed
            || !self.flow.mark_text_edits(
                &self.document,
                self.last_viewport_bounds.size.width.into(),
                self.zoom,
                &applied.change_set.dirty_blocks,
            )
        {
            self.resync_layout_with_anchor(anchor);
        }
        self.notify_transaction_applied(applied.change_set.clone(), cx);
        self.reset_caret_blink(cx);
        // Avoid jumping scroll back to a stale parent caret while focus sits inside a hosted child.
        if self.was_focused || had_next_selection {
            self.ensure_caret_visible();
        }
        cx.notify();
        applied.change_set
    }

    pub(crate) fn dispatch_completion_command(
        &mut self,
        command: RichCommand,
        range: &Range<DocPos>,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        self.dispatch_command_using(
            command,
            CommandSource::User,
            cx,
            |view, command, source, cx| {
                if !view.policy.editing.enabled {
                    return CommandOutcome::RejectedReadOnly;
                }
                if !command.is_document_mutation() {
                    let deletion = RichCommand::ReplaceText {
                        range: Box::new(range.clone()),
                        text: String::new(),
                    };
                    let outcome = view.execute_command(&deletion, source, cx);
                    return if outcome == CommandOutcome::Executed {
                        view.execute_command(command, source, cx)
                    } else {
                        outcome
                    };
                }
                view.execute_completion_edit(command, range, source, cx)
            },
        )
    }

    fn execute_completion_edit(
        &mut self,
        command: &RichCommand,
        range: &Range<DocPos>,
        source: CommandSource,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        if let RichCommand::InsertText(text) = command {
            return self.execute_command(
                &RichCommand::ReplaceText {
                    range: Box::new(range.clone()),
                    text: text.clone(),
                },
                source,
                cx,
            );
        }
        if self.source.is_some() {
            return self.execute_source_completion_edit(command, range, cx);
        }
        if let RichCommand::InsertInlineObject(object) = command {
            return self.execute_insert_inline_object(Some(range), object.clone(), cx);
        }
        let Some((start, end, _)) = self.replacement_selection(Some(range)) else {
            return CommandOutcome::NoOp;
        };
        let Some(block_id) = start.leaf_block_id() else {
            return CommandOutcome::NoOp;
        };
        if end.leaf_block_id() != Some(block_id) || start.offset >= end.offset {
            return CommandOutcome::NoOp;
        }
        let offsets = start.offset..end.offset;
        let Some(inline) = self
            .document
            .find_block_mut(block_id)
            .and_then(|block| block.kind.inline_content_mut())
        else {
            return CommandOutcome::NoOp;
        };
        // Planners inspect post-trigger text without publishing changes to the live editor.
        let mut staged = inline.clone();
        drop(staged.delete_range(offsets.clone()));
        let original = std::mem::replace(inline, staged);
        let caret = DocumentSelection::caret(start.clone(), Affinity::Downstream);
        let plan = self.plan_completion_edit(command, block_id, &start, &caret);
        if let Some(inline) = self
            .document
            .find_block_mut(block_id)
            .and_then(|block| block.kind.inline_content_mut())
        {
            *inline = original;
        }
        let mut transaction = match plan {
            Ok(Some(transaction)) => transaction,
            Ok(None) => return CommandOutcome::NoOp,
            Err(outcome) => return outcome,
        };
        transaction.steps.insert(
            0,
            Step::DeleteRange {
                block_id,
                range: offsets,
            },
        );
        transaction.selection_before = self.selection.clone();
        if transaction.selection_after.is_none() {
            transaction.selection_after = Some(caret);
        }
        self.ime_preedit = None;
        self.commit_atomic(transaction, cx)
    }

    fn plan_completion_edit(
        &mut self,
        command: &RichCommand,
        block_id: BlockId,
        pos: &DocPos,
        caret: &DocumentSelection,
    ) -> Result<Option<Transaction>, CommandOutcome> {
        let transaction = match command {
            RichCommand::SetHeading(level) => {
                let steps = self.heading_steps(*level, vec![block_id]);
                (!steps.is_empty()).then(|| Transaction::new(steps))
            }
            RichCommand::ToggleList(kind) => {
                let steps = self.list_steps(*kind, vec![block_id]);
                (!steps.is_empty()).then(|| Transaction::new(steps))
            }
            RichCommand::ToggleBlockquote => self
                .document
                .build_toggle_blockquote_transaction(&[block_id], Some(caret.clone())),
            RichCommand::ToggleCodeBlock => self
                .document
                .build_toggle_code_block_transaction(&[block_id], Some(caret.clone())),
            RichCommand::InsertHorizontalRule => self
                .document
                .build_insert_horizontal_rule_transaction(pos, Some(caret.clone())),
            RichCommand::InsertTable {
                rows,
                columns,
                with_header,
            } => self.document.build_insert_table_transaction(
                pos,
                *rows,
                *columns,
                *with_header,
                Some(caret.clone()),
            ),
            RichCommand::Extension(invocation) => match self.extensions.execute_extension_command(
                invocation,
                &self.document,
                Some(caret),
            ) {
                CommandExecutionResult::Edit {
                    transaction: Some(transaction),
                    next_block_id,
                    ..
                } if !transaction.steps.is_empty() => {
                    self.document.reserve_block_ids_up_to(next_block_id);
                    Some(*transaction)
                }
                _ => None,
            },
            _ => return Err(CommandOutcome::Unsupported),
        };
        Ok(transaction)
    }
}
