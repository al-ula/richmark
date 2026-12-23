#[cfg(not(target_family = "wasm"))]
pub(crate) mod io;

#[cfg(not(target_family = "wasm"))]
use super::commands::AppCommand;
use crate::RichmarkApp;
use crate::document_tab::{DocumentTab, decode_text_bytes};
#[cfg(target_family = "wasm")]
use crate::storage::VfsPath;
use crate::storage::{DocumentLocation, StorageError, WriteCondition};
use gpui_kit::component::{WindowExt as _, notification::Notification};
use gpui_kit::{App, Context, SharedString, Window};
#[cfg(not(target_family = "wasm"))]
use gpui_kit::{AppContext as _, Task};
use gpui_rich::model::command::CommandOutcome;
#[cfg(not(target_family = "wasm"))]
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

impl RichmarkApp {
    /// Opens a native file dialog (or browser upload picker on Web) to load a document.
    pub fn prompt_open_document(&mut self, window: &mut Window, context: &mut Context<Self>) {
        if !self.policy.allows_local_open() {
            return;
        }
        #[cfg(not(target_family = "wasm"))]
        {
            let receiver = context.prompt_for_paths(gpui_kit::PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Open Markdown document".into()),
            });
            let window_handle = window.window_handle();
            context
                .spawn(async move |weak_app, async_app| {
                    let selection = match receiver.await {
                        Ok(Ok(Some(paths))) => paths,
                        Ok(Ok(None)) => return,
                        Ok(Err(error)) => {
                            eprintln!("richmark: file dialog failed: {error}");
                            return;
                        }
                        Err(error) => {
                            eprintln!("richmark: file dialog cancelled unexpectedly: {error}");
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
                                        AppCommand::OpenFilePath {
                                            path,
                                            preview: false,
                                        },
                                        window,
                                        context,
                                    );
                                });
                            }
                        });
                    if let Err(error) = update_result {
                        eprintln!("richmark: failed to apply opened document: {error}");
                    }
                })
                .detach();
        }

        #[cfg(target_family = "wasm")]
        {
            let _ = window;
            if let Some(upload) = context
                .try_global::<crate::web::HostCallbacks>()
                .and_then(|callbacks| callbacks.upload.as_ref())
                && let Err(error) = upload.call0(&wasm_bindgen::JsValue::UNDEFINED)
            {
                log::error!("richmark: failed to open upload dialog: {error:?}");
            }
        }
    }

    /// Exports the active tab's Markdown text as a browser file download on WebAssembly.
    pub(super) fn export_document(&mut self, context: &mut Context<Self>) -> CommandOutcome {
        #[cfg(target_family = "wasm")]
        {
            let Some(tab) = self.active_tab() else {
                return CommandOutcome::Unsupported;
            };
            if tab.is_binary() {
                return CommandOutcome::Unsupported;
            }
            let Some(source) = tab.source(context) else {
                return CommandOutcome::Unsupported;
            };
            let Some(download) = context
                .try_global::<crate::web::HostCallbacks>()
                .and_then(|callbacks| callbacks.download.as_ref())
            else {
                return CommandOutcome::Unsupported;
            };
            use wasm_bindgen::JsValue;
            if let Err(error) = download.call2(
                &JsValue::UNDEFINED,
                &JsValue::from_str(&tab.suggested_save_name()),
                &JsValue::from_str(source),
            ) {
                log::error!("richmark: Markdown download failed: {error:?}");
                self.report_save_error("Could not download the Markdown document.", context);
                return CommandOutcome::Cancelled;
            }
            CommandOutcome::Executed
        }
        #[cfg(not(target_family = "wasm"))]
        {
            let _ = context;
            CommandOutcome::Unsupported
        }
    }

    pub(super) fn save_document(
        &mut self,
        window: Option<&mut Window>,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(tab) = self.active_tab() else {
            return CommandOutcome::Unsupported;
        };
        if tab.is_binary() {
            return CommandOutcome::Unsupported;
        }
        let tab_id = tab.id();
        match tab.location().cloned() {
            Some(location) => self.save_to_location(tab_id, location, true, context),
            None => self.prompt_save_tab(tab_id, window, context),
        }
    }

    pub(super) fn prompt_save_document(
        &mut self,
        window: Option<&mut Window>,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(tab_id) = self.active_tab_id() else {
            return CommandOutcome::Unsupported;
        };
        self.prompt_save_tab(tab_id, window, context)
    }

    pub(super) fn prompt_save_tab(
        &mut self,
        tab_id: u64,
        window: Option<&mut Window>,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        if self
            .policy
            .book
            .is_some_and(|actions| !actions.save || !actions.save_as)
        {
            return CommandOutcome::RejectedByPolicy;
        }
        let Some(tab) = self.tabs.iter().find(|tab| tab.id() == tab_id) else {
            return CommandOutcome::Unsupported;
        };
        if tab.is_binary() {
            return CommandOutcome::Unsupported;
        }
        let suggested_name = tab.suggested_save_name();

        #[cfg(not(target_family = "wasm"))]
        {
            let _ = window;
            let directory = tab
                .native_path()
                .and_then(|path| path.parent().map(Path::to_path_buf))
                .filter(|path| path.is_absolute())
                .or_else(|| {
                    self.open_directory.as_ref().and_then(|open_dir| {
                        open_dir.location().native_root().map(Path::to_path_buf)
                    })
                })
                .map_or_else(std::env::current_dir, Ok);
            let directory = match directory {
                Ok(directory) => directory,
                Err(error) => {
                    self.report_save_error(
                        format!("Could not open the save dialog: {error}"),
                        context,
                    );
                    return CommandOutcome::Cancelled;
                }
            };

            let receiver = context.prompt_for_new_path(&directory, Some(&suggested_name));
            context
                .spawn(async move |weak_app, async_app| {
                    let selection = receiver.await;
                    if let Err(error) = weak_app.update(async_app, |app, context| match selection {
                        Ok(Ok(Some(path))) => {
                            let location = app.location_for_native_path(path);
                            if app.save_to_location(tab_id, location, false, context)
                                != CommandOutcome::Executed
                            {
                                app.abort_pending_close();
                            }
                        }
                        Ok(Ok(None)) => {
                            app.abort_pending_close();
                        }
                        Ok(Err(error)) => {
                            app.abort_pending_close();
                            app.report_save_error(
                                format!("Could not open the save dialog: {error}"),
                                context,
                            );
                        }
                        Err(error) => {
                            app.abort_pending_close();
                            app.report_save_error(
                                format!("The save dialog did not respond: {error}"),
                                context,
                            );
                        }
                    }) {
                        eprintln!("richmark: could not apply save dialog result: {error}");
                    }
                })
                .detach();
            CommandOutcome::Executed
        }

        #[cfg(target_family = "wasm")]
        {
            let initial_path = tab
                .location()
                .and_then(|loc| match loc {
                    DocumentLocation::Entry { path, .. } => Some(path.as_str().to_owned()),
                    DocumentLocation::StandaloneNative { .. } => None,
                })
                .unwrap_or(suggested_name);
            let weak_app = context.entity().downgrade();
            if let Some(window) = window {
                crate::chrome::open_save_to_vfs_dialog(
                    weak_app,
                    tab_id,
                    initial_path,
                    window,
                    context,
                );
                return CommandOutcome::Executed;
            }
            let window_handle = self.window;
            context.defer(move |application| {
                if let Err(error) = window_handle.update(application, |_, window, application| {
                    crate::chrome::open_save_to_vfs_dialog(
                        weak_app.clone(),
                        tab_id,
                        initial_path,
                        window,
                        application,
                    );
                }) {
                    eprintln!("richmark: failed to open Save dialog: {error}");
                }
            });
            CommandOutcome::Executed
        }
    }

    /// Saves `tab_id` into the active directory backend at `relative_path` (creating missing
    /// parent directories when needed).
    #[cfg(target_family = "wasm")]
    pub(crate) fn save_tab_to_vfs_path(
        &mut self,
        tab_id: u64,
        raw_path: String,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(directory) = self.open_directory.as_ref() else {
            self.report_save_error("No storage directory is open.", context);
            self.abort_pending_close();
            return CommandOutcome::Cancelled;
        };
        let parsed = match VfsPath::parse_user_input(&raw_path) {
            Ok(path) if !path.is_root() => path,
            Ok(_) => {
                self.report_save_error("Enter a file name to save.", context);
                return CommandOutcome::Cancelled;
            }
            Err(error) => {
                self.report_save_error(error.to_string(), context);
                return CommandOutcome::Cancelled;
            }
        };
        let storage = directory.location().clone();
        let location = DocumentLocation::entry(storage, parsed);
        self.save_to_location(tab_id, location, false, context)
    }

    pub(super) fn save_to_location(
        &mut self,
        tab_id: u64,
        location: DocumentLocation,
        check_conflict: bool,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let book = self.policy.book;
        if book.is_some_and(|actions| !actions.save || (!check_conflict && !actions.save_as)) {
            return CommandOutcome::RejectedByPolicy;
        }
        if book.is_some() && !self.open_directory.as_ref().is_some_and(|directory| {
            matches!(&location, DocumentLocation::Entry { storage, .. } if storage == directory.location())
        }) {
            return CommandOutcome::RejectedByPolicy;
        }
        let Some(tab) = self.tabs.iter().find(|tab| tab.id() == tab_id) else {
            return CommandOutcome::NoOp;
        };
        if book.is_some() && tab.is_read_only() {
            return CommandOutcome::RejectedReadOnly;
        }
        let Some(source) = tab.source(context).map(str::to_owned) else {
            return CommandOutcome::Unsupported;
        };
        let Some((saved_source, dismissed_external_source)) = tab.overwrite_baseline() else {
            return CommandOutcome::Unsupported;
        };

        // Route directory-scoped locations through the active DirectoryBackend when matching.
        if let Some(directory) = self.open_directory.as_ref()
            && let Some(vfs_path) = location.relative_to(directory.location())
            && !vfs_path.is_root()
        {
            let backend = Arc::clone(directory.backend());
            let storage = directory.location().clone();
            let resolved_location = DocumentLocation::entry(storage, vfs_path.clone());
            let condition = if book.is_some() {
                if check_conflict {
                    let Some(revision) = tab.revision().cloned() else {
                        self.report_save_error(
                            "The book provider did not supply a file revision.",
                            context,
                        );
                        return CommandOutcome::Cancelled;
                    };
                    WriteCondition::IfRevisionMatches(revision)
                } else {
                    WriteCondition::CreateNew
                }
            } else if check_conflict {
                WriteCondition::IfContentMatches {
                    saved_bytes: saved_source.into_bytes(),
                    dismissed_external: dismissed_external_source.map(String::into_bytes),
                }
            } else {
                WriteCondition::Unconditional
            };
            let bytes = source.as_bytes().to_vec();

            context
                .spawn(async move |weak_app, async_app| {
                    if !check_conflict
                        && book.is_none()
                        && let Some(parent) = vfs_path.parent()
                        && !parent.is_root()
                        && let Err(error) = backend.create_dir(&parent, true).await
                    {
                        eprintln!(
                            "richmark: failed to create parent directory {}: {error}",
                            parent.display_or_root()
                        );
                    }
                    let outcome = backend.write_file(&vfs_path, bytes, condition).await;
                    if let Err(error) = weak_app.update(async_app, |app, context| match outcome {
                        Ok(written) => {
                            let Some(tab) = app.tabs.iter_mut().find(|tab| tab.id() == tab_id)
                            else {
                                app.abort_pending_close();
                                return;
                            };
                            #[cfg(not(target_family = "wasm"))]
                            if tab.location() != Some(&resolved_location)
                                && let Some(native_path) = resolved_location.native_path()
                                && let Some(watcher) = app.file_watcher.as_mut()
                                && let Err(watch_error) = watcher.watch_tab(tab_id, &native_path)
                            {
                                eprintln!(
                                    "richmark: failed to watch {}: {watch_error}",
                                    native_path.display()
                                );
                            }
                            let saved_source = source.clone();
                            tab.record_saved_location(
                                resolved_location.clone(),
                                source,
                                written.revision,
                                context,
                            );
                            tab.set_read_only(false, context);
                            app.update_book_index_note(&vfs_path, &saved_source, context);
                            app.refresh_directory(context);
                            #[cfg(not(target_family = "wasm"))]
                            if let Some(native_path) = resolved_location.native_path() {
                                app.record_recent_file(native_path);
                            }
                            app.persist_state_now(context);
                            context.notify();
                            if app.pending_close.is_some() {
                                app.continue_pending_close(context);
                            }
                        }
                        Err(StorageError::Conflict { current_bytes, .. }) => {
                            app.abort_pending_close();
                            if let Some(bytes) = current_bytes
                                && let Some(disk_source) = decode_text_bytes(bytes)
                                && let Some(tab) =
                                    app.tabs.iter_mut().find(|tab| tab.id() == tab_id)
                                && tab.apply_external_change(disk_source, context)
                            {
                                context.notify();
                            }
                            app.report_save_error(
                                if book.is_some_and(|actions| !actions.save_as) {
                                    "File changed externally. Review the changes before saving."
                                } else {
                                    "File changed externally. Review the changes or use Save As."
                                },
                                context,
                            );
                        }
                        Err(error) => {
                            app.abort_pending_close();
                            app.report_save_error(
                                format!("Could not save {}: {error}", vfs_path.display_or_root()),
                                context,
                            );
                        }
                    }) {
                        eprintln!("richmark: failed to apply save outcome: {error}");
                    }
                })
                .detach();
            return CommandOutcome::Executed;
        }

        #[cfg(not(target_family = "wasm"))]
        if let Some(path) = location.native_path() {
            context
                .spawn(async move |weak_app, async_app| {
                    let save_source = source.clone();
                    let save_path = path.clone();
                    let outcome = async_app
                        .background_executor()
                        .spawn(async move {
                            if check_conflict {
                                match std::fs::read_to_string(&save_path) {
                                    Ok(disk_source) if disk_source == save_source => {
                                        return SaveDiskOutcome::Unchanged;
                                    }
                                    Ok(disk_source)
                                        if disk_source != saved_source
                                            && dismissed_external_source.as_deref()
                                                != Some(disk_source.as_str()) =>
                                    {
                                        return SaveDiskOutcome::ExternalConflict(disk_source);
                                    }
                                    Ok(_) => {}
                                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                                    Err(error) => return SaveDiskOutcome::ReadError(error),
                                }
                            }
                            match io::write_markdown(&save_path, &save_source) {
                                Ok(()) => SaveDiskOutcome::Saved,
                                Err(error) => SaveDiskOutcome::WriteError(error),
                            }
                        })
                        .await;

                    if let Err(error) = weak_app.update(async_app, |app, context| match outcome {
                        SaveDiskOutcome::Saved | SaveDiskOutcome::Unchanged => {
                            let final_location = app.location_for_native_path(path.clone());
                            let Some(tab) = app.tabs.iter_mut().find(|tab| tab.id() == tab_id)
                            else {
                                app.abort_pending_close();
                                return;
                            };
                            if tab.location() != Some(&final_location)
                                && let Some(watcher) = app.file_watcher.as_mut()
                                && let Err(watch_error) = watcher.watch_tab(tab_id, &path)
                            {
                                eprintln!(
                                    "richmark: failed to watch {}: {watch_error}",
                                    path.display()
                                );
                            }
                            let saved_source = source.clone();
                            tab.record_saved_location(
                                final_location.clone(),
                                source,
                                None,
                                context,
                            );
                            tab.set_read_only(false, context);
                            if let Some(directory) = app.open_directory.as_ref()
                                && let Some(vfs) = final_location.relative_to(directory.location())
                                && !vfs.is_root()
                            {
                                app.update_book_index_note(&vfs, &saved_source, context);
                            }
                            app.record_recent_file(path);
                            app.persist_state_now(context);
                            context.notify();
                            if app.pending_close.is_some() {
                                app.continue_pending_close(context);
                            }
                        }
                        SaveDiskOutcome::ExternalConflict(disk_source) => {
                            app.abort_pending_close();
                            if let Some(tab) = app.tabs.iter_mut().find(|tab| tab.id() == tab_id)
                                && tab.apply_external_change(disk_source, context)
                            {
                                context.notify();
                            }
                            app.report_save_error(
                                "File changed on disk. Review the changes or use Save As.",
                                context,
                            );
                        }
                        SaveDiskOutcome::ReadError(error) => {
                            app.abort_pending_close();
                            app.report_save_error(
                                format!("Could not read {} before saving: {error}", path.display()),
                                context,
                            );
                        }
                        SaveDiskOutcome::WriteError(error) => {
                            app.abort_pending_close();
                            app.report_save_error(
                                format!("Could not save {}: {error}", path.display()),
                                context,
                            );
                        }
                    }) {
                        eprintln!("richmark: could not apply save result: {error}");
                    }
                })
                .detach();
            return CommandOutcome::Executed;
        }

        CommandOutcome::Unsupported
    }

    pub(super) fn reload_tab_from_disk(
        &mut self,
        tab_id: u64,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(tab) = self.tabs.iter().find(|tab| tab.id() == tab_id) else {
            return CommandOutcome::NoOp;
        };
        if tab.is_binary() {
            return CommandOutcome::NoOp;
        }
        let Some(location) = tab.location().cloned() else {
            let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id() == tab_id) else {
                return CommandOutcome::NoOp;
            };
            return if tab.reload_from_disk(context) {
                context.notify();
                CommandOutcome::Executed
            } else {
                CommandOutcome::NoOp
            };
        };

        if let Some(directory) = self.open_directory.as_ref()
            && let Some(vfs_path) = location.relative_to(directory.location())
            && !vfs_path.is_root()
        {
            let backend = Arc::clone(directory.backend());
            context
                .spawn(async move |weak_app, async_app| {
                    let result = backend.read_file(&vfs_path).await;
                    if let Err(error) = weak_app.update(async_app, |app, context| match result {
                        Ok(loaded) => match decode_text_bytes(loaded.bytes) {
                            Some(source) => {
                                if let Some(tab) =
                                    app.tabs.iter_mut().find(|tab| tab.id() == tab_id)
                                {
                                    tab.apply_reloaded_source(
                                        source,
                                        loaded.metadata.read_only,
                                        loaded.metadata.revision,
                                        context,
                                    );
                                    context.notify();
                                }
                            }
                            None => {
                                app.report_error(
                                    format!(
                                        "{} is no longer valid UTF-8 text.",
                                        vfs_path.display_or_root()
                                    ),
                                    context,
                                );
                            }
                        },
                        Err(error) => {
                            app.report_error(
                                format!("Could not reload {}: {error}", vfs_path.display_or_root()),
                                context,
                            );
                        }
                    }) {
                        eprintln!("richmark: failed to apply reload outcome: {error}");
                    }
                })
                .detach();
            return CommandOutcome::Executed;
        }

        #[cfg(not(target_family = "wasm"))]
        if let Some(path) = location.native_path() {
            context
                .spawn(async move |weak_app, async_app| {
                    let read_path = path.clone();
                    let result = async_app
                        .background_executor()
                        .spawn(async move {
                            let source = std::fs::read_to_string(&read_path)?;
                            let read_only = io::is_path_read_only(&read_path);
                            Ok::<(String, bool), std::io::Error>((source, read_only))
                        })
                        .await;

                    if let Err(error) = weak_app.update(async_app, |app, context| match result {
                        Ok((source, read_only)) => {
                            if let Some(tab) = app.tabs.iter_mut().find(|tab| tab.id() == tab_id) {
                                tab.apply_reloaded_source(source, read_only, None, context);
                                context.notify();
                            }
                        }
                        Err(error) => {
                            app.report_error(
                                format!("Could not reload {}: {error}", path.display()),
                                context,
                            );
                        }
                    }) {
                        eprintln!("richmark: could not apply reload result: {error}");
                    }
                })
                .detach();
            return CommandOutcome::Executed;
        }

        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id() == tab_id) else {
            return CommandOutcome::NoOp;
        };
        if tab.reload_from_disk(context) {
            context.notify();
            CommandOutcome::Executed
        } else {
            CommandOutcome::NoOp
        }
    }

    pub(crate) fn open_document(
        &mut self,
        title: impl Into<SharedString>,
        path: Option<PathBuf>,
        source: String,
        context: &mut Context<Self>,
    ) {
        #[cfg(not(target_family = "wasm"))]
        let location = path.map(|p| self.location_for_native_path(p));
        #[cfg(target_family = "wasm")]
        let location = path.map(DocumentLocation::standalone_native);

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
        let mut tab = DocumentTab::new_with_context(
            id,
            title,
            location.clone(),
            source,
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
        self.attach_tab_persistence(&mut tab, context);
        #[cfg(not(target_family = "wasm"))]
        if let Some(tab_path) = location.as_ref().and_then(DocumentLocation::native_path) {
            if io::is_path_read_only(&tab_path) {
                tab.set_read_only(true, context);
            }
            self.record_recent_file(tab_path);
        }
        if let [existing] = self.tabs.as_mut_slice()
            && existing.is_empty_untitled(context)
        {
            *existing = tab;
        } else {
            self.tabs.push(tab);
        }
        self.active_tab_index = self.tabs.len() - 1;
        context.notify();
    }

    pub(crate) fn open_binary_tab(
        &mut self,
        title: impl Into<SharedString>,
        location: Option<DocumentLocation>,
        preview: bool,
        context: &mut Context<Self>,
    ) {
        let id = self.allocate_tab_id();
        let tab = DocumentTab::new_binary(id, title, location);
        tab.set_preview(preview);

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

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn matching_watched_tabs(
        &self,
        changed_paths: &std::collections::HashSet<PathBuf>,
    ) -> Vec<(u64, PathBuf, u64)> {
        self.file_watcher
            .as_ref()
            .map(|watcher| watcher.matching_tabs(changed_paths))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(tab_id, path)| {
                let tab = self.tabs.iter().find(|tab| tab.id() == tab_id)?;
                Some((tab_id, path, tab.save_generation()))
            })
            .collect()
    }

    pub(crate) fn report_error(&self, message: impl Into<SharedString>, context: &mut App) {
        self.report_save_error(message, context);
    }

    pub(super) fn report_save_error(&self, message: impl Into<SharedString>, context: &mut App) {
        let window = self.window;
        let message = message.into();
        context.defer(move |context| {
            if let Err(error) = window.update(context, |_, window, context| {
                window.push_notification(Notification::error(message), context);
            }) {
                #[cfg(not(target_family = "wasm"))]
                eprintln!("richmark: could not show save error: {error}");
                #[cfg(target_family = "wasm")]
                log::error!("richmark: could not show save error: {error}");
            }
        });
    }
}

