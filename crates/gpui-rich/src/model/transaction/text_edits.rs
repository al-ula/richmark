use super::*;

impl Document {
    pub(super) fn breaks_editable_slots(&self, steps: &[Step]) -> bool {
        let mut introduced_parents = HashSet::new();
        let mut introduced_slots = HashSet::new();
        for step in steps {
            let (id, kind) = match step {
                Step::InsertBlock { block, .. } | Step::InsertBlockIn { block, .. } => {
                    (block.id, &block.kind)
                }
                Step::SetBlockKind { block_id, kind } => (*block_id, kind),
                _ => continue,
            };
            collect_editable_slots(kind, id, &mut introduced_parents, &mut introduced_slots);
        }
        steps.iter().any(|step| match step {
            Step::InsertBlockIn { target, .. }
            | Step::RemoveBlockIn { target, .. }
            | Step::MoveBlockIn { target, .. } => {
                let ContainerTarget::Container(id) = target else {
                    return false;
                };
                self.is_slotted_target(*target) || introduced_parents.contains(id)
            }
            Step::SetBlockKind { block_id, kind } => {
                let previous = self.find_block(*block_id).map(|block| &block.kind);
                if let Some(previous) = previous.filter(|kind| kind.editable_slots().is_some()) {
                    return previous.editable_slots() != kind.editable_slots()
                        || previous.semantic_kind() != kind.semantic_kind()
                        || previous
                            .children()
                            .into_iter()
                            .flatten()
                            .map(|child| child.id)
                            .ne(kind.children().into_iter().flatten().map(|child| child.id))
                        || kind
                            .children()
                            .into_iter()
                            .flatten()
                            .any(|child| child.kind.inline_content().is_none());
                }
                kind.editable_slots().is_some()
                    || introduced_parents.contains(block_id)
                    || (kind.inline_content().is_none()
                        && (self.is_editable_slot(*block_id)
                            || introduced_slots.contains(block_id)))
            }
            _ => false,
        })
    }

    pub(super) fn repair_bookmarks_after_removal(&mut self, order: &[BlockId]) {
        use crate::model::anchors::AnchorPosition;

        let repairs: Vec<_> = self
            .anchors
            .bookmarks()
            .filter_map(|bookmark| {
                let position = bookmark.position;
                let text = |id| self.find_block(id)?.kind.inline_content();
                if let Some(inline) = text(position.block_id) {
                    let offset = inline
                        .text
                        .floor_char_boundary(position.offset.min(inline.len()));
                    return (offset != position.offset).then_some((
                        bookmark.id,
                        Some(AnchorPosition {
                            block_id: position.block_id,
                            offset,
                        }),
                    ));
                }
                let fallback = order
                    .iter()
                    .position(|id| *id == position.block_id)
                    .and_then(|index| {
                        order[index + 1..]
                            .iter()
                            .find_map(|&id| {
                                text(id).map(|_| AnchorPosition {
                                    block_id: id,
                                    offset: 0,
                                })
                            })
                            .or_else(|| {
                                order[..index].iter().rev().find_map(|&id| {
                                    text(id).map(|inline| AnchorPosition {
                                        block_id: id,
                                        offset: inline.len(),
                                    })
                                })
                            })
                    })
                    .or_else(|| {
                        self.collect_leaf_blocks()
                            .first()
                            .map(|leaf| AnchorPosition {
                                block_id: leaf.id,
                                offset: 0,
                            })
                    });
                Some((bookmark.id, fallback))
            })
            .collect();
        for (id, fallback) in repairs {
            if let Some(position) = fallback {
                self.anchors.set_bookmark_position(id, position);
            } else {
                self.anchors.remove_bookmark(id);
            }
        }
    }

