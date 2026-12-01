use super::*;

impl Document {
    /// Toggles blockquote wrapping for `block_ids`: unwraps if all selected blocks are already
    /// inside blockquotes, or wraps the contiguous sibling span in a new blockquote otherwise.
    pub fn build_toggle_blockquote_transaction(
        &mut self,
        block_ids: &[BlockId],
        selection_before: Option<DocumentSelection>,
    ) -> Option<Transaction> {
        if block_ids.is_empty() {
            return None;
        }

        let enclosing_quotes: Vec<Option<BlockId>> = block_ids
            .iter()
            .map(|&block_id| self.enclosing_blockquote_id(block_id))
            .collect();

        if enclosing_quotes.iter().all(Option::is_some) {
            let mut quote_id_order: Vec<BlockId> = Vec::new();
            for quote_id in enclosing_quotes.into_iter().flatten() {
                if !quote_id_order.contains(&quote_id) {
                    quote_id_order.push(quote_id);
                }
            }
            if quote_id_order.len() != 1 {
                return None;
            }
            let quote_id = quote_id_order[0];
            let quote_block = self.find_block(quote_id)?.clone();
            let quote_children = quote_block.kind.children()?;
            let (parent_target, quote_index) = self.locate_block(quote_id)?;

            let mut min_child_index = usize::MAX;
            let mut max_child_index = 0usize;
            for &block_id in block_ids {
                let child_index = quote_children
                    .iter()
                    .position(|child| child.id == block_id || contains_block_id(child, block_id))?;
                min_child_index = min_child_index.min(child_index);
                max_child_index = max_child_index.max(child_index);
            }
            if min_child_index > max_child_index || max_child_index >= quote_children.len() {
                return None;
            }

            let before = quote_children[..min_child_index].to_vec();
            let lifted = quote_children[min_child_index..=max_child_index].to_vec();
            let after = quote_children[(max_child_index + 1)..].to_vec();

            let mut steps = vec![Step::RemoveBlockIn {
                target: parent_target,
                index: quote_index,
            }];
            let mut insert_at = quote_index;
            if !before.is_empty() {
                steps.push(Step::InsertBlockIn {
                    target: parent_target,
                    index: insert_at,
                    block: BlockNode::new(
                        quote_id,
                        BlockKind::blockquote(before),
                        quote_block.style.clone(),
                    ),
                });
                insert_at += 1;
            }
            for child in lifted {
                steps.push(Step::InsertBlockIn {
                    target: parent_target,
                    index: insert_at,
                    block: child,
                });
                insert_at += 1;
            }
            if !after.is_empty() {
                let trailing_quote_id = self.alloc_block_id();
                steps.push(Step::InsertBlockIn {
                    target: parent_target,
                    index: insert_at,
                    block: BlockNode::new(
                        trailing_quote_id,
                        BlockKind::blockquote(after),
                        quote_block.style,
                    ),
                });
            }

            let selection_after = selection_before
                .clone()
                .map(|selection| remove_path_segment_from_selection(selection, quote_id));
            return Some(
                Transaction::new(steps).with_selections(selection_before, selection_after),
            );
        }

        let first_id = *block_ids.first()?;
        let (target, first_index) = self.locate_block(first_id)?;
        if self.is_slotted_target(target) {
            return None;
        }
        let siblings = self.container_blocks(target)?;
        let mut min_index = first_index;
        let mut max_index = first_index;
        for &block_id in block_ids.iter().skip(1) {
            let (other_target, other_index) = self.locate_block(block_id)?;
            if other_target != target {
                return None;
            }
            min_index = min_index.min(other_index);
            max_index = max_index.max(other_index);
        }
        if target == ContainerTarget::Root && max_index >= self.content_end_index() {
            return None;
        }
        let wrapped_slice = siblings.get(min_index..=max_index)?;
        if wrapped_slice
            .iter()
            .any(crate::model::anchors::is_footnote_body)
        {
            return None;
        }
        let wrapped_ids: Vec<BlockId> = wrapped_slice.iter().map(|block| block.id).collect();
        let wrapped_children = wrapped_slice.to_vec();
        let quote_id = self.alloc_block_id();
        let quote_block = BlockNode::new(
            quote_id,
            BlockKind::blockquote(wrapped_children),
            default_blockquote_style(),
        );

        let mut steps = Vec::with_capacity(wrapped_ids.len() + 1);
        for index in (min_index..=max_index).rev() {
            steps.push(Step::RemoveBlockIn { target, index });
        }
        steps.push(Step::InsertBlockIn {
            target,
            index: min_index,
            block: quote_block,
        });

        let selection_after = selection_before
            .clone()
            .map(|selection| insert_path_ancestor_in_selection(selection, &wrapped_ids, quote_id));
        Some(Transaction::new(steps).with_selections(selection_before, selection_after))
    }

