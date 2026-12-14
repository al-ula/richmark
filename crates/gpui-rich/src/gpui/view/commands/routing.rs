use super::*;

impl RichDocumentView {
    pub(super) fn execute_command(
        &mut self,
        command: &RichCommand,
        source: CommandSource,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        if let Some(outcome) = self.execute_source_command(command, cx) {
            return outcome;
        }
        match command {
            RichCommand::SetHorizontalLayout(layout) => {
                let mut config = self.document.config.clone();
                config.horizontal_layout = *layout;
                self.execute_document_layout(config, cx)
            }
            RichCommand::SetMargins(margins) => {
                let mut config = self.document.config.clone();
                config.set_active_margins_pt(*margins);
                self.execute_document_layout(config, cx)
            }
            RichCommand::SetZoom(target_zoom) => self.apply_zoom(*target_zoom, cx),
            RichCommand::AdjustZoom(delta) => self.apply_zoom(self.zoom + *delta, cx),
            RichCommand::AdjustZoomAt {
                delta,
                viewport_x,
                viewport_y,
            } => self.apply_zoom_at(
                self.zoom + *delta,
                Some(Point::new(*viewport_x, *viewport_y)),
                cx,
            ),
            RichCommand::ResetZoom => self.apply_zoom(1.0, cx),
            RichCommand::ScrollBy { delta_x, delta_y } => {
                let viewport_width: f32 = self.last_viewport_bounds.size.width.into();
                let viewport_height: f32 = self.last_viewport_bounds.size.height.into();
                let horizontal =
                    resolve_horizontal_metrics(viewport_width, &self.document.config, self.zoom);
                let max_scroll_x = (horizontal.canvas_width - viewport_width).max(0.0);
                let max_scroll_y = (self.flow.total_height() - viewport_height).max(0.0);

                let next_x = (self.scroll_x - *delta_x).clamp(0.0, max_scroll_x);
                let next_y = (self.scroll_y - *delta_y).clamp(0.0, max_scroll_y);
                if (next_x - self.scroll_x).abs() < 0.01 && (next_y - self.scroll_y).abs() < 0.01 {
                    return CommandOutcome::NoOp;
                }
                self.scroll_x = next_x;
                self.scroll_y = next_y;
                cx.notify();
                CommandOutcome::Executed
            }
            RichCommand::ToggleDebugOverlay => {
                self.debug_overlay = !self.debug_overlay;
                cx.notify();
                CommandOutcome::Executed
            }
            RichCommand::SetSelection(selection) => {
                self.ime_preedit = None;
                self.history.break_coalescing();
                if self.update_selection(selection.as_deref().cloned(), cx) {
                    self.reset_caret_blink(cx);
                    CommandOutcome::Executed
                } else {
                    CommandOutcome::NoOp
                }
            }
            RichCommand::ClearSelection => {
                self.ime_preedit = None;
                self.history.break_coalescing();
                let dismissed = self.active_chip_popover.take().is_some()
                    || self.selected_image.take().is_some()
                    || self.pinned_hover_target.take().is_some();
                let cleared = self.update_selection(None, cx);
                if dismissed || cleared {
                    cx.notify();
                    CommandOutcome::Executed
                } else {
                    CommandOutcome::NoOp
                }
            }
            RichCommand::SelectAll => {
                self.ime_preedit = None;
                self.history.break_coalescing();
                let leaves = self.document.collect_leaf_blocks();
                let (Some(first), Some(last)) = (leaves.first(), leaves.last()) else {
                    return CommandOutcome::NoOp;
                };
                let end_offset = last
                    .kind
                    .inline_content()
                    .map(|inline| inline.text.len())
                    .unwrap_or(0);
                let (Some(anchor), Some(focus)) = (
                    self.document.doc_pos_for_block(first.id, 0),
                    self.document.doc_pos_for_block(last.id, end_offset),
                ) else {
                    return CommandOutcome::NoOp;
                };
                let next_selection = DocumentSelection::Text {
                    anchor,
                    focus,
                    affinity: Affinity::Downstream,
                    goal_x: None,
                    stored_marks: None,
                };
                if self.update_selection(Some(next_selection), cx) {
                    CommandOutcome::Executed
                } else {
                    CommandOutcome::NoOp
                }
            }
            RichCommand::SelectWordAt(position) => {
                self.ime_preedit = None;
                self.history.break_coalescing();
                let Some((word_start, word_end)) = self.word_bounds_at(position) else {
                    return CommandOutcome::NoOp;
                };
                let mut anchor_position = position.clone();
                anchor_position.offset = word_start;
                let mut focus_position = position.clone();
                focus_position.offset = word_end;
                let next_selection = DocumentSelection::Text {
                    anchor: anchor_position,
                    focus: focus_position,
                    affinity: Affinity::Downstream,
                    goal_x: None,
                    stored_marks: None,
                };
                if self.update_selection(Some(next_selection), cx) {
                    CommandOutcome::Executed
                } else {
                    CommandOutcome::NoOp
                }
            }
            RichCommand::MoveCaret {
                direction,
                unit,
                extend_selection,
            } => self.execute_move_caret(*direction, *unit, *extend_selection, cx),
            RichCommand::CopySelection => {
                let Some(item) = self.clipboard_item_for_selection() else {
                    return CommandOutcome::NoOp;
                };
                cx.write_to_clipboard(item);
                CommandOutcome::Executed
            }
            RichCommand::CopyCodeBlock(block_id) => self.execute_copy_code_block(*block_id, cx),
            RichCommand::ActivateCodeBlockLanguage { block_id } => {
                if !self
                    .document
                    .find_block(*block_id)
                    .is_some_and(|block| block.kind.code_block_data().is_some())
                {
                    return CommandOutcome::NoOp;
                }
                cx.emit(RichDocumentEvent::CodeBlockLanguageRequested {
                    block_id: *block_id,
                });
                self.toggle_code_block_language_picker(*block_id, cx);
                CommandOutcome::Executed
            }
            RichCommand::OpenLink(href) => {
                if href.is_empty() {
                    return CommandOutcome::NoOp;
                }
                cx.emit(RichDocumentEvent::LinkActivated { href: href.clone() });
                if self.open_external_links && is_external_uri(href) {
                    cx.open_url(href);
                }
                CommandOutcome::Executed
            }
            RichCommand::ActivateSmartChip {
                block_id,
                object_id,
            } => self.execute_activate_smart_chip(*block_id, *object_id, cx),
            RichCommand::ToggleHeadingCollapsed(heading_id) => {
                let Some(block) = self.document.find_block(*heading_id) else {
                    return CommandOutcome::NoOp;
                };
                if block.kind.heading_data().is_none() {
                    return CommandOutcome::NoOp;
                }
                let collapsed = !self.flow.heading_collapsed(block);
                let anchor = self.flow.capture_anchor(self.scroll_y);
                self.flow
                    .set_heading_collapsed_override(*heading_id, collapsed);
                self.resync_layout_with_anchor(anchor);
                self.refresh_search_matches();
                cx.notify();
                CommandOutcome::Executed
            }
            RichCommand::SetHeadingCollapseDefault {
                block_id,
                collapsed,
            } => {
                let transaction = Transaction::new(vec![Step::SetHeadingCollapseDefault {
                    block_id: *block_id,
                    collapsed: *collapsed,
                }]);
                self.commit_atomic(transaction, cx)
            }
            RichCommand::Undo => {
                self.ime_preedit = None;
                let anchor = self.flow.capture_anchor(self.scroll_y);
                let Some((change_set, restored_selection)) = self.history.undo(&mut self.document)
                else {
                    return CommandOutcome::NoOp;
                };
                if let Some(selection) = restored_selection {
                    self.update_selection(Some(selection), cx);
                }
                self.resync_layout_with_anchor(anchor);
                self.notify_transaction_applied(change_set, cx);
                self.reset_caret_blink(cx);
                self.ensure_caret_visible();
                cx.notify();
                CommandOutcome::Executed
            }
            RichCommand::Redo => {
                self.ime_preedit = None;
                let anchor = self.flow.capture_anchor(self.scroll_y);
                let Some((change_set, restored_selection)) = self.history.redo(&mut self.document)
                else {
                    return CommandOutcome::NoOp;
                };
                if let Some(selection) = restored_selection {
                    self.update_selection(Some(selection), cx);
                }
                self.resync_layout_with_anchor(anchor);
                self.notify_transaction_applied(change_set, cx);
                self.reset_caret_blink(cx);
                self.ensure_caret_visible();
                cx.notify();
                CommandOutcome::Executed
            }
            RichCommand::InsertText(text) => {
                if source == CommandSource::User && self.try_apply_input_rule(text, cx) {
                    CommandOutcome::Executed
                } else {
                    self.execute_insert_text_inner(text, cx)
                }
            }
            RichCommand::ReplaceText { range, text } => {
                self.execute_replace_text(Some(range), text, cx)
            }
            RichCommand::InsertInlineObject(object) => {
                self.execute_insert_inline_object(None, object.clone(), cx)
            }
            RichCommand::ReplaceWithInlineObject { range, object } => {
                self.execute_insert_inline_object(Some(range), object.clone(), cx)
            }
            RichCommand::ToggleChecklistItem(block_id) => {
                self.execute_toggle_checklist_item(*block_id, cx)
            }
            RichCommand::ResizeInlineImage {
                block_id,
                object_id,
                width_pt,
                height_pt,
            } => self.execute_resize_inline_image(*block_id, *object_id, *width_pt, *height_pt, cx),
            RichCommand::UpdateInlineImage {
                block_id,
                object_id,
                asset_id,
                alt,
            } => self.execute_update_inline_image(
                *block_id,
                *object_id,
                asset_id.clone(),
                alt.clone(),
                cx,
            ),
            RichCommand::DeleteInlineObject {
                block_id,
                object_id,
            } => self.execute_delete_inline_object(*block_id, *object_id, cx),
            RichCommand::Delete { direction, unit } => {
                self.execute_delete(*direction, *unit, source, cx)
            }
            RichCommand::SplitBlock => self.execute_split_block(cx),
            RichCommand::ExitBlock => self.execute_exit_block(cx),
            RichCommand::InsertSoftBreak => self.execute_insert_soft_break(cx),
            RichCommand::Indent => self.execute_indent(source, cx),
            RichCommand::Outdent => self.execute_outdent(source, cx),
            RichCommand::ToggleMark(mark) => self.execute_toggle_mark(*mark, cx),
            RichCommand::SetInlineStyle(style) => self.execute_set_inline_style(style, cx),
            RichCommand::ClearFormatting => self.execute_clear_formatting(cx),
            RichCommand::AdjustFontSize(delta_pt) => self.execute_adjust_font_size(*delta_pt, cx),
            RichCommand::SetLink(target) => self.execute_set_link(target.clone(), cx),
            RichCommand::UpdateLinkRange {
                block_id,
                range,
                text,
                target,
            } => self.execute_update_link_range(
                *block_id,
                range.clone(),
                text.clone(),
                target.clone(),
                cx,
            ),
            RichCommand::SetBlockStyle(style) => self.execute_set_block_style(style, cx),
            RichCommand::UpdateNamedStyle { style_id, style } => {
                self.execute_update_named_style(*style_id, style.clone(), cx)
            }
            RichCommand::SetHeading(level) => self.execute_set_heading(*level, cx),
            RichCommand::ToggleList(list_kind) => self.execute_toggle_list(*list_kind, cx),
            RichCommand::ToggleBlockquote => self.execute_toggle_blockquote(cx),
            RichCommand::ToggleCodeBlock => self.execute_toggle_code_block(cx),
            RichCommand::SetCodeBlockLanguage(language) => {
                self.execute_set_code_block_language(language.clone(), cx)
            }
            RichCommand::SetCodeBlockLanguageFor { block_id, language } => {
                self.execute_set_code_block_language_for(*block_id, language.clone(), cx)
            }
            RichCommand::InsertHorizontalRule => self.execute_insert_horizontal_rule(cx),
            RichCommand::DeleteBlock { block_id } => self.execute_delete_block(*block_id, cx),
            RichCommand::InsertTable {
                rows,
                columns,
                with_header,
            } => self.execute_insert_table(*rows, *columns, *with_header, cx),
            RichCommand::SetTextAlign(align) => self.execute_set_text_align(*align, cx),
            RichCommand::PasteHtml { html, plain_text } => {
                self.execute_paste_html(html, plain_text.as_deref(), source, cx)
            }
            RichCommand::PasteFragment {
                fragment,
                html_fallback,
                plain_text,
            } => {
                if fragment.is_empty() {
                    if let Some(html) = html_fallback.as_deref() {
                        self.execute_paste_html(html, plain_text.as_deref(), source, cx)
                    } else if let Some(plain) = plain_text.as_deref() {
                        self.execute_paste_text(plain, source, cx)
                    } else {
                        CommandOutcome::NoOp
                    }
                } else {
                    self.execute_paste_fragment(fragment.clone(), plain_text.as_deref(), source, cx)
                }
            }
            RichCommand::PasteText(text) => self.execute_paste_text(text, source, cx),
            RichCommand::SetTableColumns { table_id, columns } => {
                self.execute_set_table_columns(*table_id, columns.clone(), cx)
            }
            RichCommand::InsertTableRow { after } => self.execute_insert_table_row(*after, cx),
            RichCommand::DeleteTableRow => self.execute_delete_table_row(cx),
            RichCommand::InsertTableColumn { after } => {
                self.execute_insert_table_column(*after, cx)
            }
            RichCommand::DeleteTableColumn => self.execute_delete_table_column(cx),
            RichCommand::MergeTableCells => self.execute_merge_table_cells(cx),
            RichCommand::SplitTableCell => self.execute_split_table_cell(cx),
            RichCommand::NavigateTableCell { forward } => {
                self.execute_navigate_table_cell(*forward, source, cx)
            }
            RichCommand::Navigation(command) => self.execute_navigation_command_inner(command, cx),
            RichCommand::Grid(command) => self.execute_grid_command(command, cx),
            RichCommand::Component(command) => {
                components::execute_component_command(self, command, cx)
            }
            RichCommand::Structure(command) => self.execute_structure_command(command, cx),
            RichCommand::Anchor(command) => self.execute_anchor_command(command, cx),
            RichCommand::Extension(invocation) => self.execute_extension_command(invocation, cx),
        }
    }

    pub(super) fn execute_document_layout(
        &mut self,
        config: crate::model::style::DocumentLayoutConfig,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        if self.source.is_some() {
            if self.document.config == config {
                return CommandOutcome::NoOp;
            }
            let anchor = self.flow.capture_anchor(self.scroll_y);
            self.document.config = config;
            self.flow.invalidate_all();
            self.resync_layout_with_anchor(anchor);
            cx.notify();
            return CommandOutcome::Executed;
        }
        self.commit_atomic(
            Transaction::new(vec![Step::SetDocumentLayout(Box::new(config))]),
            cx,
        )
    }

    pub(super) fn commit_atomic(
        &mut self,
        transaction: Transaction,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        if self
            .apply_transaction(transaction, true, cx)
            .document_changed()
        {
            CommandOutcome::Executed
        } else {
            CommandOutcome::NoOp
        }
    }
}
