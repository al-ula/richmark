use super::*;

impl RichDocumentView {
    pub(super) fn execute_outdent(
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
            let (next_kind, next_style) = if item.indent_level > 0 {
                let next_level = item.indent_level - 1;
                let mut style = block.style.clone();
                style.indent_start_pt = 24.0 * (next_level as f32 + 1.0);
                (
                    BlockKind::list_item(
                        item.list_id,
                        item.kind,
                        next_level,
                        item.checked,
                        content,
                    ),
                    style,
                )
            } else {
                (BlockKind::paragraph(content), BlockStyle::default())
            };
            let Some(transaction) = self.document.build_convert_block_transaction(
                block_id,
                next_kind,
                next_style,
                selection_before.clone(),
                selection_before,
            ) else {
                return CommandOutcome::NoOp;
            };
            self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
            return CommandOutcome::Executed;
        }
        if block.kind.code_block_data().is_some()
            && let Some(content) = block.kind.inline_content()
        {
            let offset = focus.offset.min(content.len());
            let line_start = content.text[..offset]
                .rfind('\n')
                .map(|index| index + 1)
                .unwrap_or(0);
            let line_slice = content.text.get(line_start..).unwrap_or("");
            let remove_len = if line_slice.starts_with('\t') {
                1
            } else {
                line_slice
                    .bytes()
                    .take(4)
                    .take_while(|&byte| byte == b' ')
                    .count()
            };
            if remove_len == 0 {
                return CommandOutcome::NoOp;
            }
            let mut next_pos = focus;
            next_pos.offset = offset.saturating_sub(remove_len).max(line_start);
            let transaction = Transaction::new(vec![Step::DeleteRange {
                block_id,
                range: line_start..(line_start + remove_len),
            }])
            .with_selections(
                selection_before,
                Some(DocumentSelection::caret(next_pos, Affinity::Downstream)),
            );
            self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
            return CommandOutcome::Executed;
        }
        if block.kind.inline_content().is_some() {
            if source == CommandSource::User && !self.policy.can_apply_rich_styles() {
                return CommandOutcome::RejectedByPolicy;
            }
            if block.style.indent_start_pt <= 0.0 {
                return CommandOutcome::NoOp;
            }
            let mut next_style = block.style;
            next_style.indent_start_pt = (next_style.indent_start_pt - 24.0).max(0.0);
            let transaction = Transaction::new(vec![Step::SetBlockStyle {
                block_id,
                style: next_style,
            }])
            .with_selections(selection_before.clone(), selection_before);
            self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
            return CommandOutcome::Executed;
        }
        CommandOutcome::NoOp
    }

    pub(super) fn execute_insert_inline_object(
        &mut self,
        range: Option<&Range<DocPos>>,
        object: InlineObject,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        self.ime_preedit = None;
        self.history.break_coalescing();
        let Some((anchor, focus, stored_marks)) = self.replacement_selection(range) else {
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
        let style = stored_marks.unwrap_or_else(|| {
            self.document
                .find_block(block_id)
                .and_then(|block| block.kind.inline_content())
                .map(|inline| inline.style_at_caret(caret_pos.offset))
                .unwrap_or_default()
        });
        let mut content = InlineContent::empty();
        content.push_object(object, style);
        steps.push(Step::InsertContent {
            block_id,
            offset: caret_pos.offset,
            content,
        });
        let mut next_pos = caret_pos;
        next_pos.offset += OBJECT_REPLACEMENT_UTF8_LEN;
        let transaction = Transaction::new(steps).with_selections(
            selection_before,
            Some(DocumentSelection::caret(next_pos, Affinity::Downstream)),
        );
        self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
        CommandOutcome::Executed
    }

    pub(super) fn execute_toggle_mark(
        &mut self,
        mark: MarkKind,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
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
            let enabled = !next_marks.is_mark_active(mark, &base_style);
            next_marks.set_mark(mark, enabled, &base_style);
            self.set_collapsed_stored_marks(next_marks, cx);
            return CommandOutcome::Executed;
        }

        let covered = self.covered_leaf_ranges(&anchor, &focus);
        if covered.is_empty() {
            return CommandOutcome::NoOp;
        }
        let target_enabled = !self.all_ranges_have_mark(&covered, mark);
        let mut steps = Vec::with_capacity(covered.len());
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
                style.set_mark(mark, target_enabled, &base_style);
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

    pub(super) fn execute_set_inline_style(
        &mut self,
        overlay: &InlineStyle,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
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
            let next_marks = current.merge(overlay);
            self.set_collapsed_stored_marks(next_marks, cx);
            return CommandOutcome::Executed;
        }

        let covered = self.covered_leaf_ranges(&anchor, &focus);
        let mut steps = Vec::new();
        for (block_id, range) in covered {
            if !range.is_empty() {
                steps.push(Step::ApplyInlineStyle {
                    block_id,
                    range,
                    style: overlay.clone(),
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

    pub(super) fn execute_set_link(
        &mut self,
        target: Option<LinkTarget>,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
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
            let mut next_marks =
                stored_marks.unwrap_or_else(|| inline.style_at_caret(focus.offset));
            next_marks.link = target;
            self.set_collapsed_stored_marks(next_marks, cx);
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
                style.link = target.clone();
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

    pub(super) fn execute_set_block_style(
        &mut self,
        style: &BlockStyle,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        self.ime_preedit = None;
        self.history.break_coalescing();
        let block_ids = self.selected_leaf_block_ids();
        if block_ids.is_empty() {
            return CommandOutcome::NoOp;
        }
        let mut steps = Vec::with_capacity(block_ids.len());
        for block_id in block_ids {
            if self
                .document
                .find_block(block_id)
                .is_some_and(|block| &block.style != style)
            {
                steps.push(Step::SetBlockStyle {
                    block_id,
                    style: style.clone(),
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

    pub(super) fn execute_set_text_align(
        &mut self,
        align: TextAlign,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        self.ime_preedit = None;
        self.history.break_coalescing();
        let block_ids = self.selected_leaf_block_ids();
        if block_ids.is_empty() {
            return CommandOutcome::NoOp;
        }
        let mut steps = Vec::new();
        for block_id in block_ids {
            if let Some(block) = self.document.find_block(block_id)
                && block.style.align != Some(align)
            {
                let mut next_style = block.style.clone();
                next_style.align = Some(align);
                steps.push(Step::SetBlockStyle {
                    block_id,
                    style: next_style,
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

    pub(super) fn execute_set_heading(
        &mut self,
        target_level: Option<u8>,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        self.ime_preedit = None;
        self.history.break_coalescing();
        let steps = self.heading_steps(target_level, self.selected_leaf_block_ids());
        if steps.is_empty() {
            return CommandOutcome::NoOp;
        }
        let selection_before = self.selection.clone();
        let selection_after = selection_before.clone().map(|mut selection| {
            if let DocumentSelection::Text {
                stored_marks: Some(marks),
                ..
            } = &mut selection
            {
                marks.font_size_pt = None;
            }
            selection
        });
        self.commit_atomic(
            Transaction::new(steps).with_selections(selection_before, selection_after),
            cx,
        )
    }

    pub(super) fn heading_steps(
        &self,
        target_level: Option<u8>,
        block_ids: Vec<BlockId>,
    ) -> Vec<Step> {
        let clamped_level = target_level.map(|level| level.clamp(1, 6));
        let mut steps = Vec::new();

        for block_id in block_ids {
            let Some(block) = self.document.find_block(block_id) else {
                continue;
            };
            let align = block.style.align;
            if block.kind.code_block_data().is_some() {
                continue;
            }
            let Some(mut content) = block.kind.inline_content().cloned() else {
                continue;
            };
            let has_inline_size = content
                .spans
                .iter()
                .any(|span| span.style.font_size_pt.is_some());

            let already_matches = match clamped_level {
                Some(target) => {
                    block.kind.heading_data().is_some_and(|h| h.level == target)
                        && block.style.named_style == Some(StyleId::heading(target))
                        && !has_inline_size
                }
                None => {
                    block.kind.is_paragraph()
                        && block.style.named_style == Some(StyleId::NORMAL)
                        && !has_inline_size
                }
            };
            if already_matches {
                continue;
            }

            // Clear explicit inline font-size overrides so the block adopts the target style size.
            if has_inline_size {
                for span in &mut content.spans {
                    span.style.font_size_pt = None;
                }
                content.normalize();
            }

            let (next_kind, next_style) = match clamped_level {
                Some(level) => {
                    let mut style = BlockStyle::named(StyleId::heading(level));
                    style.align = align;
                    (
                        BlockKind::heading(
                            level,
                            block
                                .kind
                                .heading_data()
                                .is_some_and(|heading| heading.collapsed),
                            content,
                        ),
                        style,
                    )
                }
                None => (
                    BlockKind::paragraph(content),
                    BlockStyle {
                        align,
                        ..BlockStyle::default()
                    },
                ),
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
}
