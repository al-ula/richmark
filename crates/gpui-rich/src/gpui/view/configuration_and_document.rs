use super::*;

impl RichDocumentView {
    /// Creates a view with host configuration applied before it is first rendered.
    pub fn new_with_config(document: Document, config: ViewConfig, cx: &mut Context<Self>) -> Self {
        crate::gpui::color_glyphs::warm_colrv1_async();
        let mut view = Self {
            document,
            source: None,
            history: History::default(),
            flow: FlowLayout::default(),
            table_paint_cache: TablePaintCache::default(),
            selection: None,
            focus_handle: cx.focus_handle(),
            scroll_x: 0.0,
            scroll_y: 0.0,
            scrollbar_handle: RichScrollbarHandle::default(),
            zoom: 1.0,
            debug_overlay: false,
            policy: InteractionPolicy::viewer(),
            disabled_commands: BTreeSet::new(),
            theme: RichTheme::light(),
            follow_app_theme: false,
            theme_customizer: None,
            last_ui_font_family: RichTheme::light().ui.font_family,
            placeholder: None,
            smart_chip_popover_renderer: None,
            dropdown_menu_renderer: None,
            code_block_language_picker_renderer: None,
            active_code_language_picker_block: None,
            open_external_links: true,
            link_activation: LinkActivation::default(),
            ime_preedit: None,
            extensions: ExtensionRegistry::new(),
            extension_diagnostics: Vec::new(),
            navigation: navigation::NavigationState::default(),
            pending_reveal: None,
            input_rules: Vec::new(),
            pending_input_rule_undo: None,
            font_resolver: None,
            decoration_providers: Vec::new(),
            last_viewport_bounds: Bounds::default(),
            hover_target: None,
            emit_hover_events: false,
            canvas_hover_position: None,
            last_reported_viewport: (0.0, 0.0, 1.0),
            canvas_drag: None,
            canvas_drag_scroll_pending: false,
            external_drag_position: None,
            hovered_link: false,
            hovered_code_block: None,
            hovered_code_copy: None,
            hovered_code_delete: None,
            hovered_code_language: None,
            hovered_horizontal_rule: None,
            pinned_hover_target: None,
            hovered_pointer: false,
            caret_visible: true,
            last_ime_anchor: None,
            copied_code_block: None,
            selected_image: None,
            hovered_image: None,
            image_resize_drag: None,
            hovered_image_handle: None,
            active_chip_popover: None,
            overlays: OverlayRegistry::default(),
            completion: CompletionManager::default(),
            hover_popup: hover_popup::HoverPopupState::default(),
            selection_toolbar: selection_toolbar::SelectionToolbarState::default(),
            hovered_column_divider: None,
            table_column_drag: None,
            table_controls: table::TableControlsState::default(),
            asset_provider: None,
            asset_cache: HashMap::new(),
            asset_lru: crate::model::lru::LruCache::new(premeasurement::MAX_ASSET_CACHE_ENTRIES),
            asset_cache_bytes: 0,
            asset_tasks: HashMap::new(),
            premeasurement: premeasurement::PremeasurementState::new(),
            _copy_feedback_task: Task::ready(()),
            _paste_task: Task::ready(()),
            document_revision: 0,
            was_focused: false,
            blink_epoch: 0,
            _blink_task: Task::ready(()),
            middleware: Vec::new(),
            next_middleware_id: 1,
            next_decoration_provider_id: 1,
            dragging: false,
            drag_moved: false,
            drag_origin: None,
            drag_anchor_pos: None,
            pending_link: None,
            pending_chip: None,
            pending_footnote: None,
        };
        view.policy = config.policy;
        view.open_external_links = config.open_external_links;
        view.link_activation = config.link_activation;
        view.flow.configure_presentation(
            Some(config.style_override),
            Some(config.chrome_metrics),
            false,
        );
        match config.theme {
            ThemeSource::Explicit(theme) => {
                view.last_ui_font_family = theme.ui.font_family.clone();
                view.theme = *theme;
            }
            ThemeSource::FollowApp => view.follow_app_theme = true,
        }
        view.configure_completion_menu(
            Some(config.completion),
            Some(config.completion_renderer),
            cx,
        );
        view.configure_hover_popup(
            Some(config.hover_popup),
            Some(config.hover_popup_renderer),
            cx,
        );
        view.emit_hover_events = config.emit_hover_events;
        view
    }

