use super::*;

impl RichDocumentView {
    pub(super) fn execute_move_caret(
        &mut self,
        direction: MoveDirection,
        unit: MoveUnit,
        extend_selection: bool,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        self.ime_preedit = None;
        self.history.break_coalescing();

        let (anchor, focus, affinity, goal_x) = match self.selection.clone() {
            Some(DocumentSelection::Text {
                anchor,
                focus,
                affinity,
                goal_x,
                ..
            }) => (anchor, focus, affinity, goal_x),
            Some(DocumentSelection::TableCells {
                table_id,
                anchor_cell,
                ..
            }) => {
                let Some(pos) = self.first_pos_in_table_cell(table_id, anchor_cell) else {
                    return CommandOutcome::NoOp;
                };
                (pos.clone(), pos, Affinity::Downstream, None)
            }
            None => {
                if unit == MoveUnit::Paragraph {
                    let target = match direction {
                        MoveDirection::Backward | MoveDirection::Up => {
                            crate::model::navigation::NavigationTarget::PreviousParagraph
                        }
                        MoveDirection::Forward | MoveDirection::Down => {
                            crate::model::navigation::NavigationTarget::NextParagraph
                        }
                    };
                    let Some(position) =
                        crate::model::navigation::navigate_target(&self.document, &target, None)
                    else {
                        return CommandOutcome::NoOp;
                    };
                    self.pending_reveal = Some(position.clone());
                    let next_selection = DocumentSelection::caret(position, Affinity::Downstream);
                    self.update_selection(Some(next_selection), cx);
                    self.reset_caret_blink(cx);
                    self.ensure_caret_visible();
                    return CommandOutcome::Executed;
                }
                let visible_leaves = self.flow.visible_leaf_blocks(&self.document);
                let fallback_leaf = match direction {
                    MoveDirection::Backward | MoveDirection::Up => visible_leaves.last(),
                    MoveDirection::Forward | MoveDirection::Down => visible_leaves.first(),
                };
                let Some(leaf) = fallback_leaf else {
                    return CommandOutcome::NoOp;
                };
                let offset = match direction {
                    MoveDirection::Backward | MoveDirection::Up => {
                        leaf.kind.inline_content().map(|c| c.len()).unwrap_or(0)
                    }
                    MoveDirection::Forward | MoveDirection::Down => 0,
                };
                let Some(pos) = self.document.doc_pos_for_block(leaf.id, offset) else {
                    return CommandOutcome::NoOp;
                };
                let next_selection = DocumentSelection::caret(pos, Affinity::Downstream);
                self.update_selection(Some(next_selection), cx);
                self.reset_caret_blink(cx);
                self.ensure_caret_visible();
                return CommandOutcome::Executed;
            }
        };

        // Collapsing a non-empty selection with Left/Right jumps to the selection edge.
        if !extend_selection
            && anchor != focus
            && unit == MoveUnit::Grapheme
            && matches!(direction, MoveDirection::Backward | MoveDirection::Forward)
        {
            let (start_pos, end_pos) = self.ordered_positions(&anchor, &focus);
            let collapsed = if direction == MoveDirection::Backward {
                start_pos
            } else {
                end_pos
            };
            let next_selection = DocumentSelection::caret(collapsed, Affinity::Downstream);
            self.update_selection(Some(next_selection), cx);
            self.reset_caret_blink(cx);
            self.ensure_caret_visible();
            return CommandOutcome::Executed;
        }

        let viewport_width: f32 = self.last_viewport_bounds.size.width.into();
        let mut next_goal_x = None;
        let (next_focus, next_affinity) = match unit {
            MoveUnit::DocumentBoundary => {
                let visible_leaves = self.flow.visible_leaf_blocks(&self.document);
                let target_leaf = match direction {
                    MoveDirection::Backward | MoveDirection::Up => visible_leaves.first(),
                    MoveDirection::Forward | MoveDirection::Down => visible_leaves.last(),
                };
                let Some(leaf) = target_leaf else {
                    return CommandOutcome::NoOp;
                };
                let offset = match direction {
                    MoveDirection::Backward | MoveDirection::Up => 0,
                    MoveDirection::Forward | MoveDirection::Down => {
                        leaf.kind.inline_content().map(|c| c.len()).unwrap_or(0)
                    }
                };
                let Some(pos) = self.document.doc_pos_for_block(leaf.id, offset) else {
                    return CommandOutcome::NoOp;
                };
                (pos, Affinity::Downstream)
            }
            MoveUnit::LineBoundary => {
                let to_end = matches!(direction, MoveDirection::Forward | MoveDirection::Down);
                let (offset, line_affinity) = self
                    .flow
                    .cached_line_boundary(&focus, affinity, to_end)
                    .unwrap_or_else(|| {
                        let fallback = if to_end {
                            focus
                                .leaf_block_id()
                                .and_then(|id| self.document.find_block(id))
                                .and_then(|block| block.kind.inline_content())
                                .map(|inline| inline.len())
                                .unwrap_or(0)
                        } else {
                            0
                        };
                        (fallback, Affinity::Downstream)
                    });
                let mut pos = focus.clone();
                pos.offset = offset;
                (pos, line_affinity)
            }
            MoveUnit::Line => {
                let delta = match direction {
                    MoveDirection::Up | MoveDirection::Backward => -1,
                    MoveDirection::Down | MoveDirection::Forward => 1,
                };
                if let Some((pos, vertical_affinity, preserved_goal_x)) =
                    self.flow.cached_vertical_move(
                        &focus,
                        affinity,
                        goal_x,
                        delta,
                        &self.document,
                        viewport_width.max(200.0),
                        self.zoom,
                    )
                {
                    next_goal_x = Some(preserved_goal_x);
                    (pos, vertical_affinity)
                } else {
                    return CommandOutcome::NoOp;
                }
            }
            MoveUnit::Grapheme => {
                let Some(pos) = self.step_horizontal(&focus, direction, false) else {
                    return CommandOutcome::NoOp;
                };
                (pos, Affinity::Downstream)
            }
            MoveUnit::Word => {
                let Some(pos) = self.step_horizontal(&focus, direction, true) else {
                    return CommandOutcome::NoOp;
                };
                (pos, Affinity::Downstream)
            }
            MoveUnit::Paragraph => {
                let target = match direction {
                    MoveDirection::Backward | MoveDirection::Up => {
                        crate::model::navigation::NavigationTarget::PreviousParagraph
                    }
                    MoveDirection::Forward | MoveDirection::Down => {
                        crate::model::navigation::NavigationTarget::NextParagraph
                    }
                };
                let Some(position) = crate::model::navigation::navigate_target(
                    &self.document,
                    &target,
                    Some(&focus),
                ) else {
                    return CommandOutcome::NoOp;
                };
                self.pending_reveal = Some(position.clone());
                (position, Affinity::Downstream)
            }
        };

        let next_selection = if extend_selection {
            DocumentSelection::Text {
                anchor,
                focus: next_focus,
                affinity: next_affinity,
                goal_x: next_goal_x,
                stored_marks: None,
            }
        } else {
            DocumentSelection::Text {
                anchor: next_focus.clone(),
                focus: next_focus,
                affinity: next_affinity,
                goal_x: next_goal_x,
                stored_marks: None,
            }
        };

        if self.update_selection(Some(next_selection), cx) {
            self.reset_caret_blink(cx);
            self.ensure_caret_visible();
            CommandOutcome::Executed
        } else {
            CommandOutcome::NoOp
        }
    }

