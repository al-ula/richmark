//! App-level open directory lifecycle, async tree loading, entry opening, and directory event loop.

mod operations;

pub(crate) use operations::{DirectoryEditKind, DirectoryEditState};

use super::commands::{AppCommand, SidebarPanel};
use crate::RichmarkApp;
use crate::directory_tree::OpenDirectory;
use crate::document_tab::decode_text_bytes;
use crate::storage::{
    DirectoryEvent, DocumentLocation, StorageLocation, StorageMultiplicity, StorageUsage, VfsPath,
};
#[cfg(not(target_family = "wasm"))]
use gpui_kit::{AppContext as _, Window};
use gpui_kit::{Context, Task};
use gpui_rich::model::command::CommandOutcome;
use std::collections::HashSet;
#[cfg(not(target_family = "wasm"))]
use std::path::PathBuf;
use std::sync::Arc;

impl RichmarkApp {
    /// Opens a native picker that accepts a file (and a directory on platforms supporting mixed
    /// selection) and dispatches either [`AppCommand::OpenDirectory`] or [`AppCommand::OpenFilePath`].
    #[cfg(not(target_family = "wasm"))]
    pub fn prompt_open_path(&mut self, window: &mut Window, context: &mut Context<Self>) {
        if !self.policy.allows_local_open() && !self.policy.allows_open_folder() {
            return;
        }
        let allow_directories =
            self.policy.allows_open_folder() && context.can_select_mixed_files_and_dirs();
        let allow_files = self.policy.allows_local_open();
        let prompt = if allow_files && allow_directories {
            "Open file or folder"
        } else if allow_directories {
            "Open folder"
        } else {
            "Open file"
        };
        let receiver = context.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: allow_files,
            directories: allow_directories,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        let window_handle = window.window_handle();
        context
            .spawn(async move |weak_app, async_app| {
                let selection = match receiver.await {
                    Ok(Ok(Some(paths))) => paths,
                    Ok(Ok(None)) => return,
                    Ok(Err(error)) => {
                        eprintln!("richmark: open dialog failed: {error}");
                        return;
                    }
                    Err(error) => {
                        eprintln!("richmark: open dialog cancelled unexpectedly: {error}");
                        return;
                    }
                };

                let Some(path) = selection.into_iter().next() else {
                    return;
                };

                let command = if path.is_dir() {
                    AppCommand::OpenDirectory(StorageLocation::Native { path })
                } else {
                    AppCommand::OpenFilePath {
                        path,
                        preview: false,
                    }
                };

                let update_result =
                    async_app.update_window(window_handle, |_root, window, application| {
                        if let Some(app_entity) = weak_app.upgrade() {
                            app_entity.update(application, |app, context| {
                                app.dispatch_user_command_in_window(command, window, context);
                            });
                        }
                    });
                if let Err(error) = update_result {
                    eprintln!("richmark: failed to apply opened path: {error}");
                }
            })
            .detach();
    }