    /// Applies a partial host configuration. `Clear` restores the corresponding default.
    pub fn configure(&mut self, patch: ViewConfigPatch, cx: &mut Context<Self>) -> ConfigOutcome {
        let theme_changed = match patch
            .theme
            .resolve(|| ThemeSource::Explicit(Box::default()))
        {
            Some(ThemeSource::Explicit(theme)) if self.follow_app_theme || self.theme != *theme => {
                self.theme = *theme;
                self.follow_app_theme = false;
                true
            }
            Some(ThemeSource::FollowApp) if !self.follow_app_theme => {
                self.follow_app_theme = true;
                true
            }
            _ => false,
        };
        let font_changed = if theme_changed {
            let font = self.active_theme(cx).ui.font_family;
            let changed = font != self.last_ui_font_family;
            self.last_ui_font_family = font;
            changed
        } else {
            false
        };
        let mut changed = theme_changed;
        changed |= self.flow.configure_presentation(
            patch.style_override.optional(),
            patch.chrome_metrics.resolve(BlockChromeMetrics::default),
            font_changed,
        );
        if let Some(enabled) = patch
            .emit_hover_events
            .resolve(|| false)
            .filter(|value| *value != self.emit_hover_events)
        {
            self.emit_hover_events = enabled;
            changed = true;
        }
        if let Some(enabled) = patch
            .open_external_links
            .resolve(|| true)
            .filter(|value| *value != self.open_external_links)
        {
            self.open_external_links = enabled;
            changed = true;
        }
        if let Some(mode) = patch
            .link_activation
            .resolve(LinkActivation::default)
            .filter(|value| *value != self.link_activation)
        {
            self.link_activation = mode;
            changed = true;
        }
        if let Some(policy) = patch
            .policy
            .resolve(InteractionPolicy::viewer)
            .filter(|value| *value != self.policy)
        {
            self.apply_policy(policy, cx);
            changed = true;
        }
        changed |= self.configure_completion_menu(
            patch.completion.resolve(CompletionMenuConfig::default),
            patch.completion_renderer.optional(),
            cx,
        );
        changed |= self.configure_hover_popup(
            patch.hover_popup.resolve(HoverPopupConfig::default),
            patch.hover_popup_renderer.optional(),
            cx,
        );
        if changed {
            cx.notify();
            ConfigOutcome::Changed
        } else {
            ConfigOutcome::Unchanged
        }
    }

    /// Returns the hosted document without permitting mutation outside view commands.
    pub fn document(&self) -> &Document {
        &self.document
    }

    /// Returns the configured switches, including children currently masked by a parent.
    pub const fn policy(&self) -> InteractionPolicy {
        self.policy
    }

    /// Configures the host resolver for linked inline images. Bundled images need no provider.
    pub fn with_asset_provider(mut self, provider: impl AssetProvider) -> Self {
        self.asset_provider = Some(Arc::new(provider));
        self.premeasurement.mark_dirty();
        self
    }

    /// Returns the currently configured host [`AssetProvider`], if any.
    pub fn asset_provider(&self) -> Option<Arc<dyn AssetProvider>> {
        self.asset_provider.clone()
    }

    /// Replaces or clears the [`AssetProvider`], clearing cached decoded images.
    pub fn set_asset_provider(
        &mut self,
        provider: Option<Arc<dyn AssetProvider>>,
        cx: &mut Context<Self>,
    ) {
        self.asset_provider = provider;
        self.clear_loaded_asset_entries();
        self.premeasurement.clear_image_probes();
        self.flow.clear_image_dimensions();
        self.flow.invalidate_all();
        self.schedule_background_premeasurement(cx);
        cx.notify();
    }

    /// Evicts `asset_id` from the image cache so the next paint reloads it.
    pub fn invalidate_asset(&mut self, asset_id: &ImageAssetId, cx: &mut Context<Self>) {
        self.remove_cached_asset(asset_id);
        self.premeasurement.invalidate_image(asset_id);
        self.flow.remove_image_dimensions(asset_id);
        let affected = self.blocks_referencing_image(asset_id);
        if affected.is_empty() {
            self.flow.invalidate_all();
        } else {
            self.refresh_estimated_block_heights(&affected, cx);
        }
        self.schedule_background_premeasurement(cx);
        cx.notify();
    }