    /// Toggles code-block formatting for `block_ids`: converts a code block into sibling
    /// paragraphs split by `\n`, or merges contiguous text siblings into one code block.
    pub fn build_toggle_code_block_transaction(
        &mut self,
        block_ids: &[BlockId],
        selection_before: Option<DocumentSelection>,
    ) -> Option<Transaction> {
        if block_ids.is_empty() {
            return None;
        }

        if block_ids.len() == 1 {
            let block_id = block_ids[0];
            let block = self.find_block(block_id)?;
            if block.kind.code_block_data().is_some() {
                let text = block.kind.inline_content()?.text.clone();
                let focus_offset = match selection_before.as_ref() {
                    Some(DocumentSelection::Text { focus, .. })
                        if focus.leaf_block_id() == Some(block_id) =>
                    {
                        focus.offset.min(text.len())
                    }
                    _ => text.len(),
                };
                let lines: Vec<&str> = text.split('\n').collect();
                let (target, block_index) = self.locate_block(block_id)?;
                let mut steps = vec![
                    Step::SetBlockKind {
                        block_id,
                        kind: BlockKind::paragraph(InlineContent::plain(
                            lines.first().copied().unwrap_or(""),
                        )),
                    },
                    Step::SetBlockStyle {
                        block_id,
                        style: BlockStyle::default(),
                    },
                ];

                let mut line_block_ids = Vec::with_capacity(lines.len());
                line_block_ids.push(block_id);
                for (line_offset, line) in lines.iter().enumerate().skip(1) {
                    let new_id = self.alloc_block_id();
                    line_block_ids.push(new_id);
                    steps.push(Step::InsertBlockIn {
                        target,
                        index: block_index + line_offset,
                        block: BlockNode::new(
                            new_id,
                            BlockKind::paragraph(InlineContent::plain(*line)),
                            BlockStyle::default(),
                        ),
                    });
                }

                let mut remaining = focus_offset;
                let mut target_line_index = 0usize;
                for (line_index, line) in lines.iter().enumerate() {
                    if remaining <= line.len() || line_index + 1 == lines.len() {
                        target_line_index = line_index;
                        break;
                    }
                    remaining = remaining.saturating_sub(line.len() + 1);
                }
                let caret_block_id = line_block_ids[target_line_index];
                let caret_offset = remaining.min(lines[target_line_index].len());
                let next_pos =
                    self.doc_pos_for_container_child(target, caret_block_id, caret_offset)?;
                return Some(Transaction::new(steps).with_selections(
                    selection_before,
                    Some(DocumentSelection::caret(next_pos, Affinity::Downstream)),
                ));
            }
        }

        let first_id = *block_ids.first()?;
        let (target, first_index) = self.locate_block(first_id)?;
        let siblings = self.container_blocks(target)?;
        let mut min_index = first_index;
        let mut max_index = first_index;
        for &block_id in block_ids.iter().skip(1) {
            let (other_target, other_index) = self.locate_block(block_id)?;
            if other_target != target {
                return None;
            }
            min_index = min_index.min(other_index);
            max_index = max_index.max(other_index);
        }
        let slice = siblings.get(min_index..=max_index)?;
        if !slice
            .iter()
            .all(|block| block.kind.inline_content().is_some())
        {
            return None;
        }

        let focus_target = match selection_before.as_ref() {
            Some(DocumentSelection::Text { focus, .. }) => {
                focus.leaf_block_id().map(|id| (id, focus.offset))
            }
            _ => None,
        };
        let mut joined = String::new();
        let mut mapped_focus_offset = None;
        for (offset_index, block) in slice.iter().enumerate() {
            if offset_index > 0 {
                joined.push('\n');
            }
            let text = &block.kind.inline_content()?.text;
            if let Some((focus_id, focus_offset)) = focus_target
                && focus_id == block.id
            {
                mapped_focus_offset = Some(joined.len() + focus_offset.min(text.len()));
            }
            joined.push_str(text);
        }

        let kept_id = slice.first()?.id;
        let mut steps = vec![
            Step::SetBlockKind {
                block_id: kept_id,
                kind: BlockKind::code_block(None, InlineContent::plain(joined.clone())),
            },
            Step::SetBlockStyle {
                block_id: kept_id,
                style: BlockStyle::named(StyleId::CODE_BLOCK),
            },
        ];
        for index in ((min_index + 1)..=max_index).rev() {
            steps.push(Step::RemoveBlockIn { target, index });
        }
        let caret_offset = mapped_focus_offset.unwrap_or(joined.len());
        let next_pos = self.doc_pos_for_container_child(target, kept_id, caret_offset)?;
        Some(Transaction::new(steps).with_selections(
            selection_before,
            Some(DocumentSelection::caret(next_pos, Affinity::Downstream)),
        ))
    }

