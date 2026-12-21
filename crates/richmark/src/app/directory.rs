//! App-level open directory operations, directory dialogs, and directory-watch task.

mod operations;

pub(crate) use operations::{DirectoryEditKind, DirectoryEditState};

use super::commands::{AppCommand, SidebarPanel};
use crate::RichmarkApp;
use crate::directory_tree::{OpenDirectory, normalize_path};
use crate::document_tab::{DocumentTab, decode_text_bytes};
use gpui_kit::{AppContext as _, Context, Task, Window};
use gpui_rich::model::command::CommandOutcome;
use std::collections::HashSet;
use std::path::PathBuf;

impl RichmarkApp {
    /// Opens a native picker that accepts a file (and a directory on platforms supporting mixed
    /// selection) and dispatches either [`AppCommand::OpenDirectory`] or [`AppCommand::OpenFilePath`].
    pub fn prompt_open_path(&mut self, window: &mut Window, context: &mut Context<Self>) {
        let allow_directories = context.can_select_mixed_files_and_dirs();
        let prompt = if allow_directories {
            "Open file or folder"
        } else {
            "Open file"
        };
        let receiver = context.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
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
                    AppCommand::OpenDirectory(path)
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
                                app.dispatch_command_in_window(command, window, context);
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
    pub fn prompt_open_directory(&mut self, window: &mut Window, context: &mut Context<Self>) {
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
                                app.dispatch_command_in_window(
                                    AppCommand::OpenDirectory(path),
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

    pub(super) fn open_directory_path(
        &mut self,
        path: PathBuf,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let directory = match OpenDirectory::open(path.clone()) {
            Ok(directory) => directory,
            Err(error) => {
                self.report_error(
                    format!("Could not open folder {}: {error}", path.display()),
                    context,
                );
                return CommandOutcome::Cancelled;
            }
        };

        let root = directory.root().to_path_buf();
        if let Some(watcher) = self.directory_watcher.as_mut() {
            watcher.sync_directories(&directory.watched_directories());
        }
        self.open_directory = Some(directory);
        self.directory_edit = None;
        self.sidebar_open = true;
        self.sidebar_panel = SidebarPanel::Files;
        self.record_recent_directory(root);
        self.refresh_book_index(context);
        context.notify();
        CommandOutcome::Executed
    }

    pub(super) fn close_directory(&mut self, context: &mut Context<Self>) -> CommandOutcome {
        if self.open_directory.is_none() {
            return CommandOutcome::NoOp;
        }
        self.open_directory = None;
        self.directory_edit = None;
        self.book_index.set(None);
        if let Some(watcher) = self.directory_watcher.as_mut() {
            watcher.clear();
        }
        self.notify_all_editor_views(context);
        context.notify();
        CommandOutcome::Executed
    }

    pub(super) fn refresh_directory(&mut self, context: &mut Context<Self>) -> CommandOutcome {
        let Some(directory) = self.open_directory.as_mut() else {
            return CommandOutcome::NoOp;
        };
        directory.refresh();
        let watched = directory.watched_directories();
        if let Some(watcher) = self.directory_watcher.as_mut() {
            watcher.sync_directories(&watched);
        }
        self.refresh_book_index(context);
        context.notify();
        CommandOutcome::Executed
    }

    pub(super) fn toggle_directory_entry(
        &mut self,
        path: PathBuf,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(directory) = self.open_directory.as_mut() else {
            return CommandOutcome::NoOp;
        };
        if !directory.toggle_directory(&path) {
            return CommandOutcome::NoOp;
        }
        let watched = directory.watched_directories();
        if let Some(watcher) = self.directory_watcher.as_mut() {
            watcher.sync_directories(&watched);
        }
        context.notify();
        CommandOutcome::Executed
    }

    pub(super) fn open_file_path(
        &mut self,
        path: PathBuf,
        preview: bool,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let normalized_target = normalize_path(&path);

        if let Some(existing_index) = self.tabs.iter().position(|tab| {
            tab.path()
                .is_some_and(|tab_path| normalize_path(tab_path) == normalized_target)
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
                        tab.path()
                            .is_some_and(|tab_path| normalize_path(tab_path) == normalized_target)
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
                                Some(path),
                                source,
                                preview,
                                read_only,
                                context,
                            );
                        }
                        None => {
                            app.open_binary_tab(title, Some(path.clone()), preview, context);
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

    pub(super) fn open_document_with_preview(
        &mut self,
        title: impl Into<gpui_kit::SharedString>,
        path: Option<PathBuf>,
        source: String,
        preview: bool,
        read_only: bool,
        context: &mut Context<Self>,
    ) {
        let id = self.allocate_tab_id();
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
        tab.set_read_only(read_only, context);
        tab.set_preview(preview);
        self.attach_tab_persistence(&mut tab, context);
        if let Some(tab_path) = tab.path().map(std::path::Path::to_path_buf) {
            self.record_recent_file(tab_path);
        }

        if preview
            && let Some(preview_index) = self
                .tabs
                .iter()
                .position(|existing| existing.is_preview(context))
        {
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

    pub(super) fn apply_directory_watch_events(
        &mut self,
        changed_paths: &HashSet<PathBuf>,
        context: &mut Context<Self>,
    ) {
        let affected = self
            .directory_watcher
            .as_ref()
            .map(|watcher| watcher.affected_directories(changed_paths))
            .unwrap_or_default();
        if affected.is_empty() {
            return;
        }
        let Some(directory) = self.open_directory.as_mut() else {
            return;
        };
        if directory.refresh_directories(&affected) {
            let watched = directory.watched_directories();
            if let Some(watcher) = self.directory_watcher.as_mut() {
                watcher.sync_directories(&watched);
            }
            let touches_markdown_or_dir = changed_paths.iter().any(|path| {
                path.extension()
                    .and_then(|ext| ext.to_str())
                    .is_none_or(crate::document_tab::is_markdown_extension)
            });
            if touches_markdown_or_dir {
                self.refresh_book_index(context);
            }
            context.notify();
        }
    }
}

pub(super) fn spawn_directory_watch_task(
    receiver: async_channel::Receiver<Vec<PathBuf>>,
    context: &mut Context<RichmarkApp>,
) -> Task<()> {
    context.spawn(async move |weak_app, async_app| {
        use std::time::Duration;

        while let Ok(initial_paths) = receiver.recv().await {
            let mut changed_paths: HashSet<PathBuf> = initial_paths.into_iter().collect();

            // Coalesce burst filesystem events from external tools or directory operations.
            async_app
                .background_executor()
                .timer(Duration::from_millis(80))
                .await;
            while let Ok(more_paths) = receiver.try_recv() {
                changed_paths.extend(more_paths);
            }

            if weak_app
                .update(async_app, |app, context| {
                    app.apply_directory_watch_events(&changed_paths, context);
                })
                .is_err()
            {
                break;
            }
        }
    })
}
