//! Typed command launcher subcommands, actions, and dispatch against [`RichmarkApp`].

use crate::RichmarkApp;
#[cfg(target_os = "linux")]
use crate::app::commands::WindowDecorationsMode;
use crate::app::commands::{AppCommand, SidebarPanel, ThemeSelection};
use crate::chrome::open_move_entry_dialog;
use crate::frontmatter::{FrontmatterCardView, FrontmatterDisplayMode};
use crate::slash_commands::InsertCodeBlock;
#[cfg(not(target_family = "wasm"))]
use crate::storage::StorageLocation;
use crate::storage::VfsPath;
use gpui_kit::assets::IconName;
use gpui_kit::component::ThemeMode;
use gpui_kit::{Action, App, WeakEntity, Window};
use gpui_rich::gpui::view::{
    ClearFormatting, InsertHorizontalRule, Redo, SelectAll, SetHeading1, SetHeading2, SetHeading3,
    SetParagraph, ToggleBlockquote, ToggleBulletList, ToggleChecklist, ToggleOrderedList, Undo,
};
use gpui_rich::model::block::{ListKind, NumberStyle};
use gpui_rich::model::command::{ExtensionCommand as _, RichCommand};
#[cfg(not(target_family = "wasm"))]
use std::path::PathBuf;

/// Identifiers for nested command launcher sub-pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SubcommandId {
    SwitchTheme,
    InsertTable,
    InsertCodeBlock,
    SwitchTab,
    GoToHeading,
    #[cfg(not(target_family = "wasm"))]
    OpenRecent,
}

impl SubcommandId {
    pub(super) const fn title(self) -> &'static str {
        match self {
            Self::SwitchTheme => "Switch Theme",
            Self::InsertTable => "Insert Table",
            Self::InsertCodeBlock => "Insert Code Block",
            Self::SwitchTab => "Switch Tab",
            Self::GoToHeading => "Go to Heading",
            #[cfg(not(target_family = "wasm"))]
            Self::OpenRecent => "Open Recent",
        }
    }

    pub(super) const fn placeholder(self) -> &'static str {
        match self {
            Self::SwitchTheme => "Search themes…",
            Self::InsertTable => "Rows x Columns (e.g. 3x4)…",
            Self::InsertCodeBlock => "Language…",
            Self::SwitchTab => "Search tabs…",
            Self::GoToHeading => "Search headings…",
            #[cfg(not(target_family = "wasm"))]
            Self::OpenRecent => "Search recent…",
        }
    }

    /// Search aliases that match this subcommand as a parent prefix in root queries.
    pub(super) const fn parent_aliases(self) -> &'static [&'static str] {
        match self {
            Self::SwitchTheme => &["theme", "themes", "appearance", "mode", "color"],
            Self::InsertTable => &["table", "grid", "insert"],
            Self::InsertCodeBlock => &["code", "fence", "snippet", "block", "insert"],
            Self::SwitchTab => &["tab", "tabs", "switch", "window"],
            Self::GoToHeading => &["heading", "headings", "outline", "toc", "jump", "goto", "#"],
            #[cfg(not(target_family = "wasm"))]
            Self::OpenRecent => &["recent", "open", "history"],
        }
    }
}

/// Static specification for an editor formatting or history command in the root launcher.
pub(super) struct EditorCommandSpec {
    pub label: &'static str,
    pub icon: Option<IconName>,
    pub binding: fn() -> Box<dyn Action>,
    pub requires_writable: bool,
    pub keywords: &'static [&'static str],
    pub command: fn() -> RichCommand,
}

