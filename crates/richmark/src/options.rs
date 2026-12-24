//! Startup configuration shared by native and browser hosts.

pub mod commands;
mod ui;

use self::commands::normalize_disabled_commands;
pub use commands as command_ids;
pub(crate) use ui::UiStateUpdate;
pub use ui::{
    DialogsUi, DialogsUiFields, DialogsUiPatch, FooterUi, FooterUiFields, FooterUiPatch, SidebarUi,
    SidebarUiFields, SidebarUiPatch, TabBarMode, TitleBarUi, TitleBarUiFields, TitleBarUiPatch,
    UiOptions, UiPatch,
};

use crate::app::commands::AppCommand;
use crate::document_tab::decode_text_bytes;
use crate::storage::{DirEntry, DirectoryBackend, Revision, StorageError, VfsPath};
use gpui_rich::model::command::RichCommand;
use serde::Deserialize;
use std::collections::BTreeSet;
use std::sync::Arc;

/// The storage available to a Richmark window.
#[derive(Default)]
pub enum WorkspaceOptions {
    #[default]
    Standalone,
    Memory,
    /// The session can only open entries within this backend.
    Bound {
        backend: Arc<dyn DirectoryBackend>,
        initial_path: Option<VfsPath>,
    },
}

/// Optional operations on a bound workspace.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct BookActions {
    pub save: bool,
    pub save_as: bool,
    pub create: bool,
    pub rename: bool,
    pub move_entries: bool,
    pub duplicate: bool,
    pub delete: bool,
    pub upload: bool,
    pub export: bool,
}

impl Default for BookActions {
    fn default() -> Self {
        Self {
            save: true,
            save_as: false,
            create: false,
            rename: false,
            move_entries: false,
            duplicate: false,
            delete: false,
            upload: false,
            export: false,
        }
    }
}

/// A user-editable setting. An omitted allowlist uses standalone defaults for
/// standalone and memory workspaces, and locks settings for bound workspaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EditableSetting {
    SourceMode,
    LaunchBehavior,
    LaunchTargetsOverrideSession,
    Theme,
    ThemeImport,
    Keymap,
    Footer,
    StatusMetric,
    TabBar,
    WindowDecorations,
    UiFontFamily,
    UiFontSize,
    Layout,
    PageSize,
    Margins,
    EditorFontFamily,
    ParagraphFontSize,
    LineSpacing,
    ParagraphSpacing,
    ParagraphAlign,
    HeadingFontSize,
    SoftBreaks,
    HardBreakMarkers,
    CollapsibleHeadings,
    FrontmatterDisplay,
    FrontmatterView,
}

impl EditableSetting {
    pub(crate) fn for_command(command: &AppCommand) -> Option<Self> {
        use AppCommand as Command;

        Some(match command {
            Command::SetSourceRevealed(_) => Self::SourceMode,
            Command::SetLaunchBehavior(_) => Self::LaunchBehavior,
            Command::SetLaunchTargetsOverrideSession(_) => Self::LaunchTargetsOverrideSession,
            Command::AssignTheme { .. } | Command::SetThemeSelection(_) => Self::Theme,
            Command::ImportThemeJson(_) => Self::ThemeImport,
            Command::SetKeybinding { .. } | Command::ResetKeybinding(_) | Command::ResetKeymap => {
                Self::Keymap
            }
            Command::SetFooterVisible(_) => Self::Footer,
            Command::SetStatusMetric(_) | Command::CycleStatusMetric => Self::StatusMetric,
            Command::SetAlwaysShowTabBar(_) => Self::TabBar,
            Command::SetWindowDecorations(_) => Self::WindowDecorations,
            Command::SetUiFontFamily(_) => Self::UiFontFamily,
            Command::SetUiFontSize(_) => Self::UiFontSize,
            Command::SetLayoutMode(_) | Command::Editor(RichCommand::SetHorizontalLayout(_)) => {
                Self::Layout
            }
            Command::SetPageSize(_) => Self::PageSize,
            Command::SetMargins(_) | Command::Editor(RichCommand::SetMargins(_)) => Self::Margins,
            Command::SetEditorFontFamily(_) => Self::EditorFontFamily,
            Command::SetParagraphFontSize(_) => Self::ParagraphFontSize,
            Command::SetLineSpacing(_) => Self::LineSpacing,
            Command::SetParagraphSpacing(_) => Self::ParagraphSpacing,
            Command::SetParagraphAlign(_) => Self::ParagraphAlign,
            Command::SetHeadingFontSize { .. } => Self::HeadingFontSize,
            Command::SetSoftBreaksVisible(_) => Self::SoftBreaks,
            Command::SetHardBreakMarkersVisible(_) => Self::HardBreakMarkers,
            Command::SetCollapsibleHeadings(_) => Self::CollapsibleHeadings,
            Command::SetFrontmatterDisplay(_) => Self::FrontmatterDisplay,
            Command::SetFrontmatterView(_) => Self::FrontmatterView,
            #[cfg(not(target_family = "wasm"))]
            Command::OpenThemeDirectory => Self::ThemeImport,
            #[cfg(not(target_family = "wasm"))]
            Command::OpenKeymapFile => Self::Keymap,
            _ => return None,
        })
    }
}

