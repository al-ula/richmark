//! Root command catalog construction and hybrid multi-level query resolution.

use super::actions::{EDITOR_COMMANDS, LauncherAction, SubcommandId};
use super::subcommands::{
    build_subcommand_page, matches_all_tokens, resolve_inline_argument_entries,
    resolve_subcommand_children_for_root,
};
use crate::RichmarkApp;
#[cfg(target_family = "wasm")]
use crate::app::commands::ExportDocument;
use crate::app::commands::{
    ActiveDirectoryCapabilities, ActiveDirectoryLocation, ActiveExternalChangePending,
    ActiveLaunchBehavior, ActiveOutlineHeadings, ActiveTabIsBinary, ActiveTabIsReadOnly,
    CanNavigateBack, CanNavigateForward, CloseTab, LaunchBehavior, NewTab, OpenFile, OpenKeymap,
    OpenSettings, RefreshDirectory, Save, SaveAs,
};
#[cfg(not(target_family = "wasm"))]
use crate::app::commands::{
    LaunchTargetsOverrideSession, OpenFolder, RecentDirectories, RecentFiles,
};
use crate::storage::{DocumentLocation, StorageMultiplicity};
use gpui_kit::App;
use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::command::{CommandGroup, CommandItem};
use view::append_view_group;

mod view;

/// Active page inside the command launcher modal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum LauncherPage {
    #[default]
    Root,
    Subcommand(SubcommandId),
}

/// Rendered command groups paired 1-to-1 with executable actions by `(section, row)`.
pub(super) struct LauncherCatalog {
    pub groups: Vec<CommandGroup>,
    pub actions: Vec<Vec<LauncherAction>>,
}

struct RootItem {
    item: CommandItem,
    label: String,
    terms: Vec<String>,
    action: LauncherAction,
}

struct RootGroupBuilder {
    label: &'static str,
    items: Vec<RootItem>,
}

impl RootGroupBuilder {
    fn new(label: &'static str) -> Self {
        Self {
            label,
            items: Vec::new(),
        }
    }

    fn push(
        &mut self,
        label: impl Into<String>,
        item: CommandItem,
        terms: &[&str],
        action: LauncherAction,
    ) {
        self.items.push(RootItem {
            item,
            label: label.into(),
            terms: terms.iter().map(|term| (*term).to_string()).collect(),
            action,
        });
    }

    fn push_subcommand(
        &mut self,
        subcommand: SubcommandId,
        icon: IconName,
        disabled: bool,
        extra_terms: &[&str],
    ) {
        let label = format!("{}…", subcommand.title());
        let mut terms: Vec<String> = subcommand
            .parent_aliases()
            .iter()
            .map(|alias| (*alias).to_string())
            .collect();
        terms.extend(extra_terms.iter().map(|term| (*term).to_string()));
        self.items.push(RootItem {
            item: CommandItem::new()
                .label(label.clone())
                .icon(icon)
                .disabled(disabled),
            label,
            terms,
            action: LauncherAction::OpenSubcommand(subcommand),
        });
    }

    fn finish(self, app: &RichmarkApp, query: &str, catalog: &mut LauncherCatalog) {
        let mut group = CommandGroup::new().label(self.label);
        let mut actions = Vec::new();
        for entry in self.items {
            if entry.action.allowed(app) && matches_all_tokens(query, &entry.label, &entry.terms) {
                group = group.item(entry.item);
                actions.push(entry.action);
            }
        }
        if !actions.is_empty() {
            catalog.groups.push(group);
            catalog.actions.push(actions);
        }
    }
}

/// Builds the launcher catalog for `page` and the live search `query`.
pub(super) fn build_catalog(
    page: LauncherPage,
    app: &RichmarkApp,
    query: &str,
    context: &App,
) -> LauncherCatalog {
    match page {
        LauncherPage::Root => build_root_catalog(app, query, context),
        LauncherPage::Subcommand(subcommand) => {
            let (groups, actions) = build_subcommand_page(subcommand, app, query, context);
            LauncherCatalog { groups, actions }
        }
    }
}

