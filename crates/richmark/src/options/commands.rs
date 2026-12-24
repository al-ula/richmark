//! Stable command identifiers for user-facing Richmark actions and commands.

use crate::app::commands::AppCommand;
use std::collections::BTreeSet;

/// Opens the native file picker or browser upload prompt.
pub const OPEN_FILE: &str = "richmark.open_file";
/// Opens the native folder picker prompt.
pub const OPEN_FOLDER: &str = "richmark.open_folder";
/// Opens the modal Settings dialog.
pub const OPEN_SETTINGS: &str = "richmark.open_settings";
/// Opens the modal Keymap dialog.
pub const OPEN_KEYMAP: &str = "richmark.open_keymap";
/// Opens the modal Command Palette dialog.
pub const OPEN_COMMAND_PALETTE: &str = "richmark.open_command_palette";

impl AppCommand {
    /// Returns the stable dot-namespaced identifier for this command.
    ///
    /// [`AppCommand::Editor`] delegates directly to [`gpui_rich::model::command::RichCommand::command_id`].
    pub fn command_id(&self) -> &'static str {
        match self {
            Self::SetSourceRevealed(_) => "richmark.set_source_revealed",
            Self::SetReadOnly(_) => "richmark.set_read_only",
            Self::SetSoftBreaksVisible(_) => "richmark.set_soft_breaks_visible",
            Self::SetHardBreakMarkersVisible(_) => "richmark.set_hard_break_markers_visible",
            Self::SetCollapsibleHeadings(_) => "richmark.set_collapsible_headings",
            Self::SetFrontmatterDisplay(_) => "richmark.set_frontmatter_display",
            Self::SetFrontmatterView(_) => "richmark.set_frontmatter_view",
            Self::SetLaunchBehavior(_) => "richmark.set_launch_behavior",
            Self::SetLaunchTargetsOverrideSession(_) => {
                "richmark.set_launch_targets_override_session"
            }
            Self::NewTab => "richmark.new_tab",
            Self::OpenDocument { .. } => "richmark.open_document",
            Self::OpenBinaryNotice { .. } => "richmark.open_binary_notice",
            #[cfg(not(target_family = "wasm"))]
            Self::OpenInDefaultApp(_) => "richmark.open_in_default_app",
            Self::SaveDocument => "richmark.save",
            Self::SaveDocumentAs => "richmark.save_as",
            Self::ExportDocument => "richmark.export_document",
            Self::ClearWebStorage => "richmark.clear_web_storage",
            Self::ExternalFileChanged { .. } => "richmark.external_file_changed",
            Self::ReloadFromDisk(_) => "richmark.reload_from_disk",
            Self::DismissExternalChange(_) => "richmark.dismiss_external_change",
            Self::SelectTab(_) => "richmark.select_tab",
            Self::CloseTab(_) => "richmark.close_tab",
            Self::ForceCloseTab(_) => "richmark.force_close_tab",
            Self::RequestCloseWindow => "richmark.request_close_window",
            Self::DiscardAndCloseWindow => "richmark.discard_and_close_window",
            Self::SaveAndClose { .. } => "richmark.save_and_close",
            Self::PromotePreviewTab(_) => "richmark.promote_preview_tab",
            Self::SetSidebarOpen(_) => "richmark.set_sidebar_open",
            Self::SetSidebarPanel(_) => "richmark.set_sidebar_panel",
            Self::OpenDirectory(_) => "richmark.open_directory",
            Self::CloseDirectory => "richmark.close_directory",
            Self::RefreshDirectory => "richmark.refresh_directory",
            Self::ToggleDirectoryEntry(_) => "richmark.toggle_directory_entry",
            Self::CreateDirectoryFile { .. } => "richmark.create_directory_file",
            Self::CreateDirectoryFolder { .. } => "richmark.create_directory_folder",
            Self::RenameDirectoryEntry { .. } => "richmark.rename_directory_entry",
            Self::MoveDirectoryEntry { .. } => "richmark.move_directory_entry",
            Self::DuplicateDirectoryEntry(_) => "richmark.duplicate_directory_entry",
            Self::DeleteDirectoryEntry(_) => "richmark.delete_directory_entry",
            #[cfg(not(target_family = "wasm"))]
            Self::RevealInFileManager(_) => "richmark.reveal_in_file_manager",
            Self::CopyPathToClipboard { .. } => "richmark.copy_path_to_clipboard",
            Self::ExpandAllDirectories(_) => "richmark.expand_all_directories",
            Self::CollapseAllDirectories(_) => "richmark.collapse_all_directories",
            Self::OpenEntry { .. } => "richmark.open_entry",
            #[cfg(not(target_family = "wasm"))]
            Self::OpenFilePath { .. } => "richmark.open_file_path",
            Self::SetFooterVisible(_) => "richmark.set_footer_visible",
            Self::SetAlwaysShowTabBar(_) => "richmark.set_always_show_tab_bar",
            Self::SetWindowDecorations(_) => "richmark.set_window_decorations",
            Self::SetStatusMetric(_) => "richmark.set_status_metric",
            Self::CycleStatusMetric => "richmark.cycle_status_metric",
            Self::JumpToOffset(_) => "richmark.jump_to_offset",
            Self::ActivateLink(_) => "richmark.activate_link",
            Self::ImportThemeJson(_) => "richmark.import_theme_json",
            #[cfg(not(target_family = "wasm"))]
            Self::OpenThemeDirectory => "richmark.open_theme_directory",
            Self::AssignTheme { .. } => "richmark.assign_theme",
            Self::SetThemeSelection(_) => "richmark.set_theme_selection",
            Self::SetLayoutMode(_) => "richmark.set_layout_mode",
            Self::SetPageSize(_) => "richmark.set_page_size",
            Self::SetMargins(_) => "richmark.set_margins",
            Self::SetLineSpacing(_) => "richmark.set_line_spacing",
            Self::SetParagraphSpacing(_) => "richmark.set_paragraph_spacing",
            Self::SetParagraphAlign(_) => "richmark.set_paragraph_align",
            Self::SetParagraphFontSize(_) => "richmark.set_paragraph_font_size",
            Self::SetHeadingFontSize { .. } => "richmark.set_heading_font_size",
            Self::SetEditorFontFamily(_) => "richmark.set_editor_font_family",
            Self::SetUiFontFamily(_) => "richmark.set_ui_font_family",
            Self::SetUiFontSize(_) => "richmark.set_ui_font_size",
            Self::ResetSettings => "richmark.reset_settings",
            Self::SetKeybinding { .. } => "richmark.set_keybinding",
            Self::ResetKeybinding(_) => "richmark.reset_keybinding",
            Self::ResetKeymap => "richmark.reset_keymap",
            #[cfg(not(target_family = "wasm"))]
            Self::OpenKeymapFile => "richmark.open_keymap_file",
            Self::CreateBookNote { .. } => "richmark.create_book_note",
            Self::NavigateBack => "richmark.navigate_back",
            Self::NavigateForward => "richmark.navigate_forward",
            Self::Editor(command) => command.command_id(),
        }
    }
}

pub(crate) fn normalize_disabled_commands(
    commands: impl IntoIterator<Item = String>,
) -> BTreeSet<String> {
    commands
        .into_iter()
        .map(|id| id.trim().to_owned())
        .filter(|id| !id.is_empty())
        .collect()
}
