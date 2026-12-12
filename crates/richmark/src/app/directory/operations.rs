//! Filesystem mutation, clipboard, and tree-expansion operations for the open directory sidebar.

use crate::RichmarkApp;
use crate::app::commands::AppCommand;
use crate::directory_tree::{DirectoryEntryKind, normalize_path};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AppContext as _, ClipboardItem, Context, Entity, Focusable as _, Subscription, Window,
};
use gpui_rich::model::command::CommandOutcome;
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};

/// Which inline directory tree edit is currently active.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DirectoryEditKind {
    /// Creating a new file inside `parent`.
    NewFile { parent: PathBuf },
    /// Creating a new subfolder inside `parent`.
    NewFolder { parent: PathBuf },
    /// Renaming an existing file or folder at `path`.
    Rename {
        path: PathBuf,
        kind: DirectoryEntryKind,
    },
}

/// Active inline input state for creating or renaming an entry in the Files sidebar.
pub(crate) struct DirectoryEditState {
    pub(crate) kind: DirectoryEditKind,
    pub(crate) input: Entity<InputState>,
    _subscription: Subscription,
}

/// Validates a single directory entry name entered by the user.
pub(crate) fn validate_entry_name(raw_name: &str) -> Result<&str, String> {
    let trimmed = raw_name.trim();
    if trimmed.is_empty() {
        return Err("Name cannot be empty.".to_owned());
    }
    if trimmed == "." || trimmed == ".." {
        return Err("Name cannot be '.' or '..'.".to_owned());
    }
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains('\0') {
        return Err("Name cannot contain path separators.".to_owned());
    }
    Ok(trimmed)
}

