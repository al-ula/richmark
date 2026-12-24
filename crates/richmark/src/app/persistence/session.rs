//! Session restore, debounced persistence scheduling, and recovery sync for [`RichmarkApp`].

#[cfg(target_family = "wasm")]
use super::super::commands::LaunchBehavior;
#[cfg(not(target_family = "wasm"))]
use super::super::files::io::is_path_read_only;
use super::super::theme_settings;
#[cfg(target_family = "wasm")]
use super::WebWorkspaceTab;
#[cfg(target_family = "wasm")]
use super::save_state;
use super::{
    AppSettings, AppState, DirectoryState, SCHEMA_VERSION, SidebarState, save_settings_async,
};
#[cfg(not(target_family = "wasm"))]
use super::{
    NativeRestorePlan, PersistedTab, RecoverySnapshot, SessionLock, WindowState, record_recent_path,
};
use crate::RichmarkApp;
use crate::document_tab::DocumentTab;
use crate::document_tab::decode_text_bytes;
#[cfg(target_family = "wasm")]
use crate::storage::{DocumentLocation, StorageLocation};
use gpui_kit::{App, Context, Window};
#[cfg(not(target_family = "wasm"))]
use std::collections::HashSet;
#[cfg(not(target_family = "wasm"))]
use std::path::{Path, PathBuf};
use std::time::Duration;

const STATE_SAVE_DEBOUNCE: Duration = Duration::from_millis(300);

/// Computed native session state and recovery file mutations for a single persistence pass.
#[cfg(not(target_family = "wasm"))]
pub(in crate::app) struct NativeStatePlan {
    pub state: AppState,
    pub save_snapshots: Vec<RecoverySnapshot>,
    pub remove_snapshot_ids: Vec<String>,
    pub active_recovery_ids: HashSet<String>,
}

impl RichmarkApp {
    /// Returns true when this instance owns session-state writes (`state.json` and `recovery/`).
    pub(in crate::app) fn owns_session(&self) -> bool {
        #[cfg(not(target_family = "wasm"))]
        {
            self.persistence_enabled && self.session_lock.is_some()
        }
        #[cfg(target_family = "wasm")]
        {
            self.persistence_enabled
        }
    }

    /// Applies persisted settings and restores session state, wiring window/quit flush hooks.
    pub(in crate::app) fn initialize_persistence(
        &mut self,
        settings: AppSettings,
        state: AppState,
        #[cfg(not(target_family = "wasm"))] restore_plan: NativeRestorePlan,
        #[cfg(not(target_family = "wasm"))] session_lock: Option<SessionLock>,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        self.persistence_enabled = true;
        #[cfg(not(target_family = "wasm"))]
        {
            self.session_lock = session_lock;
        }
        self.apply_persisted_settings(settings, context);
        self.restore_persisted_state(
            state,
            #[cfg(not(target_family = "wasm"))]
            restore_plan,
            window,
            context,
        );

        #[cfg(not(target_family = "wasm"))]
        if self.owns_session() {
            self.last_window_state = Some(WindowState::from_window_bounds(window.window_bounds()));
            let bounds_subscription =
                context.observe_window_bounds(window, |this, window, context| {
                    let current = WindowState::from_window_bounds(window.window_bounds());
                    if this.last_window_state != Some(current) {
                        this.last_window_state = Some(current);
                        this.schedule_state_save(context);
                    }
                });
            self._window_bounds_subscription = Some(bounds_subscription);

            let quit_subscription = context.on_app_quit(|app, context| {
                app.persist_state_now(context);
                async {}
            });
            self._app_quit_subscription = Some(quit_subscription);
        }
    }

    fn apply_persisted_settings(&mut self, settings: AppSettings, context: &mut Context<Self>) {
        self.footer_visible = settings.footer_visible;
        self.always_show_tab_bar = settings.always_show_tab_bar;
        self.window_decorations = settings.window_decorations;
        #[cfg(target_os = "linux")]
        {
            self.last_requested_decorations = settings.window_decorations;
        }
        self.soft_breaks_visible = settings.soft_breaks_visible;
        self.hard_break_markers_visible = settings.hard_break_markers_visible;
        self.collapsible_headings = settings.collapsible_headings;
        self.frontmatter_display = settings.frontmatter_display;
        self.frontmatter_view = settings.frontmatter_view;
        self.status_metric = settings.status_metric;
        self.launch_behavior = settings.launch_behavior;
        self.launch_targets_override_session = settings.launch_targets_override_session;
        self.presentation = settings.presentation.normalized();
        theme_settings::set_ui_font_overrides(
            self.presentation.ui_font_family.clone(),
            self.presentation.ui_font_size_px,
            context,
        );
        for tab in &mut self.tabs {
            tab.set_soft_breaks_visible(self.soft_breaks_visible, context);
            tab.set_hard_break_markers_visible(self.hard_break_markers_visible, context);
            tab.set_collapsible_headings(self.collapsible_headings, context);
            tab.set_frontmatter_display(self.frontmatter_display, context);
            tab.set_frontmatter_view(self.frontmatter_view, context);
            tab.apply_presentation(&self.presentation, context);
        }
    }

