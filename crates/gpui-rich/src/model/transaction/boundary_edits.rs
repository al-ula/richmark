use super::*;

impl Document {
    /// Plans Backspace at offset 0 of `pos`, distinguishing destructive edits from safe
    /// non-destructive caret entry into preceding tables, containers, or code blocks.
    pub fn plan_backward_boundary_delete(
        &self,
        pos: &DocPos,
        selection_before: Option<DocumentSelection>,
    ) -> Option<BoundaryDeleteOutcome> {
        let leaf_id = pos.leaf_block_id()?;
        let (target, block_index) = self.locate_block(leaf_id)?;
        let block = self.find_block(leaf_id)?;
        if self.is_slotted_target(target) {
            return None;
        }

        // Backspace at offset 0 of a list item or heading converts/outdents before merging upward.
        if let Some(item) = block.kind.list_item_data()
            && let Some(content) = block.kind.inline_content()
        {
            let (new_kind, new_style) = if item.indent_level > 0 {
                let next_level = item.indent_level - 1;
                let mut next_style = block.style.clone();
                next_style.indent_start_pt = 24.0 * (next_level as f32 + 1.0);
                (
                    BlockKind::list_item(
                        item.list_id,
                        item.kind,
                        next_level,
                        item.checked,
                        content.clone(),
                    ),
                    next_style,
                )
            } else {
                (BlockKind::paragraph(content.clone()), BlockStyle::default())
            };
            return self
                .build_convert_block_transaction(
                    leaf_id,
                    new_kind,
                    new_style,
                    selection_before,
                    Some(DocumentSelection::caret(pos.clone(), Affinity::Downstream)),
                )
                .map(|transaction| BoundaryDeleteOutcome::Edit(Box::new(transaction)));
        }
        if block.kind.heading_data().is_some()
            && let Some(content) = block.kind.inline_content()
        {
            return self
                .build_convert_block_transaction(
                    leaf_id,
                    BlockKind::paragraph(content.clone()),
                    BlockStyle::default(),
                    selection_before,
                    Some(DocumentSelection::caret(pos.clone(), Affinity::Downstream)),
                )
                .map(|transaction| BoundaryDeleteOutcome::Edit(Box::new(transaction)));
        }
        if block.kind.code_block_data().is_some()
            && let Some(content) = block.kind.inline_content()
        {
            if content.is_empty() {
                return self
                    .build_convert_block_transaction(
                        leaf_id,
                        BlockKind::paragraph(InlineContent::empty()),
                        BlockStyle::default(),
                        selection_before,
                        Some(DocumentSelection::caret(pos.clone(), Affinity::Downstream)),
                    )
                    .map(|transaction| BoundaryDeleteOutcome::Edit(Box::new(transaction)));
            }
            return None;
        }

        if block_index == 0 {
            if let ContainerTarget::Container(container_id) = target
                && let Some(container_block) = self.find_block(container_id)
                && !crate::model::anchors::is_footnote_body(container_block)
                && let Some(siblings) = self.container_blocks(target)
                && let Some((parent_target, container_index)) = self.locate_block(container_id)
            {
                let lifted_block = block.clone();
                let mut steps = Vec::new();
                if siblings.len() == 1 {
                    steps.push(Step::RemoveBlockIn {
                        target: parent_target,
                        index: container_index,
                    });
                } else {
                    steps.push(Step::RemoveBlockIn { target, index: 0 });
                }
                steps.push(Step::InsertBlockIn {
                    target: parent_target,
                    index: container_index,
                    block: lifted_block,
                });
                let next_pos = self.doc_pos_for_container_child(parent_target, leaf_id, 0)?;
                return Some(BoundaryDeleteOutcome::Edit(Box::new(
                    Transaction::new(steps).with_selections(
                        selection_before,
                        Some(DocumentSelection::caret(next_pos, Affinity::Downstream)),
                    ),
                )));
            }
            return None;
        }

        if target == ContainerTarget::Root && block_index >= self.content_end_index() {
            return None;
        }

        let siblings = self.container_blocks(target)?;
        let prev_block = siblings.get(block_index - 1)?;
        match &prev_block.kind {
            BlockKind::Leaf { .. } => {
                let steps = vec![Step::RemoveBlockIn {
                    target,
                    index: block_index - 1,
                }];
                return Some(BoundaryDeleteOutcome::Edit(Box::new(
                    Transaction::new(steps).with_selections(
                        selection_before,
                        Some(DocumentSelection::caret(pos.clone(), Affinity::Downstream)),
                    ),
                )));
            }
            BlockKind::Grid { .. } => {
                let target_pos = self.last_text_pos_in_node(prev_block)?;
                return Some(BoundaryDeleteOutcome::MoveSelection(Box::new(
                    DocumentSelection::caret(target_pos, Affinity::Downstream),
                )));
            }
            BlockKind::Container { .. } => {
                if let Some(target_pos) = self.last_text_pos_in_node(prev_block) {
                    return Some(BoundaryDeleteOutcome::MoveSelection(Box::new(
                        DocumentSelection::caret(target_pos, Affinity::Downstream),
                    )));
                }
                let steps = vec![Step::RemoveBlockIn {
                    target,
                    index: block_index - 1,
                }];
                return Some(BoundaryDeleteOutcome::Edit(Box::new(
                    Transaction::new(steps).with_selections(
                        selection_before,
                        Some(DocumentSelection::caret(pos.clone(), Affinity::Downstream)),
                    ),
                )));
            }
            BlockKind::Text { .. } if prev_block.kind.code_block_data().is_some() => {
                let prev_inline = prev_block.kind.inline_content()?;
                if prev_inline.is_empty() {
                    let steps = vec![Step::RemoveBlockIn {
                        target,
                        index: block_index - 1,
                    }];
                    return Some(BoundaryDeleteOutcome::Edit(Box::new(
                        Transaction::new(steps).with_selections(
                            selection_before,
                            Some(DocumentSelection::caret(pos.clone(), Affinity::Downstream)),
                        ),
                    )));
                }
                let target_pos = self.doc_pos_for_block(prev_block.id, prev_inline.len())?;
                return Some(BoundaryDeleteOutcome::MoveSelection(Box::new(
                    DocumentSelection::caret(target_pos, Affinity::Downstream),
                )));
            }
            BlockKind::Text { .. } => {}
        }

        let prev_inline = prev_block.kind.inline_content()?;
        let current_inline = block.kind.inline_content()?;
        let join_offset = prev_inline.len();

        let mut steps = Vec::new();
        if !current_inline.is_empty() {
            steps.push(Step::InsertContent {
                block_id: prev_block.id,
                offset: join_offset,
                content: current_inline.clone(),
            });
        }
        if self.anchors.bookmarks().next().is_some() {
            steps.push(Step::MapMergeAnchors {
                block_id: prev_block.id,
                offset: join_offset,
                source_block_id: leaf_id,
                source_offset: 0,
            });
        }
        steps.push(Step::RemoveBlockIn {
            target,
            index: block_index,
        });

        let next_pos = self.doc_pos_for_block(prev_block.id, join_offset)?;
        Some(BoundaryDeleteOutcome::Edit(Box::new(
            Transaction::new(steps).with_selections(
                selection_before,
                Some(DocumentSelection::caret(next_pos, Affinity::Downstream)),
            ),
        )))
    }

