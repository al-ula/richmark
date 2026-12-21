#[cfg(not(target_family = "wasm"))]
pub(super) mod io;

#[cfg(not(target_family = "wasm"))]
use super::commands::AppCommand;
use crate::RichmarkApp;
use crate::document_tab::DocumentTab;
use gpui_kit::component::{WindowExt as _, notification::Notification};
use gpui_kit::{App, Context, SharedString, Window};
#[cfg(not(target_family = "wasm"))]
use gpui_kit::{AppContext as _, Task};
use gpui_rich::model::command::CommandOutcome;
#[cfg(not(target_family = "wasm"))]
use std::path::Path;
use std::path::PathBuf;

impl RichmarkApp {
    /// Opens a native file dialog to load a UTF-8 Markdown document into a new tab.
    pub fn prompt_open_document(&mut self, window: &mut Window, context: &mut Context<Self>) {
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
                                    app.dispatch_command_in_window(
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
            let _ = context;
            if let Some(browser_window) = web_sys::window() {
                let host = js_sys::Reflect::get(
                    browser_window.as_ref(),
                    &wasm_bindgen::JsValue::from_str("richmark"),
                );
                if let Ok(richmark_api) = host
                    && let Ok(upload_fn) = js_sys::Reflect::get(
                        &richmark_api,
                        &wasm_bindgen::JsValue::from_str("uploadDocument"),
                    )
                    && let Some(function) =
                        wasm_bindgen::JsCast::dyn_ref::<js_sys::Function>(&upload_fn)
                {
                    if let Err(error) = function.call0(&richmark_api) {
                        log::error!("richmark: failed to open upload dialog: {error:?}");
                    }
                    return;
                }
            }
            log::warn!("richmark: upload dialog bridge is not available");
        }
    }

    #[cfg(target_family = "wasm")]
    pub(super) fn save_document(&mut self, context: &mut Context<Self>) -> CommandOutcome {
        let Some(tab_id) = self.active_tab_id() else {
            return CommandOutcome::Unsupported;
        };
        self.save_tab_wasm(tab_id, context)
    }