pub(super) const EDITOR_COMMANDS: &[EditorCommandSpec] = &[
    EditorCommandSpec {
        label: "Undo",
        icon: Some(IconName::Undo2),
        binding: || Box::new(Undo),
        requires_writable: true,
        keywords: &["history", "revert"],
        command: || RichCommand::Undo,
    },
    EditorCommandSpec {
        label: "Redo",
        icon: Some(IconName::Redo2),
        binding: || Box::new(Redo),
        requires_writable: true,
        keywords: &["history"],
        command: || RichCommand::Redo,
    },
    EditorCommandSpec {
        label: "Select All",
        icon: None,
        binding: || Box::new(SelectAll),
        requires_writable: false,
        keywords: &["selection", "document"],
        command: || RichCommand::SelectAll,
    },
    EditorCommandSpec {
        label: "Clear Formatting",
        icon: None,
        binding: || Box::new(ClearFormatting),
        requires_writable: true,
        keywords: &["reset", "plain", "style", "format"],
        command: || RichCommand::ClearFormatting,
    },
    EditorCommandSpec {
        label: "Heading 1",
        icon: None,
        binding: || Box::new(SetHeading1),
        requires_writable: true,
        keywords: &["h1", "title", "format"],
        command: || RichCommand::SetHeading(Some(1)),
    },
    EditorCommandSpec {
        label: "Heading 2",
        icon: None,
        binding: || Box::new(SetHeading2),
        requires_writable: true,
        keywords: &["h2", "subtitle", "format"],
        command: || RichCommand::SetHeading(Some(2)),
    },
    EditorCommandSpec {
        label: "Heading 3",
        icon: None,
        binding: || Box::new(SetHeading3),
        requires_writable: true,
        keywords: &["h3", "format"],
        command: || RichCommand::SetHeading(Some(3)),
    },
    EditorCommandSpec {
        label: "Paragraph",
        icon: None,
        binding: || Box::new(SetParagraph),
        requires_writable: true,
        keywords: &["normal", "body", "text", "format"],
        command: || RichCommand::SetHeading(None),
    },
    EditorCommandSpec {
        label: "Bullet List",
        icon: None,
        binding: || Box::new(ToggleBulletList),
        requires_writable: true,
        keywords: &["unordered", "ul", "list", "format"],
        command: || RichCommand::ToggleList(ListKind::Bullet),
    },
    EditorCommandSpec {
        label: "Ordered List",
        icon: None,
        binding: || Box::new(ToggleOrderedList),
        requires_writable: true,
        keywords: &["numbered", "ol", "list", "format"],
        command: || RichCommand::ToggleList(ListKind::Ordered(NumberStyle::Decimal)),
    },
    EditorCommandSpec {
        label: "Checklist",
        icon: None,
        binding: || Box::new(ToggleChecklist),
        requires_writable: true,
        keywords: &["todo", "task", "checkbox", "list", "format"],
        command: || RichCommand::ToggleList(ListKind::Checklist),
    },
    EditorCommandSpec {
        label: "Blockquote",
        icon: None,
        binding: || Box::new(ToggleBlockquote),
        requires_writable: true,
        keywords: &["quote", "callout", "format"],
        command: || RichCommand::ToggleBlockquote,
    },
    EditorCommandSpec {
        label: "Horizontal Rule",
        icon: Some(IconName::Minus),
        binding: || Box::new(InsertHorizontalRule),
        requires_writable: true,
        keywords: &["divider", "separator", "hr", "insert"],
        command: || RichCommand::InsertHorizontalRule,
    },
];

/// Typed action triggered when a command launcher item is confirmed.
#[derive(Clone, Debug)]
pub(super) enum LauncherAction {
    OpenSubcommand(SubcommandId),
    NewTab,
    OpenFile,
    #[cfg(not(target_family = "wasm"))]
    OpenDirectory,
    SaveDocument,
    SaveDocumentAs,
    #[cfg(target_family = "wasm")]
    ExportDocument,
    SetReadOnly(bool),
    ReloadFromDisk(u64),
    CloseTab(u64),
    RefreshDirectory,
    MoveActiveFile(VfsPath),
    CloseDirectory,
    SetSourceRevealed(bool),
    SetSidebarOpen(bool),
    ShowSidebarPanel(SidebarPanel),
    SetFooterVisible(bool),
    SetAlwaysShowTabBar(bool),
    #[cfg(target_os = "linux")]
    SetWindowDecorations(WindowDecorationsMode),
    CycleStatusMetric,
    SetCollapsibleHeadings(bool),
    SetFrontmatterDisplay(FrontmatterDisplayMode),
    SetFrontmatterView(FrontmatterCardView),
    SetSoftBreaksVisible(bool),
    SetHardBreakMarkersVisible(bool),
    OpenSettings,
    OpenKeymap,
    #[cfg(not(target_family = "wasm"))]
    OpenKeymapFile,
    SetThemeSelection(ThemeSelection),
    ApplyTheme {
        mode: ThemeMode,
        name: String,
        switch_selection: bool,
    },
    #[cfg(not(target_family = "wasm"))]
    OpenThemeDirectory,
    Editor(RichCommand),
    InsertTable {
        rows: usize,
        columns: usize,
    },
    InsertCodeBlock(Option<String>),
    SelectTab(usize),
    JumpToOffset(usize),
    #[cfg(not(target_family = "wasm"))]
    OpenRecentFile(PathBuf),
    #[cfg(not(target_family = "wasm"))]
    OpenRecentDirectory(PathBuf),
}