    fn restore_persisted_state(
        &mut self,
        state: AppState,
        #[cfg(not(target_family = "wasm"))] restore_plan: NativeRestorePlan,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        #[cfg(not(target_family = "wasm"))]
        let should_restore_session = self.owns_session() && restore_plan.restore_session;
        #[cfg(target_family = "wasm")]
        let should_restore_session =
            self.owns_session() && self.launch_behavior == LaunchBehavior::RestoreSession;

        #[cfg(not(target_family = "wasm"))]
        {
            self.recent_files = state.recent_files;
            self.recent_directories = state.recent_directories;
        }

        #[cfg(target_family = "wasm")]
        let web_expanded = state
            .directory
            .as_ref()
            .filter(|dir| dir.location == StorageLocation::WebStorage)
            .map(|dir| dir.expanded.clone())
            .unwrap_or_default();

        if should_restore_session {
            self.sidebar_open = state.sidebar.open;
            self.sidebar_panel = state.sidebar.panel;
            if state.empty_workspace {
                self.tabs.clear();
                self.focus_active_editor(window, context);
            }

            #[cfg(not(target_family = "wasm"))]
            {
                if restore_plan.restore_directory
                    && let Some(directory_state) = state.directory
                {
                    self.restore_directory_state(directory_state, context);
                }
                self.restore_native_tabs(state.tabs, state.active_tab_index, window, context);
            }

            #[cfg(target_family = "wasm")]
            {
                self.restore_web_workspace_tabs(
                    state.workspace_tabs,
                    state.active_tab_index,
                    window,
                    context,
                );
            }
        }

        // Singular WebStorage is always mounted on Web startup regardless of LaunchBehavior.
        #[cfg(target_family = "wasm")]
        {
            self.open_directory_location(StorageLocation::WebStorage, false, web_expanded, context);
        }

        let observe_changes = self.owns_session();
        for tab in &mut self.tabs {
            tab.set_link_activated_handler(context, |app, href, context| {
                app.handle_editor_link_activated(href, context);
            });
            if observe_changes {
                tab.set_change_observer(context, |app, context| {
                    app.schedule_state_save(context);
                });
            }
        }
        context.notify();
    }

    #[cfg(not(target_family = "wasm"))]
    fn restore_directory_state(
        &mut self,
        directory_state: DirectoryState,
        context: &mut Context<Self>,
    ) {
        self.open_directory_location(
            directory_state.location,
            false,
            directory_state.expanded,
            context,
        );
    }

    #[cfg(not(target_family = "wasm"))]
    fn restore_native_tabs(
        &mut self,
        persisted_tabs: Vec<PersistedTab>,
        saved_active_index: usize,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        let mut restored_tabs = Vec::new();
        for entry in persisted_tabs {
            if let Some(tab) = self.restore_single_native_tab(entry, context) {
                restored_tabs.push(tab);
            }
        }

        if restored_tabs.is_empty() {
            return;
        }

        self.tabs = restored_tabs;
        self.sync_next_untitled_number();
        self.active_tab_index = saved_active_index.min(self.tabs.len().saturating_sub(1));
        self.focus_active_editor(window, context);
    }