    #[cfg(target_family = "wasm")]
    pub(super) fn save_tab_wasm(
        &mut self,
        tab_id: u64,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id() == tab_id) else {
            return CommandOutcome::Unsupported;
        };
        let Some(source) = tab.source(context) else {
            return CommandOutcome::Unsupported;
        };
        if let Err(error) = crate::web::download_document(&tab.suggested_save_name(), source) {
            log::error!("richmark: Markdown download failed: {error:?}");
            self.report_save_error("Could not download the Markdown document.", context);
            return CommandOutcome::Cancelled;
        }
        tab.record_saved_source(source.to_owned());
        context.notify();
        CommandOutcome::Executed
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn save_document(&mut self, context: &mut Context<Self>) -> CommandOutcome {
        let Some(tab) = self.active_tab() else {
            return CommandOutcome::Unsupported;
        };
        if tab.is_binary() {
            return CommandOutcome::Unsupported;
        }
        match tab.path() {
            Some(path) => self.save_to_path(tab.id(), path.to_path_buf(), true, context),
            None => self.prompt_save_document(context),
        }
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn prompt_save_document(&mut self, context: &mut Context<Self>) -> CommandOutcome {
        let Some(tab_id) = self.active_tab_id() else {
            return CommandOutcome::Unsupported;
        };
        self.prompt_save_tab(tab_id, context)
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn prompt_save_tab(
        &mut self,
        tab_id: u64,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(tab) = self.tabs.iter().find(|tab| tab.id() == tab_id) else {
            return CommandOutcome::Unsupported;
        };
        if tab.is_binary() {
            return CommandOutcome::Unsupported;
        }
        let name = tab.suggested_save_name();
        let directory = tab
            .path()
            .and_then(Path::parent)
            .filter(|path| path.is_absolute())
            .map(Path::to_path_buf)
            .or_else(|| {
                self.open_directory
                    .as_ref()
                    .map(|open_dir| open_dir.root().to_path_buf())
            })
            .map_or_else(std::env::current_dir, Ok);
        let directory = match directory {
            Ok(directory) => directory,
            Err(error) => {
                self.report_save_error(format!("Could not open the save dialog: {error}"), context);
                return CommandOutcome::Cancelled;
            }
        };

        let receiver = context.prompt_for_new_path(&directory, Some(&name));
        context
            .spawn(async move |weak_app, async_app| {
                let selection = receiver.await;
                if let Err(error) = weak_app.update(async_app, |app, context| match selection {
                    Ok(Ok(Some(path))) => {
                        if app.save_to_path(tab_id, path, false, context)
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

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn save_to_path(
        &mut self,
        tab_id: u64,
        path: PathBuf,
        check_disk: bool,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(tab) = self.tabs.iter().find(|tab| tab.id() == tab_id) else {
            return CommandOutcome::NoOp;
        };
        let Some(source) = tab.source(context).map(str::to_owned) else {
            return CommandOutcome::Unsupported;
        };
        let Some((saved_source, dismissed_external_source)) = tab.overwrite_baseline() else {
            return CommandOutcome::Unsupported;
        };

        context
            .spawn(async move |weak_app, async_app| {
                let save_source = source.clone();
                let save_path = path.clone();
                let outcome = async_app
                    .background_executor()
                    .spawn(async move {
                        if check_disk {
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
                        let Some(tab) = app.tabs.iter_mut().find(|tab| tab.id() == tab_id) else {
                            app.abort_pending_close();
                            return;
                        };
                        if tab.path() != Some(path.as_path())
                            && let Some(watcher) = app.file_watcher.as_mut()
                            && let Err(watch_error) = watcher.watch_tab(tab_id, &path)
                        {
                            eprintln!(
                                "richmark: failed to watch {}: {watch_error}",
                                path.display()
                            );
                        }
                        let saved_source = source.clone();
                        tab.record_saved_path(path.clone(), source, context);
                        tab.set_read_only(false, context);
                        app.update_book_index_note(&path, &saved_source, context);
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
        CommandOutcome::Executed
    }

    pub(super) fn reload_tab_from_disk(
        &mut self,
        tab_id: u64,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        #[cfg(not(target_family = "wasm"))]
        {
            let Some(tab) = self.tabs.iter().find(|tab| tab.id() == tab_id) else {
                return CommandOutcome::NoOp;
            };
            if tab.is_binary() {
                return CommandOutcome::NoOp;
            }
            let Some(path) = tab.path().map(Path::to_path_buf) else {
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
                                tab.apply_reloaded_source(source, read_only, context);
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
            CommandOutcome::Executed
        }

        #[cfg(target_family = "wasm")]
        {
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
    }

    pub(crate) fn open_document(
        &mut self,
        title: impl Into<SharedString>,
        path: Option<PathBuf>,
        source: String,
        context: &mut Context<Self>,
    ) {
        let id = self.allocate_tab_id();
        #[cfg(not(target_family = "wasm"))]
        if let (Some(watcher), Some(watch_path)) = (self.file_watcher.as_mut(), path.as_deref())
            && let Err(error) = watcher.watch_tab(id, watch_path)
        {
            eprintln!(
                "richmark: failed to watch {}: {error}",
                watch_path.display()
            );
        }
        let mut tab = DocumentTab::new_with_book(
            id,
            title,
            path,
            source,
            self.soft_breaks_visible,
            self.book_index.clone(),
            context,
        );
        tab.set_hard_break_markers_visible(self.hard_break_markers_visible, context);
        tab.set_collapsible_headings(self.collapsible_headings, context);
        tab.set_frontmatter_display(self.frontmatter_display, context);
        tab.set_frontmatter_view(self.frontmatter_view, context);
        tab.apply_presentation(&self.presentation, context);
        self.attach_tab_persistence(&mut tab, context);
        #[cfg(not(target_family = "wasm"))]
        if let Some(tab_path) = tab.path().map(Path::to_path_buf) {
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
        path: Option<PathBuf>,
        preview: bool,
        context: &mut Context<Self>,
    ) {
        let id = self.allocate_tab_id();
        let tab = DocumentTab::new_binary(id, title, path);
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

    pub(super) fn report_error(&self, message: impl Into<SharedString>, context: &mut App) {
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

            // Coalesce burst filesystem events from atomic save-and-rename editors.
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
                        // A read started before a save may still contain the old disk contents.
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
