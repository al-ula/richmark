//! Typed command launcher subcommands, actions, and dispatch against [`RichmarkApp`].

use crate::RichmarkApp;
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
use gpui_rich::model::command::RichCommand;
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

        let setting = match self {
            Action::OpenSubcommand(SubcommandId::SwitchTheme)
            | Action::SetThemeSelection(_)
            | Action::ApplyTheme { .. } => EditableSetting::Theme,
            Action::SetSourceRevealed(_) => EditableSetting::SourceMode,
            Action::SetFooterVisible(_) => EditableSetting::Footer,
            Action::SetAlwaysShowTabBar(_) => EditableSetting::TabBar,
            Action::CycleStatusMetric => EditableSetting::StatusMetric,
            Action::SetCollapsibleHeadings(_) => EditableSetting::CollapsibleHeadings,
            Action::SetFrontmatterDisplay(_) => EditableSetting::FrontmatterDisplay,
            Action::SetFrontmatterView(_) => EditableSetting::FrontmatterView,
            Action::SetSoftBreaksVisible(_) => EditableSetting::SoftBreaks,
            Action::SetHardBreakMarkersVisible(_) => EditableSetting::HardBreakMarkers,
            Action::OpenSettings => return app.policy.ui.dialogs.settings,
            Action::OpenKeymap => {
                return app.policy.ui.dialogs.keymap
                    && app.policy.allows_setting(EditableSetting::Keymap);
            }
            Action::SetSidebarOpen(_) => return app.policy.ui.sidebar.is_available(),
            Action::ShowSidebarPanel(panel) => return app.policy.ui.sidebar.allows_panel(*panel),
            #[cfg(not(target_family = "wasm"))]
            Action::OpenKeymapFile => EditableSetting::Keymap,
            #[cfg(not(target_family = "wasm"))]
            Action::OpenThemeDirectory => EditableSetting::ThemeImport,
            Action::OpenFile => return app.policy.allows_local_open(),
            Action::NewTab => return app.policy.allows_command(&AppCommand::NewTab),
            Action::CloseDirectory => {
                return app.policy.allows_command(&AppCommand::CloseDirectory);
            }
            Action::SaveDocument => return app.policy.allows_command(&AppCommand::SaveDocument),
            Action::SaveDocumentAs => {
                return app.policy.allows_command(&AppCommand::SaveDocumentAs);
            }
            #[cfg(target_family = "wasm")]
            Action::ExportDocument => {
                return app.policy.allows_command(&AppCommand::ExportDocument);
            }
            Action::SetReadOnly(value) => {
                return app.policy.allows_command(&AppCommand::SetReadOnly(*value));
            }
            Action::MoveActiveFile(_) => {
                return app.policy.book.is_none_or(|actions| actions.move_entries);
            }
            #[cfg(not(target_family = "wasm"))]
            Action::OpenDirectory
            | Action::OpenRecentFile(_)
            | Action::OpenRecentDirectory(_)
            | Action::OpenSubcommand(SubcommandId::OpenRecent) => return app.policy.book.is_none(),
            _ => return true,
        };
        app.policy.allows_setting(setting)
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
        LauncherAction::NewTab => {
            app.dispatch_command_in_window(AppCommand::NewTab, window, app_context);
        }
        LauncherAction::OpenFile => {
            app.prompt_open_document(window, app_context);
        }
        #[cfg(not(target_family = "wasm"))]
        LauncherAction::OpenDirectory => {
            app.prompt_open_directory(window, app_context);
        }
        LauncherAction::SaveDocument => {
            app.dispatch_command_in_window(AppCommand::SaveDocument, window, app_context);
        }
        LauncherAction::SaveDocumentAs => {
            app.dispatch_command_in_window(AppCommand::SaveDocumentAs, window, app_context);
        }
        #[cfg(target_family = "wasm")]
        LauncherAction::ExportDocument => {
            app.dispatch_command_in_window(AppCommand::ExportDocument, window, app_context);
        }
        LauncherAction::SetReadOnly(read_only) => {
            app.dispatch_command_in_window(AppCommand::SetReadOnly(read_only), window, app_context);
        }
        LauncherAction::ReloadFromDisk(tab_id) => {
            app.dispatch_command_in_window(AppCommand::ReloadFromDisk(tab_id), window, app_context);
        }
        LauncherAction::CloseTab(tab_id) => {
            app.dispatch_command_in_window(AppCommand::CloseTab(tab_id), window, app_context);
        }
        LauncherAction::RefreshDirectory => {
            app.dispatch_command_in_window(AppCommand::RefreshDirectory, window, app_context);
        }
        LauncherAction::CloseDirectory => {
            app.dispatch_command_in_window(AppCommand::CloseDirectory, window, app_context);
        }
        LauncherAction::SetSourceRevealed(revealed) => {
            app.dispatch_command_in_window(
                AppCommand::SetSourceRevealed(revealed),
                window,
                app_context,
            );
        }
        LauncherAction::SetSidebarOpen(open) => {
            app.dispatch_command_in_window(AppCommand::SetSidebarOpen(open), window, app_context);
        }
        LauncherAction::ShowSidebarPanel(panel) => {
            app.dispatch_command_in_window(AppCommand::SetSidebarPanel(panel), window, app_context);
            if !app.sidebar_open() {
                app.dispatch_command_in_window(
                    AppCommand::SetSidebarOpen(true),
                    window,
                    app_context,
                );
            }
        }
        LauncherAction::SetFooterVisible(visible) => {
            app.dispatch_command_in_window(
                AppCommand::SetFooterVisible(visible),
                window,
                app_context,
            );
        }
        LauncherAction::SetAlwaysShowTabBar(visible) => {
            app.dispatch_command_in_window(
                AppCommand::SetAlwaysShowTabBar(visible),
                window,
                app_context,
            );
        }
        LauncherAction::CycleStatusMetric => {
            app.dispatch_command_in_window(AppCommand::CycleStatusMetric, window, app_context);
        }
        LauncherAction::SetCollapsibleHeadings(enabled) => {
            app.dispatch_command_in_window(
                AppCommand::SetCollapsibleHeadings(enabled),
                window,
                app_context,
            );
        }
        LauncherAction::SetFrontmatterDisplay(display) => {
            app.dispatch_command_in_window(
                AppCommand::SetFrontmatterDisplay(display),
                window,
                app_context,
            );
        }
        LauncherAction::SetFrontmatterView(card_view) => {
            app.dispatch_command_in_window(
                AppCommand::SetFrontmatterView(card_view),
                window,
                app_context,
            );
        }
        LauncherAction::SetSoftBreaksVisible(visible) => {
            app.dispatch_command_in_window(
                AppCommand::SetSoftBreaksVisible(visible),
                window,
                app_context,
            );
        }
        LauncherAction::SetHardBreakMarkersVisible(visible) => {
            app.dispatch_command_in_window(
                AppCommand::SetHardBreakMarkersVisible(visible),
                window,
                app_context,
            );
        }
        LauncherAction::OpenSettings => {
            app.open_settings(window, app_context);
        }
        LauncherAction::OpenKeymap => {
            app.open_keymap(window, app_context);
        }
        #[cfg(not(target_family = "wasm"))]
        LauncherAction::OpenKeymapFile => {
            app.dispatch_command_in_window(AppCommand::OpenKeymapFile, window, app_context);
        }
        LauncherAction::SetThemeSelection(selection) => {
            app.dispatch_command_in_window(
                AppCommand::SetThemeSelection(selection),
                window,
                app_context,
            );
        }
        LauncherAction::ApplyTheme {
            mode,
            name,
            switch_selection,
        } => {
            app.dispatch_command_in_window(
                AppCommand::AssignTheme { mode, name },
                window,
                app_context,
            );
            if switch_selection {
                let selection = match mode {
                    ThemeMode::Light => ThemeSelection::Light,
                    ThemeMode::Dark => ThemeSelection::Dark,
                };
                app.dispatch_command_in_window(
                    AppCommand::SetThemeSelection(selection),
                    window,
                    app_context,
                );
            }
        }
        #[cfg(not(target_family = "wasm"))]
        LauncherAction::OpenThemeDirectory => {
            app.dispatch_command_in_window(AppCommand::OpenThemeDirectory, window, app_context);
        }
        LauncherAction::Editor(command) => {
            app.dispatch_command_in_window(AppCommand::Editor(command), window, app_context);
        }
        LauncherAction::InsertTable { rows, columns } => {
            app.dispatch_command_in_window(
                AppCommand::Editor(RichCommand::InsertTable {
                    rows,
                    columns,
                    with_header: true,
                }),
                window,
                app_context,
            );
        }
        LauncherAction::InsertCodeBlock(language) => {
            app.dispatch_command_in_window(
                AppCommand::Editor(RichCommand::extension(InsertCodeBlock::new(language))),
                window,
                app_context,
            );
        }
        LauncherAction::SelectTab(index) => {
            app.dispatch_command_in_window(AppCommand::SelectTab(index), window, app_context);
        }
        LauncherAction::JumpToOffset(offset) => {
            app.dispatch_command_in_window(AppCommand::JumpToOffset(offset), window, app_context);
        }
        #[cfg(not(target_family = "wasm"))]
        LauncherAction::OpenRecentFile(path) => {
            app.dispatch_command_in_window(
                AppCommand::OpenFilePath {
                    path,
                    preview: false,
                },
                window,
                app_context,
            );
        }
        #[cfg(not(target_family = "wasm"))]
        LauncherAction::OpenRecentDirectory(path) => {
            app.dispatch_command_in_window(
                AppCommand::OpenDirectory(StorageLocation::Native { path }),
                window,
                app_context,
            );
        }
    });
}