    /// Builds a container-aware transaction merging the block at `pos` into its preceding sibling
    /// (used for Backspace at offset 0).
    pub fn build_merge_with_previous_transaction(
        &self,
        pos: &DocPos,
        selection_before: Option<DocumentSelection>,
    ) -> Option<Transaction> {
        match self.plan_backward_boundary_delete(pos, selection_before)? {
            BoundaryDeleteOutcome::Edit(transaction) => Some(*transaction),
            BoundaryDeleteOutcome::MoveSelection(_) => None,
        }
    }

    /// Plans forward Delete at the end of `pos`, distinguishing destructive edits from safe
    /// non-destructive caret entry into following tables, containers, or code blocks.
    pub fn plan_forward_boundary_delete(
        &self,
        pos: &DocPos,
        selection_before: Option<DocumentSelection>,
    ) -> Option<BoundaryDeleteOutcome> {
        let leaf_id = pos.leaf_block_id()?;
        let (target, block_index) = self.locate_block(leaf_id)?;
        if self.is_slotted_target(target) {
            return None;
        }
        let siblings = self.container_blocks(target)?;
        let current_block = siblings.get(block_index)?;
        if current_block.kind.code_block_data().is_some() {
            return None;
        }
        if target == ContainerTarget::Root && block_index + 1 >= self.content_end_index() {
            return None;
        }
        let next_block = siblings.get(block_index + 1)?;
        match &next_block.kind {
            BlockKind::Leaf { .. } => {
                let steps = vec![Step::RemoveBlockIn {
                    target,
                    index: block_index + 1,
                }];
                return Some(BoundaryDeleteOutcome::Edit(Box::new(
                    Transaction::new(steps).with_selections(
                        selection_before,
                        Some(DocumentSelection::caret(pos.clone(), Affinity::Downstream)),
                    ),
                )));
            }
            BlockKind::Grid { .. } => {
                let target_pos = self.first_text_pos_in_node(next_block)?;
                return Some(BoundaryDeleteOutcome::MoveSelection(Box::new(
                    DocumentSelection::caret(target_pos, Affinity::Downstream),
                )));
            }
            BlockKind::Container { .. } => {
                if let Some(target_pos) = self.first_text_pos_in_node(next_block) {
                    return Some(BoundaryDeleteOutcome::MoveSelection(Box::new(
                        DocumentSelection::caret(target_pos, Affinity::Downstream),
                    )));
                }
                let steps = vec![Step::RemoveBlockIn {
                    target,
                    index: block_index + 1,
                }];
                return Some(BoundaryDeleteOutcome::Edit(Box::new(
                    Transaction::new(steps).with_selections(
                        selection_before,
                        Some(DocumentSelection::caret(pos.clone(), Affinity::Downstream)),
                    ),
                )));
            }
            BlockKind::Text { .. } if next_block.kind.code_block_data().is_some() => {
                let next_inline = next_block.kind.inline_content()?;
                if next_inline.is_empty() {
                    let steps = vec![Step::RemoveBlockIn {
                        target,
                        index: block_index + 1,
                    }];
                    return Some(BoundaryDeleteOutcome::Edit(Box::new(
                        Transaction::new(steps).with_selections(
                            selection_before,
                            Some(DocumentSelection::caret(pos.clone(), Affinity::Downstream)),
                        ),
                    )));
                }
                let target_pos = self.doc_pos_for_block(next_block.id, 0)?;
                return Some(BoundaryDeleteOutcome::MoveSelection(Box::new(
                    DocumentSelection::caret(target_pos, Affinity::Downstream),
                )));
            }
            BlockKind::Text { .. } => {}
        }

        let current_inline = current_block.kind.inline_content()?;
        let next_inline = next_block.kind.inline_content()?;
        let join_offset = current_inline.len();

        let mut steps = Vec::new();
        if !next_inline.is_empty() {
            steps.push(Step::InsertContent {
                block_id: leaf_id,
                offset: join_offset,
                content: next_inline.clone(),
            });
        }
        if self.anchors.bookmarks().next().is_some() {
            steps.push(Step::MapMergeAnchors {
                block_id: leaf_id,
                offset: join_offset,
                source_block_id: next_block.id,
                source_offset: 0,
            });
        }
        steps.push(Step::RemoveBlockIn {
            target,
            index: block_index + 1,
        });

        Some(BoundaryDeleteOutcome::Edit(Box::new(
            Transaction::new(steps).with_selections(
                selection_before,
                Some(DocumentSelection::caret(pos.clone(), Affinity::Downstream)),
            ),
        )))
    }

