use super::*;

impl Document {
    pub fn apply(&mut self, tx: Transaction) -> AppliedTransaction {
        if self.breaks_editable_slots(&tx.steps) {
            return AppliedTransaction {
                change_set: ChangeSet::default(),
                inverse: Transaction::new(Vec::new()),
            };
        }
        let mut change_set = ChangeSet::default();
        let mut inverse_steps = Vec::with_capacity(tx.steps.len());

        let has_bookmarks = self.anchors.bookmarks().next().is_some();
        let needs_anchor_snapshot = tx.steps.iter().any(|step| match step {
            Step::SetAnchors { .. } => true,
            Step::InsertText { block_id, .. }
            | Step::DeleteRange { block_id, .. }
            | Step::InsertContent { block_id, .. }
            | Step::RestoreInlineContent { block_id, .. } => {
                has_bookmarks
                    && self
                        .anchors
                        .bookmarks()
                        .any(|bookmark| bookmark.position.block_id == *block_id)
            }
            Step::RemoveBlock { .. } | Step::RemoveBlockIn { .. } | Step::SetBlockKind { .. } => {
                has_bookmarks
            }
            _ => false,
        });
        let original_block_order = (has_bookmarks
            && tx.steps.iter().any(|step| {
                matches!(
                    step,
                    Step::RemoveBlock { .. }
                        | Step::RemoveBlockIn { .. }
                        | Step::SetBlockKind { .. }
                )
            }))
        .then(|| {
            self.collect_leaf_blocks()
                .into_iter()
                .map(|block| block.id)
                .collect::<Vec<_>>()
        });
        let anchors_before = needs_anchor_snapshot.then(|| self.anchors.clone());

        for step in tx.steps {
            let restore_inline_identity = matches!(&step, Step::RestoreInlineContent { .. });
            match step {
                Step::InsertText {
                    block_id,
                    offset,
                    text,
                    style,
                } => {
                    let inserted_len = text.len();
                    let applied = if let Some(block) = self.find_block_mut(block_id)
                        && let Some(inline) = block.kind.inline_content_mut()
                    {
                        let clamped = offset.min(inline.len());
                        inline.insert_text(clamped, &text, style);
                        block.bump_version();
                        Some(clamped)
                    } else {
                        None
                    };
                    if let Some(clamped) = applied {
                        self.anchors.map_insert(block_id, clamped, inserted_len);
                        change_set.mark_dirty(block_id);
                        self.bump_ancestors_of_block(block_id, &mut change_set);
                        inverse_steps.push(Step::DeleteRange {
                            block_id,
                            range: clamped..(clamped + inserted_len),
                        });
                    }
                }
                Step::InsertContent {
                    block_id,
                    offset,
                    content,
                }
                | Step::RestoreInlineContent {
                    block_id,
                    offset,
                    content,
                } => {
                    let inserted_len = content.len();
                    let applied = if let Some(block) = self.find_block_mut(block_id)
                        && let Some(inline) = block.kind.inline_content_mut()
                    {
                        let clamped = offset.min(inline.len());
                        if restore_inline_identity {
                            inline.insert_content_preserving_object_ids(clamped, &content);
                        } else {
                            inline.insert_content(clamped, &content);
                        }
                        block.bump_version();
                        Some(clamped)
                    } else {
                        None
                    };
                    if let Some(clamped) = applied {
                        self.anchors.map_insert(block_id, clamped, inserted_len);
                        change_set.mark_dirty(block_id);
                        self.bump_ancestors_of_block(block_id, &mut change_set);
                        inverse_steps.push(Step::DeleteRange {
                            block_id,
                            range: clamped..(clamped + inserted_len),
                        });
                    }
                }
                Step::DeleteRange { block_id, range } => {
                    let removed = if let Some(block) = self.find_block_mut(block_id)
                        && let Some(inline) = block.kind.inline_content_mut()
                    {
                        let start = range.start.min(inline.len());
                        let end = range.end.min(inline.len()).max(start);
                        let slice = inline.delete_range(start..end);
                        block.bump_version();
                        Some((start, slice))
                    } else {
                        None
                    };
                    if let Some((start, slice)) = removed {
                        self.anchors
                            .map_delete(block_id, start, start + slice.len());
                        change_set.mark_dirty(block_id);
                        self.bump_ancestors_of_block(block_id, &mut change_set);
                        inverse_steps.push(Step::RestoreInlineContent {
                            block_id,
                            offset: start,
                            content: slice,
                        });
                    }
                }
                Step::ApplyInlineStyle {
                    block_id,
                    range,
                    style,
                } => {
                    let previous = if let Some(block) = self.find_block_mut(block_id)
                        && let Some(inline) = block.kind.inline_content_mut()
                    {
                        let start = range.start.min(inline.len());
                        let end = range.end.min(inline.len()).max(start);
                        let prev = inline.apply_style(start..end, &style);
                        block.bump_version();
                        Some(prev)
                    } else {
                        None
                    };
                    if let Some(previous) = previous {
                        change_set.mark_dirty(block_id);
                        self.bump_ancestors_of_block(block_id, &mut change_set);
                        inverse_steps.push(Step::RestoreSpans {
                            block_id,
                            spans: previous,
                        });
                    }
                }
                Step::RestoreSpans { block_id, spans } => {
                    let prev = if let Some(block) = self.find_block_mut(block_id)
                        && let Some(inline) = block.kind.inline_content_mut()
                    {
                        let previous =
                            if let (Some(first), Some(last)) = (spans.first(), spans.last()) {
                                inline.apply_style(
                                    first.range.start..last.range.end,
                                    &InlineStyle::default(),
                                )
                            } else {
                                Vec::new()
                            };
                        inline.restore_spans(&spans);
                        block.bump_version();
                        Some(previous)
                    } else {
                        None
                    };
                    if let Some(previous) = prev {
                        change_set.mark_dirty(block_id);
                        self.bump_ancestors_of_block(block_id, &mut change_set);
                        inverse_steps.push(Step::RestoreSpans {
                            block_id,
                            spans: previous,
                        });
                    }
                }
                Step::SetBlockStyle { block_id, style } => {
                    let old_style = self.find_block_mut(block_id).map(|block| {
                        let old = std::mem::replace(&mut block.style, style);
                        block.bump_version();
                        old
                    });
                    if let Some(old_style) = old_style {
                        change_set.mark_dirty(block_id);
                        self.bump_ancestors_of_block(block_id, &mut change_set);
                        inverse_steps.push(Step::SetBlockStyle {
                            block_id,
                            style: old_style,
                        });
                    }
                }
                Step::SetBlockKind { block_id, kind } => {
                    let old_kind = self.find_block_mut(block_id).map(|block| {
                        let old = std::mem::replace(&mut block.kind, kind);
                        block.bump_version();
                        old
                    });
                    if let Some(old_kind) = old_kind {
                        self.invalidate_block_index();
                        change_set.mark_dirty(block_id);
                        change_set.structure_changed = true;
                        self.bump_ancestors_of_block(block_id, &mut change_set);
                        inverse_steps.push(Step::SetBlockKind {
                            block_id,
                            kind: old_kind,
                        });
                    }
                }
                Step::UpdateBlockData {
                    block_id,
                    expected_kind,
                    expected_shape,
                    data,
                } => {
                    let previous_data = self.find_block_mut(block_id).and_then(|block| {
                        if block.kind.semantic_kind() != expected_kind.as_ref()
                            || block.kind.shape_kind() != expected_shape
                        {
                            return None;
                        }
                        let previous = std::mem::replace(block.kind.data_mut(), data);
                        block.bump_version();
                        Some(previous)
                    });
                    if let Some(previous_data) = previous_data {
                        change_set.mark_dirty(block_id);
                        self.bump_ancestors_of_block(block_id, &mut change_set);
                        inverse_steps.push(Step::UpdateBlockData {
                            block_id,
                            expected_kind,
                            expected_shape,
                            data: previous_data,
                        });
                    }
                }
                Step::InsertBlock { index, block } => {
                    let end = if crate::model::anchors::is_footnote_body(&block) {
                        self.blocks.len()
                    } else {
                        self.content_end_index()
                    };
                    let clamped = index.min(end);
                    let id = block.id;
                    self.advance_next_block_id_for_node(&block);
                    let appended_at_end = clamped == self.blocks.len();
                    self.blocks.insert(clamped, block);
                    if appended_at_end {
                        let new_len = self.blocks.len();
                        if let Some(inserted) = self.blocks.get(clamped) {
                            self.block_index
                                .insert_root_subtree(inserted, clamped, new_len);
                        }
                    } else {
                        self.invalidate_block_index();
                    }
                    change_set.mark_dirty(id);
                    change_set.structure_changed = true;
                    inverse_steps.push(Step::RemoveBlock { index: clamped });
                }
                Step::RemoveBlock { index } => {
                    if index < self.blocks.len() {
                        let removed = self.blocks.remove(index);
                        self.invalidate_block_index();
                        change_set.mark_dirty(removed.id);
                        change_set.structure_changed = true;
                        inverse_steps.push(Step::InsertBlock {
                            index,
                            block: removed,
                        });
                    }
                }
                Step::InsertBlockIn {
                    target,
                    index,
                    block,
                } => {
                    let index = if target == ContainerTarget::Root
                        && !crate::model::anchors::is_footnote_body(&block)
                    {
                        index.min(self.content_end_index())
                    } else {
                        index
                    };
                    let id = block.id;
                    self.advance_next_block_id_for_node(&block);
                    let inserted_index = self.container_blocks_mut(target).map(|blocks| {
                        let clamped = index.min(blocks.len());
                        blocks.insert(clamped, block);
                        clamped
                    });
                    if let Some(clamped) = inserted_index {
                        change_set.mark_dirty(id);
                        change_set.structure_changed = true;
                        self.bump_ancestors_of_target(target, &mut change_set);
                        inverse_steps.push(Step::RemoveBlockIn {
                            target,
                            index: clamped,
                        });
                    }
                }
                Step::RemoveBlockIn { target, index } => {
                    let removed = self.container_blocks_mut(target).and_then(|blocks| {
                        if index < blocks.len() {
                            Some(blocks.remove(index))
                        } else {
                            None
                        }
                    });
                    if let Some(removed) = removed {
                        change_set.mark_dirty(removed.id);
                        change_set.structure_changed = true;
                        self.bump_ancestors_of_target(target, &mut change_set);
                        inverse_steps.push(Step::InsertBlockIn {
                            target,
                            index,
                            block: removed,
                        });
                    }
                }
                Step::MoveBlockIn { target, from, to } => {
                    if target == ContainerTarget::Root {
                        let end = self.content_end_index();
                        if (from < end) != (to < end) {
                            continue;
                        }
                    }
                    if let Some(blocks) = self.container_blocks_mut(target)
                        && from != to
                        && from < blocks.len()
                        && to < blocks.len()
                    {
                        let block = blocks.remove(from);
                        let id = block.id;
                        blocks.insert(to, block);
                        change_set.mark_dirty(id);
                        change_set.structure_changed = true;
                        self.bump_ancestors_of_target(target, &mut change_set);
                        inverse_steps.push(Step::MoveBlockIn {
                            target,
                            from: to,
                            to: from,
                        });
                    }
                }
                Step::SetHeadingCollapseDefault {
                    block_id,
                    collapsed,
                } => {
                    if let Some(block) = self.find_block_mut(block_id)
                        && let Some(mut heading) = block.kind.heading_data()
                        && heading.collapsed != collapsed
                    {
                        heading.collapsed = collapsed;
                        *block.kind.data_mut() = CustomPayload::typed(heading);
                        block.bump_version();
                        change_set.mark_dirty(block_id);
                        self.bump_ancestors_of_block(block_id, &mut change_set);
                        inverse_steps.push(Step::SetHeadingCollapseDefault {
                            block_id,
                            collapsed: !collapsed,
                        });
                    }
                }
                Step::SetDocumentLayout(config) => {
                    if self.config != *config {
                        let previous = std::mem::replace(&mut self.config, *config);
                        change_set.layout_changed = true;
                        inverse_steps.push(Step::SetDocumentLayout(Box::new(previous)));
                    }
                }
                Step::ToggleChecklist { block_id } => {
                    if self.toggle_checklist_item(block_id).is_some() {
                        change_set.mark_dirty(block_id);
                        self.bump_ancestors_of_block(block_id, &mut change_set);
                        inverse_steps.push(Step::ToggleChecklist { block_id });
                    }
                }
                Step::UpdateInlineObject {
                    block_id,
                    object_id,
                    object,
                } => {
                    let previous = self.find_block_mut(block_id).and_then(|block| {
                        let prev = block
                            .kind
                            .inline_content_mut()?
                            .update_object_checked(object_id, object)?;
                        block.bump_version();
                        Some(prev)
                    });
                    if let Some(previous_object) = previous {
                        change_set.mark_dirty(block_id);
                        self.bump_ancestors_of_block(block_id, &mut change_set);
                        inverse_steps.push(Step::UpdateInlineObject {
                            block_id,
                            object_id,
                            object: previous_object,
                        });
                    }
                }
                Step::UpdateNamedStyle { style_id, style } => {
                    let previous = match style {
                        Some(next_style) => self.stylesheet.styles.insert(style_id, next_style),
                        None => self.stylesheet.styles.remove(&style_id),
                    };
                    let mut affected = Vec::new();
                    bump_blocks_using_named_style(&mut self.blocks, style_id, &mut affected);
                    for affected_id in affected {
                        change_set.mark_dirty(affected_id);
                        self.bump_ancestors_of_block(affected_id, &mut change_set);
                    }
                    change_set.structure_changed = true;
                    inverse_steps.push(Step::UpdateNamedStyle {
                        style_id,
                        style: previous,
                    });
                }
                Step::SetAnchors { anchors } => {
                    if self.anchors != anchors {
                        self.anchors = anchors;
                        change_set.structure_changed = true;
                    }
                }
                Step::MapSplitAnchors {
                    block_id,
                    offset,
                    new_block_id,
                } => {
                    self.anchors.map_split(block_id, offset, new_block_id);
                }
                Step::MapMergeAnchors {
                    block_id,
                    offset,
                    source_block_id,
                    source_offset,
                } => {
                    self.anchors
                        .map_merge_suffix(block_id, offset, source_block_id, source_offset);
                }
                Step::SetComponents { components } => {
                    if self.components != components {
                        let previous = std::mem::replace(&mut self.components, components);
                        let affected: Vec<_> = self
                            .collect_leaf_blocks()
                            .into_iter()
                            .filter(|block| {
                                block.kind.inline_content().is_some_and(|inline| {
                                    inline.objects.iter().any(|entry| {
                                        let InlineObject::Custom { kind, data } = &entry.object
                                        else {
                                            return false;
                                        };
                                        let Ok(payload) = data.as_json() else {
                                            return false;
                                        };
                                        match kind.as_ref() {
                                            crate::model::components::DROPDOWN_KIND => payload
                                                .get("definition_id")
                                                .and_then(serde_json::Value::as_str)
                                                .is_some_and(|id| {
                                                    previous.dropdowns.get(id)
                                                        != self.components.dropdowns.get(id)
                                                }),
                                            crate::model::components::VARIABLE_KIND => payload
                                                .get("variable_id")
                                                .and_then(serde_json::Value::as_str)
                                                .is_some_and(|id| {
                                                    previous.variables.get(id)
                                                        != self.components.variables.get(id)
                                                }),
                                            _ => false,
                                        }
                                    })
                                })
                            })
                            .map(|block| block.id)
                            .collect();
                        for block_id in affected {
                            if let Some(block) = self.find_block_mut(block_id) {
                                block.bump_version();
                            }
                            change_set.mark_dirty(block_id);
                            self.bump_ancestors_of_block(block_id, &mut change_set);
                        }
                        change_set.structure_changed = true;
                        inverse_steps.push(Step::SetComponents {
                            components: previous,
                        });
                    }
                }
                Step::SetListNumbering {
                    block_id,
                    numbering,
                } => {
                    let previous = self.ordered_lists.set(block_id, numbering);
                    if previous != numbering {
                        change_set.mark_dirty(block_id);
                        change_set.structure_changed = true;
                        inverse_steps.push(Step::SetListNumbering {
                            block_id,
                            numbering: previous,
                        });
                    }
                }
            }
        }

        if let Some(order) = original_block_order {
            self.repair_bookmarks_after_removal(&order);
        }
        inverse_steps.reverse();
        if let Some(anchors) = anchors_before
            && anchors != self.anchors
        {
            inverse_steps.push(Step::SetAnchors { anchors });
        }
        if !change_set.dirty_blocks.is_empty() || change_set.structure_changed {
            self.bump_sync_generation();
        }
        AppliedTransaction {
            change_set,
            inverse: Transaction {
                steps: inverse_steps,
                selection_before: tx.selection_after,
                selection_after: tx.selection_before,
            },
        }
    }
}
