use super::*;

/// Evaluates whether a key action should be consumed by an active completion session.
pub(crate) fn should_accept_on_key(
    action: OverlayKeyAction,
    accept_keys: CompletionAcceptKeys,
    user_navigated: bool,
) -> bool {
    match action {
        OverlayKeyAction::Tab => true,
        OverlayKeyAction::Enter => match accept_keys {
            CompletionAcceptKeys::TabOnly => false,
            CompletionAcceptKeys::TabOrEnter => true,
            CompletionAcceptKeys::TabOrSelectedEnter => user_navigated,
        },
        _ => false,
    }
}

/// Builds the Layer A [`OverlaySpec`] mounting the active completion menu.
pub(crate) fn build_completion_overlay_spec(
    anchor_pos: crate::model::selection::DocPos,
    custom_renderer: Option<CompletionMenuRenderer>,
) -> OverlaySpec {
    OverlaySpec::new(
        OverlayId::new(COMPLETION_MENU_OVERLAY_ID),
        OverlayAnchor::DocPos {
            pos: anchor_pos,
            affinity: Affinity::Downstream,
        },
        move |context, window, cx| {
            let (session_opt, scroll_handle) = {
                let view = context.view.read(cx);
                (
                    view.completion.active_session.clone(),
                    view.completion.scroll_handle.clone(),
                )
            };
            let Some(session) = session_opt else {
                return div().into_any_element();
            };
            if let Some(renderer) = &custom_renderer {
                let snapshot = CompletionMenuSnapshot {
                    session_id: session.session_id,
                    query_revision: session.query_revision,
                    header_title: &session.header_title,
                    loading: session.is_loading(),
                    accept_keys: session.accept_keys,
                    user_navigated: session.user_navigated,
                    items: &session.merged_items,
                    selected_index: session.selected_index,
                    scroll_offset: session.scroll_offset,
                    visible_rows: session.visible_rows,
                };
                return renderer(&snapshot, context, window, cx);
            }
            build_default_completion_menu(
                &session,
                &scroll_handle,
                context.theme,
                context.view.clone(),
                window,
            )
        },
    )
    .with_placement(OverlayPlacement::below_start())
    .with_z_layer(OverlayZLayer::Menu)
    .with_dismiss_policy(OverlayDismissPolicy::menu())
    .with_key_handler(|action, view, _window, cx| view.handle_completion_overlay_key(action, cx))
}