/// Computes a non-colliding sibling path for duplicating `source`.
pub(crate) fn next_duplicate_path(source: &Path) -> Option<PathBuf> {
    let parent = source.parent()?;
    let stem = source.file_stem()?.to_string_lossy();
    let extension = source
        .extension()
        .map(|ext| format!(".{}", ext.to_string_lossy()))
        .unwrap_or_default();

    let first_candidate = parent.join(format!("{stem} copy{extension}"));
    if !first_candidate.exists() {
        return Some(first_candidate);
    }

    for counter in 2..=10_000 {
        let candidate = parent.join(format!("{stem} copy {counter}{extension}"));
        if !candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

/// Formats `path` either as an absolute path or relative to `root` when `relative` is true.
pub(crate) fn format_clipboard_path(path: &Path, root: Option<&Path>, relative: bool) -> String {
    if relative
        && let Some(root_path) = root
        && let Ok(stripped) = path.strip_prefix(root_path)
    {
        return stripped.display().to_string();
    }
    path.display().to_string()
}

impl RichmarkApp {
    /// Opens an inline input in the Files tree to create a new file inside `parent`.
    pub(crate) fn begin_new_directory_file(
        &mut self,
        parent: PathBuf,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        self.expand_parent_for_inline_edit(&parent);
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
        parent: PathBuf,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        self.expand_parent_for_inline_edit(&parent);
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
        path: PathBuf,
        kind: DirectoryEntryKind,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        let initial_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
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
        self.dispatch_command_in_window(command, window, context);
        context.notify();
    }

    fn expand_parent_for_inline_edit(&mut self, parent: &Path) {
        if let Some(directory) = self.open_directory.as_mut()
            && directory.expand_directory(parent)
        {
            let watched = directory.watched_directories();
            if let Some(watcher) = self.directory_watcher.as_mut() {
                watcher.sync_directories(&watched);
            }
        }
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
        parent: PathBuf,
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

        let target = parent.join(&valid_name);
        if let Err(error) = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            self.report_error(
                format!("Could not create file {}: {error}", target.display()),
                context,
            );
            return CommandOutcome::Cancelled;
        }

        if let Some(directory) = self.open_directory.as_mut() {
            directory.expand_directory(&parent);
            directory.refresh();
            let watched = directory.watched_directories();
            if let Some(watcher) = self.directory_watcher.as_mut() {
                watcher.sync_directories(&watched);
            }
        }
        self.update_book_index_note(&target, "", context);
        context.notify();
        self.open_file_path(target, false, context)
    }

    pub(crate) fn create_directory_folder(
        &mut self,
        parent: PathBuf,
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

        let target = parent.join(&valid_name);
        if let Err(error) = std::fs::create_dir(&target) {
            self.report_error(
                format!("Could not create folder {}: {error}", target.display()),
                context,
            );
            return CommandOutcome::Cancelled;
        }

        if let Some(directory) = self.open_directory.as_mut() {
            directory.expand_directory(&parent);
            directory.refresh();
            let watched = directory.watched_directories();
            if let Some(watcher) = self.directory_watcher.as_mut() {
                watcher.sync_directories(&watched);
            }
        }
        context.notify();
        CommandOutcome::Executed
    }

    pub(crate) fn rename_directory_entry(
        &mut self,
        path: PathBuf,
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
        let target = parent.join(&valid_name);
        if target == path {
            return CommandOutcome::NoOp;
        }

        let pre_rename_index = self.book_index.get();
        let old_normalized = normalize_path(&path);
        if target.exists() && normalize_path(&target) != old_normalized {
            self.report_error(
                format!("An entry named \"{valid_name}\" already exists."),
                context,
            );
            return CommandOutcome::Cancelled;
        }

        if let Err(error) = std::fs::rename(&path, &target) {
            self.report_error(
                format!("Could not rename {}: {error}", path.display()),
                context,
            );
            return CommandOutcome::Cancelled;
        }

        let new_normalized = normalize_path(&target);
        self.remap_tabs_after_rename(&old_normalized, &new_normalized, context);
        self.navigation_history
            .remap_renamed_paths(&old_normalized, &new_normalized);

        if let Some(directory) = self.open_directory.as_mut() {
            directory.remap_renamed_paths(&old_normalized, &new_normalized);
            directory.refresh();
            let watched = directory.watched_directories();
            if let Some(watcher) = self.directory_watcher.as_mut() {
                watcher.sync_directories(&watched);
            }
        }
        self.rewrite_wikilinks_after_rename(
            pre_rename_index,
            old_normalized,
            new_normalized,
            context,
        );
        context.notify();
        CommandOutcome::Executed
    }

    pub(crate) fn duplicate_directory_entry(
        &mut self,
        path: PathBuf,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        if !path.is_file() {
            return CommandOutcome::Unsupported;
        }

        let Some(target) = next_duplicate_path(&path) else {
            self.report_error("Could not choose a unique duplicate name.", context);
            return CommandOutcome::Cancelled;
        };

        if let Err(error) = std::fs::copy(&path, &target) {
            self.report_error(
                format!("Could not duplicate {}: {error}", path.display()),
                context,
            );
            return CommandOutcome::Cancelled;
        }

        if let Some(directory) = self.open_directory.as_mut() {
            directory.refresh();
            let watched = directory.watched_directories();
            if let Some(watcher) = self.directory_watcher.as_mut() {
                watcher.sync_directories(&watched);
            }
        }
        self.refresh_book_index(context);
        context.notify();
        CommandOutcome::Executed
    }

    pub(crate) fn trash_directory_entry(
        &mut self,
        path: PathBuf,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let normalized = normalize_path(&path);
        if self
            .open_directory
            .as_ref()
            .is_some_and(|directory| directory.root() == normalized.as_path())
        {
            return CommandOutcome::Cancelled;
        }

        if let Err(error) = trash::delete(&path) {
            self.report_error(
                format!("Could not move {} to Trash: {error}", path.display()),
                context,
            );
            return CommandOutcome::Cancelled;
        }

        if let Some(directory) = self.open_directory.as_mut() {
            directory.refresh();
            let watched = directory.watched_directories();
            if let Some(watcher) = self.directory_watcher.as_mut() {
                watcher.sync_directories(&watched);
            }
        }
        self.refresh_book_index(context);
        context.notify();
        CommandOutcome::Executed
    }

    pub(crate) fn reveal_in_file_manager(
        &mut self,
        path: PathBuf,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        context.reveal_path(&path);
        CommandOutcome::Executed
    }

    pub(crate) fn copy_path_to_clipboard(
        &mut self,
        path: PathBuf,
        relative: bool,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let root = self
            .open_directory
            .as_ref()
            .map(|directory| directory.root());
        let text = format_clipboard_path(&path, root, relative);
        context.write_to_clipboard(ClipboardItem::new_string(text));
        CommandOutcome::Executed
    }

    pub(crate) fn expand_all_directories(
        &mut self,
        path: PathBuf,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(directory) = self.open_directory.as_mut() else {
            return CommandOutcome::NoOp;
        };
        if !directory.expand_all(&path) {
            return CommandOutcome::NoOp;
        }
        let watched = directory.watched_directories();
        if let Some(watcher) = self.directory_watcher.as_mut() {
            watcher.sync_directories(&watched);
        }
        context.notify();
        CommandOutcome::Executed
    }

    pub(crate) fn collapse_all_directories(
        &mut self,
        path: PathBuf,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(directory) = self.open_directory.as_mut() else {
            return CommandOutcome::NoOp;
        };
        if !directory.collapse_all(&path) {
            return CommandOutcome::NoOp;
        }
        let watched = directory.watched_directories();
        if let Some(watcher) = self.directory_watcher.as_mut() {
            watcher.sync_directories(&watched);
        }
        context.notify();
        CommandOutcome::Executed
    }

    fn remap_tabs_after_rename(
        &mut self,
        old_normalized: &Path,
        new_normalized: &Path,
        context: &mut Context<Self>,
    ) {
        for tab in &mut self.tabs {
            let Some(tab_path) = tab.path() else {
                continue;
            };
            let normalized_tab_path = normalize_path(tab_path);
            let remapped = if normalized_tab_path == old_normalized {
                Some(new_normalized.to_path_buf())
            } else if let Ok(suffix) = normalized_tab_path.strip_prefix(old_normalized) {
                Some(new_normalized.join(suffix))
            } else {
                None
            };

            if let Some(updated_path) = remapped {
                let tab_id = tab.id();
                if let Some(watcher) = self.file_watcher.as_mut() {
                    watcher.unwatch_tab(tab_id);
                    if let Err(error) = watcher.watch_tab(tab_id, &updated_path) {
                        eprintln!(
                            "richmark: failed to watch renamed file {}: {error}",
                            updated_path.display()
                        );
                    }
                }
                tab.update_renamed_path(updated_path, context);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{format_clipboard_path, next_duplicate_path, validate_entry_name};
    use std::fs;
    use std::path::Path;

    #[test]
    fn validate_entry_name_rejects_empty_dots_and_separators() {
        assert!(validate_entry_name("").is_err());
        assert!(validate_entry_name("   ").is_err());
        assert!(validate_entry_name(".").is_err());
        assert!(validate_entry_name("..").is_err());
        assert!(validate_entry_name("a/b").is_err());
        assert!(validate_entry_name("a\\b").is_err());
        assert!(validate_entry_name("a\0b").is_err());
        assert_eq!(validate_entry_name("  notes.md  "), Ok("notes.md"));
    }

    #[test]
    fn next_duplicate_path_increments_without_colliding() -> std::io::Result<()> {
        let temp = tempfile::tempdir()?;
        let original = temp.path().join("notes.md");
        fs::write(&original, "hello")?;

        let first = next_duplicate_path(&original).expect("first duplicate path");
        assert_eq!(first, temp.path().join("notes copy.md"));
        fs::write(&first, "hello")?;

        let second = next_duplicate_path(&original).expect("second duplicate path");
        assert_eq!(second, temp.path().join("notes copy 2.md"));
        Ok(())
    }

    #[test]
    fn format_clipboard_path_strips_root_when_relative() {
        let root = Path::new("/workspace/docs");
        let file = Path::new("/workspace/docs/guides/intro.md");
        assert_eq!(
            format_clipboard_path(file, Some(root), true),
            "guides/intro.md"
        );
        assert_eq!(
            format_clipboard_path(file, Some(root), false),
            "/workspace/docs/guides/intro.md"
        );
    }
}