#[cfg(not(target_family = "wasm"))]
enum SaveDiskOutcome {
    Saved,
    Unchanged,
    ExternalConflict(String),
    ReadError(std::io::Error),
    WriteError(std::io::Error),
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn spawn_file_watch_task(
    receiver: async_channel::Receiver<Vec<PathBuf>>,
    context: &mut Context<RichmarkApp>,
) -> Task<()> {
    context.spawn(async move |weak_app, async_app| {
        use std::collections::HashSet;
        use std::time::Duration;

        while let Ok(initial_paths) = receiver.recv().await {
            let mut changed_paths: HashSet<PathBuf> = initial_paths.into_iter().collect();

            async_app
                .background_executor()
                .timer(Duration::from_millis(60))
                .await;
            while let Ok(more_paths) = receiver.try_recv() {
                changed_paths.extend(more_paths);
            }

            let matched_tabs = match weak_app.read_with(async_app, |app, _context| {
                app.matching_watched_tabs(&changed_paths)
            }) {
                Ok(tabs) => tabs,
                Err(_) => break,
            };

            if matched_tabs.is_empty() {
                continue;
            }

            let updates = async_app
                .background_executor()
                .spawn(async move {
                    let mut read_updates = Vec::with_capacity(matched_tabs.len());
                    for (tab_id, path, generation) in matched_tabs {
                        match std::fs::read_to_string(&path) {
                            Ok(source) => read_updates.push((tab_id, generation, source)),
                            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                            Err(error) => {
                                eprintln!(
                                    "richmark: failed to read watched file {}: {error}",
                                    path.display()
                                );
                            }
                        }
                    }
                    read_updates
                })
                .await;

            if updates.is_empty() {
                continue;
            }

            if weak_app
                .update(async_app, |app, context| {
                    for (tab_id, generation, source) in updates {
                        if !app
                            .tabs
                            .iter()
                            .any(|tab| tab.id() == tab_id && tab.save_generation() == generation)
                        {
                            continue;
                        }
                        app.dispatch_command(
                            AppCommand::ExternalFileChanged { tab_id, source },
                            context,
                        );
                    }
                })
                .is_err()
            {
                break;
            }
        }
    })
}