    pub(in super::super) fn execute_insert_text_inner(
        &mut self,
        raw_text: &str,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        self.execute_replace_text(None, raw_text, cx)
    }

    pub(super) fn execute_replace_text(
        &mut self,
        range: Option<&Range<DocPos>>,
        raw_text: &str,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some((anchor, focus, stored_marks)) = self.replacement_selection(range) else {
            return CommandOutcome::NoOp;
        };
        let selection_before = self.selection.clone();
        let was_collapsed = range.is_none() && anchor == focus;

        let Some((mut steps, caret_pos)) = self.document.delete_selection_steps(&anchor, &focus)
        else {
            return CommandOutcome::NoOp;
        };
        let Some(block_id) = caret_pos.leaf_block_id() else {
            return CommandOutcome::NoOp;
        };
        let normalized = if raw_text.contains('\r') {
            std::borrow::Cow::Owned(raw_text.replace("\r\n", "\n").replace('\r', "\n"))
        } else {
            std::borrow::Cow::Borrowed(raw_text)
        };

        if normalized.is_empty() {
            if steps.is_empty() {
                return CommandOutcome::NoOp;
            }
            let transaction = Transaction::new(steps).with_selections(
                selection_before,
                Some(DocumentSelection::caret(caret_pos, Affinity::Downstream)),
            );
            self.ime_preedit = None;
            return self.commit_atomic(transaction, cx);
        }

        self.ime_preedit = None;
        let is_code_block = self
            .document
            .find_block(block_id)
            .is_some_and(|block| block.kind.code_block_data().is_some());

        // Fixed text slots keep pasted line breaks within the child.
        if normalized.contains('\n') && !is_code_block && !self.document.is_editable_slot(block_id)
        {
            return self.execute_insert_multiline_text(
                &normalized,
                steps,
                caret_pos,
                stored_marks,
                selection_before,
                cx,
            );
        }

        let inserted_len = normalized.len();
        let is_single_typing_burst =
            was_collapsed && normalized.graphemes(true).count() == 1 && normalized != "\n";
        let ends_word = normalized.chars().all(char::is_whitespace);

        steps.push(Step::InsertText {
            block_id,
            offset: caret_pos.offset,
            text: normalized.into_owned(),
            style: stored_marks,
        });

        let mut next_pos = caret_pos;
        next_pos.offset += inserted_len;
        let transaction = Transaction::new(steps).with_selections(
            selection_before,
            Some(DocumentSelection::caret(next_pos, Affinity::Downstream)),
        );

        let group = if is_single_typing_burst {
            HistoryMergeGroup::Typing { block_id }
        } else {
            HistoryMergeGroup::Atomic
        };
        self.apply_transaction_grouped(transaction, Some(group), cx);
        if ends_word {
            self.history.break_coalescing();
        }
        CommandOutcome::Executed
    }