fn build_highlighted_label(label: &str, match_indices: &[usize], theme: &RichTheme) -> AnyElement {
    let text_size = px(theme.ui.text_sm);
    if match_indices.is_empty() {
        return div()
            .whitespace_nowrap()
            .text_size(text_size)
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.canvas.text)
            .child(label.to_owned())
            .into_any_element();
    }

    let mut row = div()
        .flex()
        .items_center()
        .whitespace_nowrap()
        .text_size(text_size);
    let mut current_text = String::new();
    let mut current_matched = false;

    for (char_index, character) in label.chars().enumerate() {
        let is_matched =
            match_indices.binary_search(&char_index).is_ok() || match_indices.contains(&char_index);
        if current_text.is_empty() {
            current_matched = is_matched;
            current_text.push(character);
        } else if is_matched == current_matched {
            current_text.push(character);
        } else {
            let segment = std::mem::take(&mut current_text);
            row = row.child(
                div()
                    .font_weight(if current_matched {
                        FontWeight::BOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if current_matched {
                        theme.ui.item_selected_foreground
                    } else {
                        theme.canvas.text
                    })
                    .child(segment),
            );
            current_matched = is_matched;
            current_text.push(character);
        }
    }
    if !current_text.is_empty() {
        row = row.child(
            div()
                .font_weight(if current_matched {
                    FontWeight::BOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if current_matched {
                    theme.ui.item_selected_foreground
                } else {
                    theme.canvas.text
                })
                .child(current_text),
        );
    }
    row.into_any_element()
}

fn build_default_completion_menu(
    session: &ActiveCompletionSession,
    scroll_handle: &ScrollHandle,
    theme: &RichTheme,
    view: Entity<RichDocumentView>,
    window: &Window,
) -> AnyElement {
    let viewport = window.viewport_size();
    let max_menu_width = px(session.menu_width).min(viewport.width.max(px(1.0)));
    let max_list_height = px((session.visible_rows.max(1) as f32 * 30.0)
        .min((f32::from(viewport.height) - 24.0).max(30.0)));
    let shadow = theme.ui.popover_shadow.clone();
    let pad_xs = theme.ui.spacing_xs;
    let pad_sm = theme.ui.spacing_sm;
    let text_xs = theme.ui.text_xs;
    let text_sm = theme.ui.text_sm;
    let selected_bg = theme.ui.item_selected_background;
    let hover_bg = theme.ui.item_hover_background;

    let mut list_items = div()
        .id("rich-completion-list")
        .max_h(max_list_height)
        .overflow_y_scroll()
        .track_scroll(scroll_handle)
        .flex()
        .flex_col()
        .gap(px((pad_xs * 0.5).max(2.0)));

    if session.merged_items.is_empty() {
        let empty_text = if session.is_loading() {
            "Searching…"
        } else {
            "No matching items"
        };
        list_items = list_items.child(
            div()
                .px(px((pad_sm * 1.25).max(8.0)))
                .py(px(theme.ui.spacing_md))
                .text_size(px(text_sm))
                .text_color(theme.canvas.muted_text)
                .child(empty_text),
        );
    } else {
        let mut previous_category: Option<&str> = None;
        for (absolute_index, entry) in session.merged_items.iter().enumerate() {
            let category = entry.item.category.as_deref();
            if category != previous_category {
                if let Some(category) = category {
                    list_items = list_items.child(
                        div()
                            .px(px(pad_sm))
                            .pt(px((pad_xs * 1.25).max(4.0)))
                            .pb(px((pad_xs * 0.5).max(2.0)))
                            .text_size(px((text_xs - 0.5).max(9.0)))
                            .text_color(theme.canvas.muted_text)
                            .child(category.to_owned()),
                    );
                }
                previous_category = category;
            }
            let is_selected = absolute_index == session.selected_index;
            let view_for_click = view.clone();
            let view_for_hover = view.clone();

            let label =
                build_highlighted_label(&entry.item.label, &entry.item.match_indices, theme);

            let label_with_hint: AnyElement = if let Some(command_hint) = &entry.item.command_hint {
                div()
                    .flex()
                    .items_center()
                    .gap(px(pad_sm))
                    .min_w_0()
                    .child(label)
                    .child(
                        div()
                            .whitespace_nowrap()
                            .text_size(px((text_xs - 0.5).max(9.5)))
                            .text_color(theme.canvas.muted_text)
                            .child(command_hint.clone()),
                    )
                    .into_any_element()
            } else {
                label
            };

            let left_content: AnyElement = if let Some(icon) = &entry.item.icon {
                div()
                    .flex()
                    .items_center()
                    .gap(px(pad_sm))
                    .min_w_0()
                    .child(crate::gpui::color_glyphs::render_emoji_element(
                        icon.as_ref(),
                        16.0,
                        &theme.ui.font_family,
                        window,
                    ))
                    .child(label_with_hint)
                    .into_any_element()
            } else {
                label_with_hint
            };

            let mut row = gpui_kit::base::Button::new(("rich-completion-row", absolute_index))
                .focusable(false)
                .selected(is_selected)
                .w_full()
                .flex_shrink_0()
                .px(px(pad_sm))
                .py(px((pad_xs * 1.25).max(4.0)))
                .rounded(px(theme.ui.control_radius))
                .cursor_pointer()
                .justify_between()
                .gap(px((pad_sm * 2.0).max(16.0)))
                .styles(move |styles| styles.selected(move |style| style.bg(selected_bg)))
                .hover(move |style| {
                    if is_selected {
                        style
                    } else {
                        style.bg(hover_bg)
                    }
                })
                .on_hover(move |hovered, _window, cx| {
                    if *hovered {
                        view_for_hover.update(cx, |this, cx| {
                            this.select_completion_index(absolute_index, cx);
                        });
                    }
                })
                .on_click(move |_, _window, cx| {
                    view_for_click.update(cx, |this, cx| {
                        this.accept_completion_at(absolute_index, cx);
                    });
                })
                .child(left_content);

            if let Some(badge) = &entry.item.badge {
                row = row.child(
                    div()
                        .whitespace_nowrap()
                        .px(px((pad_xs * 1.5).max(4.0)))
                        .py(px(1.5))
                        .rounded(px(theme.ui.control_radius))
                        .bg(theme.ui.control_background)
                        .border_1()
                        .border_color(theme.ui.control_border)
                        .text_size(px((text_xs - 0.5).max(9.0)))
                        .text_color(theme.ui.control_foreground)
                        .child(badge.clone()),
                );
            }

            list_items = list_items.child(row);
        }
    }

    let mut list = div()
        .relative()
        .max_w(max_menu_width)
        .p(px((pad_xs * 1.25).max(4.0)))
        .font_family(theme.ui.font_family.clone())
        .rounded(px(theme.ui.popover_radius))
        .bg(theme.ui.popover_background)
        .border_1()
        .border_color(theme.ui.popover_border)
        .shadow(shadow.clone())
        .flex()
        .flex_col();

    if session.header_title.starts_with('/') {
        list = list.child(
            div()
                .px(px(pad_sm))
                .pb(px((pad_xs * 1.25).max(4.0)))
                .mb(px((pad_xs * 0.75).max(2.0)))
                .border_b_1()
                .border_color(theme.ui.separator)
                .text_size(px(text_xs))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.canvas.muted_text)
                .child(session.header_title.clone()),
        );
    }

    list = list.child(list_items);

    if session.merged_items.len() > session.visible_rows {
        list = list.child(
            Scrollbar::new(scroll_handle)
                .id("rich-completion-scrollbar")
                .axis(ScrollbarAxis::Vertical)
                .mode(ScrollbarMode::Hover)
                .viewport_from_layout(),
        );
    }

    let side_detail = session
        .selected_item()
        .and_then(|entry| entry.item.detail.as_ref());

    if let Some(detail) = side_detail {
        let mut detail_card = div()
            .w(px(220.0))
            .p(px((pad_sm * 1.25).max(8.0)))
            .font_family(theme.ui.font_family.clone())
            .rounded(px(theme.ui.popover_radius))
            .bg(theme.ui.popover_background)
            .border_1()
            .border_color(theme.ui.popover_border)
            .shadow(shadow)
            .flex()
            .flex_col()
            .gap(px((pad_xs * 1.25).max(4.0)))
            .child(
                div()
                    .text_size(px(text_sm))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.canvas.text)
                    .child(detail.title.clone()),
            )
            .child(
                div()
                    .text_size(px(text_xs))
                    .text_color(theme.canvas.muted_text)
                    .child(detail.description.clone()),
            );

        if let Some(preview) = &detail.preview {
            detail_card = detail_card.child(
                div()
                    .p(px((pad_sm * 0.875).max(6.0)))
                    .rounded(px(theme.ui.card_radius))
                    .bg(theme.ui.card_background)
                    .border_1()
                    .border_color(theme.ui.card_border)
                    .text_size(px(text_xs))
                    .text_color(theme.canvas.text)
                    .child(preview.clone()),
            );
        }

        return div()
            .flex()
            .items_start()
            .gap(px(pad_sm))
            .child(list)
            .child(detail_card)
            .into_any_element();
    }

    list.into_any_element()
}