fn build_root_catalog(app: &RichmarkApp, query: &str, context: &App) -> LauncherCatalog {
    let mut catalog = LauncherCatalog {
        groups: Vec::new(),
        actions: Vec::new(),
    };
    let trimmed = query.trim();

    if !trimmed.is_empty() {
        let inline_args = resolve_inline_argument_entries(app, trimmed, context);
        append_resolved_group("Quick Actions", inline_args, app, &mut catalog);
    }

    append_file_group(&mut catalog, app, trimmed, context);
    append_view_group(&mut catalog, app, trimmed, context);
    append_appearance_group(&mut catalog, app, trimmed, context);
    append_edit_format_group(&mut catalog, app, trimmed, context);
    append_navigation_group(&mut catalog, app, trimmed, context);

    if !trimmed.is_empty() {
        let children = resolve_subcommand_children_for_root(app, trimmed, context);
        append_resolved_group("Matching Subcommands", children, app, &mut catalog);
    }

    catalog
}

fn append_resolved_group(
    heading: &'static str,
    entries: Vec<(SubcommandId, super::subcommands::SubcommandEntry)>,
    app: &RichmarkApp,
    catalog: &mut LauncherCatalog,
) {
    if entries.is_empty() {
        return;
    }
    let mut group = CommandGroup::new().label(heading);
    let mut actions = Vec::with_capacity(entries.len());
    for (subcommand, entry) in entries {
        if entry.action.allowed(app) {
            group = group.item(entry.to_command_item(Some(subcommand.title())));
            actions.push(entry.action);
        }
    }
    if !actions.is_empty() {
        catalog.groups.push(group);
        catalog.actions.push(actions);
    }
}

fn append_file_group(catalog: &mut LauncherCatalog, app: &RichmarkApp, query: &str, context: &App) {
    let active_is_binary = app.query(ActiveTabIsBinary, context);
    let active_read_only = app.query(ActiveTabIsReadOnly, context);
    let external_change_pending = app.query(ActiveExternalChangePending, context);
    let active_tab_id = app.active_tab_id();
    let can_edit_document = active_tab_id.is_some() && !active_is_binary;
    let directory_location = app.query(ActiveDirectoryLocation, context);
    let directory_capabilities = app.query(ActiveDirectoryCapabilities, context);

    let mut group = RootGroupBuilder::new("File");

    group.push(
        "New Tab",
        CommandItem::new()
            .label("New Tab")
            .icon(IconName::FilePlus)
            .action(Box::new(NewTab)),
        &["file", "create", "document", "untitled"],
        LauncherAction::NewTab,
    );

    #[cfg(target_family = "wasm")]
    group.push(
        "Import File…",
        CommandItem::new()
            .label("Import File…")
            .icon(IconName::Upload)
            .action(Box::new(OpenFile)),
        &["open", "file", "upload", "import", "load"],
        LauncherAction::OpenFile,
    );

    #[cfg(not(target_family = "wasm"))]
    group.push(
        "Open File…",
        CommandItem::new()
            .label("Open File…")
            .icon(IconName::FolderOpen)
            .action(Box::new(OpenFile)),
        &["file", "load", "import"],
        LauncherAction::OpenFile,
    );

    #[cfg(not(target_family = "wasm"))]
    group.push(
        "Open Folder…",
        CommandItem::new()
            .label("Open Folder…")
            .icon(IconName::FolderOpen)
            .action(Box::new(OpenFolder)),
        &["directory", "workspace", "project"],
        LauncherAction::OpenDirectory,
    );

    group.push(
        "Save",
        CommandItem::new()
            .label("Save")
            .icon(IconName::Save)
            .action(Box::new(Save))
            .disabled(!can_edit_document),
        &["file", "write", "store"],
        LauncherAction::SaveDocument,
    );

    group.push(
        "Save As…",
        CommandItem::new()
            .label("Save As…")
            .icon(IconName::Save)
            .action(Box::new(SaveAs))
            .disabled(!can_edit_document),
        &["file", "copy", "rename"],
        LauncherAction::SaveDocumentAs,
    );

    #[cfg(target_family = "wasm")]
    group.push(
        "Download Markdown…",
        CommandItem::new()
            .label("Download Markdown…")
            .icon(IconName::Download)
            .action(Box::new(ExportDocument))
            .disabled(!can_edit_document),
        &["file", "export", "download", "markdown"],
        LauncherAction::ExportDocument,
    );

    group.push(
        "Toggle Read-Only",
        CommandItem::new()
            .label("Toggle Read-Only")
            .icon(IconName::Lock)
            .checked(active_read_only)
            .disabled(!can_edit_document),
        &["lock", "unlock", "edit", "protect"],
        LauncherAction::SetReadOnly(!active_read_only),
    );

    if external_change_pending && let Some(tab_id) = active_tab_id {
        #[cfg(target_family = "wasm")]
        let reload_label = "Reload from Storage";
        #[cfg(not(target_family = "wasm"))]
        let reload_label = "Reload from Disk";
        group.push(
            reload_label,
            CommandItem::new()
                .label(reload_label)
                .icon(IconName::RefreshCw),
            &["refresh", "revert", "external", "disk", "storage"],
            LauncherAction::ReloadFromDisk(tab_id),
        );
    }

    if let Some(directory_root) = &directory_location
        && let Some(active_tab) = app.active_tab()
        && let Some(DocumentLocation::Entry { storage, path }) = active_tab.location()
        && storage == directory_root
    {
        group.push(
            "Move Active File…",
            CommandItem::new()
                .label("Move Active File…")
                .icon(IconName::Folder),
            &["move", "folder", "directory", "relocate", "file"],
            LauncherAction::MoveActiveFile(path.clone()),
        );
    }

    if directory_location.is_some() {
        group.push(
            "Refresh Folder",
            CommandItem::new()
                .label("Refresh Folder")
                .icon(IconName::RefreshCw)
                .action(Box::new(RefreshDirectory)),
            &["directory", "files", "reload", "sync", "storage"],
            LauncherAction::RefreshDirectory,
        );
    }

    if let Some(tab_id) = active_tab_id {
        group.push(
            "Close Tab",
            CommandItem::new()
                .label("Close Tab")
                .icon(IconName::X)
                .action(Box::new(CloseTab)),
            &["file", "document"],
            LauncherAction::CloseTab(tab_id),
        );
    }

    if directory_capabilities
        .is_some_and(|capabilities| capabilities.multiplicity != StorageMultiplicity::Singular)
    {
        group.push(
            "Close Folder",
            CommandItem::new()
                .label("Close Folder")
                .icon(IconName::Folder),
            &["directory", "workspace"],
            LauncherAction::CloseDirectory,
        );
    }

    #[cfg(target_family = "wasm")]
    group.push(
        "Clear Browser Storage…",
        CommandItem::new()
            .label("Clear Browser Storage…")
            .icon(IconName::Trash),
        &[
            "storage",
            "clear",
            "reset",
            "delete",
            "wipe",
            "localstorage",
        ],
        LauncherAction::ClearWebStorage,
    );

    group.finish(app, query, catalog);
}

