//! Storage-agnostic mutation, move, clipboard, upload import, and tree-expansion operations
//! for the active open directory.

use crate::RichmarkApp;
use crate::app::commands::AppCommand;
use crate::directory_tree::{DirectoryEntryKind, OpenDirectory};
#[cfg(target_family = "wasm")]
use crate::document_tab::decode_text_bytes;
use crate::storage::{
    DeleteCapability, DeleteMode, StorageLocation, VfsPath, WriteCondition, validate_entry_name,
};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AppContext as _, ClipboardItem, Context, Entity, Focusable as _, Subscription, Window,
};
use gpui_rich::model::command::CommandOutcome;
use std::collections::HashSet;
use std::sync::Arc;

/// Which inline directory tree edit is currently active.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DirectoryEditKind {
    /// Creating a new file inside `parent`.
    NewFile { parent: VfsPath },
    /// Creating a new subfolder inside `parent`.
    NewFolder { parent: VfsPath },
    /// Renaming an existing file or folder at `path`.
    Rename {
        path: VfsPath,
        kind: DirectoryEntryKind,
    },
}

/// Active inline input state for creating or renaming an entry in the Files sidebar.
pub(crate) struct DirectoryEditState {
    pub(crate) kind: DirectoryEditKind,
    pub(crate) input: Entity<InputState>,
    _subscription: Subscription,
}

impl RichmarkApp {
    /// Opens an inline input in the Files tree to create a new file inside `parent`.
    pub(crate) fn begin_new_directory_file(
        &mut self,
        parent: VfsPath,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        if !self
            .policy
            .allows_user_command(&AppCommand::CreateDirectoryFile {
                parent: parent.clone(),
                name: String::new(),
            })
        {
            return;
        }
        self.expand_parent_for_inline_edit(&parent, context);
        self.start_directory_edit(
            DirectoryEditKind::NewFile { parent },
            "New file name…",
            None,
            window,
            context,
        );
    }

    /// Opens an inline input in the Files tree to create a new folder inside `parent`.
    pub(crate) fn begin_new_directory_folder(
        &mut self,
        parent: VfsPath,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        if !self
            .policy
            .allows_user_command(&AppCommand::CreateDirectoryFolder {
                parent: parent.clone(),
                name: String::new(),
            })
        {
            return;
        }
        self.expand_parent_for_inline_edit(&parent, context);
        self.start_directory_edit(
            DirectoryEditKind::NewFolder { parent },
            "New folder name…",
            None,
            window,
            context,
        );
    }

    /// Opens an inline input in the Files tree to rename `path`.
    pub(crate) fn begin_rename_directory_entry(
        &mut self,
        path: VfsPath,
        kind: DirectoryEntryKind,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        if !self
            .policy
            .allows_user_command(&AppCommand::RenameDirectoryEntry {
                path: path.clone(),
                new_name: String::new(),
            })
        {
            return;
        }
        let initial_name = path.file_name().unwrap_or_default().to_owned();
        self.start_directory_edit(
            DirectoryEditKind::Rename { path, kind },
            "Rename…",
            Some(initial_name),
            window,
            context,
        );
    }

    /// Cancels any active inline directory tree edit.
    pub(crate) fn cancel_directory_edit(&mut self, context: &mut Context<Self>) {
        if self.directory_edit.take().is_some() {
            context.notify();
        }
    }

    /// Commits the active inline directory tree edit by dispatching the matching [`AppCommand`].
    pub(crate) fn commit_directory_edit(
        &mut self,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        let Some(edit) = self.directory_edit.take() else {
            return;
        };
        let value = edit.input.read(context).value().to_string();
        let command = match edit.kind {
            DirectoryEditKind::NewFile { parent } => AppCommand::CreateDirectoryFile {
                parent,
                name: value,
            },
            DirectoryEditKind::NewFolder { parent } => AppCommand::CreateDirectoryFolder {
                parent,
                name: value,
            },
            DirectoryEditKind::Rename { path, .. } => AppCommand::RenameDirectoryEntry {
                path,
                new_name: value,
            },
        };
        self.dispatch_user_command_in_window(command, window, context);
        context.notify();
    }