impl RichDocumentView {
    /// Registers a caret [`CompletionProvider`] under [`ExtensionNamespace::Completion`].
    ///
    /// Returns [`ExtensionRegistrationError`] when the provider's [`CompletionProvider::id`] is
    /// empty or duplicates an already registered provider.
    pub fn register_completion_provider(
        &mut self,
        provider: impl CompletionProvider,
    ) -> Result<CompletionProviderId, ExtensionRegistrationError> {
        self.completion.register_provider(Rc::new(provider))
    }

    /// Unregisters a previously registered [`CompletionProvider`] by handle.
    pub fn unregister_completion_provider(&mut self, id: CompletionProviderId) -> bool {
        self.completion.unregister_provider(id)
    }

    /// Unregisters a previously registered [`CompletionProvider`] by its string key.
    pub fn unregister_completion_provider_by_key(&mut self, key: &str) -> bool {
        self.completion.unregister_provider_by_key(key)
    }

    pub(crate) fn configure_completion_menu(
        &mut self,
        config: Option<CompletionMenuConfig>,
        renderer: Option<Option<CompletionMenuRenderer>>,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut changed = false;
        if let Some(config) = config {
            let config = CompletionMenuConfig {
                visible_rows: config.visible_rows.clamp(1, isize::MAX as usize),
                width: if config.width.is_finite() {
                    config.width.max(1.0)
                } else {
                    CompletionMenuConfig::default().width
                },
            };
            if self.completion.menu_config != config {
                self.completion.menu_config = config;
                changed = true;
                if let Some(session) = &mut self.completion.active_session {
                    session.visible_rows = config.visible_rows;
                    session.menu_width = config.width;
                    session.ensure_selected_in_window();
                }
            }
        }
        if let Some(renderer) = renderer {
            let renderer_changed = match (&self.completion.custom_renderer, &renderer) {
                (Some(current), Some(next)) => !Rc::ptr_eq(current, next),
                (None, None) => false,
                _ => true,
            };
            if renderer_changed {
                self.completion.custom_renderer = renderer;
                changed = true;
            }
        }
        if changed
            && let Some(session) = &self.completion.active_session
            && let Some(anchor_pos) = self
                .document
                .doc_pos_for_block(session.block_id, session.trigger_start)
        {
            let spec =
                build_completion_overlay_spec(anchor_pos, self.completion.custom_renderer.clone());
            self.set_overlay(spec, cx);
        }
        changed
    }