    /// Opens a native folder picker to set the app-level open directory.
    #[cfg(not(target_family = "wasm"))]
    pub fn prompt_open_directory(&mut self, window: &mut Window, context: &mut Context<Self>) {
        if !self.policy.allows_open_folder() {
            return;
        }
        let receiver = context.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open folder".into()),
        });
        let window_handle = window.window_handle();
        context
            .spawn(async move |weak_app, async_app| {
                let selection = match receiver.await {
                    Ok(Ok(Some(paths))) => paths,
                    Ok(Ok(None)) => return,
                    Ok(Err(error)) => {
                        eprintln!("richmark: folder dialog failed: {error}");
                        return;
                    }
                    Err(error) => {
                        eprintln!("richmark: folder dialog cancelled unexpectedly: {error}");
                        return;
                    }
                };

                let Some(path) = selection.into_iter().next() else {
                    return;
                };

                let update_result =
                    async_app.update_window(window_handle, |_root, window, application| {
                        if let Some(app_entity) = weak_app.upgrade() {
                            app_entity.update(application, |app, context| {
                                app.dispatch_user_command_in_window(
                                    AppCommand::OpenDirectory(StorageLocation::Native { path }),
                                    window,
                                    context,
                                );
                            });
                        }
                    });
                if let Err(error) = update_result {
                    eprintln!("richmark: failed to open folder: {error}");
                }
            })
            .detach();
    }

    pub(crate) fn open_directory_location(
        &mut self,
        location: StorageLocation,
        reveal_sidebar: bool,
        restore_expanded: Vec<VfsPath>,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let registry = self.storage_registry.clone();
        self.directory_mount_generation = self.directory_mount_generation.wrapping_add(1);
        let generation = self.directory_mount_generation;

        context
            .spawn(async move |weak_app, async_app| {
                let backend = match registry.open(location.clone()).await {
                    Ok(backend) => backend,
                    Err(error) => {
                        let _ = weak_app.update(async_app, |app, context| {
                            if app.directory_mount_generation == generation {
                                app.report_error(
                                    format!(
                                        "Could not open {}: {error}",
                                        location.default_display_name()
                                    ),
                                    context,
                                );
                            }
                        });
                        return;
                    }
                };

                let root_entries = match backend.list_dir(&VfsPath::root()).await {
                    Ok(entries) => entries,
                    Err(error) => {
                        let _ = weak_app.update(async_app, |app, context| {
                            if app.directory_mount_generation == generation {
                                app.report_error(
                                    format!("Could not list {}: {error}", backend.display_name()),
                                    context,
                                );
                            }
                        });
                        return;
                    }
                };

                let mut expanded_batches = Vec::new();
                for dir in restore_expanded {
                    if !dir.is_root()
                        && let Ok(entries) = backend.list_dir(&dir).await
                    {
                        expanded_batches.push((dir, entries));
                    }
                }

                let usage = backend.usage().await.ok().flatten();
                let watched_dirs: Vec<VfsPath> = std::iter::once(VfsPath::root())
                    .chain(expanded_batches.iter().map(|(path, _)| path.clone()))
                    .collect();
                if let Err(error) = backend.sync_watched_dirs(&watched_dirs).await {
                    log_dir_error("failed to sync watched directories", &error);
                }

                if let Err(error) = weak_app.update(async_app, |app, context| {
                    if app.directory_mount_generation != generation {
                        return;
                    }
                    let mut directory =
                        OpenDirectory::from_root_entries(Arc::clone(&backend), root_entries);
                    directory.apply_expanded_batch(expanded_batches);
                    app.apply_open_directory(directory, usage, reveal_sidebar, context);
                }) {
                    log_dir_error("failed to apply opened directory", &error);
                }
            })
            .detach();

        CommandOutcome::Executed
    }

    pub(super) fn initialize_memory_workspace(&mut self, context: &mut Context<Self>) {
        let backend = Arc::new(crate::storage::MemoryDirectoryBackend::new(
            "Richmark".to_owned(),
        ));
        self.storage_registry = crate::storage::StorageRegistry::memory_only();
        self.storage_registry.register_memory(Arc::clone(&backend));
        let directory = OpenDirectory::from_root_entries(backend, Vec::new());
        self.apply_open_directory(directory, None, false, context);
    }

    pub(super) fn apply_open_directory(
        &mut self,
        directory: OpenDirectory,
        usage: Option<StorageUsage>,
        reveal_sidebar: bool,
        context: &mut Context<Self>,
    ) {
        #[cfg(not(target_family = "wasm"))]
        if directory.capabilities().multiplicity != StorageMultiplicity::Singular
            && let Some(root) = directory.location().native_root()
        {
            self.record_recent_directory(root.to_path_buf());
        }

        let backend = directory.backend();
        self.active_directory.set(Some(Arc::clone(backend)));
        self.storage_usage = usage;
        self._directory_watch_task = backend
            .subscribe_events()
            .map(|receiver| spawn_directory_event_task(receiver, context));
        self.open_directory = Some(directory);
        self.directory_edit = None;

        if reveal_sidebar && self.policy.ui.sidebar.allows_panel(SidebarPanel::Files) {
            self.sidebar_open = true;
            self.sidebar_panel = SidebarPanel::Files;
        }

        self.refresh_book_index(context);
        self.persist_state_now(context);
        context.notify();
    }

    pub(super) fn close_directory(&mut self, context: &mut Context<Self>) -> CommandOutcome {
        let Some(directory) = self.open_directory.as_ref() else {
            return CommandOutcome::NoOp;
        };
        if directory.capabilities().multiplicity == StorageMultiplicity::Singular {
            return CommandOutcome::RejectedByPolicy;
        }
        self.directory_mount_generation = self.directory_mount_generation.wrapping_add(1);
        self.open_directory = None;
        self.directory_edit = None;
        self.active_directory.set(None);
        self.book_index.set(None);
        self.storage_usage = None;
        self._directory_watch_task = None;
        self.notify_all_editor_views(context);
        context.notify();
        CommandOutcome::Executed
    }

    pub(crate) fn refresh_directory(&mut self, context: &mut Context<Self>) -> CommandOutcome {
        let Some(directory) = self.open_directory.as_ref() else {
            return CommandOutcome::NoOp;
        };
        let backend = Arc::clone(directory.backend());
        let expected_location = directory.location().clone();
        let watched = directory.watched_directories();

        context
            .spawn(async move |weak_app, async_app| {
                let snapshots =
                    OpenDirectory::fetch_refresh_snapshot(Arc::clone(&backend), watched).await;
                let usage = backend.usage().await.ok().flatten();
                let _ = weak_app.update(async_app, |app, context| {
                    let Some(directory) = app.open_directory.as_mut() else {
                        return;
                    };
                    if directory.location() != &expected_location {
                        return;
                    }
                    directory.apply_refresh_snapshot(snapshots);
                    let synced_dirs = directory.watched_directories();
                    let sync_backend = Arc::clone(directory.backend());
                    app.storage_usage = usage;
                    context
                        .spawn(async move |_, _| {
                            if let Err(error) = sync_backend.sync_watched_dirs(&synced_dirs).await {
                                log_dir_error("failed to sync watched directories", &error);
                            }
                        })
                        .detach();
                    app.refresh_book_index(context);
                    context.notify();
                });
            })
            .detach();
        CommandOutcome::Executed
    }

    pub(crate) fn refresh_storage_usage(&self, context: &mut Context<Self>) {
        let Some(backend) = self.active_directory.get() else {
            return;
        };
        let expected_location = backend.location().clone();
        context
            .spawn(async move |weak_app, async_app| {
                let usage = backend.usage().await.ok().flatten();
                let _ = weak_app.update(async_app, |app, context| {
                    if app
                        .open_directory
                        .as_ref()
                        .is_some_and(|dir| dir.location() == &expected_location)
                    {
                        app.storage_usage = usage;
                        context.notify();
                    }
                });
            })
            .detach();
    }

    pub(crate) fn clear_web_storage(&mut self, context: &mut Context<Self>) -> CommandOutcome {
        let Some(directory) = self.open_directory.as_ref() else {
            return CommandOutcome::Unsupported;
        };
        if directory.location() != &StorageLocation::WebStorage {
            return CommandOutcome::Unsupported;
        }
        let backend = Arc::clone(directory.backend());
        context
            .spawn(async move |weak_app, async_app| {
                let result = backend.clear_all().await;
                let _ = weak_app.update(async_app, |app, context| match result {
                    Ok(()) => {
                        app.refresh_directory(context);
                        app.persist_state_now(context);
                        context.notify();
                    }
                    Err(error) => {
                        app.report_error(
                            format!("Could not clear browser storage: {error}"),
                            context,
                        );
                    }
                });
            })
            .detach();
        CommandOutcome::Executed
    }

    pub(super) fn toggle_directory_entry(
        &mut self,
        path: VfsPath,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(directory) = self.open_directory.as_mut() else {
            return CommandOutcome::NoOp;
        };
        if directory.is_expanded(&path) {
            if !directory.collapse_directory(&path) {
                return CommandOutcome::NoOp;
            }
            let watched = directory.watched_directories();
            let backend = Arc::clone(directory.backend());
            context
                .spawn(async move |_, _| {
                    if let Err(error) = backend.sync_watched_dirs(&watched).await {
                        log_dir_error("failed to sync watched directories", &error);
                    }
                })
                .detach();
            context.notify();
            return CommandOutcome::Executed;
        }

        let backend = Arc::clone(directory.backend());
        let expected_location = directory.location().clone();
        context
            .spawn(async move |weak_app, async_app| {
                let entries = match backend.list_dir(&path).await {
                    Ok(entries) => entries,
                    Err(error) => {
                        log_dir_error("failed to read directory", &error);
                        return;
                    }
                };
                let _ = weak_app.update(async_app, |app, context| {
                    let Some(directory) = app.open_directory.as_mut() else {
                        return;
                    };
                    if directory.location() != &expected_location {
                        return;
                    }
                    if directory.apply_directory_children(path, entries, true) {
                        let watched = directory.watched_directories();
                        let sync_backend = Arc::clone(directory.backend());
                        context
                            .spawn(async move |_, _| {
                                if let Err(error) = sync_backend.sync_watched_dirs(&watched).await {
                                    log_dir_error("failed to sync watched directories", &error);
                                }
                            })
                            .detach();
                        app.persist_state_now(context);
                        context.notify();
                    }
                });
            })
            .detach();
        CommandOutcome::Executed
    }

    /// Opens a file addressed by relative `VfsPath` inside the active open directory.
    pub(crate) fn open_entry(
        &mut self,
        path: VfsPath,
        preview: bool,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(directory) = self.open_directory.as_ref() else {
            return CommandOutcome::Unsupported;
        };
        let storage = directory.location().clone();
        let target_location = DocumentLocation::entry(storage, path.clone());

        if let Some(existing_index) = self.tabs.iter().position(|tab| {
            tab.location()
                .is_some_and(|loc| loc.same_document(&target_location))
        }) {
            if !preview && let Some(tab) = self.tabs.get(existing_index) {
                tab.promote_preview();
            }
            self.active_tab_index = existing_index;
            context.notify();
            return CommandOutcome::Executed;
        }

        let backend = Arc::clone(directory.backend());
        context
            .spawn(async move |weak_app, async_app| {
                let result = backend.read_file(&path).await;
                let _ = weak_app.update(async_app, |app, context| {
                    if let Some(existing_index) = app.tabs.iter().position(|tab| {
                        tab.location()
                            .is_some_and(|loc| loc.same_document(&target_location))
                    }) {
                        if !preview && let Some(tab) = app.tabs.get(existing_index) {
                            tab.promote_preview();
                        }
                        app.active_tab_index = existing_index;
                        context.notify();
                        return;
                    }

                    let loaded = match result {
                        Ok(loaded) => loaded,
                        Err(error) => {
                            app.report_error(
                                format!("Could not open {}: {error}", path.display_or_root()),
                                context,
                            );
                            return;
                        }
                    };

                    let title = path.file_name().unwrap_or("Untitled").to_owned();
                    match decode_text_bytes(loaded.bytes) {
                        Some(source) => {
                            app.open_document_with_preview(
                                title,
                                Some(target_location),
                                source,
                                loaded.metadata.revision,
                                preview,
                                loaded.metadata.read_only,
                                context,
                            );
                        }
                        None => {
                            app.open_binary_tab(
                                title,
                                Some(target_location.clone()),
                                preview,
                                context,
                            );
                            #[cfg(not(target_family = "wasm"))]
                            if let Some(native_path) = target_location.native_path() {
                                app.record_recent_file(native_path);
                            }
                        }
                    }
                    app.persist_state_now(context);
                });
            })
            .detach();
        CommandOutcome::Executed
    }

    /// Opens a standalone native filesystem path into a tab (or focuses it if already open).
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn open_file_path(
        &mut self,
        path: PathBuf,
        preview: bool,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let target_location = self.location_for_native_path(path.clone());
        if let DocumentLocation::Entry { path: vfs_path, .. } = &target_location {
            return self.open_entry(vfs_path.clone(), preview, context);
        }

        if let Some(existing_index) = self.tabs.iter().position(|tab| {
            tab.location()
                .is_some_and(|loc| loc.same_document(&target_location))
        }) {
            if !preview && let Some(tab) = self.tabs.get(existing_index) {
                tab.promote_preview();
            }
            self.active_tab_index = existing_index;
            context.notify();
            return CommandOutcome::Executed;
        }

        let read_path = path.clone();
        context
            .spawn(async move |weak_app, async_app| {
                let result = async_app
                    .background_executor()
                    .spawn(async move {
                        let bytes = std::fs::read(&read_path)?;
                        let read_only = super::files::io::is_path_read_only(&read_path);
                        Ok::<(Vec<u8>, bool), std::io::Error>((bytes, read_only))
                    })
                    .await;

                if let Err(error) = weak_app.update(async_app, |app, context| {
                    if let Some(existing_index) = app.tabs.iter().position(|tab| {
                        tab.location()
                            .is_some_and(|loc| loc.same_document(&target_location))
                    }) {
                        if !preview && let Some(tab) = app.tabs.get(existing_index) {
                            tab.promote_preview();
                        }
                        app.active_tab_index = existing_index;
                        context.notify();
                        return;
                    }

                    let (bytes, read_only) = match result {
                        Ok(loaded) => loaded,
                        Err(error) => {
                            app.report_error(
                                format!("Could not open {}: {error}", path.display()),
                                context,
                            );
                            return;
                        }
                    };

                    let title = path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("Untitled")
                        .to_string();

                    match decode_text_bytes(bytes) {
                        Some(source) => {
                            app.open_document_with_preview(
                                title,
                                Some(target_location),
                                source,
                                None,
                                preview,
                                read_only,
                                context,
                            );
                        }
                        None => {
                            app.open_binary_tab(title, Some(target_location), preview, context);
                            app.record_recent_file(path);
                        }
                    }
                    app.persist_state_now(context);
                }) {
                    eprintln!("richmark: could not apply opened file: {error}");
                }
            })
            .detach();
        CommandOutcome::Executed
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn location_for_native_path(&self, path: PathBuf) -> DocumentLocation {
        let standalone = DocumentLocation::standalone_native(path);
        if let Some(directory) = self.open_directory.as_ref()
            && let Some(vfs) = standalone.relative_to(directory.location())
            && !vfs.is_root()
        {
            return DocumentLocation::entry(directory.location().clone(), vfs);
        }
        standalone
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn open_document_with_preview(
        &mut self,
        title: impl Into<gpui_kit::SharedString>,
        location: Option<DocumentLocation>,
        source: String,
        revision: Option<crate::storage::Revision>,
        preview: bool,
        read_only: bool,
        context: &mut Context<Self>,
    ) {
        let id = self.allocate_tab_id();
        #[cfg(not(target_family = "wasm"))]
        if let (Some(watcher), Some(native_path)) = (
            self.file_watcher.as_mut(),
            location.as_ref().and_then(DocumentLocation::native_path),
        ) && let Err(error) = watcher.watch_tab(id, &native_path)
        {
            eprintln!(
                "richmark: failed to watch {}: {error}",
                native_path.display()
            );
        }
        let mut tab = crate::document_tab::DocumentTab::new_with_context(
            id,
            title,
            location.clone(),
            source,
            self.soft_breaks_visible,
            self.book_index.clone(),
            self.active_directory.clone(),
            context,
        );
        tab.set_revision(revision);
        tab.set_hard_break_markers_visible(self.hard_break_markers_visible, context);
        tab.set_collapsible_headings(self.collapsible_headings, context);
        tab.set_frontmatter_display(self.frontmatter_display, context);
        tab.set_frontmatter_view(self.frontmatter_view, context);
        tab.apply_presentation(&self.presentation, context);
        tab.set_read_only(read_only, context);
        tab.set_preview(preview);
        self.attach_tab_persistence(&mut tab, context);
        #[cfg(not(target_family = "wasm"))]
        if let Some(native_path) = location.as_ref().and_then(DocumentLocation::native_path) {
            self.record_recent_file(native_path);
        }

        if preview
            && let Some(preview_index) = self
                .tabs
                .iter()
                .position(|existing| existing.is_preview(context))
        {
            #[cfg(not(target_family = "wasm"))]
            if let Some(previous) = self.tabs.get(preview_index)
                && let Some(watcher) = self.file_watcher.as_mut()
            {
                watcher.unwatch_tab(previous.id());
            }
            if let Some(slot) = self.tabs.get_mut(preview_index) {
                *slot = tab;
            }
            self.active_tab_index = preview_index;
            context.notify();
            return;
        }

        if let [existing] = self.tabs.as_mut_slice()
            && existing.is_empty_untitled(context)
        {
            *existing = tab;
            self.active_tab_index = 0;
        } else {
            self.tabs.push(tab);
            self.active_tab_index = self.tabs.len() - 1;
        }
        context.notify();
    }

    pub(super) fn apply_directory_events(
        &mut self,
        events: Vec<DirectoryEvent>,
        context: &mut Context<Self>,
    ) {
        let Some(directory) = self.open_directory.as_ref() else {
            return;
        };
        let backend = Arc::clone(directory.backend());
        let expected_location = directory.location().clone();
        let watched = directory.watched_directories();

        let mut full_refresh = false;
        let mut changed_dirs: HashSet<VfsPath> = HashSet::new();
        let mut changed_files: HashSet<VfsPath> = HashSet::new();

        for event in events {
            match event {
                DirectoryEvent::FullRefreshNeeded => full_refresh = true,
                DirectoryEvent::DirectoriesChanged(dirs) => changed_dirs.extend(dirs),
                DirectoryEvent::FilesChanged(files) => changed_files.extend(files),
                DirectoryEvent::Renamed { from, to } => {
                    if let Some(parent) = from.parent() {
                        changed_dirs.insert(parent);
                    }
                    if let Some(parent) = to.parent() {
                        changed_dirs.insert(parent);
                    }
                }
            }
        }

        let dirs_to_refresh: Vec<VfsPath> = if full_refresh {
            watched
        } else {
            changed_dirs
                .into_iter()
                .filter(|dir| dir.is_root() || directory.is_expanded(dir))
                .collect()
        };

        let matching_tabs: Vec<(u64, VfsPath, u64, Option<crate::storage::Revision>)> = self
            .tabs
            .iter()
            .filter_map(|tab| {
                let vfs = tab.location()?.relative_to(&expected_location)?;
                if changed_files.contains(&vfs) || full_refresh {
                    Some((
                        tab.id(),
                        vfs,
                        tab.save_generation(),
                        tab.revision().cloned(),
                    ))
                } else {
                    None
                }
            })
            .collect();

        if dirs_to_refresh.is_empty() && matching_tabs.is_empty() {
            return;
        }

        let touches_book = full_refresh
            || !dirs_to_refresh.is_empty()
            || changed_files.iter().any(|path| {
                path.extension()
                    .is_none_or(crate::document_tab::is_markdown_extension)
            });

        context
            .spawn(async move |weak_app, async_app| {
                let snapshots = if dirs_to_refresh.is_empty() {
                    Vec::new()
                } else {
                    OpenDirectory::fetch_refresh_snapshot(Arc::clone(&backend), dirs_to_refresh)
                        .await
                };

                let mut file_updates = Vec::new();
                for (tab_id, vfs_path, generation, known_revision) in matching_tabs {
                    if let Ok(loaded) = backend.read_file(&vfs_path).await {
                        if known_revision.is_some()
                            && loaded.metadata.revision.is_some()
                            && loaded.metadata.revision == known_revision
                        {
                            continue;
                        }
                        if let Some(source) = decode_text_bytes(loaded.bytes) {
                            file_updates.push((tab_id, generation, source));
                        }
                    }
                }

                let usage = backend.usage().await.ok().flatten();

                if let Err(error) =
                    weak_app.update(async_app, |app, context| {
                        let still_mounted = app
                            .open_directory
                            .as_ref()
                            .is_some_and(|dir| dir.location() == &expected_location);
                        if !still_mounted {
                            return;
                        }

                        let mut tree_changed = false;
                        if !snapshots.is_empty()
                            && let Some(directory) = app.open_directory.as_mut()
                        {
                            tree_changed = directory.apply_refresh_snapshot(snapshots);
                            if tree_changed {
                                let synced = directory.watched_directories();
                                let sync_backend = Arc::clone(directory.backend());
                                context
                                .spawn(async move |_, _| {
                                    if let Err(error) =
                                        sync_backend.sync_watched_dirs(&synced).await
                                    {
                                        eprintln!(
                                            "richmark: failed to sync watched directories: {error}"
                                        );
                                    }
                                })
                                .detach();
                            }
                        }

                        app.storage_usage = usage;

                        for (tab_id, generation, source) in file_updates {
                            if !app.tabs.iter().any(|tab| {
                                tab.id() == tab_id && tab.save_generation() == generation
                            }) {
                                continue;
                            }
                            app.dispatch_command(
                                AppCommand::ExternalFileChanged { tab_id, source },
                                context,
                            );
                        }

                        if tree_changed || touches_book {
                            app.refresh_book_index(context);
                        }
                        context.notify();
                    })
                {
                    eprintln!("richmark: failed to apply directory event update: {error}");
                }
            })
            .detach();
    }
}

pub(super) fn spawn_directory_event_task(
    receiver: async_channel::Receiver<DirectoryEvent>,
    context: &mut Context<RichmarkApp>,
) -> Task<()> {
    context.spawn(async move |weak_app, async_app| {
        use std::time::Duration;

        while let Ok(initial_event) = receiver.recv().await {
            let mut events = vec![initial_event];
            async_app
                .background_executor()
                .timer(Duration::from_millis(80))
                .await;
            while let Ok(more) = receiver.try_recv() {
                events.push(more);
            }

            if weak_app
                .update(async_app, |app, context| {
                    app.apply_directory_events(events, context);
                })
                .is_err()
            {
                break;
            }
        }
    })
}

fn log_dir_error(context_msg: &str, error: &dyn std::fmt::Display) {
    #[cfg(not(target_family = "wasm"))]
    eprintln!("richmark: {context_msg}: {error}");
    #[cfg(target_family = "wasm")]
    log::error!("richmark: {context_msg}: {error}");
}