    /// Returns the current cached load state for `asset_id`, if any.
    pub fn asset_state(&self, asset_id: &ImageAssetId) -> Option<&LoadedAsset> {
        self.asset_cache.get(asset_id)
    }

    /// Returns `true` when `asset_id` failed to load or is a linked image without a provider.
    pub(crate) fn is_image_unavailable(&self, asset_id: &ImageAssetId) -> bool {
        crate::gpui::asset::is_image_unavailable(
            asset_id,
            &self.asset_cache,
            self.asset_provider.is_some(),
        )
    }

    /// Clears all cached decoded images.
    pub fn clear_asset_cache(&mut self, cx: &mut Context<Self>) {
        self.clear_loaded_asset_entries();
        self.premeasurement.clear_image_probes();
        self.flow.clear_image_dimensions();
        self.flow.invalidate_all();
        self.schedule_background_premeasurement(cx);
        cx.notify();
    }

    /// Returns the cached state, starting a background task for an uncached bundled image or
    /// a linked image with a configured provider.
    pub(crate) fn resolve_or_request_image(
        &mut self,
        asset_id: &ImageAssetId,
        cx: &mut Context<Self>,
    ) -> Option<LoadedAsset> {
        if let Some(existing) = self.asset_cache.get(asset_id).cloned() {
            self.asset_lru.touch(asset_id);
            return Some(existing);
        }
        let provider = match asset_id.source() {
            ImageAssetSource::Linked(_) => Some(self.asset_provider.as_ref()?.clone()),
            ImageAssetSource::Bundled(_) => None,
        };
        let key = asset_id.clone();
        self.asset_cache.insert(key.clone(), LoadedAsset::Loading);
        let svg_renderer = cx.svg_renderer();
        let key_for_decode = key.clone();
        let key_for_task = key.clone();
        let task = cx.spawn(async move |weak_view, cx| {
            let decoded_result = cx
                .background_executor()
                .spawn(async move {
                    let raw = match provider {
                        Some(provider) => provider.load_image(&key_for_decode).await?,
                        None => decode_bundled_image(&key_for_decode)?,
                    };
                    decode_image_asset(&key_for_decode, raw, svg_renderer)
                })
                .await;
            if let Err(error) = weak_view.update(cx, |view, cx| {
                view.asset_tasks.remove(&key_for_task);
                match decoded_result {
                    Ok(image) => {
                        view.apply_decoded_image(key_for_task, image, cx);
                    }
                    Err(error) => {
                        view.remove_cached_asset_budget(&key_for_task);
                        view.asset_cache
                            .insert(key_for_task.clone(), LoadedAsset::Failed(error));
                        if view.selected_image.is_some_and(|selected| {
                            view.document
                                .find_block(selected.block_id)
                                .and_then(|block| block.kind.inline_content())
                                .and_then(|inline| inline.object_by_id(selected.object_id))
                                .is_some_and(|entry| {
                                    matches!(
                                        &entry.object,
                                        InlineObject::Image { asset_id, .. }
                                            if asset_id == &key_for_task
                                    )
                                })
                        }) {
                            view.selected_image = None;
                            view.image_resize_drag = None;
                        }
                        let affected = view.blocks_referencing_image(&key_for_task);
                        for block_id in affected {
                            view.flow.invalidate_block(&view.document, block_id);
                        }
                    }
                }
                cx.notify();
            }) {
                // View was dropped before the async image load completed.
                let _ = error;
            }
        });
        self.asset_tasks.insert(key, task);
        Some(LoadedAsset::Loading)
    }

    /// Dismisses any open smart chip popover.
    pub fn dismiss_chip_popover(&mut self, cx: &mut Context<Self>) {
        if self.active_chip_popover.take().is_some() {
            cx.notify();
        }
    }

    /// Registers or replaces an anchored Layer A overlay identified by [`OverlaySpec::id`].
    pub fn set_overlay(&mut self, spec: OverlaySpec, cx: &mut Context<Self>) {
        self.overlays.set(spec);
        cx.notify();
    }