    /// Builds steps deleting the text range between `anchor` and `focus` (same-block or cross-block)
    /// and returns `(steps, collapsed_caret_pos)`.
    pub fn delete_selection_steps(
        &self,
        anchor: &DocPos,
        focus: &DocPos,
    ) -> Option<(Vec<Step>, DocPos)> {
        if anchor == focus {
            return Some((Vec::new(), anchor.clone()));
        }

        let anchor_leaf_id = anchor.leaf_block_id()?;
        let focus_leaf_id = focus.leaf_block_id()?;
        if anchor_leaf_id == focus_leaf_id {
            let inline = self.find_block(anchor_leaf_id)?.kind.inline_content()?;
            let start_offset = anchor.offset.min(focus.offset).min(inline.len());
            let end_offset = anchor.offset.max(focus.offset).min(inline.len());
            let mut steps = Vec::new();
            if start_offset < end_offset {
                steps.push(Step::DeleteRange {
                    block_id: anchor_leaf_id,
                    range: start_offset..end_offset,
                });
            }
            let mut caret = if anchor.offset <= focus.offset {
                anchor.clone()
            } else {
                focus.clone()
            };
            caret.offset = start_offset;
            return Some((steps, caret));
        }

        let leaves = self.collect_leaf_blocks();
        let anchor_order = leaves.iter().position(|block| block.id == anchor_leaf_id)?;
        let focus_order = leaves.iter().position(|block| block.id == focus_leaf_id)?;

        let ((start_order, start_pos), (end_order, end_pos)) =
            if (anchor_order, anchor.offset) <= (focus_order, focus.offset) {
                ((anchor_order, anchor.clone()), (focus_order, focus.clone()))
            } else {
                ((focus_order, focus.clone()), (anchor_order, anchor.clone()))
            };

        let start_id = start_pos.leaf_block_id()?;
        let end_id = end_pos.leaf_block_id()?;

        if start_id == end_id {
            let inline = self.find_block(start_id)?.kind.inline_content()?;
            let start_offset = start_pos.offset.min(inline.len());
            let end_offset = end_pos.offset.min(inline.len()).max(start_offset);
            let mut steps = Vec::new();
            if start_offset < end_offset {
                steps.push(Step::DeleteRange {
                    block_id: start_id,
                    range: start_offset..end_offset,
                });
            }
            let mut caret = start_pos;
            caret.offset = start_offset;
            return Some((steps, caret));
        }

        let start_inline = self.find_block(start_id)?.kind.inline_content()?;
        let end_inline = self.find_block(end_id)?.kind.inline_content()?;
        let start_offset = start_pos.offset.min(start_inline.len());
        let end_offset = end_pos.offset.min(end_inline.len());

        let (start_target, start_container_index) = self.locate_block(start_id)?;
        let (end_target, end_container_index) = self.locate_block(end_id)?;

        let mut steps = Vec::new();

        if start_target == end_target
            && start_container_index < end_container_index
            && !self.is_slotted_target(start_target)
        {
            // Merge trailing content of `end_id` onto `start_id` and remove all covered blocks in reverse order.
            if start_offset < start_inline.len() {
                steps.push(Step::DeleteRange {
                    block_id: start_id,
                    range: start_offset..start_inline.len(),
                });
            }
            if end_offset < end_inline.len() {
                let trailing = end_inline.slice(end_offset..end_inline.len());
                steps.push(Step::InsertContent {
                    block_id: start_id,
                    offset: start_offset,
                    content: trailing,
                });
            }
            if self.anchors.bookmarks().next().is_some() {
                steps.push(Step::MapMergeAnchors {
                    block_id: start_id,
                    offset: start_offset,
                    source_block_id: end_id,
                    source_offset: end_offset,
                });
            }
            for remove_index in ((start_container_index + 1)..=end_container_index).rev() {
                steps.push(Step::RemoveBlockIn {
                    target: start_target,
                    index: remove_index,
                });
            }
        } else {
            // Preserve container boundaries and required slots when clearing their text.
            if start_offset < start_inline.len() {
                steps.push(Step::DeleteRange {
                    block_id: start_id,
                    range: start_offset..start_inline.len(),
                });
            }
            for leaf in leaves
                .iter()
                .take(end_order)
                .skip(start_order.saturating_add(1))
            {
                if let Some(inline) = leaf.kind.inline_content()
                    && !inline.is_empty()
                {
                    steps.push(Step::DeleteRange {
                        block_id: leaf.id,
                        range: 0..inline.len(),
                    });
                }
            }
            if end_offset > 0 {
                steps.push(Step::DeleteRange {
                    block_id: end_id,
                    range: 0..end_offset,
                });
            }
        }

        let mut caret = start_pos;
        caret.offset = start_offset;
        Some((steps, caret))
    }

