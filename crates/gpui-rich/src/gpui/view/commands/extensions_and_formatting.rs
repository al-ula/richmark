use super::*;

impl RichDocumentView {
    pub(super) fn execute_activate_smart_chip(
        &mut self,
        block_id: BlockId,
        object_id: InlineObjectId,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(entry) = self
            .document
            .find_block(block_id)
            .and_then(|block| block.kind.inline_content())
            .and_then(|inline| inline.object_by_id(object_id))
        else {
            return CommandOutcome::NoOp;
        };
        let chip = match &entry.object {
            InlineObject::SmartChip {
                kind,
                label,
                accent,
            } => ActiveSmartChipPopover {
                block_id,
                object_id,
                kind: *kind,
                label: label.clone(),
                accent: *accent,
            },
            InlineObject::Custom { kind, data }
                if kind.as_ref() == crate::model::components::DROPDOWN_KIND =>
            {
                ActiveSmartChipPopover {
                    block_id,
                    object_id,
                    kind: ChipKind::Tag,
                    label: data
                        .to_json()
                        .ok()
                        .map(|json| self.document.components.inline_fallback(kind, &json))
                        .unwrap_or_default(),
                    accent: None,
                }
            }
            _ => return CommandOutcome::NoOp,
        };
        let same_open = self
            .active_chip_popover
            .as_ref()
            .is_some_and(|open| open.block_id == chip.block_id && open.object_id == chip.object_id);
        if same_open {
            self.active_chip_popover = None;
        } else {
            cx.emit(RichDocumentEvent::SmartChipActivated {
                block_id: chip.block_id,
                object_id: chip.object_id,
                kind: chip.kind,
                label: chip.label.clone(),
            });
            self.active_chip_popover = Some(chip);
        }
        cx.notify();
        CommandOutcome::Executed
    }

    pub(super) fn execute_extension_command(
        &mut self,
        invocation: &ExtensionInvocation,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        match self.extensions.execute_extension_command(
            invocation,
            &self.document,
            self.selection.as_ref(),
        ) {
            CommandExecutionResult::Read {
                outcome: ReadCommandOutcome::Executed,
                invalidated_blocks,
            } => {
                for block_id in invalidated_blocks {
                    self.flow.invalidate_block(&self.document, block_id);
                }
                cx.notify();
                CommandOutcome::Executed
            }
            CommandExecutionResult::Read {
                outcome: ReadCommandOutcome::NoOp,
                ..
            } => CommandOutcome::NoOp,
            CommandExecutionResult::Edit {
                transaction: Some(transaction),
                next_block_id,
                history_group,
            } => {
                if transaction.steps.is_empty() {
                    return CommandOutcome::NoOp;
                }
                self.document.reserve_block_ids_up_to(next_block_id);
                let change_set =
                    self.apply_transaction_grouped(*transaction, Some(history_group), cx);
                if !change_set.document_changed() {
                    CommandOutcome::NoOp
                } else {
                    CommandOutcome::Executed
                }
            }
            CommandExecutionResult::Edit {
                transaction: None, ..
            } => CommandOutcome::NoOp,
            CommandExecutionResult::Unregistered => CommandOutcome::UnregisteredCommand,
            CommandExecutionResult::Mismatched => CommandOutcome::MismatchedCommandType,
        }
    }