    /// Removes the anchored Layer A overlay matching `id`, returning true when one was active.
    pub fn remove_overlay(&mut self, id: &OverlayId, cx: &mut Context<Self>) -> bool {
        if self.remove_overlay_without_notify(id) {
            cx.notify();
            true
        } else {
            false
        }
    }

    pub(crate) fn remove_overlay_without_notify(&mut self, id: &OverlayId) -> bool {
        if self.overlays.remove(id) {
            match id.as_str() {
                crate::gpui::overlay::COMPLETION_MENU_OVERLAY_ID => {
                    self.completion.active_session = None;
                }
                crate::gpui::overlay::HOVER_POPUP_OVERLAY_ID => {
                    self.hover_popup.clear_state();
                }
                crate::gpui::overlay::CODE_BLOCK_LANGUAGE_PICKER_OVERLAY_ID => {
                    self.active_code_language_picker_block = None;
                }
                _ => {}
            }
            true
        } else {
            false
        }
    }

    /// Returns true when an anchored Layer A overlay with `id` is currently registered.
    pub fn has_overlay(&self, id: &OverlayId) -> bool {
        self.overlays.contains(id)
    }

    /// Removes all registered Layer A overlays.
    pub fn clear_overlays(&mut self, cx: &mut Context<Self>) {
        let had_completion = self.completion.active_session.take().is_some();
        self.hover_popup.clear_state();
        self.active_code_language_picker_block = None;
        if self.overlays.clear() || had_completion {
            cx.notify();
        }
    }

    pub(crate) fn dismiss_overlays_where(
        &mut self,
        mut should_dismiss: impl FnMut(&OverlaySpec) -> bool,
        cx: &mut Context<Self>,
    ) {
        if self.overlays.retain(|spec| !should_dismiss(spec)) {
            if !self.overlays.contains(&OverlayId::new(
                crate::gpui::overlay::COMPLETION_MENU_OVERLAY_ID,
            )) {
                self.completion.active_session = None;
            }
            if !self.overlays.contains(&OverlayId::new(
                crate::gpui::overlay::HOVER_POPUP_OVERLAY_ID,
            )) {
                self.hover_popup.clear_state();
            }
            if !self.overlays.contains(&OverlayId::new(
                crate::gpui::overlay::CODE_BLOCK_LANGUAGE_PICKER_OVERLAY_ID,
            )) {
                self.active_code_language_picker_block = None;
            }
            cx.notify();
        }
    }