    #[cfg(not(target_family = "wasm"))]
    fn restore_single_native_tab(
        &mut self,
        entry: PersistedTab,
        context: &mut Context<Self>,
    ) -> Option<DocumentTab> {
        let snapshot = entry
            .recovery_id
            .as_deref()
            .and_then(super::load_recovery_snapshot);

        if let Some(path) = entry.path {
            match std::fs::read(&path) {
                Ok(bytes) => {
                    let title = title_for_path(&path);
                    let id = self.allocate_tab_id();
                    let tab = match decode_text_bytes(bytes) {
                        Some(disk_source) => {
                            let file_read_only = is_path_read_only(&path);
                            let doc_location = self.location_for_native_path(path.clone());
                            let mut tab = if let Some(snapshot) = snapshot {
                                let mut tab = DocumentTab::new_restored(
                                    id,
                                    title,
                                    Some(doc_location),
                                    snapshot.source,
                                    disk_source,
                                    false,
                                    self.soft_breaks_visible,
                                    self.book_index.clone(),
                                    self.active_directory.clone(),
                                    context,
                                );
                                tab.set_recovery_id(Some(snapshot.id));
                                tab
                            } else {
                                DocumentTab::new_with_context(
                                    id,
                                    title,
                                    Some(doc_location),
                                    disk_source,
                                    self.soft_breaks_visible,
                                    self.book_index.clone(),
                                    self.active_directory.clone(),
                                    context,
                                )
                            };
                            tab.set_hard_break_markers_visible(
                                self.hard_break_markers_visible,
                                context,
                            );
                            tab.set_collapsible_headings(self.collapsible_headings, context);
                            tab.set_frontmatter_display(self.frontmatter_display, context);
                            tab.set_frontmatter_view(self.frontmatter_view, context);
                            tab.apply_presentation(&self.presentation, context);
                            if entry.is_preview {
                                tab.set_preview(true);
                            }
                            if entry.source_revealed {
                                tab.set_source_revealed(true, &self.presentation, context);
                            }
                            if file_read_only {
                                tab.set_read_only(true, context);
                            }
                            if let Some(watcher) = self.file_watcher.as_mut()
                                && let Err(error) = watcher.watch_tab(id, &path)
                            {
                                eprintln!("richmark: failed to watch {}: {error}", path.display());
                            }
                            tab
                        }
                        None => {
                            let doc_location = self.location_for_native_path(path);
                            let tab = DocumentTab::new_binary(id, title, Some(doc_location));
                            if entry.is_preview {
                                tab.set_preview(true);
                            }
                            tab
                        }
                    };
                    Some(tab)
                }
                Err(_) => {
                    let snapshot = snapshot?;
                    let id = self.allocate_tab_id();
                    let mut tab = DocumentTab::new_restored(
                        id,
                        snapshot.title,
                        None,
                        snapshot.source,
                        String::new(),
                        true,
                        self.soft_breaks_visible,
                        self.book_index.clone(),
                        self.active_directory.clone(),
                        context,
                    );
                    tab.set_recovery_id(Some(snapshot.id));
                    tab.set_hard_break_markers_visible(self.hard_break_markers_visible, context);
                    tab.set_collapsible_headings(self.collapsible_headings, context);
                    tab.set_frontmatter_display(self.frontmatter_display, context);
                    tab.set_frontmatter_view(self.frontmatter_view, context);
                    tab.apply_presentation(&self.presentation, context);
                    if entry.source_revealed {
                        tab.set_source_revealed(true, &self.presentation, context);
                    }
                    Some(tab)
                }
            }
        } else {
            let snapshot = snapshot?;
            let id = self.allocate_tab_id();
            let title = entry.title.unwrap_or(snapshot.title);
            let mut tab = DocumentTab::new_restored(
                id,
                title,
                None,
                snapshot.source,
                String::new(),
                snapshot.is_untitled,
                self.soft_breaks_visible,
                self.book_index.clone(),
                self.active_directory.clone(),
                context,
            );
            tab.set_recovery_id(Some(snapshot.id));
            tab.set_hard_break_markers_visible(self.hard_break_markers_visible, context);
            tab.set_collapsible_headings(self.collapsible_headings, context);
            tab.set_frontmatter_display(self.frontmatter_display, context);
            tab.set_frontmatter_view(self.frontmatter_view, context);
            tab.apply_presentation(&self.presentation, context);
            if entry.source_revealed {
                tab.set_source_revealed(true, &self.presentation, context);
            }
            Some(tab)
        }
    }

