use super::*;

impl RichDocumentView {
    pub(in super::super) fn active_text_selection(
        &self,
    ) -> Option<(DocPos, DocPos, Option<crate::model::style::InlineStyle>)> {
        match self.selection.as_ref()? {
            DocumentSelection::Text {
                anchor,
                focus,
                stored_marks,
                ..
            } => Some((anchor.clone(), focus.clone(), stored_marks.clone())),
            DocumentSelection::TableCells {
                table_id,
                anchor_cell,
                ..
            } => {
                let pos = self.first_pos_in_table_cell(*table_id, *anchor_cell)?;
                Some((pos.clone(), pos, None))
            }
        }
    }

    pub(in super::super) fn first_pos_in_table_cell(
        &self,
        table_id: BlockId,
        cell_coords: (usize, usize),
    ) -> Option<DocPos> {
        let table = self.document.find_block(table_id)?.kind.table_block()?;
        let (_, placements, occupancy) = table.resolve_grid();
        let placement_idx = occupancy
            .get(cell_coords.0)
            .and_then(|row| row.get(cell_coords.1))
            .and_then(|slot| *slot)?;
        let placement = placements.get(placement_idx)?;
        let first_block = table
            .rows
            .get(placement.row_index)?
            .cells
            .get(placement.cell_index)?
            .blocks
            .first()?;
        self.document.doc_pos_for_block(first_block.id, 0)
    }

    pub(super) fn ordered_positions(&self, first: &DocPos, second: &DocPos) -> (DocPos, DocPos) {
        if first.leaf_block_id() == second.leaf_block_id() {
            return if first.offset <= second.offset {
                (first.clone(), second.clone())
            } else {
                (second.clone(), first.clone())
            };
        }
        if let (Some(first_id), Some(second_id)) = (first.leaf_block_id(), second.leaf_block_id())
            && let (Some(first_top), Some(second_top)) = (
                self.document.top_level_index(first_id),
                self.document.top_level_index(second_id),
            )
        {
            return if (first_top, first.offset) <= (second_top, second.offset) {
                (first.clone(), second.clone())
            } else {
                (second.clone(), first.clone())
            };
        }
        let leaves = self.document.collect_leaf_blocks();
        let first_index = first
            .leaf_block_id()
            .and_then(|id| leaves.iter().position(|block| block.id == id))
            .unwrap_or(0);
        let second_index = second
            .leaf_block_id()
            .and_then(|id| leaves.iter().position(|block| block.id == id))
            .unwrap_or(0);
        if (first_index, first.offset) <= (second_index, second.offset) {
            (first.clone(), second.clone())
        } else {
            (second.clone(), first.clone())
        }
    }

    pub(super) fn step_horizontal(
        &self,
        pos: &DocPos,
        direction: MoveDirection,
        by_word: bool,
    ) -> Option<DocPos> {
        let leaf_id = pos.leaf_block_id()?;
        let inline = self.document.find_block(leaf_id)?.kind.inline_content()?;
        let offset = pos.offset.min(inline.len());

        match direction {
            MoveDirection::Backward | MoveDirection::Up => {
                if offset > 0 {
                    let next_offset = if by_word {
                        previous_word_boundary(&inline.text, offset)
                    } else {
                        previous_grapheme_boundary(&inline.text, offset)
                    };
                    let mut next = pos.clone();
                    next.offset = next_offset;
                    Some(next)
                } else {
                    let visible_leaves = self.flow.visible_leaf_blocks(&self.document);
                    let current_index = visible_leaves
                        .iter()
                        .position(|block| block.id == leaf_id)?;
                    let prev_leaf = visible_leaves.get(current_index.checked_sub(1)?)?;
                    let prev_len = prev_leaf
                        .kind
                        .inline_content()
                        .map(|content| content.len())
                        .unwrap_or(0);
                    self.document.doc_pos_for_block(prev_leaf.id, prev_len)
                }
            }
            MoveDirection::Forward | MoveDirection::Down => {
                if offset < inline.len() {
                    let next_offset = if by_word {
                        next_word_boundary(&inline.text, offset)
                    } else {
                        next_grapheme_boundary(&inline.text, offset)
                    };
                    let mut next = pos.clone();
                    next.offset = next_offset;
                    Some(next)
                } else {
                    let visible_leaves = self.flow.visible_leaf_blocks(&self.document);
                    let current_index = visible_leaves
                        .iter()
                        .position(|block| block.id == leaf_id)?;
                    let next_leaf = visible_leaves.get(current_index + 1)?;
                    self.document.doc_pos_for_block(next_leaf.id, 0)
                }
            }
        }
    }