    pub(super) fn route_overlay_key(
        &mut self,
        action: OverlayKeyAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> OverlayKeyResult {
        if self.ime_preedit.is_some() {
            return OverlayKeyResult::PassThrough;
        }
        let Some(handler) = self.overlays.top_key_handler() else {
            return OverlayKeyResult::PassThrough;
        };
        match handler.try_borrow_mut() {
            Ok(mut callback) => (callback)(action, self, window, cx),
            Err(_) => OverlayKeyResult::PassThrough,
        }
    }

    /// Builds the GPUI [`ClipboardItem`] for the active selection, carrying plain text plus
    /// HTML and versioned structured fragment metadata for same-process rich paste.
    pub fn clipboard_item_for_selection(&self) -> Option<ClipboardItem> {
        if let Some(source) = self.source_buffer() {
            let range = self.source_selection()?;
            return (!range.is_empty())
                .then(|| ClipboardItem::new_string(source.text()[range].to_owned()));
        }
        let fragment = self.query(crate::model::query::SelectedFragment)?;
        let formatter = clipboard::ComponentClipboardFormatter::new(self);
        let plain_text = fragment.to_plain_text_with(&formatter);
        let html = fragment.to_html_with(&formatter);
        let mut structured = fragment;
        clipboard::attach_component_definitions(&self.document.components, &mut structured);
        let mut metadata_map = serde_json::Map::new();
        metadata_map.insert(
            CLIPBOARD_HTML_METADATA_KEY.to_owned(),
            serde_json::Value::String(html),
        );
        if let Ok(fragment_json) = structured.to_versioned_json() {
            metadata_map.insert(
                CLIPBOARD_FRAGMENT_METADATA_KEY.to_owned(),
                serde_json::Value::String(fragment_json),
            );
        }
        let metadata = serde_json::Value::Object(metadata_map).to_string();
        Some(ClipboardItem::new_string_with_metadata(
            plain_text, metadata,
        ))
    }

    /// Pastes a GPUI [`ClipboardItem`] through the user command dispatch path.
    ///
    /// When `plain_text_only` is `true` (or rich paste is disabled by policy), private clipboard
    /// metadata is ignored and only plain text is dispatched.
    pub fn paste_clipboard_item(
        &mut self,
        item: &ClipboardItem,
        plain_text_only: bool,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let plain_text = item.text();
        if self.source.is_none() && !plain_text_only && self.policy.can_paste_rich_text() {
            let html = extract_clipboard_html(item);
            if let Some(fragment) = extract_clipboard_fragment(item) {
                return self.dispatch_command(
                    RichCommand::PasteFragment {
                        fragment,
                        html_fallback: html,
                        plain_text,
                    },
                    cx,
                );
            }
            if let Some(html) = html {
                return self.dispatch_command(RichCommand::PasteHtml { html, plain_text }, cx);
            }
        }
        if let Some(text) = plain_text {
            self.dispatch_command(RichCommand::PasteText(text), cx)
        } else {
            CommandOutcome::NoOp
        }
    }

    pub(super) fn handle_paste_action(
        &mut self,
        plain_text_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.policy.editing.enabled {
            return;
        }
        if let Some(item) = cx.read_from_clipboard() {
            self.ime_preedit = None;
            self.paste_clipboard_item(&item, plain_text_only, cx);
            return;
        }
        // Web browsers expose clipboard reads asynchronously behind user activation.
        let read = cx.read_from_clipboard_async();
        let target_revision = self.document_revision;
        let target_selection = self.selection.clone();
        self._paste_task = cx.spawn_in(window, async move |weak_view, cx| match read.await {
            Ok(Some(item)) => {
                if weak_view
                    .update_in(cx, |view, window, cx| {
                        if view.policy.editing.enabled
                            && view.focus_handle.is_focused(window)
                            && view.document_revision == target_revision
                            && view.selection == target_selection
                        {
                            view.ime_preedit = None;
                            view.paste_clipboard_item(&item, plain_text_only, cx);
                        }
                    })
                    .is_err()
                {
                    // View was dropped before the asynchronous clipboard read completed.
                }
            }
            Ok(None) => {}
            Err(error) => {
                eprintln!("rich-gpui: failed to read clipboard for paste: {error}");
            }
        });
    }

    /// Encodes the current [`Document`] using a dynamically looked-up [`DynamicDocumentCodec`].
    pub fn export_document_dynamic(
        &self,
        codec: &dyn DynamicDocumentCodec,
    ) -> Result<String, CodecError> {
        codec.encode_raw(&self.document)
    }

    /// Replaces the displayed [`Document`], resetting selection, undo history, and layout cache.
    pub fn replace_document(&mut self, document: Document, cx: &mut Context<Self>) {
        self.source = None;
        self.document = document;
        self.document_revision = self.document_revision.wrapping_add(1);
        self._paste_task = Task::ready(());
        self.history = History::default();
        self.flow.cache.clear();
        self.prune_unused_assets();
        self.flow.clear_heading_collapsed_overrides();
        self.flow.set_source_hidden_blocks(Vec::new());
        self.extensions.clear_resolved_caches();
        self.extension_diagnostics.clear();
        self.scroll_x = 0.0;
        self.scroll_y = 0.0;
        self.ime_preedit = None;
        self.navigation = navigation::NavigationState::default();
        self.pending_reveal = None;
        self.pending_input_rule_undo = None;
        self.clear_hover_and_pin_state();
        self.image_resize_drag = None;
        self.active_chip_popover = None;
        self.overlays.clear();
        self.completion.active_session = None;
        self.table_column_drag = None;
        self.canvas_drag = None;
        self.external_drag_position = None;
        self.update_canvas_hover(None, cx);
        self.update_selection(None, cx);
        self.resync_layout_with_anchor(None);
        self.schedule_background_premeasurement(cx);
        cx.notify();
    }
}