fn append_appearance_group(
    catalog: &mut LauncherCatalog,
    app: &RichmarkApp,
    query: &str,
    context: &App,
) {
    let launch_behavior = app.query(ActiveLaunchBehavior, context);
    #[cfg(not(target_family = "wasm"))]
    let launch_targets_override = app.query(LaunchTargetsOverrideSession, context);
    let mut group = RootGroupBuilder::new("Appearance");

    group.push_subcommand(SubcommandId::SwitchTheme, IconName::Palette, false, &[]);

    group.push(
        "Open Settings…",
        CommandItem::new()
            .label("Open Settings…")
            .icon(IconName::Settings)
            .action(Box::new(OpenSettings)),
        &["preferences", "config", "theme", "options"],
        LauncherAction::OpenSettings,
    );

    group.push(
        "Reset Settings to Default",
        CommandItem::new()
            .label("Reset Settings to Default")
            .icon(IconName::Undo2),
        &["preferences", "config", "options", "restore", "defaults"],
        LauncherAction::ResetSettings,
    );

    group.push(
        "Open Keymap…",
        CommandItem::new()
            .label("Open Keymap…")
            .icon(IconName::Settings)
            .action(Box::new(OpenKeymap)),
        &[
            "keyboard",
            "shortcuts",
            "keybindings",
            "bindings",
            "keys",
            "hotkey",
        ],
        LauncherAction::OpenKeymap,
    );

    group.push(
        "Reset Keymap to Default",
        CommandItem::new()
            .label("Reset Keymap to Default")
            .icon(IconName::Undo2),
        &[
            "keyboard",
            "shortcuts",
            "keybindings",
            "restore",
            "defaults",
        ],
        LauncherAction::ResetKeymap,
    );

    #[cfg(not(target_family = "wasm"))]
    group.push(
        "Open Keymap File",
        CommandItem::new()
            .label("Open Keymap File")
            .icon(IconName::File),
        &["keymap.json", "keyboard", "shortcuts", "json", "config"],
        LauncherAction::OpenKeymapFile,
    );

    #[cfg(not(target_family = "wasm"))]
    group.push(
        "Open Themes Folder",
        CommandItem::new()
            .label("Open Themes Folder")
            .icon(IconName::FolderOpen),
        &["custom", "json", "directory", "appearance", "theme"],
        LauncherAction::OpenThemeDirectory,
    );

    for (behavior, label, extra_term) in [
        (
            LaunchBehavior::RestoreSession,
            "On Launch: Restore Session",
            "restore",
        ),
        (
            LaunchBehavior::NewDocument,
            "On Launch: New Document",
            "blank",
        ),
        (
            LaunchBehavior::EmptyWindow,
            "On Launch: Empty Window",
            "empty",
        ),
    ] {
        group.push(
            label,
            CommandItem::new()
                .label(label)
                .icon(IconName::Settings)
                .checked(launch_behavior == behavior),
            &["startup", "launch", "session", extra_term],
            LauncherAction::SetLaunchBehavior(behavior),
        );
    }

    #[cfg(not(target_family = "wasm"))]
    group.push(
        "Toggle Replace Session on File or Folder Launch",
        CommandItem::new()
            .label("Toggle Replace Session on File or Folder Launch")
            .icon(IconName::Check)
            .checked(launch_targets_override),
        &["startup", "launch", "session", "cli", "override", "replace"],
        LauncherAction::SetLaunchTargetsOverrideSession(!launch_targets_override),
    );

    group.finish(app, query, catalog);
}