    /// Builds a container-aware transaction merging the next sibling into the block at `pos`
    /// (used for forward Delete at the end of a block).
    pub fn build_merge_with_next_transaction(
        &self,
        pos: &DocPos,
        selection_before: Option<DocumentSelection>,
    ) -> Option<Transaction> {
        match self.plan_forward_boundary_delete(pos, selection_before)? {
            BoundaryDeleteOutcome::Edit(transaction) => Some(*transaction),
            BoundaryDeleteOutcome::MoveSelection(_) => None,
        }
    }

    /// Exits a code block, non-footnote container, or table by moving to the next sibling text
    /// block or inserting a fresh paragraph immediately after it.
    pub fn plan_exit_block(
        &mut self,
        pos: &DocPos,
        selection_before: Option<DocumentSelection>,
    ) -> Option<BoundaryDeleteOutcome> {
        let leaf_id = pos.leaf_block_id()?;
        if self.is_editable_slot(leaf_id) {
            return None;
        }
        let exit_block_id = if self
            .find_block(leaf_id)
            .is_some_and(|block| block.kind.code_block_data().is_some())
        {
            leaf_id
        } else {
            pos.path
                .iter()
                .rev()
                .skip(1)
                .find_map(|segment| match *segment {
                    PathSegment::Block(id) => self
                        .find_block(id)
                        .filter(|block| {
                            matches!(block.kind, BlockKind::Container { .. })
                                && !crate::model::anchors::is_footnote_body(block)
                        })
                        .map(|_| id),
                    PathSegment::TableCell { table_id, .. } => Some(table_id),
                })?
        };

        let (parent_target, block_index) = self.locate_block(exit_block_id)?;
        let siblings = self.container_blocks(parent_target)?;
        let next_index = block_index + 1;
        let within_content =
            parent_target != ContainerTarget::Root || next_index < self.content_end_index();
        if within_content
            && let Some(next_sibling) = siblings.get(next_index)
            && next_sibling.kind.inline_content().is_some()
        {
            let target_pos = self.doc_pos_for_block(next_sibling.id, 0)?;
            return Some(BoundaryDeleteOutcome::MoveSelection(Box::new(
                DocumentSelection::caret(target_pos, Affinity::Downstream),
            )));
        }

        let new_paragraph_id = self.alloc_block_id();
        let new_paragraph = BlockNode::new(
            new_paragraph_id,
            BlockKind::paragraph(InlineContent::empty()),
            BlockStyle::default(),
        );
        let next_pos = self.doc_pos_for_container_child(parent_target, new_paragraph_id, 0)?;
        let transaction = Transaction::new(vec![Step::InsertBlockIn {
            target: parent_target,
            index: next_index,
            block: new_paragraph,
        }])
        .with_selections(
            selection_before,
            Some(DocumentSelection::caret(next_pos, Affinity::Downstream)),
        );
        Some(BoundaryDeleteOutcome::Edit(Box::new(transaction)))
    }
}