    #[cfg(target_family = "wasm")]
    fn restore_web_workspace_tabs(
        &mut self,
        workspace_tabs: Vec<WebWorkspaceTab>,
        saved_active_index: usize,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        if workspace_tabs.is_empty() {
            return;
        }

        let vfs_backend = crate::storage::web_storage::open_browser_web_storage().ok();
        let mut restored_tabs = Vec::with_capacity(workspace_tabs.len());
        let mut pending_vfs_reloads: Vec<(u64, crate::storage::VfsPath, bool, String)> = Vec::new();

        for entry in workspace_tabs {
            let id = self.allocate_tab_id();
            let title = if entry.title.trim().is_empty() {
                "Untitled".to_owned()
            } else {
                entry.title
            };
            let location = entry.location.clone();
            let tab = if entry.is_binary {
                let tab = DocumentTab::new_binary(id, title, location);
                if entry.is_preview {
                    tab.set_preview(true);
                }
                tab
            } else {
                if let Some(DocumentLocation::Entry {
                    storage: StorageLocation::WebStorage,
                    path: ref vfs_path,
                }) = location
                {
                    if entry.dirty {
                        pending_vfs_reloads.push((
                            id,
                            vfs_path.clone(),
                            true,
                            entry.source.clone(),
                        ));
                    } else {
                        pending_vfs_reloads.push((id, vfs_path.clone(), false, String::new()));
                    }
                }
                let mut tab = DocumentTab::new_restored(
                    id,
                    title,
                    location,
                    entry.source,
                    entry.saved_source,
                    entry.is_untitled,
                    self.soft_breaks_visible,
                    self.book_index.clone(),
                    self.active_directory.clone(),
                    context,
                );
                tab.set_hard_break_markers_visible(self.hard_break_markers_visible, context);
                tab.set_collapsible_headings(self.collapsible_headings, context);
                tab.set_frontmatter_display(self.frontmatter_display, context);
                tab.set_frontmatter_view(self.frontmatter_view, context);
                tab.apply_presentation(&self.presentation, context);
                if entry.is_preview {
                    tab.set_preview(true);
                }
                if entry.source_revealed {
                    tab.set_source_revealed(true, &self.presentation, context);
                }
                if entry.read_only {
                    tab.set_read_only(true, context);
                }
                tab
            };
            restored_tabs.push(tab);
        }

        self.tabs = restored_tabs;
        self.sync_next_untitled_number();
        self.active_tab_index = saved_active_index.min(self.tabs.len().saturating_sub(1));
        self.focus_active_editor(window, context);

        if let Some(backend) = vfs_backend
            && !pending_vfs_reloads.is_empty()
        {
            use crate::storage::DirectoryBackend as _;
            context
                .spawn(async move |weak_app, async_app| {
                    let mut loaded_results = Vec::new();
                    for (tab_id, vfs_path, is_dirty, unsaved_source) in pending_vfs_reloads {
                        if let Ok(read) = backend.read_file(&vfs_path).await
                            && let Some(disk_source) = decode_text_bytes(read.bytes)
                        {
                            loaded_results.push((
                                tab_id,
                                disk_source,
                                read.metadata.revision,
                                is_dirty,
                                unsaved_source,
                            ));
                        }
                    }
                    let _ = weak_app.update(async_app, |app, context| {
                        for (tab_id, disk_source, revision, is_dirty, _unsaved) in loaded_results {
                            if let Some(tab) = app.tabs.iter_mut().find(|tab| tab.id() == tab_id) {
                                if !is_dirty {
                                    tab.apply_reloaded_source(
                                        disk_source,
                                        false,
                                        revision,
                                        context,
                                    );
                                } else {
                                    tab.set_revision(revision);
                                }
                            }
                        }
                        context.notify();
                    });
                })
                .detach();
        }
    }

    fn sync_next_untitled_number(&mut self) {
        let mut max_number = 1usize;
        for tab in &self.tabs {
            if let Some(suffix) = tab.title().strip_prefix("Untitled ")
                && let Ok(number) = suffix.parse::<usize>()
            {
                max_number = max_number.max(number);
            }
        }
        self.next_untitled_number = max_number + 1;
    }

    /// Attaches link activation, command policy, and persistence observers to `tab`.
    pub(in crate::app) fn attach_tab_persistence(
        &self,
        tab: &mut DocumentTab,
        context: &mut Context<Self>,
    ) {
        tab.set_disabled_commands(self.policy.disabled_commands(), context);
        tab.set_link_activated_handler(context, |app, href, context| {
            app.handle_editor_link_activated(href, context);
        });
        if !self.owns_session() {
            return;
        }
        tab.set_change_observer(context, |app, context| {
            app.schedule_state_save(context);
        });
    }

