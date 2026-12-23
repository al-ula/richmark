//! Per-tab document state, editor initialization, and live document statistics.

use crate::book::BookIndexHandle;
use crate::frontmatter::{
    FrontmatterCardView, FrontmatterDisplayMode, SetFrontmatterCardDefaults,
    detect_frontmatter_in_str,
};
use crate::markdown::source::MarkdownSourcePresentation;
use crate::storage::{ActiveDirectoryHandle, DocumentLocation, Revision};
use gpui_kit::{App, AppContext as _, Context, Entity, SharedString, Subscription};
use gpui_rich::gpui::view::{
    ConfigChange, LinkActivation, RichDocumentEvent, RichDocumentView, ThemeSource, ViewConfigPatch,
};
use gpui_rich::model::command::{InteractionPolicy, RichCommand};
use gpui_rich::model::extensions::syntax::SetSourceLanguageCommand;
use gpui_rich::model::source::{SourceBuffer, SourceEdit};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

struct EditorTabState {
    saved_source: String,
    save_generation: u64,
    revision: Option<Revision>,
    read_only: bool,
    collapsible_headings: bool,
    pending_external_source: Option<String>,
    dismissed_external_source: Option<String>,
    document_view: Entity<RichDocumentView>,
    document_location: Rc<RefCell<Option<DocumentLocation>>>,
    book_index: BookIndexHandle,
    active_directory: ActiveDirectoryHandle,
    soft_breaks_visible: Cell<bool>,
    hard_break_markers: Rc<Cell<bool>>,
    frontmatter_display: Cell<FrontmatterDisplayMode>,
    frontmatter_view: Cell<FrontmatterCardView>,
    cache: cache::CachedTabMetrics,
    _observer: Subscription,
    _change_observer: Option<Subscription>,
    _link_subscription: Subscription,
}

enum TabContent {
    Editor(Box<EditorTabState>),
    Binary,
}

/// An open document tab with either a source-preserving editor or a binary-file notice.
pub struct DocumentTab {
    id: u64,
    title: SharedString,
    location: Option<DocumentLocation>,
    is_untitled: bool,
    is_preview: Cell<bool>,
    #[cfg(not(target_family = "wasm"))]
    recovery_id: Option<String>,
    #[cfg(not(target_family = "wasm"))]
    last_persisted_recovery_revision: Option<u64>,
    content: TabContent,
}