impl LauncherAction {
    pub(super) fn allowed(&self, app: &RichmarkApp) -> bool {
        use crate::EditableSetting;
        use LauncherAction as Action;

        let policy = &app.policy;
        match self {
            Action::OpenSubcommand(SubcommandId::SwitchTheme) => {
                policy.allows_setting(EditableSetting::Theme)
                    && (policy.allows_user_command_id("richmark.set_theme_selection")
                        || policy.allows_user_command_id("richmark.assign_theme"))
            }
            Action::OpenSubcommand(SubcommandId::InsertTable) => {
                policy.allows_user_command_id("rich.table.insert")
            }
            Action::OpenSubcommand(SubcommandId::InsertCodeBlock) => {
                policy.allows_user_command_id(InsertCodeBlock::ID)
            }
            Action::OpenSubcommand(SubcommandId::SwitchTab) => {
                policy.allows_user_command_id("richmark.select_tab")
            }
            Action::OpenSubcommand(SubcommandId::GoToHeading) => {
                policy.allows_user_command_id("richmark.jump_to_offset")
            }
            #[cfg(not(target_family = "wasm"))]
            Action::OpenSubcommand(SubcommandId::OpenRecent) => {
                policy.book.is_none()
                    && (policy.allows_user_command_id("richmark.open_file_path")
                        || policy.allows_user_command_id("richmark.open_directory"))
            }
            Action::NewTab => policy.allows_user_command(&AppCommand::NewTab),
            Action::OpenFile => policy.allows_local_open(),
            #[cfg(not(target_family = "wasm"))]
            Action::OpenDirectory => policy.allows_open_folder(),
            Action::SaveDocument => policy.allows_user_command(&AppCommand::SaveDocument),
            Action::SaveDocumentAs => policy.allows_user_command(&AppCommand::SaveDocumentAs),
            #[cfg(target_family = "wasm")]
            Action::ExportDocument => policy.allows_user_command(&AppCommand::ExportDocument),
            Action::SetReadOnly(value) => {
                policy.allows_user_command(&AppCommand::SetReadOnly(*value))
            }
            Action::ReloadFromDisk(tab_id) => {
                policy.allows_user_command(&AppCommand::ReloadFromDisk(*tab_id))
            }
            Action::CloseTab(tab_id) => policy.allows_user_command(&AppCommand::CloseTab(*tab_id)),
            Action::RefreshDirectory => policy.allows_user_command(&AppCommand::RefreshDirectory),
            Action::MoveActiveFile(_) => {
                policy.book.is_none_or(|actions| actions.move_entries)
                    && policy.allows_user_command_id("richmark.move_directory_entry")
            }
            Action::CloseDirectory => policy.allows_user_command(&AppCommand::CloseDirectory),
            Action::SetSourceRevealed(revealed) => {
                policy.allows_user_command(&AppCommand::SetSourceRevealed(*revealed))
            }
            Action::SetSidebarOpen(open) => {
                policy.ui.sidebar.is_available()
                    && policy.allows_user_command(&AppCommand::SetSidebarOpen(*open))
            }
            Action::ShowSidebarPanel(panel) => {
                policy.ui.sidebar.allows_panel(*panel)
                    && policy.allows_user_command(&AppCommand::SetSidebarPanel(*panel))
            }
            Action::SetFooterVisible(visible) => {
                policy.allows_user_command(&AppCommand::SetFooterVisible(*visible))
            }
            Action::SetAlwaysShowTabBar(visible) => {
                policy.allows_user_command(&AppCommand::SetAlwaysShowTabBar(*visible))
            }
            #[cfg(target_os = "linux")]
            Action::SetWindowDecorations(mode) => {
                policy.allows_user_command(&AppCommand::SetWindowDecorations(*mode))
            }
            Action::CycleStatusMetric => policy.allows_user_command(&AppCommand::CycleStatusMetric),
            Action::SetCollapsibleHeadings(enabled) => {
                policy.allows_user_command(&AppCommand::SetCollapsibleHeadings(*enabled))
            }
            Action::SetFrontmatterDisplay(display) => {
                policy.allows_user_command(&AppCommand::SetFrontmatterDisplay(*display))
            }
            Action::SetFrontmatterView(view) => {
                policy.allows_user_command(&AppCommand::SetFrontmatterView(*view))
            }
            Action::SetSoftBreaksVisible(visible) => {
                policy.allows_user_command(&AppCommand::SetSoftBreaksVisible(*visible))
            }
            Action::SetHardBreakMarkersVisible(visible) => {
                policy.allows_user_command(&AppCommand::SetHardBreakMarkersVisible(*visible))
            }
            Action::OpenSettings => policy.allows_settings_dialog(),
            Action::OpenKeymap => policy.allows_keymap_dialog(),
            #[cfg(not(target_family = "wasm"))]
            Action::OpenKeymapFile => policy.allows_user_command(&AppCommand::OpenKeymapFile),
            Action::SetThemeSelection(selection) => {
                policy.allows_user_command(&AppCommand::SetThemeSelection(*selection))
            }
            Action::ApplyTheme { mode, name, .. } => {
                policy.allows_user_command(&AppCommand::AssignTheme {
                    mode: *mode,
                    name: name.clone(),
                })
            }
            #[cfg(not(target_family = "wasm"))]
            Action::OpenThemeDirectory => {
                policy.allows_user_command(&AppCommand::OpenThemeDirectory)
            }
            Action::Editor(command) => policy.allows_user_command_id(command.command_id()),
            Action::InsertTable { .. } => policy.allows_user_command_id("rich.table.insert"),
            Action::InsertCodeBlock(_) => policy.allows_user_command_id(InsertCodeBlock::ID),
            Action::SelectTab(index) => policy.allows_user_command(&AppCommand::SelectTab(*index)),
            Action::JumpToOffset(offset) => {
                policy.allows_user_command(&AppCommand::JumpToOffset(*offset))
            }
            #[cfg(not(target_family = "wasm"))]
            Action::OpenRecentFile(_) => {
                policy.book.is_none() && policy.allows_user_command_id("richmark.open_file_path")
            }
            #[cfg(not(target_family = "wasm"))]
            Action::OpenRecentDirectory(_) => {
                policy.book.is_none() && policy.allows_user_command_id("richmark.open_directory")
            }
        }
    }
}