    /// Updates the language tag on a code block without altering its content or structure.
    pub fn build_set_code_block_language_transaction(
        &self,
        block_id: BlockId,
        language: Option<String>,
        selection_before: Option<DocumentSelection>,
    ) -> Option<Transaction> {
        let block = self.find_block(block_id)?;
        let current = block.kind.code_block_data()?;
        let normalized = language
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        if current.language == normalized {
            return None;
        }
        let step = Step::UpdateBlockData {
            block_id,
            expected_kind: Arc::from(block_kinds::CODE_BLOCK),
            expected_shape: BlockShapeKind::Text,
            data: CustomPayload::typed(CodeBlockData {
                language: normalized,
            }),
        };
        Some(
            Transaction::new(vec![step])
                .with_selections(selection_before.clone(), selection_before),
        )
    }

    /// Inserts a horizontal rule at collapsed position `pos`, ensuring the caret lands in an
    /// editable paragraph immediately after the rule.
    pub fn build_insert_horizontal_rule_transaction(
        &mut self,
        pos: &DocPos,
        selection_before: Option<DocumentSelection>,
    ) -> Option<Transaction> {
        if self.is_editable_slot(pos.leaf_block_id()?) {
            return None;
        }
        let rule_id = self.alloc_block_id();
        let rule_block = BlockNode::new(
            rule_id,
            BlockKind::horizontal_rule(),
            default_horizontal_rule_style(),
        );
        self.build_insert_structural_block_transaction(pos, rule_block, None, selection_before)
    }

    /// Inserts a `rows × columns` table at collapsed position `pos`, ensuring a trailing paragraph
    /// exists when inserted at the end of a container and placing the caret in cell `(0, 0)`.
    pub fn build_insert_table_transaction(
        &mut self,
        pos: &DocPos,
        rows: usize,
        columns: usize,
        with_header: bool,
        selection_before: Option<DocumentSelection>,
    ) -> Option<Transaction> {
        if self.is_editable_slot(pos.leaf_block_id()?) {
            return None;
        }
        let row_count = rows.max(1);
        let col_count = columns.max(1);
        let table_id = self.alloc_block_id();
        let mut table_rows = Vec::with_capacity(row_count);
        let mut first_cell_para_id = None;
        for row_index in 0..row_count {
            let mut cells = Vec::with_capacity(col_count);
            for col_index in 0..col_count {
                let cell_id = self.alloc_block_id();
                let para_id = self.alloc_block_id();
                if row_index == 0 && col_index == 0 {
                    first_cell_para_id = Some(para_id);
                }
                cells.push(TableCell::simple(
                    cell_id,
                    vec![BlockNode::new(
                        para_id,
                        BlockKind::paragraph(InlineContent::empty()),
                        BlockStyle::default(),
                    )],
                ));
            }
            table_rows.push(TableRow {
                is_header: with_header && row_index == 0,
                cells,
            });
        }
        let table_block = BlockNode::new(
            table_id,
            BlockKind::table(TableBlock {
                columns: vec![ColumnSpec::Auto; col_count],
                column_kinds: Default::default(),
                rows: table_rows,
                border_style: TableBorderStyle::default(),
            }),
            BlockStyle::default(),
        );
        let caret_in_table = first_cell_para_id.map(|para_id| (table_id, para_id));
        self.build_insert_structural_block_transaction(
            pos,
            table_block,
            caret_in_table,
            selection_before,
        )
    }