fn append_edit_format_group(
    catalog: &mut LauncherCatalog,
    app: &RichmarkApp,
    query: &str,
    context: &App,
) {
    let active_is_binary = app.query(ActiveTabIsBinary, context);
    let active_read_only = app.query(ActiveTabIsReadOnly, context);
    let edit_disabled = active_is_binary || active_read_only;

    let mut group = RootGroupBuilder::new("Edit & Format");
    group.push_subcommand(
        SubcommandId::InsertTable,
        IconName::Plus,
        edit_disabled,
        &["rows", "columns"],
    );
    group.push_subcommand(
        SubcommandId::InsertCodeBlock,
        IconName::Code,
        edit_disabled,
        &["language", "syntax", "pre"],
    );

    for entry in EDITOR_COMMANDS {
        let disabled = if entry.requires_writable {
            edit_disabled
        } else {
            active_is_binary
        };
        let mut item = CommandItem::new()
            .label(entry.label)
            .action((entry.binding)())
            .disabled(disabled);
        if let Some(icon) = entry.icon {
            item = item.icon(icon);
        }
        group.push(
            entry.label,
            item,
            entry.keywords,
            LauncherAction::Editor((entry.command)()),
        );
    }
    group.finish(app, query, catalog);
}

fn append_navigation_group(
    catalog: &mut LauncherCatalog,
    app: &RichmarkApp,
    query: &str,
    context: &App,
) {
    let can_go_back = app.query(CanNavigateBack, context);
    let can_go_forward = app.query(CanNavigateForward, context);
    let mut group = RootGroupBuilder::new("Navigation");

    group.push(
        "Navigate Back",
        CommandItem::new()
            .label("Navigate Back")
            .icon(IconName::ChevronLeft)
            .disabled(!can_go_back),
        &["back", "history", "previous", "link", "jump"],
        LauncherAction::NavigateBack,
    );

    group.push(
        "Navigate Forward",
        CommandItem::new()
            .label("Navigate Forward")
            .icon(IconName::ChevronRight)
            .disabled(!can_go_forward),
        &["forward", "history", "next", "link", "jump"],
        LauncherAction::NavigateForward,
    );

    if app.tabs().len() > 1 {
        group.push_subcommand(
            SubcommandId::SwitchTab,
            IconName::File,
            false,
            &["document"],
        );
    }

    if !app.query(ActiveOutlineHeadings, context).is_empty() {
        group.push_subcommand(
            SubcommandId::GoToHeading,
            IconName::Hash,
            false,
            &["section"],
        );
    }

    #[cfg(not(target_family = "wasm"))]
    if !app.query(RecentFiles, context).is_empty()
        || !app.query(RecentDirectories, context).is_empty()
    {
        group.push_subcommand(
            SubcommandId::OpenRecent,
            IconName::FolderOpen,
            false,
            &["file", "folder"],
        );
    }

    group.finish(app, query, catalog);
}