    /// Records a recently opened or saved file path on native targets.
    #[cfg(not(target_family = "wasm"))]
    pub(in crate::app) fn record_recent_file(&mut self, path: PathBuf) {
        if !self.persistence_enabled {
            return;
        }
        record_recent_path(&mut self.recent_files, path);
    }

    /// Records a recently opened directory root on native targets.
    #[cfg(not(target_family = "wasm"))]
    pub(in crate::app) fn record_recent_directory(&mut self, path: PathBuf) {
        if !self.persistence_enabled {
            return;
        }
        record_recent_path(&mut self.recent_directories, path);
    }

    /// Persists user settings immediately when persistence is enabled.
    pub(in crate::app) fn persist_settings_now(&self, context: &App) {
        if !self.persistence_enabled {
            return;
        }
        let (theme_selection, light_theme, dark_theme) =
            theme_settings::current_preferences(context);
        let settings = AppSettings {
            version: SCHEMA_VERSION,
            theme_selection,
            light_theme: Some(light_theme),
            dark_theme: Some(dark_theme),
            footer_visible: self.footer_visible,
            always_show_tab_bar: self.always_show_tab_bar,
            window_decorations: self.window_decorations,
            soft_breaks_visible: self.soft_breaks_visible,
            hard_break_markers_visible: self.hard_break_markers_visible,
            collapsible_headings: self.collapsible_headings,
            frontmatter_display: self.frontmatter_display,
            frontmatter_view: self.frontmatter_view,
            status_metric: self.status_metric,
            launch_behavior: self.launch_behavior,
            launch_targets_override_session: self.launch_targets_override_session,
            presentation: self.presentation.clone(),
        };
        save_settings_async(settings);
    }

    /// Schedules a debounced session state (and recovery / web workspace) write.
    pub(in crate::app) fn schedule_state_save(&mut self, context: &mut Context<Self>) {
        if !self.owns_session() || self.allow_window_close {
            return;
        }
        self.state_save_generation = self.state_save_generation.wrapping_add(1);
        let target_generation = self.state_save_generation;
        context
            .spawn(async move |weak_app, async_app| {
                async_app
                    .background_executor()
                    .timer(STATE_SAVE_DEBOUNCE)
                    .await;
                if let Some(app_entity) = weak_app.upgrade() {
                    app_entity.update(async_app, |app, context| {
                        if app.state_save_generation == target_generation {
                            app.persist_state_now(context);
                        }
                    });
                }
            })
            .detach();
    }

    /// Writes session state (and native recovery snapshots or web workspace tabs) asynchronously
    /// on native targets so `fsync()` never stalls the UI thread.
    pub(crate) fn persist_state_now(&mut self, context: &App) {
        if !self.owns_session() {
            return;
        }

        #[cfg(not(target_family = "wasm"))]
        {
            let plan = self.collect_native_state_plan(context, !self.allow_window_close);
            super::worker::enqueue_state_plan(plan);
        }

        #[cfg(target_family = "wasm")]
        {
            let state = self.build_web_state(context);
            save_state(&state);
        }
    }

    /// Writes clean shutdown state and deletes all crash-recovery snapshots synchronously.
    #[cfg(not(target_family = "wasm"))]
    pub(in crate::app) fn persist_clean_shutdown_state(&mut self, context: &App) {
        // Invalidate any queued debounced write so teardown cannot recreate recovery files.
        self.state_save_generation = self.state_save_generation.wrapping_add(1);
        if !self.owns_session() {
            return;
        }
        let plan = self.collect_native_state_plan(context, false);
        super::worker::flush_and_write_clean_shutdown(plan);
    }