    pub(super) fn execute_copy_code_block(
        &mut self,
        block_id: BlockId,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(block) = self.document.find_block(block_id) else {
            return CommandOutcome::NoOp;
        };
        if block.kind.code_block_data().is_none() {
            return CommandOutcome::NoOp;
        }
        let Some(content) = block.kind.inline_content() else {
            return CommandOutcome::NoOp;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(content.text.clone()));
        self.copied_code_block = Some(block_id);
        cx.emit(RichDocumentEvent::CodeBlockCopied { block_id });
        cx.notify();

        self._copy_feedback_task = cx.spawn(async move |weak_view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1500))
                .await;
            if weak_view
                .update(cx, |view, cx| {
                    if view.copied_code_block == Some(block_id) {
                        view.copied_code_block = None;
                        cx.notify();
                    }
                })
                .is_err()
            {
                // View dropped before feedback timer elapsed.
            }
        });
        CommandOutcome::Executed
    }

    pub(super) fn execute_toggle_checklist_item(
        &mut self,
        block_id: BlockId,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let is_checklist = self
            .document
            .find_block(block_id)
            .and_then(|block| block.kind.list_item_data())
            .is_some_and(|item| item.checked.is_some());
        if !is_checklist {
            return CommandOutcome::NoOp;
        }
        let selection_before = self.selection.clone();
        let transaction = Transaction::new(vec![Step::ToggleChecklist { block_id }])
            .with_selections(selection_before.clone(), selection_before);
        self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
        CommandOutcome::Executed
    }

    pub(super) fn execute_resize_inline_image(
        &mut self,
        block_id: BlockId,
        object_id: InlineObjectId,
        width_pt: f32,
        height_pt: f32,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(existing) = self
            .document
            .find_block(block_id)
            .and_then(|block| block.kind.inline_content())
            .and_then(|inline| inline.object_by_id(object_id))
            .map(|entry| entry.object.clone())
        else {
            return CommandOutcome::NoOp;
        };
        let InlineObject::Image {
            asset_id,
            alt,
            valign,
            width_pt: prev_w,
            height_pt: prev_h,
        } = existing
        else {
            return CommandOutcome::NoOp;
        };
        let next_w = width_pt.clamp(24.0, 2000.0);
        let next_h = height_pt.clamp(24.0, 2000.0);
        if (next_w - prev_w).abs() < 0.25 && (next_h - prev_h).abs() < 0.25 {
            return CommandOutcome::NoOp;
        }
        let selection_before = self.selection.clone();
        let transaction = Transaction::new(vec![Step::UpdateInlineObject {
            block_id,
            object_id,
            object: InlineObject::Image {
                asset_id,
                alt,
                width_pt: next_w,
                height_pt: next_h,
                valign,
            },
        }])
        .with_selections(selection_before.clone(), selection_before);
        self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
        CommandOutcome::Executed
    }

    pub(super) fn execute_update_inline_image(
        &mut self,
        block_id: BlockId,
        object_id: InlineObjectId,
        asset_id: crate::model::inline::ImageAssetId,
        alt: String,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(existing) = self
            .document
            .find_block(block_id)
            .and_then(|block| block.kind.inline_content())
            .and_then(|inline| inline.object_by_id(object_id))
            .map(|entry| entry.object.clone())
        else {
            return CommandOutcome::NoOp;
        };
        let InlineObject::Image {
            width_pt,
            height_pt,
            valign,
            ..
        } = existing
        else {
            return CommandOutcome::NoOp;
        };
        let selection_before = self.selection.clone();
        let transaction = Transaction::new(vec![Step::UpdateInlineObject {
            block_id,
            object_id,
            object: InlineObject::Image {
                asset_id,
                alt,
                width_pt,
                height_pt,
                valign,
            },
        }])
        .with_selections(selection_before.clone(), selection_before);
        self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
        CommandOutcome::Executed
    }

    pub(super) fn execute_delete_inline_object(
        &mut self,
        block_id: BlockId,
        object_id: InlineObjectId,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(entry_offset) = self
            .document
            .find_block(block_id)
            .and_then(|block| block.kind.inline_content())
            .and_then(|inline| inline.object_by_id(object_id))
            .map(|entry| entry.byte_offset)
        else {
            return CommandOutcome::NoOp;
        };
        let end_offset = entry_offset + crate::model::inline::OBJECT_REPLACEMENT_UTF8_LEN;
        let selection_before = self.selection.clone();
        let next_selection = self
            .document
            .doc_pos_for_block(block_id, entry_offset)
            .map(|pos| DocumentSelection::caret(pos, Affinity::Downstream));
        let transaction = Transaction::new(vec![Step::DeleteRange {
            block_id,
            range: entry_offset..end_offset,
        }])
        .with_selections(selection_before, next_selection);
        self.selected_image = None;
        self.hovered_image = None;
        if self.is_inline_menu_pinned(block_id, object_id) {
            self.pinned_hover_target = None;
        }
        self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
        CommandOutcome::Executed
    }

    pub(super) fn execute_update_link_range(
        &mut self,
        block_id: BlockId,
        range: Range<usize>,
        text: Option<String>,
        target: Option<LinkTarget>,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(inline) = self
            .document
            .find_block(block_id)
            .and_then(|block| block.kind.inline_content())
        else {
            return CommandOutcome::NoOp;
        };
        if range.start >= range.end || range.end > inline.len() {
            return CommandOutcome::NoOp;
        }
        let mut base_style = inline.style_at(range.start);
        base_style.link = target.clone();
        let selection_before = self.selection.clone();
        let steps = if let Some(replacement_text) = text {
            let mut steps = vec![Step::DeleteRange {
                block_id,
                range: range.clone(),
            }];
            if !replacement_text.is_empty() {
                steps.push(Step::InsertText {
                    block_id,
                    offset: range.start,
                    text: replacement_text,
                    style: Some(base_style),
                });
            }
            steps
        } else {
            let patch = InlineStyle {
                link: target,
                ..InlineStyle::default()
            };
            vec![Step::ApplyInlineStyle {
                block_id,
                range,
                style: patch,
            }]
        };
        let transaction =
            Transaction::new(steps).with_selections(selection_before.clone(), selection_before);
        self.dismiss_hover_popup(cx);
        self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
        CommandOutcome::Executed
    }

    pub(super) fn execute_delete_block(
        &mut self,
        block_id: BlockId,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(index) = self.document.top_level_index(block_id) else {
            return CommandOutcome::NoOp;
        };
        let selection_before = self.selection.clone();
        let mut steps = vec![Step::RemoveBlock { index }];
        let selection_after = if self.document.blocks.len() <= 1 {
            let next_id = self.document.alloc_block_id();
            steps.push(Step::InsertBlock {
                index: 0,
                block: BlockNode::new(
                    next_id,
                    BlockKind::paragraph(InlineContent::empty()),
                    BlockStyle::default(),
                ),
            });
            Some(DocumentSelection::caret(
                DocPos::top_level(next_id, 0),
                Affinity::Downstream,
            ))
        } else {
            let target_index = index.min(self.document.blocks.len() - 2);
            self.document
                .blocks
                .iter()
                .enumerate()
                .filter(|&(block_index, _)| block_index != index)
                .nth(target_index)
                .and_then(|(_, block)| self.document.doc_pos_for_block(block.id, 0))
                .map(|pos| DocumentSelection::caret(pos, Affinity::Downstream))
        };
        self.hovered_code_block = None;
        self.hovered_code_copy = None;
        self.hovered_code_delete = None;
        self.hovered_code_language = None;
        self.hovered_horizontal_rule = None;
        if self.is_block_menu_pinned(block_id) {
            self.pinned_hover_target = None;
        }
        let transaction =
            Transaction::new(steps).with_selections(selection_before, selection_after);
        self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
        CommandOutcome::Executed
    }

    pub(super) fn set_collapsed_stored_marks(
        &mut self,
        marks: InlineStyle,
        cx: &mut Context<Self>,
    ) {
        if let Some(DocumentSelection::Text {
            anchor,
            focus,
            affinity,
            goal_x,
            ..
        }) = self.selection.clone()
        {
            let next_selection = DocumentSelection::Text {
                anchor,
                focus,
                affinity,
                goal_x,
                stored_marks: Some(marks),
            };
            self.update_selection(Some(next_selection), cx);
        }
    }

    pub(super) fn covered_leaf_ranges(
        &self,
        anchor: &DocPos,
        focus: &DocPos,
    ) -> Vec<(BlockId, Range<usize>)> {
        let (Some(anchor_leaf_id), Some(focus_leaf_id)) =
            (anchor.leaf_block_id(), focus.leaf_block_id())
        else {
            return Vec::new();
        };
        let leaves = self.document.collect_leaf_blocks();
        let (Some(anchor_idx), Some(focus_idx)) = (
            leaves.iter().position(|block| block.id == anchor_leaf_id),
            leaves.iter().position(|block| block.id == focus_leaf_id),
        ) else {
            return Vec::new();
        };
        let ((start_idx, start_off), (end_idx, end_off)) =
            if (anchor_idx, anchor.offset) <= (focus_idx, focus.offset) {
                ((anchor_idx, anchor.offset), (focus_idx, focus.offset))
            } else {
                ((focus_idx, focus.offset), (anchor_idx, anchor.offset))
            };

        let mut covered = Vec::new();
        for index in start_idx..=end_idx {
            let Some(block) = leaves.get(index) else {
                continue;
            };
            let Some(inline) = block.kind.inline_content() else {
                continue;
            };
            let range_start = if index == start_idx {
                start_off.min(inline.len())
            } else {
                0
            };
            let range_end = if index == end_idx {
                end_off.min(inline.len()).max(range_start)
            } else {
                inline.len()
            };
            covered.push((block.id, range_start..range_end));
        }
        covered
    }

    pub(super) fn selected_leaf_block_ids(&self) -> Vec<BlockId> {
        let Some((anchor, focus, _)) = self.active_text_selection() else {
            return Vec::new();
        };
        if anchor == focus {
            return focus.leaf_block_id().into_iter().collect();
        }
        self.covered_leaf_ranges(&anchor, &focus)
            .into_iter()
            .map(|(block_id, _)| block_id)
            .collect()
    }

    pub(super) fn all_ranges_have_mark(
        &self,
        ranges: &[(BlockId, Range<usize>)],
        mark: MarkKind,
    ) -> bool {
        let mut saw_any_content = false;
        for (block_id, range) in ranges {
            if range.is_empty() {
                continue;
            }
            let Some(block) = self.document.find_block(*block_id) else {
                continue;
            };
            let Some(inline) = block.kind.inline_content() else {
                continue;
            };
            let base_style = block.style.resolved_base_text(
                &self.document.stylesheet,
                &self.document.config.default_style,
            );
            for span in &inline.spans {
                if span.range.end <= range.start || span.range.start >= range.end {
                    continue;
                }
                saw_any_content = true;
                if !span.style.is_mark_active(mark, &base_style) {
                    return false;
                }
            }
        }
        saw_any_content
    }

    pub(super) fn adjacent_list_id_for(
        &self,
        block_id: BlockId,
        target_kind: ListKind,
    ) -> Option<crate::model::block::ListId> {
        let (target, index) = self.document.locate_block(block_id)?;
        let siblings = self.document.container_blocks(target)?;
        if index > 0
            && let Some(prev) = siblings.get(index - 1)
            && let Some(item) = prev.kind.list_item_data()
            && item.kind == target_kind
        {
            return Some(item.list_id);
        }
        if let Some(next) = siblings.get(index + 1)
            && let Some(item) = next.kind.list_item_data()
            && item.kind == target_kind
        {
            return Some(item.list_id);
        }
        None
    }

    pub(super) fn execute_clear_formatting(&mut self, cx: &mut Context<Self>) -> CommandOutcome {
        self.ime_preedit = None;
        self.history.break_coalescing();
        let Some((anchor, focus, stored_marks)) = self.active_text_selection() else {
            return CommandOutcome::NoOp;
        };

        if anchor == focus {
            let Some(block_id) = focus.leaf_block_id() else {
                return CommandOutcome::NoOp;
            };
            let Some(inline) = self
                .document
                .find_block(block_id)
                .and_then(|block| block.kind.inline_content())
            else {
                return CommandOutcome::NoOp;
            };
            let current = stored_marks.unwrap_or_else(|| inline.style_at_caret(focus.offset));
            let cleared = current.cleared_formatting();
            self.set_collapsed_stored_marks(cleared, cx);
            return CommandOutcome::Executed;
        }

        let covered = self.covered_leaf_ranges(&anchor, &focus);
        let mut steps = Vec::new();
        for (block_id, range) in covered {
            if range.is_empty() {
                continue;
            }
            let Some(inline) = self
                .document
                .find_block(block_id)
                .and_then(|block| block.kind.inline_content())
            else {
                continue;
            };
            let mapped = inline.mapped_spans_in_range(range, |style| {
                *style = style.cleared_formatting();
            });
            if !mapped.is_empty() {
                steps.push(Step::RestoreSpans {
                    block_id,
                    spans: mapped,
                });
            }
        }
        if steps.is_empty() {
            return CommandOutcome::NoOp;
        }
        let selection_snapshot = self.selection.clone();
        let transaction =
            Transaction::new(steps).with_selections(selection_snapshot.clone(), selection_snapshot);
        self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
        CommandOutcome::Executed
    }

    pub(super) fn execute_adjust_font_size(
        &mut self,
        delta_pt: f32,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        if delta_pt.abs() < 0.01 {
            return CommandOutcome::NoOp;
        }
        self.ime_preedit = None;
        self.history.break_coalescing();
        let Some((anchor, focus, stored_marks)) = self.active_text_selection() else {
            return CommandOutcome::NoOp;
        };

        if anchor == focus {
            let Some(block_id) = focus.leaf_block_id() else {
                return CommandOutcome::NoOp;
            };
            let Some(block) = self.document.find_block(block_id) else {
                return CommandOutcome::NoOp;
            };
            let Some(inline) = block.kind.inline_content() else {
                return CommandOutcome::NoOp;
            };
            let base_style = block.style.resolved_base_text(
                &self.document.stylesheet,
                &self.document.config.default_style,
            );
            let mut next_marks =
                stored_marks.unwrap_or_else(|| inline.style_at_caret(focus.offset));
            let current_pt = next_marks.font_size_pt.unwrap_or(base_style.font_size_pt);
            let next_pt = (current_pt + delta_pt).clamp(6.0, 96.0);
            if (next_pt - current_pt).abs() < 0.01 {
                return CommandOutcome::NoOp;
            }
            next_marks.font_size_pt = Some(next_pt);
            self.set_collapsed_stored_marks(next_marks, cx);
            return CommandOutcome::Executed;
        }

        let covered = self.covered_leaf_ranges(&anchor, &focus);
        let mut steps = Vec::new();
        for (block_id, range) in covered {
            if range.is_empty() {
                continue;
            }
            let Some(block) = self.document.find_block(block_id) else {
                continue;
            };
            let Some(inline) = block.kind.inline_content() else {
                continue;
            };
            let base_style = block.style.resolved_base_text(
                &self.document.stylesheet,
                &self.document.config.default_style,
            );
            let mapped = inline.mapped_spans_in_range(range, |style| {
                let current_pt = style.font_size_pt.unwrap_or(base_style.font_size_pt);
                style.font_size_pt = Some((current_pt + delta_pt).clamp(6.0, 96.0));
            });
            if !mapped.is_empty() {
                steps.push(Step::RestoreSpans {
                    block_id,
                    spans: mapped,
                });
            }
        }
        if steps.is_empty() {
            return CommandOutcome::NoOp;
        }
        let selection_snapshot = self.selection.clone();
        let transaction =
            Transaction::new(steps).with_selections(selection_snapshot.clone(), selection_snapshot);
        self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
        CommandOutcome::Executed
    }

    pub(super) fn execute_update_named_style(
        &mut self,
        style_id: StyleId,
        style: NamedStyle,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        self.ime_preedit = None;
        self.history.break_coalescing();
        if self.document.stylesheet.get(style_id) == Some(&style) {
            return CommandOutcome::NoOp;
        }
        let selection_snapshot = self.selection.clone();
        let transaction = Transaction::new(vec![Step::UpdateNamedStyle {
            style_id,
            style: Some(style),
        }])
        .with_selections(selection_snapshot.clone(), selection_snapshot);
        self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
        CommandOutcome::Executed
    }
}