    pub(super) fn build_insert_structural_block_transaction(
        &mut self,
        pos: &DocPos,
        inserted_block: BlockNode,
        caret_in_table: Option<(BlockId, BlockId)>,
        selection_before: Option<DocumentSelection>,
    ) -> Option<Transaction> {
        let leaf_id = pos.leaf_block_id()?;
        let (target, block_index) = self.locate_block(leaf_id)?;
        let block = self.find_block(leaf_id)?.clone();
        let inline = block.kind.inline_content()?;
        let offset = pos.offset.min(inline.len());
        let siblings = self.container_blocks(target)?;

        let mut steps = Vec::new();
        let following_pos: DocPos;

        if block.kind.code_block_data().is_some() || offset == inline.len() {
            if inline.is_empty() && block.kind.is_paragraph() {
                steps.push(Step::InsertBlockIn {
                    target,
                    index: block_index,
                    block: inserted_block,
                });
                following_pos = self.doc_pos_for_container_child(target, leaf_id, 0)?;
            } else {
                steps.push(Step::InsertBlockIn {
                    target,
                    index: block_index + 1,
                    block: inserted_block,
                });
                let next_sibling_index = block_index + 1;
                let has_following_text = (target != ContainerTarget::Root
                    || next_sibling_index < self.content_end_index())
                    && siblings
                        .get(next_sibling_index)
                        .is_some_and(|sibling| sibling.kind.inline_content().is_some());
                if has_following_text {
                    let next_id = siblings.get(next_sibling_index)?.id;
                    following_pos = self.doc_pos_for_container_child(target, next_id, 0)?;
                } else {
                    let trailing_id = self.alloc_block_id();
                    steps.push(Step::InsertBlockIn {
                        target,
                        index: block_index + 2,
                        block: BlockNode::new(
                            trailing_id,
                            BlockKind::paragraph(InlineContent::empty()),
                            BlockStyle::default(),
                        ),
                    });
                    following_pos = self.doc_pos_for_container_child(target, trailing_id, 0)?;
                }
            }
        } else if offset == 0 {
            steps.push(Step::InsertBlockIn {
                target,
                index: block_index,
                block: inserted_block,
            });
            following_pos = self.doc_pos_for_container_child(target, leaf_id, 0)?;
        } else {
            let trailing_content = inline.slice(offset..inline.len());
            let trailing_id = self.alloc_block_id();
            if self.anchors.bookmarks().next().is_some() {
                steps.push(Step::MapSplitAnchors {
                    block_id: leaf_id,
                    offset,
                    new_block_id: trailing_id,
                });
            }
            steps.push(Step::DeleteRange {
                block_id: leaf_id,
                range: offset..inline.len(),
            });
            steps.push(Step::InsertBlockIn {
                target,
                index: block_index + 1,
                block: inserted_block,
            });
            steps.push(Step::InsertBlockIn {
                target,
                index: block_index + 2,
                block: BlockNode::new(
                    trailing_id,
                    BlockKind::paragraph(trailing_content),
                    BlockStyle::default(),
                ),
            });
            following_pos = self.doc_pos_for_container_child(target, trailing_id, 0)?;
        }

        let caret_pos = if let Some((table_id, para_id)) = caret_in_table {
            let mut path = self.path_for_container_target(target)?;
            path.push(PathSegment::TableCell {
                table_id,
                row: 0,
                col: 0,
            });
            path.push(PathSegment::Block(para_id));
            DocPos { path, offset: 0 }
        } else {
            following_pos
        };

        Some(Transaction::new(steps).with_selections(
            selection_before,
            Some(DocumentSelection::caret(caret_pos, Affinity::Downstream)),
        ))
    }
}
