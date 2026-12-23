use super::*;

impl RichDocumentView {
    /// Applies an incoming CRDT [`SyncDelta`] through `bridge` without recording into local undo
    /// history or re-broadcasting to remote peers. Returns true when the document changed.
    pub fn apply_remote_sync_delta(
        &mut self,
        bridge: &mut CrdtSyncBridge,
        delta: &SyncDelta,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.source.is_some() {
            return false;
        }
        let Some(transaction) = bridge.apply_remote_delta(delta, &self.document) else {
            return false;
        };
        bridge.set_applying_remote(true);
        let change_set = self.apply_transaction(transaction, false, cx);
        bridge.set_applying_remote(false);
        !change_set.dirty_blocks.is_empty() || change_set.structure_changed
    }

    /// Returns metadata describing the active table cell or selection, if any.
    pub fn active_table_context(&self) -> Option<ActiveTableContext> {
        crate::model::query::compute_active_table_context(&self.document, self.selection.as_ref())
    }

    /// Builder method configuring a render-time [`FontResolver`] for mapping `(font_family, weight, italic)`
    /// into custom GPUI [`Font`]s without mutating the underlying [`Document`].
    pub fn with_font_resolver(
        mut self,
        resolver: impl Fn(&ShaperRunSpec, &Window) -> Option<Font> + 'static,
    ) -> Self {
        self.font_resolver = Some(Box::new(resolver));
        self
    }

    /// Replaces or clears the render-time [`FontResolver`], invalidating cached block layouts.
    pub fn set_font_resolver(
        &mut self,
        resolver: Option<Box<FontResolver>>,
        cx: &mut Context<Self>,
    ) {
        self.font_resolver = resolver;
        self.flow.invalidate_all();
        cx.notify();
    }

    /// Builder method attaching a [`ThemeCustomizer`] applied after resolving the active theme.
    pub fn with_theme_customizer(
        mut self,
        customizer: impl Fn(&mut RichTheme, &App) + 'static,
    ) -> Self {
        self.theme_customizer = Some(Rc::new(customizer));
        self
    }

    /// Builder method configuring placeholder text shown when the document has a single empty
    /// paragraph.
    pub fn with_placeholder(mut self, placeholder: impl Into<gpui_kit::SharedString>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    /// Updates or clears the empty-document placeholder text.
    pub fn set_placeholder(
        &mut self,
        placeholder: Option<gpui_kit::SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.placeholder = placeholder;
        cx.notify();
    }

    /// Returns the configured empty-document placeholder text, if any.
    pub fn placeholder(&self) -> Option<&str> {
        self.placeholder.as_deref()
    }

    /// Builder method overriding the default smart chip popover UI.
    pub fn with_smart_chip_popover_renderer(mut self, renderer: SmartChipPopoverRenderer) -> Self {
        self.smart_chip_popover_renderer = Some(renderer);
        self
    }

    /// Replaces or clears the custom [`SmartChipPopoverRenderer`].
    pub fn set_smart_chip_popover_renderer(
        &mut self,
        renderer: Option<SmartChipPopoverRenderer>,
        cx: &mut Context<Self>,
    ) {
        self.smart_chip_popover_renderer = renderer;
        cx.notify();
    }

    /// Builder method overriding the default component dropdown menu UI.
    pub fn with_dropdown_menu_renderer(mut self, renderer: DropdownMenuRenderer) -> Self {
        self.dropdown_menu_renderer = Some(renderer);
        self
    }

    /// Replaces or clears the custom [`DropdownMenuRenderer`].
    pub fn set_dropdown_menu_renderer(
        &mut self,
        renderer: Option<DropdownMenuRenderer>,
        cx: &mut Context<Self>,
    ) {
        self.dropdown_menu_renderer = renderer;
        cx.notify();
    }

    /// Builder method overriding the default code block language picker overlay UI.
    pub fn with_code_block_language_picker_renderer(
        mut self,
        renderer: CodeBlockLanguagePickerRenderer,
    ) -> Self {
        self.code_block_language_picker_renderer = Some(renderer);
        self
    }

    /// Replaces or clears the custom [`CodeBlockLanguagePickerRenderer`].
    pub fn set_code_block_language_picker_renderer(
        &mut self,
        renderer: Option<CodeBlockLanguagePickerRenderer>,
        cx: &mut Context<Self>,
    ) {
        self.code_block_language_picker_renderer = renderer;
        cx.notify();
    }

    /// Builder method overriding the default hover popup UI.
    pub fn with_hover_popup_renderer(mut self, renderer: HoverPopupRenderer) -> Self {
        self.hover_popup.renderer = Some(renderer);
        self
    }

    /// Replaces or clears the custom [`HoverPopupRenderer`].
    pub fn set_hover_popup_renderer(
        &mut self,
        renderer: Option<HoverPopupRenderer>,
        cx: &mut Context<Self>,
    ) {
        self.configure_hover_popup(None, Some(renderer), cx);
    }

    /// Returns the active view-only [`StyleSheet`] overlay, if any.
    pub fn style_override(&self) -> Option<&StyleSheet> {
        self.flow.style_override()
    }

    /// Resolves the effective [`StyleSheet`] for layout and presentation queries by merging any
    /// view-level overlay onto [`Document::stylesheet`].
    pub fn effective_stylesheet(&self) -> std::borrow::Cow<'_, StyleSheet> {
        self.flow.effective_stylesheet(&self.document.stylesheet)
    }