    fn expand_parent_for_inline_edit(&mut self, parent: &VfsPath, context: &mut Context<Self>) {
        if parent.is_root() {
            return;
        }
        let Some(directory) = self.open_directory.as_ref() else {
            return;
        };
        if directory.is_expanded(parent) {
            return;
        }
        self.toggle_directory_entry(parent.clone(), context);
    }

    fn start_directory_edit(
        &mut self,
        kind: DirectoryEditKind,
        placeholder: &'static str,
        initial_value: Option<String>,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        let input = context.new(|input_context| {
            let state = InputState::new(window, input_context).placeholder(placeholder);
            match initial_value {
                Some(value) => state.default_value(value),
                None => state,
            }
        });
        let focus = input.read(context).focus_handle(context);
        window.focus(&focus, context);

        let subscription = context.subscribe_in(
            &input,
            window,
            |this, _, event, window, context| match event {
                InputEvent::PressEnter { .. } => {
                    this.commit_directory_edit(window, context);
                }
                InputEvent::Blur => {
                    this.cancel_directory_edit(context);
                }
                _ => {}
            },
        );

        self.directory_edit = Some(DirectoryEditState {
            kind,
            input,
            _subscription: subscription,
        });
        context.notify();
    }

    pub(crate) fn create_directory_file(
        &mut self,
        parent: VfsPath,
        name: String,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let valid_name = match validate_entry_name(&name) {
            Ok(valid) => valid.to_owned(),
            Err(message) => {
                self.report_error(message, context);
                return CommandOutcome::Cancelled;
            }
        };
        let target = match parent.join_segment(&valid_name) {
            Ok(path) => path,
            Err(error) => {
                self.report_error(error.to_string(), context);
                return CommandOutcome::Cancelled;
            }
        };
        let Some(directory) = self.open_directory.as_ref() else {
            return CommandOutcome::Unsupported;
        };
        let backend = Arc::clone(directory.backend());
        let expected_location = directory.location().clone();

        context
            .spawn(async move |weak_app, async_app| {
                let write_result = backend
                    .write_file(&target, Vec::new(), WriteCondition::CreateNew)
                    .await;
                let parent_entries = backend.list_dir(&parent).await.ok();
                let _ = weak_app.update(async_app, |app, context| match write_result {
                    Ok(_) => {
                        if let Some(directory) = app.open_directory.as_mut()
                            && directory.location() == &expected_location
                            && let Some(entries) = parent_entries
                        {
                            directory.apply_directory_children(parent.clone(), entries, true);
                        }
                        app.update_book_index_note(&target, "", context);
                        app.refresh_storage_usage(context);
                        context.notify();
                        app.open_entry(target, false, context);
                    }
                    Err(error) => {
                        app.report_error(
                            format!("Could not create {}: {error}", target.display_or_root()),
                            context,
                        );
                    }
                });
            })
            .detach();
        CommandOutcome::Executed
    }

    pub(crate) fn create_directory_folder(
        &mut self,
        parent: VfsPath,
        name: String,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let valid_name = match validate_entry_name(&name) {
            Ok(valid) => valid.to_owned(),
            Err(message) => {
                self.report_error(message, context);
                return CommandOutcome::Cancelled;
            }
        };
        let target = match parent.join_segment(&valid_name) {
            Ok(path) => path,
            Err(error) => {
                self.report_error(error.to_string(), context);
                return CommandOutcome::Cancelled;
            }
        };
        let Some(directory) = self.open_directory.as_ref() else {
            return CommandOutcome::Unsupported;
        };
        let backend = Arc::clone(directory.backend());
        let expected_location = directory.location().clone();

        context
            .spawn(async move |weak_app, async_app| {
                let result = backend.create_dir(&target, false).await;
                let parent_entries = backend.list_dir(&parent).await.ok();
                let _ = weak_app.update(async_app, |app, context| match result {
                    Ok(()) => {
                        if let Some(directory) = app.open_directory.as_mut()
                            && directory.location() == &expected_location
                            && let Some(entries) = parent_entries
                        {
                            directory.apply_directory_children(parent, entries, true);
                        }
                        app.refresh_storage_usage(context);
                        context.notify();
                    }
                    Err(error) => {
                        app.report_error(
                            format!(
                                "Could not create folder {}: {error}",
                                target.display_or_root()
                            ),
                            context,
                        );
                    }
                });
            })
            .detach();
        CommandOutcome::Executed
    }