    /// Builds a container-aware transaction splitting the block at `pos` (handling Enter in paragraphs,
    /// headings, list items, code blocks, blockquotes, and table cells).
    pub fn build_split_block_transaction(
        &mut self,
        pos: &DocPos,
        selection_before: Option<DocumentSelection>,
    ) -> Option<Transaction> {
        let leaf_id = pos.leaf_block_id()?;
        let (target, block_index) = self.locate_block(leaf_id)?;
        let block = self.find_block(leaf_id)?.clone();
        let inline = block.kind.inline_content()?;
        let offset = pos.offset.min(inline.len());

        if self.is_slotted_target(target) || block.kind.code_block_data().is_some() {
            let mut next_pos = pos.clone();
            next_pos.offset = offset + 1;
            return Some(
                Transaction::new(vec![Step::InsertText {
                    block_id: leaf_id,
                    offset,
                    text: "\n".into(),
                    style: None,
                }])
                .with_selections(
                    selection_before,
                    Some(DocumentSelection::caret(next_pos, Affinity::Downstream)),
                ),
            );
        }

        // Pressing Enter on an empty list item outdents or exits the list to a normal paragraph.
        if let Some(item) = block.kind.list_item_data()
            && inline.is_empty()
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
                        InlineContent::empty(),
                    ),
                    next_style,
                )
            } else {
                (
                    BlockKind::paragraph(InlineContent::empty()),
                    BlockStyle::default(),
                )
            };
            let mut next_pos = pos.clone();
            next_pos.offset = 0;
            return self.build_convert_block_transaction(
                leaf_id,
                new_kind,
                new_style,
                selection_before,
                Some(DocumentSelection::caret(next_pos, Affinity::Downstream)),
            );
        }

        // Pressing Enter on an empty trailing child of a non-footnote container exits the container.
        if inline.is_empty()
            && let ContainerTarget::Container(container_id) = target
            && let Some(container_block) = self.find_block(container_id)
            && !crate::model::anchors::is_footnote_body(container_block)
            && let Some(siblings) = self.container_blocks(target)
            && block_index + 1 == siblings.len()
            && let Some((parent_target, container_index)) = self.locate_block(container_id)
        {
            let lifted_block = BlockNode::new(
                leaf_id,
                BlockKind::paragraph(InlineContent::empty()),
                BlockStyle::default(),
            );
            let mut steps = Vec::new();
            let insert_index = if siblings.len() == 1 {
                steps.push(Step::RemoveBlockIn {
                    target: parent_target,
                    index: container_index,
                });
                container_index
            } else {
                steps.push(Step::RemoveBlockIn {
                    target,
                    index: block_index,
                });
                container_index + 1
            };
            steps.push(Step::InsertBlockIn {
                target: parent_target,
                index: insert_index,
                block: lifted_block,
            });
            let next_pos = self.doc_pos_for_container_child(parent_target, leaf_id, 0)?;
            return Some(Transaction::new(steps).with_selections(
                selection_before,
                Some(DocumentSelection::caret(next_pos, Affinity::Downstream)),
            ));
        }

        let trailing = inline.slice(offset..inline.len());
        let new_block_id = self.alloc_block_id();
        let (trailing_kind, trailing_style) = if block.kind.is_paragraph() {
            (BlockKind::paragraph(trailing), block.style.clone())
        } else if let Some(heading) = block.kind.heading_data() {
            if offset == inline.len() {
                (
                    BlockKind::paragraph(InlineContent::empty()),
                    BlockStyle::default(),
                )
            } else {
                (
                    BlockKind::heading(heading.level, false, trailing),
                    block.style.clone(),
                )
            }
        } else if let Some(item) = block.kind.list_item_data() {
            (
                BlockKind::list_item(
                    item.list_id,
                    item.kind,
                    item.indent_level,
                    item.checked.map(|_| false),
                    trailing,
                ),
                block.style.clone(),
            )
        } else if let BlockKind::Text { kind, data, .. } = &block.kind {
            if offset == inline.len() {
                (
                    BlockKind::paragraph(InlineContent::empty()),
                    BlockStyle::default(),
                )
            } else {
                (
                    BlockKind::raw_text(kind.clone(), data.clone(), trailing),
                    block.style.clone(),
                )
            }
        } else {
            return None;
        };

        let mut steps = Vec::new();
        if self.anchors.bookmarks().next().is_some() {
            steps.push(Step::MapSplitAnchors {
                block_id: leaf_id,
                offset,
                new_block_id,
            });
        }
        if offset < inline.len() {
            steps.push(Step::DeleteRange {
                block_id: leaf_id,
                range: offset..inline.len(),
            });
        }
        steps.push(Step::InsertBlockIn {
            target,
            index: block_index + 1,
            block: BlockNode::new(new_block_id, trailing_kind, trailing_style),
        });

        let mut next_path = pos.path.clone();
        if let Some(last_segment) = next_path.last_mut() {
            *last_segment = PathSegment::Block(new_block_id);
        }
        let next_pos = DocPos {
            path: next_path,
            offset: 0,
        };

        Some(Transaction::new(steps).with_selections(
            selection_before,
            Some(DocumentSelection::caret(next_pos, Affinity::Downstream)),
        ))
    }
}