impl DocumentTab {
    /// Creates a new document tab initialized with `title`, optional native `path`, and exact UTF-8 `source`.
    pub fn new<V: 'static>(
        id: u64,
        title: impl Into<SharedString>,
        path: Option<PathBuf>,
        source: String,
        show_soft_breaks: bool,
        context: &mut Context<V>,
    ) -> Self {
        Self::new_with_context(
            id,
            title,
            path.map(DocumentLocation::standalone_native),
            source,
            show_soft_breaks,
            BookIndexHandle::new(),
            ActiveDirectoryHandle::new(),
            context,
        )
    }

    /// Creates a new document tab wired to a shared [`BookIndexHandle`] and [`ActiveDirectoryHandle`].
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new_with_context<V: 'static>(
        id: u64,
        title: impl Into<SharedString>,
        location: Option<DocumentLocation>,
        source: String,
        show_soft_breaks: bool,
        book_index: BookIndexHandle,
        active_directory: ActiveDirectoryHandle,
        context: &mut Context<V>,
    ) -> Self {
        let title = title.into();
        let file_hint = location_file_hint(location.as_ref());
        let open_in_source_mode = should_open_in_source_mode(file_hint.as_deref(), title.as_ref());
        let source_language = source_language_for_file(file_hint.as_deref(), title.as_ref());
        let saved_source = source.clone();
        let hard_break_markers = Rc::new(Cell::new(false));
        let document_location = Rc::new(RefCell::new(location.clone()));
        let document_location_for_view = Rc::clone(&document_location);
        let document_location_for_presentation = Rc::clone(&document_location);
        let book_index_for_view = book_index.clone();
        let book_index_for_presentation = book_index.clone();
        let active_dir_for_assets = active_directory.clone();
        let initial_caret = if open_in_source_mode {
            0
        } else {
            detect_frontmatter_in_str(&source).map_or(0, |span| span.byte_end)
        };
        let document_view = context.new(|view_context| {
            let mut view = RichDocumentView::new_source(SourceBuffer::new(source), view_context);
            view.configure(
                ViewConfigPatch::new()
                    .with_theme(ConfigChange::Set(ThemeSource::FollowApp))
                    .with_link_activation(ConfigChange::Set(LinkActivation::SingleClick)),
                view_context,
            );
            if open_in_source_mode {
                view.reveal_source(true, view_context);
            }
            view.set_source_presentation(
                Some(Box::new(
                    MarkdownSourcePresentation::default()
                        .with_visible_soft_breaks(show_soft_breaks)
                        .with_hard_break_markers(Rc::clone(&hard_break_markers))
                        .with_book_context(
                            book_index_for_presentation,
                            document_location_for_presentation,
                        ),
                )),
                view_context,
            );
            let book_index_for_assets = book_index.clone();
            configure_document_view(
                &mut view,
                &source_language,
                document_location_for_view,
                book_index_for_view,
                view_context,
            );
            view.set_asset_provider(
                Some(Arc::new(RichmarkAssetProvider::for_document_with_context(
                    location.clone(),
                    book_index_for_assets,
                    active_dir_for_assets,
                ))),
                view_context,
            );
            if open_in_source_mode {
                crate::app::syntax_theme::apply_source_mode_presentation(
                    &mut view,
                    true,
                    view_context,
                );
            }
            view.select_source(initial_caret, initial_caret, view_context);
            view
        });

        let last_zoom_percent = Cell::new(100u32);
        let observer = context.subscribe(
            &document_view,
            move |_app, _view, event: &RichDocumentEvent, app_context| match event {
                RichDocumentEvent::SourceEdited { .. }
                | RichDocumentEvent::DocumentMutated { .. }
                | RichDocumentEvent::SelectionChanged { .. } => {
                    app_context.notify();
                }
                RichDocumentEvent::ViewportChanged { zoom, .. } => {
                    let zoom_percent = (zoom * 100.0).round() as u32;
                    if last_zoom_percent.replace(zoom_percent) != zoom_percent {
                        app_context.notify();
                    }
                }
                _ => {}
            },
        );
        let link_subscription = context.subscribe(
            &document_view,
            |_app, view, event: &RichDocumentEvent, app_context| {
                if let RichDocumentEvent::LinkActivated { href } = event
                    && href.starts_with('#')
                {
                    let target_offset = view
                        .read(app_context)
                        .source_buffer()
                        .and_then(|buffer| resolve_heading_anchor_offset(buffer.text(), href));
                    if let Some(offset) = target_offset {
                        view.update(app_context, |editor, editor_context| {
                            editor.jump_to_source(offset, editor_context);
                        });
                        app_context.notify();
                    }
                }
            },
        );

        Self {
            id,
            title,
            location,
            is_untitled: false,
            is_preview: Cell::new(false),
            #[cfg(not(target_family = "wasm"))]
            recovery_id: None,
            #[cfg(not(target_family = "wasm"))]
            last_persisted_recovery_revision: None,
            content: TabContent::Editor(Box::new(EditorTabState {
                saved_source,
                save_generation: 0,
                revision: None,
                read_only: false,
                collapsible_headings: true,
                pending_external_source: None,
                dismissed_external_source: None,
                document_view,
                document_location,
                book_index,
                active_directory,
                soft_breaks_visible: Cell::new(show_soft_breaks),
                hard_break_markers,
                frontmatter_display: Cell::new(FrontmatterDisplayMode::default()),
                frontmatter_view: Cell::new(FrontmatterCardView::default()),
                cache: cache::CachedTabMetrics::default(),
                _observer: observer,
                _change_observer: None,
                _link_subscription: link_subscription,
            })),
        }
    }

    /// Creates a tab that displays an unsupported-binary-file notice instead of an editor.
    pub fn new_binary(
        id: u64,
        title: impl Into<SharedString>,
        location: Option<DocumentLocation>,
    ) -> Self {
        Self {
            id,
            title: title.into(),
            location,
            is_untitled: false,
            is_preview: Cell::new(false),
            #[cfg(not(target_family = "wasm"))]
            recovery_id: None,
            #[cfg(not(target_family = "wasm"))]
            last_persisted_recovery_revision: None,
            content: TabContent::Binary,
        }
    }

    pub(crate) fn new_untitled<V: 'static>(
        id: u64,
        title: impl Into<SharedString>,
        source: String,
        show_soft_breaks: bool,
        book_index: BookIndexHandle,
        active_directory: ActiveDirectoryHandle,
        context: &mut Context<V>,
    ) -> Self {
        let mut tab = Self::new_with_context(
            id,
            title,
            None,
            source,
            show_soft_breaks,
            book_index,
            active_directory,
            context,
        );
        tab.is_untitled = true;
        tab
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new_restored<V: 'static>(
        id: u64,
        title: impl Into<SharedString>,
        location: Option<DocumentLocation>,
        source: String,
        saved_source: String,
        is_untitled: bool,
        show_soft_breaks: bool,
        book_index: BookIndexHandle,
        active_directory: ActiveDirectoryHandle,
        context: &mut Context<V>,
    ) -> Self {
        let mut tab = Self::new_with_context(
            id,
            title,
            location,
            source,
            show_soft_breaks,
            book_index,
            active_directory,
            context,
        );
        tab.is_untitled = is_untitled;
        if let Some(state) = tab.editor_state_mut() {
            state.saved_source = saved_source;
            state.cache.invalidate_saved();
        }
        tab
    }

    pub(crate) fn set_change_observer<V: 'static>(
        &mut self,
        context: &mut Context<V>,
        callback: impl Fn(&mut V, &mut Context<V>) + 'static,
    ) {
        let Some(state) = self.editor_state_mut() else {
            return;
        };
        let subscription = context.subscribe(
            &state.document_view,
            move |app, _view, event: &RichDocumentEvent, app_context| {
                if matches!(
                    event,
                    RichDocumentEvent::SourceEdited { .. }
                        | RichDocumentEvent::DocumentMutated { .. }
                ) {
                    callback(app, app_context);
                }
            },
        );
        state._change_observer = Some(subscription);
    }

    pub(crate) fn set_link_activated_handler<V: 'static>(
        &mut self,
        context: &mut Context<V>,
        callback: impl Fn(&mut V, String, &mut Context<V>) + 'static,
    ) {
        let Some(state) = self.editor_state_mut() else {
            return;
        };
        let subscription = context.subscribe(
            &state.document_view,
            move |app, _view, event: &RichDocumentEvent, app_context| {
                if let RichDocumentEvent::LinkActivated { href } = event {
                    callback(app, href.clone(), app_context);
                }
            },
        );
        state._link_subscription = subscription;
    }

    /// Applies an atomic batch of source edits to this tab's editor view.
    pub(crate) fn apply_source_edits<V: 'static>(
        &self,
        edits: Vec<SourceEdit>,
        context: &mut Context<V>,
    ) -> bool {
        let Some(state) = self.editor_state() else {
            return false;
        };
        state.document_view.update(context, |view, view_context| {
            let Some(revision) = view.source_buffer().map(|buffer| buffer.revision()) else {
                return false;
            };
            match view.apply_source_edits(revision, edits, view_context) {
                Ok(applied) => applied,
                Err(error) => {
                    #[cfg(not(target_family = "wasm"))]
                    eprintln!("richmark: failed to apply wikilink source edits: {error:?}");
                    #[cfg(target_family = "wasm")]
                    log::error!("richmark: failed to apply wikilink source edits: {error:?}");
                    false
                }
            }
        })
    }

    fn editor_state(&self) -> Option<&EditorTabState> {
        match &self.content {
            TabContent::Editor(state) => Some(state),
            TabContent::Binary => None,
        }
    }

    fn editor_state_mut(&mut self) -> Option<&mut EditorTabState> {
        match &mut self.content {
            TabContent::Editor(state) => Some(state),
            TabContent::Binary => None,
        }
    }

    /// Returns whether this tab represents an unsupported binary file.
    pub fn is_binary(&self) -> bool {
        matches!(self.content, TabContent::Binary)
    }

    pub(crate) fn is_untitled(&self) -> bool {
        self.is_untitled
    }

    pub(crate) fn is_empty_untitled(&self, context: &App) -> bool {
        self.is_untitled && self.source(context).is_some_and(str::is_empty)
    }

    pub(crate) fn is_source_revealed(&self, context: &App) -> bool {
        self.editor_state()
            .and_then(|state| state.document_view.read(context).source_syntax_revealed())
            .unwrap_or(false)
    }

    #[cfg(target_family = "wasm")]
    pub(crate) fn saved_source(&self) -> Option<&str> {
        self.editor_state().map(|state| state.saved_source.as_str())
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn recovery_id(&self) -> Option<&str> {
        self.recovery_id.as_deref()
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn set_recovery_id(&mut self, id: Option<String>) {
        self.recovery_id = id;
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn last_persisted_recovery_revision(&self) -> Option<u64> {
        self.last_persisted_recovery_revision
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn set_last_persisted_recovery_revision(&mut self, revision: Option<u64>) {
        self.last_persisted_recovery_revision = revision;
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn source_revision(&self, context: &App) -> Option<u64> {
        self.editor_state()?
            .document_view
            .read(context)
            .source_buffer()
            .map(SourceBuffer::revision)
    }

    /// Document storage location associated with this tab, if backed by storage.
    pub fn location(&self) -> Option<&DocumentLocation> {
        self.location.as_ref()
    }

    /// Underlying OS filesystem path if this tab resides on the native filesystem.
    pub fn native_path(&self) -> Option<PathBuf> {
        self.location
            .as_ref()
            .and_then(DocumentLocation::native_path)
    }

    /// Last known storage revision for optimistic concurrency checks.
    pub(crate) fn revision(&self) -> Option<&Revision> {
        self.editor_state()
            .and_then(|state| state.revision.as_ref())
    }

    pub(crate) fn set_revision(&mut self, revision: Option<Revision>) {
        if let Some(state) = self.editor_state_mut() {
            state.revision = revision;
        }
    }

    /// Returns whether this tab is currently a preview tab, automatically promoting it
    /// to permanent once local edits occur.
    pub fn is_preview(&self, context: &App) -> bool {
        if self.is_preview.get() && self.is_dirty(context) {
            self.is_preview.set(false);
        }
        self.is_preview.get()
    }

    pub(crate) fn set_preview(&self, preview: bool) {
        self.is_preview.set(preview);
    }

    /// Promotes a preview tab to a permanent tab. Returns `true` if its state changed.
    pub(crate) fn promote_preview(&self) -> bool {
        self.is_preview.replace(false)
    }

    pub(crate) fn set_soft_breaks_visible<V: 'static>(
        &self,
        visible: bool,
        context: &mut Context<V>,
    ) {
        let Some(state) = self.editor_state() else {
            return;
        };
        state.soft_breaks_visible.set(visible);
        rebuild_source_presentation(state, context);
    }

    pub(crate) fn set_frontmatter_display<V: 'static>(
        &self,
        display: FrontmatterDisplayMode,
        context: &mut Context<V>,
    ) {
        let Some(state) = self.editor_state() else {
            return;
        };
        let previous = state.frontmatter_display.replace(display);
        let was_hidden = previous == FrontmatterDisplayMode::Hidden;
        let is_hidden = display == FrontmatterDisplayMode::Hidden;
        if was_hidden != is_hidden {
            rebuild_source_presentation(state, context);
        }
        let default_view = state.frontmatter_view.get();
        state.document_view.update(context, |view, view_context| {
            view.dispatch_extension_command(
                SetFrontmatterCardDefaults {
                    default_collapsed: display == FrontmatterDisplayMode::Collapsed,
                    default_view,
                    reset_overrides: true,
                },
                view_context,
            );
        });
    }

    pub(crate) fn set_frontmatter_view<V: 'static>(
        &self,
        card_view: FrontmatterCardView,
        context: &mut Context<V>,
    ) {
        let Some(state) = self.editor_state() else {
            return;
        };
        state.frontmatter_view.set(card_view);
        let default_collapsed =
            state.frontmatter_display.get() == FrontmatterDisplayMode::Collapsed;
        state.document_view.update(context, |view, view_context| {
            view.dispatch_extension_command(
                SetFrontmatterCardDefaults {
                    default_collapsed,
                    default_view: card_view,
                    reset_overrides: true,
                },
                view_context,
            );
        });
    }

    pub(crate) fn set_hard_break_markers_visible<V: 'static>(
        &self,
        visible: bool,
        context: &mut Context<V>,
    ) {
        let Some(state) = self.editor_state() else {
            return;
        };
        if state.hard_break_markers.replace(visible) != visible {
            state.document_view.update(context, |_, cx| cx.notify());
        }
    }

    pub(crate) fn apply_presentation<V: 'static>(
        &self,
        presentation: &crate::app::presentation::PresentationSettings,
        context: &mut Context<V>,
    ) {
        let Some(state) = self.editor_state() else {
            return;
        };
        state.document_view.update(context, |view, view_context| {
            let revealed = view.source_syntax_revealed().unwrap_or(false);
            crate::app::presentation::apply_editor_presentation(
                view,
                presentation,
                revealed,
                view_context,
            );
        });
    }

    pub(crate) fn set_disabled_commands<V: 'static>(
        &self,
        command_ids: &std::collections::BTreeSet<String>,
        context: &mut Context<V>,
    ) {
        let Some(state) = self.editor_state() else {
            return;
        };
        state.document_view.update(context, |view, view_context| {
            view.set_disabled_commands(command_ids.iter().cloned(), view_context);
        });
    }

    pub(crate) fn set_source_revealed<V: 'static>(
        &self,
        revealed: bool,
        presentation: &crate::app::presentation::PresentationSettings,
        context: &mut Context<V>,
    ) {
        let Some(state) = self.editor_state() else {
            return;
        };
        state.document_view.update(context, |view, view_context| {
            view.reveal_source(revealed, view_context);
            crate::app::presentation::apply_editor_presentation(
                view,
                presentation,
                revealed,
                view_context,
            );
        });
    }

    /// Stable identifier for this tab within the current window session.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Base document title without dirty prefix or app suffix.
    pub fn title(&self) -> &SharedString {
        &self.title
    }

    /// Returns whether the Save action should be enabled for this tab (dirty or untitled, non-binary).
    pub fn can_save(&self, context: &App) -> bool {
        !self.is_binary() && (self.is_dirty(context) || self.is_untitled)
    }

    /// Filesystem path associated with this document tab, if opened from the native filesystem.
    pub fn path(&self) -> Option<PathBuf> {
        self.native_path()
    }

    pub(crate) fn suggested_save_name(&self) -> String {
        let name = Path::new(self.title.as_ref())
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("Untitled");
        if Path::new(name).extension().is_some() {
            name.to_owned()
        } else {
            format!("{name}.md")
        }
    }

    pub(crate) fn source<'a>(&self, context: &'a App) -> Option<&'a str> {
        self.editor_state()?
            .document_view
            .read(context)
            .source_buffer()
            .map(|buffer| buffer.text())
    }

    pub(crate) fn record_saved_source(&mut self, source: String) {
        self.is_untitled = false;
        if let Some(state) = self.editor_state_mut() {
            state.saved_source = source;
            state.cache.invalidate_saved();
            state.pending_external_source = None;
            state.dismissed_external_source = None;
        }
    }

    pub(crate) fn record_saved_location<V: 'static>(
        &mut self,
        location: DocumentLocation,
        source: String,
        revision: Option<Revision>,
        context: &mut Context<V>,
    ) {
        let location_changed = self.location.as_ref() != Some(&location);
        if location_changed {
            if let Some(name) = location.file_name() {
                self.title = SharedString::from(name.to_owned());
            }
            self.location = Some(location);
        }
        if let Some(state) = self.editor_state_mut() {
            state.save_generation = state.save_generation.wrapping_add(1);
            state.revision = revision;
        }
        self.record_saved_source(source);
        if location_changed {
            self.refresh_location_bindings(context);
        }
    }

    /// Updates this tab's associated location and display title after a rename or move without
    /// altering its dirty state or saved snapshot.
    pub(crate) fn update_renamed_location<V: 'static>(
        &mut self,
        location: DocumentLocation,
        context: &mut Context<V>,
    ) {
        if self.location.as_ref() == Some(&location) {
            return;
        }
        if let Some(name) = location.file_name() {
            self.title = SharedString::from(name.to_owned());
        }
        self.location = Some(location);
        self.refresh_location_bindings(context);
    }

    fn refresh_location_bindings<V: 'static>(&self, context: &mut Context<V>) {
        if let Some(state) = self.editor_state() {
            *state.document_location.borrow_mut() = self.location.clone();
            let file_hint = location_file_hint(self.location.as_ref());
            let language = source_language_for_file(file_hint.as_deref(), self.title.as_ref());
            let provider = Arc::new(RichmarkAssetProvider::for_document_with_context(
                self.location.clone(),
                state.book_index.clone(),
                state.active_directory.clone(),
            ));
            state.document_view.update(context, |view, view_context| {
                view.set_asset_provider(Some(provider), view_context);
                view.dispatch_programmatic_command(
                    RichCommand::extension(SetSourceLanguageCommand(Some(language))),
                    view_context,
                );
                view_context.notify();
            });
        }
    }

    pub(crate) fn save_generation(&self) -> u64 {
        self.editor_state().map_or(0, |state| state.save_generation)
    }

    /// Returns whether this tab is currently locked in read-only mode.
    pub fn is_read_only(&self) -> bool {
        self.editor_state().is_some_and(|state| state.read_only)
    }

    /// Locks or unlocks editing for this tab via `gpui-rich`'s interaction policy.
    pub fn set_read_only<V: 'static>(&mut self, read_only: bool, context: &mut Context<V>) -> bool {
        let Some(state) = self.editor_state_mut() else {
            return false;
        };
        if state.read_only == read_only {
            return false;
        }
        state.read_only = read_only;
        let policy = interaction_policy(state.read_only, state.collapsible_headings);
        state.document_view.update(context, |view, view_context| {
            view.configure(
                ViewConfigPatch::new().with_policy(ConfigChange::Set(policy)),
                view_context,
            );
        });
        true
    }

    pub(crate) fn set_collapsible_headings<V: 'static>(
        &mut self,
        enabled: bool,
        context: &mut Context<V>,
    ) {
        let Some(state) = self.editor_state_mut() else {
            return;
        };
        if state.collapsible_headings == enabled {
            return;
        }
        state.collapsible_headings = enabled;
        let policy = interaction_policy(state.read_only, state.collapsible_headings);
        state.document_view.update(context, |view, view_context| {
            view.configure(
                ViewConfigPatch::new().with_policy(ConfigChange::Set(policy)),
                view_context,
            );
        });
    }

    pub(crate) fn overwrite_baseline(&self) -> Option<(String, Option<String>)> {
        self.editor_state().map(|state| {
            (
                state.saved_source.clone(),
                state.dismissed_external_source.clone(),
            )
        })
    }

    pub(crate) fn apply_reloaded_source<V: 'static>(
        &mut self,
        source: String,
        read_only: bool,
        revision: Option<Revision>,
        context: &mut Context<V>,
    ) {
        self.replace_source(source, context);
        self.set_revision(revision);
        self.set_read_only(read_only, context);
    }

    /// Underlying editor entity for this tab, or `None` for non-editable tabs such as binary files.
    pub fn document_view(&self) -> Option<&Entity<RichDocumentView>> {
        self.editor_state().map(|state| &state.document_view)
    }

    /// Returns whether the document has an unresolved external disk modification.
    pub fn has_external_change(&self) -> bool {
        self.editor_state()
            .is_some_and(|state| state.pending_external_source.is_some())
    }

    /// Applies an external disk update, auto-reloading clean buffers or flagging a conflict.
    ///
    /// Returns `true` when the tab's visible state or buffer changed.
    pub fn apply_external_change<V: 'static>(
        &mut self,
        disk_source: String,
        context: &mut Context<V>,
    ) -> bool {
        let Some(state) = self.editor_state() else {
            return false;
        };
        let current_source = state
            .document_view
            .read(context)
            .source_buffer()
            .map(|buffer| buffer.text().to_string())
            .unwrap_or_default();

        match decide_external_change(
            &state.saved_source,
            &current_source,
            &disk_source,
            state.pending_external_source.as_deref(),
            state.dismissed_external_source.as_deref(),
        ) {
            ExternalChangeDecision::NoOp => false,
            ExternalChangeDecision::AutoReload => {
                self.replace_source(disk_source, context);
                true
            }
            ExternalChangeDecision::SyncClean => {
                self.record_saved_source(disk_source);
                true
            }
            ExternalChangeDecision::ClearConflict => {
                if let Some(state) = self.editor_state_mut() {
                    state.pending_external_source = None;
                    state.dismissed_external_source = None;
                }
                true
            }
            ExternalChangeDecision::ShowConflict => {
                if let Some(state) = self.editor_state_mut() {
                    state.pending_external_source = Some(disk_source);
                    state.dismissed_external_source = None;
                }
                true
            }
        }
    }

    /// Replaces the tab's buffer with any cached external disk contents, discarding local edits.
    ///
    /// Returns `true` when a reload was performed.
    pub fn reload_from_disk<V: 'static>(&mut self, context: &mut Context<V>) -> bool {
        if self.is_binary() {
            return false;
        }
        let Some(source) = self
            .editor_state_mut()
            .and_then(|state| state.pending_external_source.take())
        else {
            return false;
        };

        self.replace_source(source, context);
        true
    }

    /// Dismisses the pending external change warning ribbon while keeping local unsaved edits.
    ///
    /// Returns `true` if a pending warning was dismissed.
    pub fn dismiss_external_change(&mut self) -> bool {
        let Some(state) = self.editor_state_mut() else {
            return false;
        };
        let Some(pending) = state.pending_external_source.take() else {
            return false;
        };
        state.dismissed_external_source = Some(pending);
        true
    }

    fn replace_source<V: 'static>(&mut self, source: String, context: &mut Context<V>) {
        self.record_saved_source(source.clone());

        let Some(state) = self.editor_state_mut() else {
            return;
        };
        state.cache = cache::CachedTabMetrics::default();
        state.document_view.update(context, |view, view_context| {
            let was_revealed = view.source_syntax_revealed().unwrap_or(false);
            let previous_cursor = view.source_selection().map(|range| range.end).unwrap_or(0);
            let clamped_cursor = clamp_to_char_boundary(&source, previous_cursor);

            view.clear_asset_cache(view_context);
            view.set_source_buffer(SourceBuffer::new(source), view_context);
            if was_revealed {
                view.reveal_source(true, view_context);
                crate::app::syntax_theme::apply_source_mode_presentation(view, true, view_context);
            }
            view.select_source(clamped_cursor, clamped_cursor, view_context);
        });
    }

    /// Returns whether the current buffer differs from the last saved or opened snapshot.
    pub fn is_dirty(&self, context: &App) -> bool {
        self.editor_state().is_some_and(|state| {
            state
                .document_view
                .read(context)
                .source_buffer()
                .is_some_and(|buffer| state.cache.is_dirty(buffer, &state.saved_source))
        })
    }

    /// Tab label, prefixed with `*` when the document has unsaved edits.
    pub fn display_title(&self, context: &App) -> SharedString {
        if self.is_dirty(context) {
            SharedString::from(format!("*{}", self.title))
        } else {
            self.title.clone()
        }
    }

    /// Window title bar string formatted as `<display_title> - Richmark`.
    pub fn window_title(&self, context: &App) -> SharedString {
        SharedString::from(format!("{} - Richmark", self.display_title(context)))
    }

    /// Computes live cursor and word/character statistics from the current source buffer.
    pub fn stats(&self, context: &App) -> DocumentStats {
        let Some(state) = self.editor_state() else {
            return DocumentStats::default();
        };
        let view = state.document_view.read(context);
        let Some(buffer) = view.source_buffer() else {
            return DocumentStats::default();
        };
        let cursor_offset = view.source_selection().map(|range| range.end).unwrap_or(0);
        state.cache.stats(buffer, cursor_offset)
    }

    /// Extracts ATX headings from the current source buffer for outline navigation.
    pub fn outline_headings(&self, context: &App) -> Vec<OutlineHeading> {
        let Some(state) = self.editor_state() else {
            return Vec::new();
        };
        let view = state.document_view.read(context);
        let Some(buffer) = view.source_buffer() else {
            return Vec::new();
        };
        state.cache.outline_headings(buffer)
    }

    /// Returns the active cursor's byte offset inside the source buffer.
    pub fn cursor_byte_offset(&self, context: &App) -> usize {
        self.editor_state()
            .and_then(|state| state.document_view.read(context).source_selection())
            .map(|range| range.end)
            .unwrap_or(0)
    }
}