    pub(crate) fn rename_directory_entry(
        &mut self,
        path: VfsPath,
        new_name: String,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let valid_name = match validate_entry_name(&new_name) {
            Ok(valid) => valid.to_owned(),
            Err(message) => {
                self.report_error(message, context);
                return CommandOutcome::Cancelled;
            }
        };
        let Some(parent) = path.parent() else {
            return CommandOutcome::Cancelled;
        };
        let target = match parent.join_segment(&valid_name) {
            Ok(target) => target,
            Err(error) => {
                self.report_error(error.to_string(), context);
                return CommandOutcome::Cancelled;
            }
        };
        if target == path {
            return CommandOutcome::NoOp;
        }
        self.rename_or_move_entry(path, target, context)
    }

    pub(crate) fn move_directory_entry(
        &mut self,
        from: VfsPath,
        to_parent: VfsPath,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(name) = from.file_name() else {
            return CommandOutcome::Cancelled;
        };
        let target = match to_parent.join_segment(name) {
            Ok(path) => path,
            Err(error) => {
                self.report_error(error.to_string(), context);
                return CommandOutcome::Cancelled;
            }
        };
        if target == from {
            return CommandOutcome::NoOp;
        }
        if target.is_strict_descendant_of(&from) {
            self.report_error("Cannot move a folder inside itself.", context);
            return CommandOutcome::Cancelled;
        }
        self.rename_or_move_entry(from, target, context)
    }

    fn rename_or_move_entry(
        &mut self,
        old_path: VfsPath,
        new_path: VfsPath,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(directory) = self.open_directory.as_ref() else {
            return CommandOutcome::Unsupported;
        };
        let backend = Arc::clone(directory.backend());
        let storage = directory.location().clone();
        let pre_rename_index = self.book_index.get();

        context
            .spawn(async move |weak_app, async_app| {
                let result = backend.rename(&old_path, &new_path).await;
                let _ = weak_app.update(async_app, |app, context| match result {
                    Ok(()) => {
                        app.remap_tabs_after_rename(&storage, &old_path, &new_path, context);
                        app.navigation_history
                            .remap_renamed_paths(&storage, &old_path, &new_path);

                        if let Some(directory) = app.open_directory.as_mut()
                            && directory.location() == &storage
                        {
                            directory.remap_renamed_paths(&old_path, &new_path);
                        }
                        app.refresh_directory(context);
                        app.rewrite_wikilinks_after_rename(
                            pre_rename_index,
                            old_path,
                            new_path,
                            context,
                        );
                        app.persist_state_now(context);
                        context.notify();
                    }
                    Err(error) => {
                        app.report_error(
                            format!("Could not move {}: {error}", old_path.display_or_root()),
                            context,
                        );
                    }
                });
            })
            .detach();
        CommandOutcome::Executed
    }

    pub(crate) fn duplicate_directory_entry(
        &mut self,
        path: VfsPath,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(directory) = self.open_directory.as_ref() else {
            return CommandOutcome::Unsupported;
        };
        let Some(parent) = path.parent() else {
            return CommandOutcome::Unsupported;
        };
        let backend = Arc::clone(directory.backend());
        let expected_location = directory.location().clone();

        context
            .spawn(async move |weak_app, async_app| {
                let sibling_entries = match backend.list_dir(&parent).await {
                    Ok(entries) => entries,
                    Err(error) => {
                        let _ = weak_app.update(async_app, |app, context| {
                            app.report_error(
                                format!("Could not duplicate {}: {error}", path.display_or_root()),
                                context,
                            );
                        });
                        return;
                    }
                };
                let existing: HashSet<VfsPath> = sibling_entries
                    .into_iter()
                    .map(|entry| entry.path)
                    .collect();
                let Some(target) =
                    path.next_duplicate_with(|candidate| existing.contains(candidate))
                else {
                    let _ = weak_app.update(async_app, |app, context| {
                        app.report_error("Could not choose a unique duplicate name.", context);
                    });
                    return;
                };

                let copy_result = backend.copy_file(&path, &target).await;
                let _ = weak_app.update(async_app, |app, context| match copy_result {
                    Ok(()) => {
                        if app
                            .open_directory
                            .as_ref()
                            .is_some_and(|dir| dir.location() == &expected_location)
                        {
                            app.refresh_directory(context);
                        }
                    }
                    Err(error) => {
                        app.report_error(
                            format!("Could not duplicate {}: {error}", path.display_or_root()),
                            context,
                        );
                    }
                });
            })
            .detach();
        CommandOutcome::Executed
    }