/// Dispatches a confirmed leaf launcher action against `app`.
pub(super) fn execute_action(
    action: LauncherAction,
    app: &WeakEntity<RichmarkApp>,
    window: &mut Window,
    context: &mut App,
) {
    let Some(entity) = app.upgrade() else {
        return;
    };

    if !action.allowed(entity.read(context)) {
        return;
    }

    if let LauncherAction::MoveActiveFile(from) = action {
        let known_directories = entity
            .read(context)
            .open_directory()
            .map(|directory| directory.known_directories())
            .unwrap_or_default();
        open_move_entry_dialog(app.clone(), from, known_directories, window, context);
        return;
    }

    entity.update(context, |app, app_context| match action {
        LauncherAction::OpenSubcommand(_) | LauncherAction::MoveActiveFile(_) => {}
        LauncherAction::OpenFile => app.prompt_open_document(window, app_context),
        #[cfg(not(target_family = "wasm"))]
        LauncherAction::OpenDirectory => app.prompt_open_directory(window, app_context),
        LauncherAction::OpenSettings => app.open_settings(window, app_context),
        LauncherAction::OpenKeymap => app.open_keymap(window, app_context),
        LauncherAction::ShowSidebarPanel(panel) => {
            app.dispatch_user_command_in_window(
                AppCommand::SetSidebarPanel(panel),
                window,
                app_context,
            );
            if !app.sidebar_open() {
                app.dispatch_user_command_in_window(
                    AppCommand::SetSidebarOpen(true),
                    window,
                    app_context,
                );
            }
        }
        LauncherAction::ApplyTheme {
            mode,
            name,
            switch_selection,
        } => {
            app.dispatch_user_command_in_window(
                AppCommand::AssignTheme { mode, name },
                window,
                app_context,
            );
            if switch_selection {
                let selection = match mode {
                    ThemeMode::Light => ThemeSelection::Light,
                    ThemeMode::Dark => ThemeSelection::Dark,
                };
                app.dispatch_user_command_in_window(
                    AppCommand::SetThemeSelection(selection),
                    window,
                    app_context,
                );
            }
        }
        action => {
            let command = match action {
                LauncherAction::NewTab => AppCommand::NewTab,
                LauncherAction::SaveDocument => AppCommand::SaveDocument,
                LauncherAction::SaveDocumentAs => AppCommand::SaveDocumentAs,
                #[cfg(target_family = "wasm")]
                LauncherAction::ExportDocument => AppCommand::ExportDocument,
                LauncherAction::SetReadOnly(read_only) => AppCommand::SetReadOnly(read_only),
                LauncherAction::ReloadFromDisk(tab_id) => AppCommand::ReloadFromDisk(tab_id),
                LauncherAction::CloseTab(tab_id) => AppCommand::CloseTab(tab_id),
                LauncherAction::RefreshDirectory => AppCommand::RefreshDirectory,
                LauncherAction::CloseDirectory => AppCommand::CloseDirectory,
                LauncherAction::SetSourceRevealed(revealed) => {
                    AppCommand::SetSourceRevealed(revealed)
                }
                LauncherAction::SetSidebarOpen(open) => AppCommand::SetSidebarOpen(open),
                LauncherAction::SetFooterVisible(visible) => AppCommand::SetFooterVisible(visible),
                LauncherAction::SetAlwaysShowTabBar(visible) => {
                    AppCommand::SetAlwaysShowTabBar(visible)
                }
                #[cfg(target_os = "linux")]
                LauncherAction::SetWindowDecorations(mode) => {
                    AppCommand::SetWindowDecorations(mode)
                }
                LauncherAction::CycleStatusMetric => AppCommand::CycleStatusMetric,
                LauncherAction::SetCollapsibleHeadings(enabled) => {
                    AppCommand::SetCollapsibleHeadings(enabled)
                }
                LauncherAction::SetFrontmatterDisplay(display) => {
                    AppCommand::SetFrontmatterDisplay(display)
                }
                LauncherAction::SetFrontmatterView(card_view) => {
                    AppCommand::SetFrontmatterView(card_view)
                }
                LauncherAction::SetSoftBreaksVisible(visible) => {
                    AppCommand::SetSoftBreaksVisible(visible)
                }
                LauncherAction::SetHardBreakMarkersVisible(visible) => {
                    AppCommand::SetHardBreakMarkersVisible(visible)
                }
                #[cfg(not(target_family = "wasm"))]
                LauncherAction::OpenKeymapFile => AppCommand::OpenKeymapFile,
                LauncherAction::SetThemeSelection(selection) => {
                    AppCommand::SetThemeSelection(selection)
                }
                #[cfg(not(target_family = "wasm"))]
                LauncherAction::OpenThemeDirectory => AppCommand::OpenThemeDirectory,
                LauncherAction::Editor(command) => AppCommand::Editor(command),
                LauncherAction::InsertTable { rows, columns } => {
                    AppCommand::Editor(RichCommand::InsertTable {
                        rows,
                        columns,
                        with_header: true,
                    })
                }
                LauncherAction::InsertCodeBlock(language) => {
                    AppCommand::Editor(RichCommand::extension(InsertCodeBlock::new(language)))
                }
                LauncherAction::SelectTab(index) => AppCommand::SelectTab(index),
                LauncherAction::JumpToOffset(offset) => AppCommand::JumpToOffset(offset),
                #[cfg(not(target_family = "wasm"))]
                LauncherAction::OpenRecentFile(path) => AppCommand::OpenFilePath {
                    path,
                    preview: false,
                },
                #[cfg(not(target_family = "wasm"))]
                LauncherAction::OpenRecentDirectory(path) => {
                    AppCommand::OpenDirectory(StorageLocation::Native { path })
                }
                LauncherAction::OpenSubcommand(_)
                | LauncherAction::MoveActiveFile(_)
                | LauncherAction::OpenFile
                | LauncherAction::OpenSettings
                | LauncherAction::OpenKeymap
                | LauncherAction::ShowSidebarPanel(_)
                | LauncherAction::ApplyTheme { .. } => return,
                #[cfg(not(target_family = "wasm"))]
                LauncherAction::OpenDirectory => return,
            };
            app.dispatch_user_command_in_window(command, window, app_context);
        }
    });
}