    #[cfg(not(target_family = "wasm"))]
    pub(in crate::app) fn collect_native_state_plan(
        &mut self,
        context: &App,
        include_recovery: bool,
    ) -> NativeStatePlan {
        let mut active_recovery_ids = HashSet::new();
        let mut save_snapshots = Vec::new();
        let mut remove_snapshot_ids = Vec::new();
        let mut persisted_tabs = Vec::with_capacity(self.tabs.len());
        let mut persisted_active_index = 0usize;
        let process_id = std::process::id();

        for (index, tab) in self.tabs.iter_mut().enumerate() {
            let needs_recovery = if !include_recovery || tab.is_binary() {
                false
            } else if tab.is_untitled() {
                tab.source(context).is_some_and(|text| !text.is_empty())
            } else {
                tab.is_dirty(context)
            };

            let recovery_id = if needs_recovery {
                let had_existing_id = tab.recovery_id().is_some();
                let id = match tab.recovery_id() {
                    Some(existing) => existing.to_owned(),
                    None => {
                        let generated = format!("tab-{process_id}-{}", tab.id());
                        tab.set_recovery_id(Some(generated.clone()));
                        generated
                    }
                };
                let current_revision = tab.source_revision(context);
                let revision_changed = !had_existing_id
                    || current_revision.is_none()
                    || tab.last_persisted_recovery_revision() != current_revision;
                if revision_changed && let Some(source) = tab.source(context) {
                    save_snapshots.push(RecoverySnapshot {
                        version: SCHEMA_VERSION,
                        id: id.clone(),
                        path: tab.native_path(),
                        title: tab.title().to_string(),
                        source: source.to_owned(),
                        is_untitled: tab.is_untitled(),
                    });
                    tab.set_last_persisted_recovery_revision(current_revision);
                }
                active_recovery_ids.insert(id.clone());
                Some(id)
            } else {
                if let Some(previous_id) = tab.recovery_id().map(str::to_owned) {
                    remove_snapshot_ids.push(previous_id);
                    tab.set_recovery_id(None);
                }
                tab.set_last_persisted_recovery_revision(None);
                None
            };

            let native_path = tab.native_path();
            if native_path.is_some() || recovery_id.is_some() {
                if index == self.active_tab_index {
                    persisted_active_index = persisted_tabs.len();
                }
                persisted_tabs.push(PersistedTab {
                    title: if native_path.is_none() {
                        Some(tab.title().to_string())
                    } else {
                        None
                    },
                    path: native_path,
                    is_preview: tab.is_preview(context),
                    source_revealed: tab.is_source_revealed(context),
                    recovery_id,
                });
            }
        }

        let directory = self.open_directory.as_ref().map(|open_dir| DirectoryState {
            location: open_dir.location().clone(),
            expanded: open_dir.expanded_directories(),
        });

        let state = AppState {
            version: SCHEMA_VERSION,
            window: self.last_window_state,
            sidebar: SidebarState {
                open: self.sidebar_open,
                panel: self.sidebar_panel,
            },
            directory,
            tabs: persisted_tabs,
            workspace_tabs: Vec::new(),
            empty_workspace: self.tabs.is_empty(),
            active_tab_index: persisted_active_index,
            recent_files: self.recent_files.clone(),
            recent_directories: self.recent_directories.clone(),
        };

        NativeStatePlan {
            state,
            save_snapshots,
            remove_snapshot_ids,
            active_recovery_ids,
        }
    }

    #[cfg(target_family = "wasm")]
    fn build_web_state(&self, context: &App) -> AppState {
        let workspace_tabs = self
            .tabs
            .iter()
            .map(|tab| {
                let location = tab.location().cloned();
                let is_vfs_backed = matches!(
                    location,
                    Some(DocumentLocation::Entry {
                        storage: StorageLocation::WebStorage,
                        ..
                    })
                );
                let dirty = tab.is_dirty(context);
                // Clean WebStorage tabs reload directly from VFS blobs to avoid doubling quota usage.
                let (source, saved_source) = if is_vfs_backed && !dirty {
                    (String::new(), String::new())
                } else {
                    (
                        tab.source(context).unwrap_or_default().to_owned(),
                        tab.saved_source().unwrap_or_default().to_owned(),
                    )
                };
                WebWorkspaceTab {
                    title: tab.title().to_string(),
                    location,
                    dirty,
                    source,
                    saved_source,
                    is_untitled: tab.is_untitled(),
                    is_preview: tab.is_preview(context),
                    source_revealed: tab.is_source_revealed(context),
                    read_only: tab.is_read_only(),
                    is_binary: tab.is_binary(),
                }
            })
            .collect();

        let directory = self.open_directory.as_ref().map(|open_dir| DirectoryState {
            location: open_dir.location().clone(),
            expanded: open_dir.expanded_directories(),
        });

        AppState {
            version: SCHEMA_VERSION,
            window: None,
            sidebar: SidebarState {
                open: self.sidebar_open,
                panel: self.sidebar_panel,
            },
            directory,
            tabs: Vec::new(),
            workspace_tabs,
            empty_workspace: self.tabs.is_empty(),
            active_tab_index: self.active_tab_index,
            recent_files: Vec::new(),
            recent_directories: Vec::new(),
        }
    }
}

#[cfg(not(target_family = "wasm"))]
fn title_for_path(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Untitled".to_owned())
}