    pub(crate) fn delete_directory_entry(
        &mut self,
        path: VfsPath,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        if path.is_root() {
            return CommandOutcome::Cancelled;
        }
        let Some(directory) = self.open_directory.as_ref() else {
            return CommandOutcome::Unsupported;
        };
        let backend = Arc::clone(directory.backend());
        let mode = match directory.capabilities().delete {
            DeleteCapability::Trash => DeleteMode::Trash,
            DeleteCapability::Permanent => DeleteMode::Permanent,
        };
        let expected_location = directory.location().clone();

        context
            .spawn(async move |weak_app, async_app| {
                let result = backend.delete(&path, mode).await;
                let _ = weak_app.update(async_app, |app, context| match result {
                    Ok(()) => {
                        if app
                            .open_directory
                            .as_ref()
                            .is_some_and(|dir| dir.location() == &expected_location)
                        {
                            app.refresh_directory(context);
                        }
                    }
                    Err(error) => {
                        let action = match mode {
                            DeleteMode::Trash => "move to Trash",
                            DeleteMode::Permanent => "delete",
                        };
                        app.report_error(
                            format!("Could not {action} {}: {error}", path.display_or_root()),
                            context,
                        );
                    }
                });
            })
            .detach();
        CommandOutcome::Executed
    }