/// Configuration applied before a Richmark window is shown.
#[derive(Default)]
pub struct RichmarkOptions {
    pub workspace: WorkspaceOptions,
    pub book_actions: BookActions,
    pub editable_settings: Option<Vec<EditableSetting>>,
    /// Setting commands applied in order. These can set host-controlled values.
    pub initial_settings: Vec<AppCommand>,
    /// Visibility and feature customization for built-in application chrome.
    pub ui: UiPatch,
    /// Stable command identifiers disabled for user-triggered actions across shortcuts, menus,
    /// toolbars, slash completions, and the command palette. Programmatic host dispatch bypasses
    /// this list.
    pub disabled_commands: Vec<String>,
}

pub struct PreparedRichmarkOptions {
    pub(crate) workspace: PreparedWorkspace,
    pub(crate) policy: SessionPolicy,
    pub(crate) initial_settings: Vec<AppCommand>,
    pub(crate) initial_ui_state: UiStateUpdate,
}

pub(crate) enum PreparedWorkspace {
    Standalone,
    Memory,
    Bound {
        backend: Arc<dyn DirectoryBackend>,
        entries: Vec<DirEntry>,
        initial_document: Option<InitialDocument>,
    },
}

pub(crate) struct InitialDocument {
    pub path: VfsPath,
    pub source: String,
    pub revision: Option<Revision>,
    pub read_only: bool,
}

impl RichmarkOptions {
    /// Loads the bound root and initial document before creating the window.
    pub async fn prepare(self) -> Result<PreparedRichmarkOptions, StorageError> {
        for command in &self.initial_settings {
            if EditableSetting::for_command(command).is_none()
                || matches!(command, AppCommand::Editor(_))
                || is_platform_dialog(command)
            {
                return Err(StorageError::Unsupported("non-setting startup command"));
            }
        }

        let bound = matches!(self.workspace, WorkspaceOptions::Bound { .. });
        let workspace = match self.workspace {
            WorkspaceOptions::Standalone => PreparedWorkspace::Standalone,
            WorkspaceOptions::Memory => PreparedWorkspace::Memory,
            WorkspaceOptions::Bound {
                backend,
                initial_path,
            } => {
                let entries = backend.list_dir(&VfsPath::root()).await?;
                let initial_document = if let Some(path) = initial_path {
                    if path.is_root() {
                        return Err(StorageError::IsADirectory(path));
                    }
                    let loaded = backend.read_file(&path).await?;
                    let source = decode_text_bytes(loaded.bytes)
                        .ok_or(StorageError::Unsupported("initial document is not text"))?;
                    Some(InitialDocument {
                        path,
                        source,
                        revision: loaded.metadata.revision,
                        read_only: loaded.metadata.read_only,
                    })
                } else {
                    None
                };
                PreparedWorkspace::Bound {
                    backend,
                    entries,
                    initial_document,
                }
            }
        };
        let mut ui = UiOptions::default();
        let initial_ui_state = ui.apply_patch(self.ui);
        Ok(PreparedRichmarkOptions {
            workspace,
            initial_settings: self.initial_settings,
            initial_ui_state,
            policy: SessionPolicy {
                book: bound.then_some(self.book_actions),
                editable_settings: self.editable_settings.or_else(|| bound.then(Vec::new)),
                ui,
                disabled_commands: normalize_disabled_commands(self.disabled_commands),
                host_upload_available: true,
                host_download_available: true,
            },
        })
    }
}