    pub(super) fn replacement_selection(
        &self,
        range: Option<&Range<DocPos>>,
    ) -> Option<(DocPos, DocPos, Option<InlineStyle>)> {
        match range {
            None => self.active_text_selection(),
            Some(range) => {
                let resolve = |position: &DocPos| {
                    let block_id = position.leaf_block_id()?;
                    let content = self.document.find_block(block_id)?.kind.inline_content()?;
                    content
                        .text
                        .is_char_boundary(position.offset)
                        .then_some(())?;
                    self.document.doc_pos_for_block(block_id, position.offset)
                };
                let start = resolve(&range.start)?;
                let end = resolve(&range.end)?;
                let marks = self.active_text_selection().and_then(|(_, _, marks)| marks);
                Some((start, end, marks))
            }
        }
    }

    pub(super) fn execute_insert_multiline_text(
        &mut self,
        normalized: &str,
        mut steps: Vec<Step>,
        mut caret_pos: DocPos,
        stored_marks: Option<crate::model::style::InlineStyle>,
        selection_before: Option<DocumentSelection>,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(first_block_id) = caret_pos.leaf_block_id() else {
            return CommandOutcome::NoOp;
        };
        let Some((target, start_index)) = self.document.locate_block(first_block_id) else {
            return CommandOutcome::NoOp;
        };
        let Some(first_inline) = self
            .document
            .find_block(first_block_id)
            .and_then(|block| block.kind.inline_content())
        else {
            return CommandOutcome::NoOp;
        };
        let split_offset = caret_pos.offset.min(first_inline.len());
        let trailing = steps
            .iter()
            .rev()
            .find_map(|step| match step {
                Step::InsertContent {
                    block_id,
                    offset,
                    content,
                } if *block_id == first_block_id && *offset == split_offset => {
                    Some(content.clone())
                }
                Step::DeleteRange { block_id, range }
                    if *block_id == first_block_id && range.start == split_offset =>
                {
                    Some(first_inline.slice(range.end..first_inline.len()))
                }
                _ => None,
            })
            .unwrap_or_else(|| first_inline.slice(split_offset..first_inline.len()));
        if !trailing.is_empty() {
            steps.push(Step::DeleteRange {
                block_id: first_block_id,
                range: split_offset..split_offset + trailing.len(),
            });
        }
        let mut lines = normalized.split('\n').enumerate().peekable();
        let Some((_, first_line)) = lines.next() else {
            return CommandOutcome::NoOp;
        };
        if !first_line.is_empty() {
            steps.push(Step::InsertText {
                block_id: first_block_id,
                offset: split_offset,
                text: first_line.to_owned(),
                style: stored_marks.clone(),
            });
        }

        let Some(PathSegment::Block(last_block_id)) = caret_pos.path.last_mut() else {
            return CommandOutcome::NoOp;
        };
        caret_pos.offset = split_offset + first_line.len();
        while let Some((line_offset, line_text)) = lines.next() {
            let new_id = self.document.alloc_block_id();
            let mut content = InlineContent::empty();
            if !line_text.is_empty() {
                content.push_text(line_text, stored_marks.clone().unwrap_or_default());
            }
            let caret_in_line = content.len();
            if lines.peek().is_none() && !trailing.is_empty() {
                content.insert_content(caret_in_line, &trailing);
            }
            let new_block = crate::model::block::BlockNode::new(
                new_id,
                BlockKind::paragraph(content),
                BlockStyle::default(),
            );
            steps.push(Step::InsertBlockIn {
                target,
                index: start_index + line_offset,
                block: new_block,
            });
            *last_block_id = new_id;
            caret_pos.offset = caret_in_line;
        }

        let transaction = Transaction::new(steps).with_selections(
            selection_before,
            Some(DocumentSelection::caret(caret_pos, Affinity::Downstream)),
        );
        self.commit_atomic(transaction, cx)
    }
}