    /// Returns true when a caret completion menu session is currently open.
    pub fn has_active_completion(&self) -> bool {
        self.completion.active_session.is_some()
    }

    /// Returns the active completion session identifier, if any.
    pub fn active_completion_session_id(&self) -> Option<CompletionSessionId> {
        self.completion
            .active_session
            .as_ref()
            .map(|session| session.session_id)
    }

    /// Dismisses any active caret completion menu session.
    pub fn dismiss_completion(&mut self, cx: &mut Context<Self>) {
        let had_session = self.completion.active_session.take().is_some();
        let removed_overlay = self
            .overlays
            .remove(&OverlayId::new(COMPLETION_MENU_OVERLAY_ID));
        if had_session || removed_overlay {
            cx.notify();
        }
    }

    /// Manually invokes caret completion at the current collapsed caret (for example via `Ctrl+Space`).
    pub fn trigger_completion(&mut self, cx: &mut Context<Self>) -> bool {
        self.evaluate_completions(true, cx)
    }

    /// Pushes asynchronous completion items for `provider_id` into an active session.
    ///
    /// Returns `false` when `(session_id, query_revision)` no longer matches the active session,
    /// safely discarding stale responses. When accepted, the currently highlighted item is
    /// preserved by `(provider_id, item.id)`.
    pub fn update_completion_items(
        &mut self,
        session_id: CompletionSessionId,
        query_revision: u64,
        provider_id: &str,
        items: Vec<CompletionItem>,
        is_complete: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let filtered_items = self.filter_items_for_policy(items);
        let applied = match self.completion.active_session.as_mut() {
            Some(session) => session.apply_async_update(
                session_id,
                query_revision,
                provider_id,
                filtered_items,
                is_complete,
            ),
            None => false,
        };
        if !applied {
            return false;
        }
        let should_dismiss = self
            .completion
            .active_session
            .as_ref()
            .is_some_and(|session| session.merged_items.is_empty() && !session.is_loading());
        if should_dismiss {
            self.dismiss_completion(cx);
        } else {
            cx.notify();
        }
        true
    }

    pub(crate) fn refresh_completion_after_edit(&mut self, cx: &mut Context<Self>) {
        if self.completion.suppress_retrigger || self.completion.providers.is_empty() {
            return;
        }
        self.evaluate_completions(false, cx);
    }
}