#[derive(Clone)]
pub(crate) struct SessionPolicy {
    pub book: Option<BookActions>,
    editable_settings: Option<Vec<EditableSetting>>,
    pub ui: UiOptions,
    disabled_commands: BTreeSet<String>,
    host_upload_available: bool,
    host_download_available: bool,
}

impl Default for SessionPolicy {
    fn default() -> Self {
        Self {
            book: None,
            editable_settings: None,
            ui: UiOptions::default(),
            disabled_commands: BTreeSet::new(),
            host_upload_available: true,
            host_download_available: true,
        }
    }
}

impl SessionPolicy {
    #[cfg(any(target_family = "wasm", test))]
    pub fn set_host_callbacks(&mut self, upload_available: bool, download_available: bool) {
        self.host_upload_available = upload_available;
        self.host_download_available = download_available;
    }

    pub fn disabled_commands(&self) -> &BTreeSet<String> {
        &self.disabled_commands
    }

    pub fn set_disabled_commands(&mut self, commands: impl IntoIterator<Item = String>) {
        self.disabled_commands = normalize_disabled_commands(commands);
    }

    pub fn is_command_disabled(&self, command_id: &str) -> bool {
        self.disabled_commands.contains(command_id)
    }

    pub fn allows_user_command_id(&self, command_id: &str) -> bool {
        !self.is_command_disabled(command_id)
    }