    /// Imports an uploaded file (text or binary image) into the active directory (used on Web),
    /// auto-resolving filename collisions and opening UTF-8 files in a permanent tab.
    #[cfg(target_family = "wasm")]
    pub(crate) fn import_uploaded_file(
        &mut self,
        raw_name: String,
        bytes: Vec<u8>,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        if self.policy.book.is_some_and(|actions| !actions.upload) {
            return CommandOutcome::RejectedByPolicy;
        }
        let Some(directory) = self.open_directory.as_ref() else {
            let title = if raw_name.trim().is_empty() {
                "Untitled".to_owned()
            } else {
                raw_name
            };
            match decode_text_bytes(bytes) {
                Some(source) => self.open_document(title, None, source, context),
                None => self.open_binary_tab(title, None, false, context),
            }
            return CommandOutcome::Executed;
        };

        let backend = Arc::clone(directory.backend());
        let expected_location = directory.location().clone();
        context
            .spawn(async move |weak_app, async_app| {
                let root_entries = backend.list_dir(&VfsPath::root()).await.unwrap_or_default();
                let existing: HashSet<VfsPath> =
                    root_entries.into_iter().map(|entry| entry.path).collect();
                let clean_name = raw_name.trim();
                let fallback_name = if clean_name.is_empty() {
                    "uploaded.md"
                } else {
                    clean_name
                };
                let Some(target) =
                    VfsPath::next_available_in(&VfsPath::root(), fallback_name, |candidate| {
                        existing.contains(candidate)
                    })
                else {
                    let _ = weak_app.update(async_app, |app, context| {
                        app.report_error(
                            format!("Could not import invalid file name \"{fallback_name}\"."),
                            context,
                        );
                    });
                    return;
                };

                let is_text = decode_text_bytes(bytes.clone()).is_some();
                let write_result = backend
                    .write_file(&target, bytes, WriteCondition::CreateNew)
                    .await;
                let _ = weak_app.update(async_app, |app, context| match write_result {
                    Ok(_) => {
                        if app
                            .open_directory
                            .as_ref()
                            .is_some_and(|dir| dir.location() == &expected_location)
                        {
                            app.refresh_directory(context);
                        }
                        if is_text {
                            app.open_entry(target, false, context);
                        } else {
                            app.report_info(format!("Imported {}", target.as_str()), context);
                        }
                    }
                    Err(error) => {
                        app.report_error(
                            format!("Could not import {}: {error}", target.as_str()),
                            context,
                        );
                    }
                });
            })
            .detach();
        CommandOutcome::Executed
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn reveal_in_file_manager(
        &mut self,
        path: std::path::PathBuf,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        context.reveal_path(&path);
        CommandOutcome::Executed
    }

    pub(crate) fn copy_path_to_clipboard(
        &mut self,
        path: VfsPath,
        relative: bool,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let text = if relative {
            path.as_str().to_owned()
        } else if let Some(native_path) = self
            .open_directory
            .as_ref()
            .and_then(|directory| directory.backend().native_path(&path))
        {
            native_path.display().to_string()
        } else {
            path.as_str().to_owned()
        };
        context.write_to_clipboard(ClipboardItem::new_string(text));
        CommandOutcome::Executed
    }

    pub(crate) fn expand_all_directories(
        &mut self,
        path: VfsPath,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(directory) = self.open_directory.as_ref() else {
            return CommandOutcome::NoOp;
        };
        let backend = Arc::clone(directory.backend());
        let expected_location = directory.location().clone();
        context
            .spawn(async move |weak_app, async_app| {
                let batches = OpenDirectory::fetch_expand_all(Arc::clone(&backend), path).await;
                let _ = weak_app.update(async_app, |app, context| {
                    let Some(directory) = app.open_directory.as_mut() else {
                        return;
                    };
                    if directory.location() != &expected_location {
                        return;
                    }
                    if directory.apply_expanded_batch(batches) {
                        let watched = directory.watched_directories();
                        let sync_backend = Arc::clone(directory.backend());
                        context
                            .spawn(async move |_, _| {
                                if let Err(error) = sync_backend.sync_watched_dirs(&watched).await {
                                    eprintln!(
                                        "richmark: failed to sync watched directories: {error}"
                                    );
                                }
                            })
                            .detach();
                        context.notify();
                    }
                });
            })
            .detach();
        CommandOutcome::Executed
    }

    pub(crate) fn collapse_all_directories(
        &mut self,
        path: VfsPath,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(directory) = self.open_directory.as_mut() else {
            return CommandOutcome::NoOp;
        };
        if !directory.collapse_all(&path) {
            return CommandOutcome::NoOp;
        }
        let watched = directory.watched_directories();
        let backend = Arc::clone(directory.backend());
        context
            .spawn(async move |_, _| {
                if let Err(error) = backend.sync_watched_dirs(&watched).await {
                    eprintln!("richmark: failed to sync watched directories: {error}");
                }
            })
            .detach();
        context.notify();
        CommandOutcome::Executed
    }

    fn remap_tabs_after_rename(
        &mut self,
        storage: &StorageLocation,
        old_path: &VfsPath,
        new_path: &VfsPath,
        context: &mut Context<Self>,
    ) {
        for tab in &mut self.tabs {
            let Some(current_location) = tab.location() else {
                continue;
            };
            let Some(updated_location) =
                current_location.remap_renamed(storage, old_path, new_path)
            else {
                continue;
            };

            #[cfg(not(target_family = "wasm"))]
            {
                let tab_id = tab.id();
                if let Some(watcher) = self.file_watcher.as_mut() {
                    watcher.unwatch_tab(tab_id);
                    if let Some(native_path) = updated_location.native_path()
                        && let Err(error) = watcher.watch_tab(tab_id, &native_path)
                    {
                        eprintln!(
                            "richmark: failed to watch renamed file {}: {error}",
                            native_path.display()
                        );
                    }
                }
            }
            tab.update_renamed_location(updated_location, context);
        }
    }
}