fn location_file_hint(location: Option<&DocumentLocation>) -> Option<PathBuf> {
    location.map(|loc| match loc {
        DocumentLocation::StandaloneNative { path } => path.clone(),
        DocumentLocation::Entry { path, .. } => path.to_native_relative(),
    })
}

fn rebuild_source_presentation<V: 'static>(state: &EditorTabState, context: &mut Context<V>) {
    let show_soft_breaks = state.soft_breaks_visible.get();
    let hide_frontmatter = state.frontmatter_display.get() == FrontmatterDisplayMode::Hidden;
    state.document_view.update(context, |view, view_context| {
        view.set_source_presentation(
            Some(Box::new(
                MarkdownSourcePresentation::default()
                    .with_visible_soft_breaks(show_soft_breaks)
                    .with_hidden_frontmatter(hide_frontmatter)
                    .with_hard_break_markers(Rc::clone(&state.hard_break_markers))
                    .with_book_context(
                        state.book_index.clone(),
                        Rc::clone(&state.document_location),
                    ),
            )),
            view_context,
        );
    });
}

fn interaction_policy(read_only: bool, collapsible_headings: bool) -> InteractionPolicy {
    let mut policy = if read_only {
        InteractionPolicy::viewer()
    } else {
        InteractionPolicy::editable()
    };
    policy.reading.heading_collapse = collapsible_headings;
    policy
}

mod assets;
mod cache;
mod file_kind;
mod metadata;
#[cfg(test)]
mod tests;
mod types;
mod view_setup;

use self::assets::RichmarkAssetProvider;
pub use self::file_kind::{
    decode_text_bytes, is_markdown_extension, should_open_in_source_mode, source_language_for_file,
};
use self::metadata::clamp_to_char_boundary;
pub use self::metadata::{
    compute_document_stats, extract_outline_headings, heading_slug, next_active_index_after_close,
    resolve_heading_anchor_offset,
};
pub use self::types::{
    DocumentStats, ExternalChangeDecision, OutlineHeading, StatusMetric, decide_external_change,
};
pub(crate) use self::view_setup::configure_document_view;