    pub fn allows_local_open(&self) -> bool {
        if !self.host_upload_available || self.is_command_disabled(command_ids::OPEN_FILE) {
            return false;
        }
        #[cfg(target_family = "wasm")]
        {
            self.book.is_none_or(|book| book.upload)
        }
        #[cfg(not(target_family = "wasm"))]
        {
            self.book.is_none()
        }
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn allows_open_folder(&self) -> bool {
        self.book.is_none()
            && self.allows_user_command_id(command_ids::OPEN_FOLDER)
            && self.allows_user_command_id("richmark.open_directory")
    }

    pub fn allows_settings_dialog(&self) -> bool {
        self.ui.dialogs.settings && self.allows_user_command_id(command_ids::OPEN_SETTINGS)
    }

    pub fn allows_keymap_dialog(&self) -> bool {
        self.ui.dialogs.keymap
            && self.allows_setting(EditableSetting::Keymap)
            && self.allows_user_command_id(command_ids::OPEN_KEYMAP)
    }

    pub fn allows_command_palette(&self) -> bool {
        self.ui.dialogs.command_palette
            && self.allows_user_command_id(command_ids::OPEN_COMMAND_PALETTE)
    }

    pub fn allows_user_command(&self, command: &AppCommand) -> bool {
        if matches!(command, AppCommand::ExportDocument) && !self.host_download_available {
            return false;
        }
        self.allows_command(command) && self.allows_user_command_id(command.command_id())
    }

    pub fn allows_setting(&self, setting: EditableSetting) -> bool {
        let ui_allows = match setting {
            EditableSetting::Footer => self.ui.footer.visible,
            EditableSetting::StatusMetric => self.ui.footer.visible && self.ui.footer.status_metric,
            EditableSetting::TabBar => self.ui.tab_bar == TabBarMode::Auto,
            _ => true,
        };
        ui_allows
            && self
                .editable_settings
                .as_ref()
                .is_none_or(|settings| settings.contains(&setting))
    }

    pub fn allows_command(&self, command: &AppCommand) -> bool {
        use AppCommand as Command;

        match command {
            Command::SetSidebarOpen(true) if !self.ui.sidebar.is_available() => return false,
            Command::SetSidebarPanel(panel) if !self.ui.sidebar.allows_panel(*panel) => {
                return false;
            }
            _ => {}
        }
        if let Some(setting) = EditableSetting::for_command(command)
            && !self.allows_setting(setting)
        {
            return false;
        }
        if matches!(command, Command::ResetSettings) && self.editable_settings.is_some() {
            return false;
        }
        let Some(book) = self.book else {
            return true;
        };
        match command {
            Command::OpenDirectory(_)
            | Command::CloseDirectory
            | Command::OpenDocument { .. }
            | Command::OpenBinaryNotice { .. }
            | Command::NewTab
            | Command::ClearWebStorage
            | Command::ExternalFileChanged { .. }
            | Command::SetReadOnly(_)
            | Command::SetLaunchBehavior(_)
            | Command::SetLaunchTargetsOverrideSession(_) => false,
            #[cfg(not(target_family = "wasm"))]
            Command::OpenFilePath { .. }
            | Command::OpenInDefaultApp(_)
            | Command::RevealInFileManager(_) => false,
            Command::SaveDocument | Command::SaveAndClose { .. } => book.save,
            Command::SaveDocumentAs => book.save && book.save_as,
            Command::CreateDirectoryFile { .. }
            | Command::CreateDirectoryFolder { .. }
            | Command::CreateBookNote { .. } => book.create,
            Command::RenameDirectoryEntry { .. } => book.rename,
            Command::MoveDirectoryEntry { .. } => book.move_entries,
            Command::DuplicateDirectoryEntry(_) => book.duplicate,
            Command::DeleteDirectoryEntry(_) => book.delete,
            Command::ExportDocument => book.export,
            _ => true,
        }
    }
}

// These are useful user actions but cannot apply a startup value.
fn is_platform_dialog(command: &AppCommand) -> bool {
    #[cfg(not(target_family = "wasm"))]
    {
        matches!(
            command,
            AppCommand::OpenThemeDirectory | AppCommand::OpenKeymapFile
        )
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = command;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::commands::SidebarPanel;

    #[test]
    fn ui_options_enforce_chrome_command_policy() {
        let mut policy = SessionPolicy::default();
        policy.ui.apply_patch(
            serde_json::from_str(
                r#"{
                    "sidebar": { "files": false, "outline": true },
                    "tabBar": "hidden",
                    "footer": false
                }"#,
            )
            .expect("valid ui patch"),
        );

        assert!(policy.allows_command(&AppCommand::SetSidebarOpen(true)));
        assert!(policy.allows_command(&AppCommand::SetSidebarPanel(SidebarPanel::Outline)));
        assert!(!policy.allows_command(&AppCommand::SetSidebarPanel(SidebarPanel::Files)));
        assert!(!policy.allows_command(&AppCommand::SetAlwaysShowTabBar(true)));
        assert!(!policy.allows_command(&AppCommand::SetFooterVisible(true)));
        assert!(!policy.allows_command(&AppCommand::CycleStatusMetric));

        policy.ui.apply_patch(
            serde_json::from_str(r#"{ "sidebar": false }"#).expect("valid sidebar disable patch"),
        );
        assert!(!policy.allows_command(&AppCommand::SetSidebarOpen(true)));
        assert!(policy.allows_command(&AppCommand::SetSidebarOpen(false)));
    }

    #[test]
    fn disabled_commands_blocks_user_actions_without_blocking_host_dispatch() {
        let mut policy = SessionPolicy::default();
        policy.set_disabled_commands([
            " richmark.new_tab ".to_owned(),
            "richmark.close_tab".to_owned(),
            "richmark.open_file".to_owned(),
            "richmark.open_command_palette".to_owned(),
            "rich.table.insert".to_owned(),
            String::new(),
        ]);

        assert!(policy.allows_command(&AppCommand::NewTab));
        assert!(!policy.allows_user_command(&AppCommand::NewTab));
        assert!(policy.allows_command(&AppCommand::CloseTab(1)));
        assert!(!policy.allows_user_command(&AppCommand::CloseTab(1)));
        assert!(!policy.allows_local_open());
        assert!(!policy.allows_command_palette());
        assert!(policy.allows_settings_dialog());
        assert!(
            !policy.allows_user_command(&AppCommand::Editor(RichCommand::InsertTable {
                rows: 2,
                columns: 2,
                with_header: true,
            }))
        );
        assert!(
            policy.allows_command(&AppCommand::Editor(RichCommand::InsertTable {
                rows: 2,
                columns: 2,
                with_header: true,
            }))
        );

        policy.set_disabled_commands(Vec::new());
        assert!(policy.allows_user_command(&AppCommand::NewTab));
        assert!(policy.allows_local_open());
        assert!(policy.allows_command_palette());

        policy.set_host_callbacks(false, false);
        assert!(!policy.allows_local_open());
        assert!(!policy.allows_user_command(&AppCommand::ExportDocument));
        assert!(policy.allows_command(&AppCommand::ExportDocument));

        policy.set_host_callbacks(true, true);
        assert!(policy.allows_local_open());
        assert!(policy.allows_user_command(&AppCommand::ExportDocument));
    }
}