    pub(in super::super) fn ensure_caret_visible(&mut self) {
        let viewport_width: f32 = self.last_viewport_bounds.size.width.into();
        let viewport_height: f32 = self.last_viewport_bounds.size.height.into();
        if viewport_width <= 1.0 || viewport_height <= 1.0 {
            return;
        }
        let Some(DocumentSelection::Text {
            focus, affinity, ..
        }) = self.selection.as_ref()
        else {
            return;
        };

        let (caret_top, caret_bottom) = self
            .flow
            .cached_caret_rect(focus, *affinity, &self.document, viewport_width, self.zoom)
            .map(|rect| (rect.y, rect.bottom()))
            .or_else(|| {
                self.flow
                    .block_canvas_y(focus, &self.document)
                    .map(|y| (y, y + 24.0))
            })
            .unwrap_or((0.0, 0.0));

        let max_scroll_y = (self.flow.total_height() - viewport_height).max(0.0);
        if caret_top < self.scroll_y + CARET_SCROLL_MARGIN_PX {
            self.scroll_y = (caret_top - CARET_SCROLL_MARGIN_PX).clamp(0.0, max_scroll_y);
        } else if caret_bottom > self.scroll_y + viewport_height - CARET_SCROLL_MARGIN_PX {
            self.scroll_y =
                (caret_bottom - viewport_height + CARET_SCROLL_MARGIN_PX).clamp(0.0, max_scroll_y);
        }
    }

    pub(in super::super) fn update_selection(
        &mut self,
        next_selection: Option<DocumentSelection>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.selection == next_selection {
            return false;
        }
        self.pending_reveal = None;
        self.selection = next_selection;
        if let Some(PinnedHoverTarget::Block(block_id)) = self.pinned_hover_target
            && self
                .document
                .find_block(block_id)
                .is_some_and(|block| block.kind.code_block_data().is_some())
        {
            let focus_in_code_block = matches!(
                &self.selection,
                Some(DocumentSelection::Text { focus, .. }) if focus.leaf_block_id() == Some(block_id)
            );
            if !focus_in_code_block {
                self.pinned_hover_target = None;
            }
        }
        self.refresh_source_reveal();
        self.dismiss_overlays_where(|spec| spec.dismiss.on_selection_change, cx);
        self.sync_selection_toolbar(cx);
        cx.emit(RichDocumentEvent::SelectionChanged {
            selection: self.selection.clone().map(Box::new),
        });
        cx.notify();
        true
    }

    pub(in super::super) fn notify_transaction_applied(
        &mut self,
        change_set: ChangeSet,
        cx: &mut Context<Self>,
    ) {
        self.document_revision = self.document_revision.wrapping_add(1);
        self.prune_stale_pinned_hover_target();
        self.refresh_search_matches();
        self.dismiss_hover_popup(cx);
        self.dismiss_overlays_where(|spec| spec.dismiss.on_document_edit, cx);
        for (_, middleware) in &mut self.middleware {
            middleware.after_transaction(&change_set, &self.document, self.selection.as_ref());
        }
        cx.emit(RichDocumentEvent::DocumentMutated { change_set });
    }
}