    /// Returns the active [`BlockChromeMetrics`] used by this view's layout engine.
    pub const fn chrome_metrics(&self) -> BlockChromeMetrics {
        self.flow.chrome_metrics()
    }

    /// Builder method attaching a [`CommandMiddleware`] hook.
    pub fn with_middleware(mut self, middleware: impl CommandMiddleware + 'static) -> Self {
        self.add_middleware(middleware);
        self
    }

    /// Registers a [`CommandMiddleware`] hook executed in registration order.
    pub fn add_middleware(&mut self, middleware: impl CommandMiddleware + 'static) -> MiddlewareId {
        let id = MiddlewareId(self.next_middleware_id);
        self.next_middleware_id = self.next_middleware_id.wrapping_add(1);
        self.middleware.push((id, Box::new(middleware)));
        id
    }

    /// Removes a previously registered [`CommandMiddleware`] by its [`MiddlewareId`].
    pub fn remove_middleware(&mut self, id: MiddlewareId) -> bool {
        let previous_len = self.middleware.len();
        self.middleware.retain(|(entry_id, _)| *entry_id != id);
        self.middleware.len() != previous_len
    }

    /// Replaces the set of command identifiers disabled for user-initiated dispatch.
    ///
    /// Programmatic commands dispatched with [`Self::dispatch_programmatic_command`] bypass this set.
    pub fn set_disabled_commands(
        &mut self,
        command_ids: impl IntoIterator<Item = impl Into<String>>,
        cx: &mut Context<Self>,
    ) {
        let next: BTreeSet<String> = command_ids
            .into_iter()
            .map(Into::into)
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty())
            .collect();
        if self.disabled_commands == next {
            return;
        }
        self.disabled_commands = next;
        self.dismiss_completion(cx);
        self.sync_selection_toolbar(cx);
        cx.notify();
    }

    /// Returns the set of command identifiers currently disabled for user-initiated dispatch.
    pub fn disabled_commands(&self) -> &BTreeSet<String> {
        &self.disabled_commands
    }

    /// Returns true when `command_id` is disabled for user-initiated dispatch on this view.
    pub fn is_command_disabled(&self, command_id: &str) -> bool {
        self.disabled_commands.contains(command_id)
    }

    /// Builder method attaching an ephemeral [`DecorationProvider`].
    pub fn with_decoration_provider(mut self, provider: impl DecorationProvider + 'static) -> Self {
        self.add_decoration_provider(provider);
        self
    }

    /// Registers an ephemeral [`DecorationProvider`] feeding paint Layers 2, 4, and 5.
    pub fn add_decoration_provider(
        &mut self,
        provider: impl DecorationProvider + 'static,
    ) -> DecorationProviderId {
        let id = DecorationProviderId(self.next_decoration_provider_id);
        self.next_decoration_provider_id = self.next_decoration_provider_id.wrapping_add(1);
        self.decoration_providers
            .push((id, RegisteredDecorationProvider::Plain(Box::new(provider))));
        id
    }

    /// Builder method attaching a theme-aware [`ThemedDecorationProvider`].
    pub fn with_themed_decoration_provider(
        mut self,
        provider: impl ThemedDecorationProvider + 'static,
    ) -> Self {
        self.add_themed_decoration_provider(provider);
        self
    }

    /// Registers a theme-aware [`ThemedDecorationProvider`] feeding paint Layers 2, 4, and 5.
    pub fn add_themed_decoration_provider(
        &mut self,
        provider: impl ThemedDecorationProvider + 'static,
    ) -> DecorationProviderId {
        let id = DecorationProviderId(self.next_decoration_provider_id);
        self.next_decoration_provider_id = self.next_decoration_provider_id.wrapping_add(1);
        self.decoration_providers
            .push((id, RegisteredDecorationProvider::Themed(Box::new(provider))));
        id
    }

    /// Removes a previously registered [`DecorationProvider`].
    pub fn remove_decoration_provider(&mut self, id: DecorationProviderId) -> bool {
        let previous_len = self.decoration_providers.len();
        self.decoration_providers
            .retain(|(entry_id, _)| *entry_id != id);
        self.decoration_providers.len() != previous_len
    }

    /// Schedules a repaint so dynamic [`DecorationProvider`]s re-evaluate visible blocks.
    pub fn invalidate_decorations(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    /// Borrows the view's [`ExtensionRegistry`] immutably.
    ///
    /// Mutations must go through [`Self::register_block_renderer`],
    /// [`Self::register_inline_renderer`], and related methods so layout and payload caches are
    /// invalidated consistently.
    pub fn extensions(&self) -> &ExtensionRegistry {
        &self.extensions
    }

    /// Returns validation diagnostics collected for visible registered custom nodes on the most
    /// recent prepaint pass.
    pub(in super::super) fn extension_diagnostics(&self) -> &[ExtensionDiagnostic] {
        &self.extension_diagnostics
    }

    /// Installs an [`ExtensionPlugin`] bundle (renderers, commands, and queries) onto this view.
    pub fn install_extension<P: ExtensionPlugin>(
        &mut self,
        plugin: P,
        cx: &mut Context<Self>,
    ) -> Result<(), ExtensionRegistrationError> {
        plugin.install(self, cx)
    }

    /// Invalidates cached layout for `block_id` without modifying [`Document`] or undo history,
    /// then schedules a repaint so stateful or async custom renderers can resize cleanly.
    pub fn invalidate_block_layout(&mut self, block_id: BlockId, cx: &mut Context<Self>) {
        self.flow.invalidate_block(&self.document, block_id);
        cx.notify();
    }

    /// Registers a spec-bound [`BlockRenderer`], invalidates cached layouts, and schedules repaint.
    pub fn register_block_renderer<R: BlockRenderer>(
        &mut self,
        renderer: R,
        cx: &mut Context<Self>,
    ) -> Result<(), ExtensionRegistrationError> {
        self.extensions.register_block(renderer)?;
        self.extensions.clear_resolved_caches();
        self.extension_diagnostics.clear();
        self.sync_flow_leaf_height_estimator();
        self.flow.invalidate_all();
        self.schedule_background_premeasurement(cx);
        cx.notify();
        Ok(())
    }

    /// Registers a spec-bound [`InlineRenderer`], invalidates cached layouts, and schedules repaint.
    pub fn register_inline_renderer<R: InlineRenderer>(
        &mut self,
        renderer: R,
        cx: &mut Context<Self>,
    ) -> Result<(), ExtensionRegistrationError> {
        self.extensions.register_inline(renderer)?;
        self.extensions.clear_resolved_caches();
        self.extension_diagnostics.clear();
        self.flow.invalidate_all();
        cx.notify();
        Ok(())
    }

    /// Unregisters the [`BlockRenderer`] for [`BlockSpec`] `S` and invalidates cached layouts.
    pub fn unregister_block_renderer<S: BlockSpec>(&mut self, cx: &mut Context<Self>) -> bool {
        let removed = self.extensions.unregister_block::<S>();
        if removed {
            self.extensions.clear_resolved_caches();
            self.extension_diagnostics.clear();
            self.sync_flow_leaf_height_estimator();
            self.flow.invalidate_all();
            self.schedule_background_premeasurement(cx);
            cx.notify();
        }
        removed
    }

    /// Unregisters the [`InlineRenderer`] for [`InlineSpec`] `S` and invalidates cached layouts.
    pub fn unregister_inline_renderer<S: InlineSpec>(&mut self, cx: &mut Context<Self>) -> bool {
        let removed = self.extensions.unregister_inline::<S>();
        if removed {
            self.extensions.clear_resolved_caches();
            self.extension_diagnostics.clear();
            self.flow.invalidate_all();
            cx.notify();
        }
        removed
    }

    /// Registers a handler for a [`ReadOnly`] [`ExtensionCommand`].
    pub fn register_read_command<C>(
        &mut self,
        handler: impl Fn(&C, &ReadCommandContext<'_>) -> ReadCommandOutcome + 'static,
    ) -> Result<(), ExtensionRegistrationError>
    where
        C: ExtensionCommand<Effect = ReadOnly>,
    {
        self.extensions.register_read_command::<C>(handler)
    }

    /// Registers a transaction planner for an [`Edit`] [`ExtensionCommand`].
    pub fn register_edit_command<C>(
        &mut self,
        handler: impl Fn(&C, &mut EditCommandContext<'_>) -> Option<Transaction> + 'static,
    ) -> Result<(), ExtensionRegistrationError>
    where
        C: ExtensionCommand<Effect = Edit>,
    {
        self.extensions.register_edit_command::<C>(handler)
    }

    /// Unregisters a typed [`ExtensionCommand`] handler.
    pub fn unregister_command<C: ExtensionCommand>(&mut self) -> bool {
        self.extensions.unregister_command::<C>()
    }

    /// Dispatches a user-initiated typed [`ExtensionCommand`] through middleware, policy, and events.
    pub fn dispatch_extension_command<C: ExtensionCommand>(
        &mut self,
        command: C,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        self.dispatch_command(RichCommand::extension(command), cx)
    }

    /// Dispatches a programmatic typed [`ExtensionCommand`], bypassing user-only policy gates.
    pub fn dispatch_programmatic_extension_command<C: ExtensionCommand>(
        &mut self,
        command: C,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        self.dispatch_programmatic_command(RichCommand::extension(command), cx)
    }

    /// Applies feature switches and cancels transient interactions that are no longer enabled.
    pub(super) fn apply_policy(&mut self, policy: InteractionPolicy, cx: &mut Context<Self>) {
        self.policy = policy;
        if !self.canvas_drag_allowed() {
            self.cancel_canvas_drag(cx);
        }
        if !policy.editing.enabled {
            self.ime_preedit = None;
            if self
                .completion
                .active_session
                .as_ref()
                .is_some_and(|session| {
                    session
                        .merged_items
                        .iter()
                        .all(|entry| entry.item.accept.requires_editing())
                })
            {
                self.dismiss_completion(cx);
            }
        }
        if !policy.can_apply_input_rules() {
            self.pending_input_rule_undo = None;
        }
        if !policy.editing.enabled {
            self.hovered_horizontal_rule = None;
            if let Some(PinnedHoverTarget::Block(block_id)) = self.pinned_hover_target
                && self
                    .document
                    .find_block(block_id)
                    .is_some_and(|block| block.kind.is_horizontal_rule())
            {
                self.pinned_hover_target = None;
            }
        }
        if !policy.can_resize_images() {
            self.selected_image = None;
            self.image_resize_drag = None;
            self.hovered_image_handle = None;
        }
        if !policy.can_resize_table_columns() {
            self.table_column_drag = None;
            self.hovered_column_divider = None;
        }
        if !policy.can_activate_smart_chips() {
            self.pending_chip = None;
            self.active_chip_popover = None;
        }
        if !policy.can_open_links() {
            self.pending_link = None;
        }
        if !policy.can_collapse_headings() && !self.flow.heading_collapse_overrides().is_empty() {
            let anchor = self.flow.capture_anchor(self.scroll_y);
            self.flow.clear_heading_collapsed_overrides();
            self.resync_layout_with_anchor(anchor);
            self.refresh_search_matches();
        }
        if !policy.can_copy_code() {
            self.copied_code_block = None;
        }
        if !policy.can_select() {
            self.ime_preedit = None;
            self.dragging = false;
            self.drag_anchor_pos = None;
            self.pending_footnote = None;
            self.update_selection(None, cx);
        }
        self.hovered_pointer = false;
        if policy.should_show_caret() && self.was_focused {
            self.reset_caret_blink(cx);
        } else if !policy.should_show_caret() {
            self.stop_caret_blink();
        }
    }

    /// Replaces or clears the [`ThemeCustomizer`] applied after resolving the active theme.
    pub fn set_theme_customizer(
        &mut self,
        customizer: Option<ThemeCustomizer>,
        cx: &mut Context<Self>,
    ) {
        self.theme_customizer = customizer;
        cx.notify();
    }

    /// Resolves the active [`RichTheme`] for painting, honoring the configured [`ThemeSource`]
    /// and any registered [`ThemeCustomizer`].
    pub fn active_theme(&self, cx: &App) -> RichTheme {
        let mut resolved = if self.follow_app_theme {
            RichTheme::from_app(cx)
        } else {
            self.theme.clone()
        };
        if let Some(customizer) = &self.theme_customizer {
            customizer(&mut resolved, cx);
        }
        resolved
    }

    /// Tracks focus transitions from `RichDocumentElement::prepaint` to drive caret blinking
    /// and clean up ephemeral IME composition state on blur.
    pub(crate) fn sync_focus_state(
        &mut self,
        focused: bool,
        contains_focus: bool,
        cx: &mut Context<Self>,
    ) {
        if !contains_focus && self.pinned_hover_target.take().is_some() {
            cx.notify();
        }
        if focused == self.was_focused {
            return;
        }
        self.was_focused = focused;
        if focused {
            if self.policy.should_show_caret() {
                self.reset_caret_blink(cx);
            }
        } else {
            self.ime_preedit = None;
            self.last_ime_anchor = None;
            self.stop_caret_blink();
            self.dismiss_hover_popup(cx);
            self.dismiss_overlays_where(|spec| spec.dismiss.on_blur, cx);
        }
    }

    /// Resets the caret to visible and restarts the blink cadence according to `gpui_kit::base::Theme`.
    pub fn reset_caret_blink(&mut self, cx: &mut Context<Self>) {
        self.blink_epoch = self.blink_epoch.wrapping_add(1);
        self.caret_visible = true;
        if !self.policy.should_show_caret() {
            self._blink_task = Task::ready(());
            return;
        }

        let blink_policy = gpui_kit::base::Theme::global(cx).cursor_blink;
        let Some(interval) = blink_policy
            .interval()
            .filter(|duration| !duration.is_zero())
        else {
            self._blink_task = Task::ready(());
            return;
        };
        let idle_timeout = blink_policy
            .idle_timeout()
            .filter(|duration| !duration.is_zero());
        let epoch = self.blink_epoch;
        let started_at = cx.background_executor().now();

        self._blink_task = cx.spawn(async move |weak_view, cx| {
            let mut next_delay = CARET_BLINK_PAUSE_DELAY;
            loop {
                cx.background_executor().timer(next_delay).await;
                let keep_running = weak_view
                    .update(cx, |view, cx| {
                        if view.blink_epoch != epoch
                            || !view.was_focused
                            || !view.policy.should_show_caret()
                        {
                            return false;
                        }
                        if let Some(timeout) = idle_timeout
                            && cx
                                .background_executor()
                                .now()
                                .saturating_duration_since(started_at)
                                >= timeout
                        {
                            view.caret_visible = true;
                            cx.notify();
                            return false;
                        }
                        view.caret_visible = !view.caret_visible;
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep_running {
                    break;
                }
                next_delay = interval;
            }
        });
    }

    pub(super) fn stop_caret_blink(&mut self) {
        self.blink_epoch = self.blink_epoch.wrapping_add(1);
        self._blink_task = Task::ready(());
        self.caret_visible = false;
    }
}
