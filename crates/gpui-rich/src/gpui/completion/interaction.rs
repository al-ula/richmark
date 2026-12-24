use super::*;

impl RichDocumentView {
    pub(crate) fn reconcile_completion_with_selection(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &self.completion.active_session else {
            return;
        };
        let still_inside = match &self.selection {
            Some(DocumentSelection::Text { anchor, focus, .. }) if anchor == focus => {
                focus.leaf_block_id() == Some(session.block_id)
                    && focus.offset >= session.query_start
                    && focus.offset <= session.caret_offset
            }
            _ => false,
        };
        if !still_inside {
            self.dismiss_completion(cx);
        }
    }

    pub(crate) fn select_completion_index(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(session) = self.completion.active_session.as_mut() else {
            return;
        };
        if index < session.merged_items.len() && session.selected_index != index {
            session.selected_index = index;
            session.user_navigated = true;
            session.ensure_selected_in_window();
            cx.notify();
        }
    }

    pub(crate) fn handle_completion_overlay_key(
        &mut self,
        action: OverlayKeyAction,
        cx: &mut Context<Self>,
    ) -> OverlayKeyResult {
        let scroll_handle = self.completion.scroll_handle.clone();
        let Some(session) = self.completion.active_session.as_mut() else {
            return OverlayKeyResult::PassThrough;
        };
        match action {
            OverlayKeyAction::Up | OverlayKeyAction::ShiftTab => {
                session.move_selection(-1);
                scroll_handle.scroll_to_item(session.list_child_index_for_selected());
                cx.notify();
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Down => {
                session.move_selection(1);
                scroll_handle.scroll_to_item(session.list_child_index_for_selected());
                cx.notify();
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::PageUp => {
                session.move_selection(-(session.visible_rows as isize));
                scroll_handle.scroll_to_item(session.list_child_index_for_selected());
                cx.notify();
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::PageDown => {
                session.move_selection(session.visible_rows as isize);
                scroll_handle.scroll_to_item(session.list_child_index_for_selected());
                cx.notify();
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Left
            | OverlayKeyAction::Right
            | OverlayKeyAction::ZoomIn
            | OverlayKeyAction::ZoomOut
            | OverlayKeyAction::ZoomReset => OverlayKeyResult::PassThrough,
            OverlayKeyAction::Escape => {
                self.dismiss_completion(cx);
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Tab | OverlayKeyAction::Enter => {
                let should_accept =
                    should_accept_on_key(action, session.accept_keys, session.user_navigated);
                let has_items = !session.merged_items.is_empty();
                let selected_index = session.selected_index;
                if should_accept && has_items {
                    self.accept_completion_at_with_key(
                        selected_index,
                        action == OverlayKeyAction::Tab,
                        cx,
                    );
                    OverlayKeyResult::Handled
                } else if action == OverlayKeyAction::Enter {
                    self.dismiss_completion(cx);
                    OverlayKeyResult::PassThrough
                } else {
                    OverlayKeyResult::PassThrough
                }
            }
        }
    }

    pub(crate) fn accept_completion_at(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        self.accept_completion_at_with_key(index, false, cx)
    }

    pub(crate) fn accept_completion_at_with_key(
        &mut self,
        index: usize,
        via_tab: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(session) = self.completion.active_session.take() else {
            return false;
        };
        self.overlays
            .remove(&OverlayId::new(COMPLETION_MENU_OVERLAY_ID));
        let Some(resolved) = session.merged_items.get(index).cloned() else {
            cx.notify();
            return false;
        };

        let block_id = session.block_id;
        let replace_range = session.replace_range();
        let current_text_len = self
            .document
            .find_block(block_id)
            .and_then(|block| block.kind.inline_content())
            .map(|inline| inline.text.len())
            .unwrap_or(0);
        let safe_start = replace_range.start.min(current_text_len);
        let safe_end = replace_range.end.clamp(safe_start, current_text_len);
        let safe_range = safe_start..safe_end;

        let provider_ref = self
            .completion
            .providers
            .iter()
            .find(|registered| registered.provider.id() == resolved.provider_id)
            .map(|registered| Rc::clone(&registered.provider));

        let range = self
            .document
            .doc_pos_for_block(block_id, safe_range.start)
            .zip(self.document.doc_pos_for_block(block_id, safe_range.end))
            .map(|(start, end)| start..end);
        self.completion.suppress_retrigger = true;

        let chosen_accept = if via_tab {
            resolved
                .item
                .tab_accept
                .clone()
                .unwrap_or_else(|| resolved.item.accept.clone())
        } else {
            resolved.item.accept.clone()
        };
        let keep_open = matches!(chosen_accept, CompletionAccept::CompleteInput(_));

        let accepted_outcome = match chosen_accept {
            CompletionAccept::ReplaceText(text) | CompletionAccept::CompleteInput(text) => {
                match range {
                    Some(range) => self.dispatch_command(
                        RichCommand::ReplaceText {
                            range: Box::new(range),
                            text,
                        },
                        cx,
                    ),
                    None => CommandOutcome::NoOp,
                }
            }
            CompletionAccept::ReplaceWithInlineObject(object) => match range {
                Some(range) => self.dispatch_command(
                    RichCommand::ReplaceWithInlineObject {
                        range: Box::new(range),
                        object,
                    },
                    cx,
                ),
                None => CommandOutcome::NoOp,
            },
            CompletionAccept::RunCommand {
                command,
                delete_trigger,
            } => match range {
                _ if !delete_trigger || safe_range.is_empty() => self.dispatch_command(command, cx),
                Some(range) => self.dispatch_completion_command(command, &range, cx),
                None => CommandOutcome::NoOp,
            },
        };

        self.completion.suppress_retrigger = false;
        if keep_open && accepted_outcome == CommandOutcome::Executed {
            self.evaluate_completions(false, cx);
        }
        cx.notify();

        if accepted_outcome == CommandOutcome::Executed {
            if !keep_open && let Some(provider) = provider_ref {
                provider.on_accept(&CompletionAcceptContext {
                    session_id: session.session_id,
                    block_id,
                    trigger: &session.trigger,
                    item: &resolved.item,
                });
            }
            true
        } else {
            false
        }
    }

    pub(crate) fn active_completion_inline_preview(
        &self,
    ) -> Option<(BlockId, usize, Affinity, String)> {
        let session = self.completion.active_session.as_ref()?;
        let preview = session
            .selected_item()?
            .item
            .inline_preview
            .as_ref()
            .filter(|text| !text.is_empty())?;
        let (focus, affinity) = match self.selection.as_ref()? {
            DocumentSelection::Text {
                anchor,
                focus,
                affinity,
                ..
            } if anchor == focus => (focus, *affinity),
            _ => return None,
        };
        if focus.leaf_block_id() != Some(session.block_id) {
            return None;
        }
        Some((session.block_id, focus.offset, affinity, preview.clone()))
    }

    pub(super) fn filter_items_for_policy(
        &self,
        items: Vec<CompletionItem>,
    ) -> Vec<CompletionItem> {
        items
            .into_iter()
            .filter(|item| {
                if !self.policy().editing.enabled && item.accept.requires_editing() {
                    return false;
                }
                if let CompletionAccept::RunCommand { command, .. } = &item.accept
                    && self.is_command_disabled(command.command_id())
                {
                    return false;
                }
                true
            })
            .collect()
    }

    pub(super) fn evaluate_completions(
        &mut self,
        manual_invoke: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.ime_preedit.is_some() || self.completion.providers.is_empty() {
            self.dismiss_completion(cx);
            return false;
        }
        let Some((block_id, caret_offset)) = (match &self.selection {
            Some(DocumentSelection::Text { anchor, focus, .. }) if anchor == focus => {
                focus.leaf_block_id().map(|id| (id, focus.offset))
            }
            _ => None,
        }) else {
            self.dismiss_completion(cx);
            return false;
        };

        let Some(block) = self.document.find_block(block_id) else {
            self.dismiss_completion(cx);
            return false;
        };
        let Some(inline) = block.kind.inline_content() else {
            self.dismiss_completion(cx);
            return false;
        };
        let block_text = &inline.text;
        let block_kind = &block.kind;

        // 1. Find best matching prefix trigger (closest trigger_start to the caret), merging all
        // providers that match the exact same prefix and start offset.
        let mut best_prefix: Option<(DetectedTrigger, Vec<usize>)> = None;
        for (provider_index, registered) in self.completion.providers.iter().enumerate() {
            if !registered.provider.block_scope().matches(block_kind) {
                continue;
            }
            for trigger in registered.provider.triggers() {
                if let CompletionTrigger::Prefix {
                    prefix,
                    boundary,
                    allow_spaces,
                    closed_by,
                } = trigger
                    && let Some(detected) = match_prefix_trigger(
                        block_text,
                        caret_offset,
                        prefix.as_ref(),
                        *boundary,
                        *allow_spaces,
                        closed_by.as_deref(),
                    )
                {
                    match &mut best_prefix {
                        None => {
                            best_prefix = Some((detected, vec![provider_index]));
                        }
                        Some((current, indices)) => {
                            let detected_rank = (
                                detected.query_start,
                                detected.query_start.saturating_sub(detected.trigger_start),
                            );
                            let current_rank = (
                                current.query_start,
                                current.query_start.saturating_sub(current.trigger_start),
                            );
                            if detected_rank > current_rank {
                                *current = detected;
                                indices.clear();
                                indices.push(provider_index);
                            } else if detected_rank == current_rank
                                && detected.trigger == current.trigger
                                && !indices.contains(&provider_index)
                            {
                                indices.push(provider_index);
                            }
                        }
                    }
                }
            }
        }

        // 2. Fallback to manual triggers (explicit invoke or continuing an active manual session).
        let continuing_manual = self.completion.active_session.as_ref().and_then(|session| {
            if session.trigger == CompletionTriggerKind::Manual
                && session.block_id == block_id
                && caret_offset >= session.trigger_start
            {
                let query = block_text.get(session.trigger_start..caret_offset)?;
                if !query.chars().any(char::is_whitespace) && !query.contains('\u{FFFC}') {
                    return Some(DetectedTrigger {
                        trigger: CompletionTriggerKind::Manual,
                        trigger_start: session.trigger_start,
                        query_start: session.trigger_start,
                        caret_offset,
                        allow_spaces: false,
                    });
                }
            }
            None
        });

        let selected_match: Option<(DetectedTrigger, Vec<usize>)> = if let Some(prefix_match) =
            best_prefix
        {
            Some(prefix_match)
        } else if manual_invoke || continuing_manual.is_some() {
            let detected =
                continuing_manual.or_else(|| match_manual_trigger(block_text, caret_offset));
            detected.and_then(|detected| {
                let mut indices = Vec::new();
                for (provider_index, registered) in self.completion.providers.iter().enumerate() {
                    if !registered.provider.block_scope().matches(block_kind) {
                        continue;
                    }
                    if registered.provider.triggers().iter().any(|trigger| {
                        matches!(
                            trigger,
                            CompletionTrigger::Manual | CompletionTrigger::WordPrefix { .. }
                        )
                    }) {
                        indices.push(provider_index);
                    }
                }
                (!indices.is_empty()).then_some((detected, indices))
            })
        } else {
            // 3. Automatic word-prefix triggers (for example code block symbol completions).
            let mut word_match: Option<(DetectedTrigger, Vec<usize>)> = None;
            for (provider_index, registered) in self.completion.providers.iter().enumerate() {
                if !registered.provider.block_scope().matches(block_kind) {
                    continue;
                }
                for trigger in registered.provider.triggers() {
                    if let CompletionTrigger::WordPrefix { min_chars } = trigger
                        && let Some(detected) =
                            match_word_prefix_trigger(block_text, caret_offset, *min_chars)
                    {
                        match &mut word_match {
                            None => word_match = Some((detected, vec![provider_index])),
                            Some((current, indices))
                                if current.trigger_start == detected.trigger_start =>
                            {
                                if !indices.contains(&provider_index) {
                                    indices.push(provider_index);
                                }
                            }
                            Some(_) => {}
                        }
                    }
                }
            }
            word_match
        };

        let Some((detected, provider_indices)) = selected_match else {
            self.dismiss_completion(cx);
            return false;
        };

        let query = block_text
            .get(detected.query_start..detected.caret_offset)
            .unwrap_or("")
            .to_owned();
        let query = query.as_str();

        let same_session = self
            .completion
            .active_session
            .as_ref()
            .is_some_and(|session| {
                session.block_id == block_id
                    && session.trigger == detected.trigger
                    && session.trigger_start == detected.trigger_start
            });

        let (session_id, query_revision, preserve_key, user_navigated) = if same_session {
            if let Some(existing) = self.completion.active_session.as_ref() {
                (
                    existing.session_id,
                    existing.query_revision.saturating_add(1),
                    existing
                        .selected_item()
                        .map(|entry| (entry.provider_id, entry.item.id.clone())),
                    existing.user_navigated,
                )
            } else {
                (self.completion.allocate_session_id(), 1, None, false)
            }
        } else {
            (self.completion.allocate_session_id(), 1, None, false)
        };

        let weak_view = cx.entity().downgrade();
        let mut slices = Vec::with_capacity(provider_indices.len());
        let mut header_title: Option<String> = None;
        let mut header_priority = i32::MIN;
        let mut accept_keys = match detected.trigger {
            CompletionTriggerKind::WordPrefix => CompletionAcceptKeys::TabOrSelectedEnter,
            CompletionTriggerKind::Prefix(_) | CompletionTriggerKind::Manual => {
                CompletionAcceptKeys::TabOrEnter
            }
        };
        let mut accept_priority = i32::MIN;

        let context = CompletionQueryContext {
            session_id,
            query_revision,
            block_id,
            block_kind,
            trigger: detected.trigger.clone(),
            query,
            trigger_start: detected.trigger_start,
            caret_offset: detected.caret_offset,
            document: &self.document,
            selection: self.selection.as_ref(),
            source_text: self.source_buffer().map(|buffer| buffer.text()),
        };

        for provider_index in provider_indices {
            let Some(registered) = self.completion.providers.get(provider_index) else {
                continue;
            };
            let priority = registered.provider.priority();
            if priority >= header_priority
                && let Some(title) = registered.provider.header_title_for(&context)
            {
                header_priority = priority;
                header_title = Some(title);
            }
            if priority >= accept_priority {
                accept_priority = priority;
                accept_keys = registered.provider.accept_keys();
            }
            let result = registered.provider.query(&context, weak_view.clone(), cx);
            let (items, pending) = match result {
                CompletionQueryResult::Ready(items) => (items, false),
                CompletionQueryResult::Pending { initial } => (initial, true),
            };
            let filtered = self.filter_items_for_policy(items);
            slices.push(ProviderSlice {
                provider_id: registered.provider.id(),
                priority,
                pending,
                items: filtered,
            });
        }

        let mut session = ActiveCompletionSession {
            session_id,
            query_revision,
            block_id,
            trigger: detected.trigger,
            trigger_start: detected.trigger_start,
            query_start: detected.query_start,
            caret_offset: detected.caret_offset,
            header_title: header_title.unwrap_or_else(|| "Completions".to_owned()),
            accept_keys,
            user_navigated,
            slices,
            merged_items: Vec::new(),
            selected_index: 0,
            scroll_offset: 0,
            visible_rows: self.completion.menu_config.visible_rows.max(1),
            menu_width: self.completion.menu_config.width.max(1.0),
        };
        session.rebuild_merged_preserving_selection(preserve_key);

        if session.merged_items.is_empty() && !session.is_loading() {
            self.dismiss_completion(cx);
            return false;
        }

        let Some(anchor_pos) = self
            .document
            .doc_pos_for_block(block_id, detected.trigger_start)
        else {
            self.dismiss_completion(cx);
            return false;
        };

        let selected_child = session.list_child_index_for_selected();
        let reset_scroll = session.selected_index == 0;
        self.completion.active_session = Some(session);
        if reset_scroll {
            self.completion
                .scroll_handle
                .set_offset(point(px(0.0), px(0.0)));
        } else {
            self.completion.scroll_handle.scroll_to_item(selected_child);
        }
        let spec =
            build_completion_overlay_spec(anchor_pos, self.completion.custom_renderer.clone());
        self.set_overlay(spec, cx);
        true
    }
}
