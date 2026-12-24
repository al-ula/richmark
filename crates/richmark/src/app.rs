//! Root application view combining window chrome, multi-tab management, and source-preserving editors.
//!
//! App chrome uses the active gpui-kit theme; each tab's editor uses its gpui-rich projection.

mod book_links;
mod close;
pub mod commands;
mod configuration;
pub(crate) mod directory;
pub(crate) mod files;
pub mod keymap;
#[cfg(not(target_family = "wasm"))]
mod launch;
pub mod persistence;
pub mod presentation;
pub mod rpc;
pub(crate) mod syntax_theme;
pub(crate) mod theme_settings;
mod window;

use self::commands::{
    AppCommand, AppQuery, LaunchBehavior, SidebarPanel, SourceRevealed, WindowDecorationsMode,
};
#[cfg(not(target_family = "wasm"))]
use self::files::spawn_file_watch_task;
#[cfg(not(target_family = "wasm"))]
use self::theme_settings::{ThemeDirectoryWatcher, spawn_theme_watch_task};
use crate::book::{BookIndexHandle, NavigationHistory};
use crate::directory_tree::OpenDirectory;
use crate::document_tab::{
    DocumentStats, DocumentTab, OutlineHeading, StatusMetric, next_active_index_after_close,
};
#[cfg(not(target_family = "wasm"))]
use crate::file_watcher::FileWatcher;
#[cfg(not(target_family = "wasm"))]
use crate::ipc::IpcServerGuard;
use crate::storage::{ActiveDirectoryHandle, StorageRegistry, StorageUsage};
use gpui_kit::Task;
use gpui_kit::base::Theme as BaseTheme;
use gpui_kit::{
    AnyWindowHandle, App, Context, FocusHandle, ScrollHandle, SharedString, Subscription,
    UniformListScrollHandle, Window,
};
use gpui_rich::gpui::view::RichDocumentView;
use gpui_rich::model::command::{CommandOutcome, CommandSource};
#[cfg(not(target_family = "wasm"))]
use std::path::PathBuf;

/// Main Richmark window view containing the title bar, auto-hiding tab strip, sidebar,
/// active Markdown editor, and footer status bar.
pub struct RichmarkApp {
    pub(crate) window: AnyWindowHandle,
    focus_handle: FocusHandle,
    pub(crate) tabs: Vec<DocumentTab>,
    pub(crate) active_tab_index: usize,
    next_tab_id: u64,
    next_untitled_number: usize,
    tab_scroll_handle: ScrollHandle,
    pub(crate) outline_scroll_handle: UniformListScrollHandle,
    pub(crate) files_scroll_handle: UniformListScrollHandle,
    sidebar_open: bool,
    sidebar_panel: SidebarPanel,
    pub(crate) storage_registry: StorageRegistry,
    pub(crate) policy: crate::options::SessionPolicy,
    pub(crate) active_directory: ActiveDirectoryHandle,
    pub(crate) open_directory: Option<OpenDirectory>,
    pub(crate) directory_edit: Option<directory::DirectoryEditState>,
    pub(crate) storage_usage: Option<StorageUsage>,
    pub(crate) directory_mount_generation: u64,
    pub(crate) book_index: BookIndexHandle,
    pub(crate) navigation_history: NavigationHistory,
    footer_visible: bool,
    always_show_tab_bar: bool,
    window_decorations: WindowDecorationsMode,
    #[cfg(target_os = "linux")]
    pub(super) last_requested_decorations: WindowDecorationsMode,
    pub(super) last_window_title: SharedString,
    soft_breaks_visible: bool,
    hard_break_markers_visible: bool,
    collapsible_headings: bool,
    frontmatter_display: crate::frontmatter::FrontmatterDisplayMode,
    frontmatter_view: crate::frontmatter::FrontmatterCardView,
    status_metric: StatusMetric,
    launch_behavior: LaunchBehavior,
    launch_targets_override_session: bool,
    presentation: presentation::PresentationSettings,
    pub(super) persistence_enabled: bool,
    #[cfg(not(target_family = "wasm"))]
    pub(super) session_lock: Option<persistence::SessionLock>,
    pub(super) state_save_generation: u64,
    pending_close: Option<close::PendingCloseSequence>,
    allow_window_close: bool,
    #[cfg(not(target_family = "wasm"))]
    pub(super) last_window_state: Option<persistence::WindowState>,
    #[cfg(not(target_family = "wasm"))]
    pub(super) recent_files: Vec<PathBuf>,
    #[cfg(not(target_family = "wasm"))]
    pub(super) recent_directories: Vec<PathBuf>,
    #[cfg(not(target_family = "wasm"))]
    pub(crate) file_watcher: Option<FileWatcher>,
    #[cfg(not(target_family = "wasm"))]
    _file_watch_task: Option<Task<()>>,
    pub(crate) _directory_watch_task: Option<Task<()>>,
    #[cfg(not(target_family = "wasm"))]
    theme_directory_watcher: Option<ThemeDirectoryWatcher>,
    #[cfg(not(target_family = "wasm"))]
    _theme_watch_task: Option<Task<()>>,
    #[cfg(not(target_family = "wasm"))]
    _ipc_server: Option<IpcServerGuard>,
    #[cfg(not(target_family = "wasm"))]
    _ipc_task: Option<Task<()>>,
    #[cfg(not(target_family = "wasm"))]
    pub(super) _window_bounds_subscription: Option<Subscription>,
    #[cfg(not(target_family = "wasm"))]
    pub(super) _app_quit_subscription: Option<Subscription>,
    _theme_subscription: Subscription,
    _appearance_subscription: Subscription,
}

impl RichmarkApp {
    /// Creates a new [`RichmarkApp`] initialized from persisted settings and session state.
    pub fn new(window: &mut Window, context: &mut Context<Self>) -> Self {
        let settings = persistence::load_settings();
        let state = persistence::load_state();
        theme_settings::load_persisted_themes_and_settings(&settings, context);
        Self::new_persisted(settings, state, window, context)
    }

    /// Creates a new [`RichmarkApp`] using preloaded `settings` and `state` with persistence active.
    pub fn new_persisted(
        settings: persistence::AppSettings,
        state: persistence::AppState,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> Self {
        Self::new_persisted_with_policy(settings, state, Default::default(), window, context)
    }

    fn new_persisted_with_policy(
        settings: persistence::AppSettings,
        state: persistence::AppState,
        policy: crate::options::SessionPolicy,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> Self {
        let mut app = Self::new_at_launch(settings.launch_behavior, window, context);
        app.policy = policy;
        #[cfg(not(target_family = "wasm"))]
        let session_lock = persistence::try_acquire_session_lock();
        #[cfg(not(target_family = "wasm"))]
        let restore_plan = persistence::resolve_native_restore_plan(
            settings.launch_behavior,
            settings.launch_targets_override_session,
            false,
            false,
        );
        app.initialize_persistence(
            settings,
            state,
            #[cfg(not(target_family = "wasm"))]
            restore_plan,
            #[cfg(not(target_family = "wasm"))]
            session_lock,
            window,
            context,
        );
        app.sync_disabled_commands_to_tabs(context);
        app
    }

    /// Creates a new [`RichmarkApp`] initialized with a single tab containing exact UTF-8 `source`.
    pub fn from_source(
        source: impl Into<String>,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> Self {
        Self::with_initial_source(Some(source.into()), window, context)
    }

    fn new_at_launch(
        behavior: LaunchBehavior,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> Self {
        let source = (behavior != LaunchBehavior::EmptyWindow).then(String::new);
        Self::with_initial_source(source, window, context)
    }

    fn with_initial_source(
        source: Option<String>,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> Self {
        theme_settings::follow_appearance(window.appearance(), context);
        let appearance_subscription =
            context.observe_window_appearance(window, |_, window, context| {
                theme_settings::follow_appearance(window.appearance(), context);
                context.notify();
            });

        #[cfg(not(target_family = "wasm"))]
        {
            let weak_for_close = context.entity().downgrade();
            window.on_window_should_close(context, move |window, application| {
                let Some(app_entity) = weak_for_close.upgrade() else {
                    return true;
                };
                app_entity.update(application, |app, context| {
                    app.handle_window_should_close(window, context)
                })
            });
        }

        let storage_registry = StorageRegistry::new();
        let active_directory = ActiveDirectoryHandle::new();
        let book_index = BookIndexHandle::new();
        let theme_subscription = context.observe_global::<BaseTheme>(|this, context| {
            for tab in &this.tabs {
                if let Some(view) = tab.document_view() {
                    view.update(context, |_view, view_context| {
                        view_context.notify();
                    });
                }
            }
            context.notify();
        });

        #[cfg(not(target_family = "wasm"))]
        let (file_watcher, file_watch_task) = match FileWatcher::new() {
            Ok((watcher, receiver)) => {
                let task = spawn_file_watch_task(receiver, context);
                (Some(watcher), Some(task))
            }
            Err(error) => {
                eprintln!("richmark: failed to start file watcher: {error}");
                (None, None)
            }
        };

        #[cfg(not(target_family = "wasm"))]
        let (theme_directory_watcher, theme_watch_task) = match persistence::themes_dir() {
            Some(themes_directory) => match ThemeDirectoryWatcher::new(themes_directory) {
                Ok((watcher, receiver)) => {
                    let task = spawn_theme_watch_task(receiver, window.window_handle(), context);
                    (Some(watcher), Some(task))
                }
                Err(error) => {
                    eprintln!("richmark: failed to start theme directory watcher: {error}");
                    (None, None)
                }
            },
            None => (None, None),
        };

        let mut app = Self {
            window: window.window_handle(),
            focus_handle: context.focus_handle(),
            tabs: Vec::new(),
            active_tab_index: 0,
            next_tab_id: 1,
            next_untitled_number: 2,
            tab_scroll_handle: ScrollHandle::new(),
            outline_scroll_handle: UniformListScrollHandle::new(),
            files_scroll_handle: UniformListScrollHandle::new(),
            sidebar_open: false,
            sidebar_panel: SidebarPanel::default(),
            storage_registry,
            policy: Default::default(),
            active_directory,
            open_directory: None,
            directory_edit: None,
            storage_usage: None,
            directory_mount_generation: 0,
            book_index,
            navigation_history: NavigationHistory::default(),
            footer_visible: true,
            always_show_tab_bar: false,
            window_decorations: WindowDecorationsMode::default(),
            #[cfg(target_os = "linux")]
            last_requested_decorations: WindowDecorationsMode::default(),
            last_window_title: SharedString::default(),
            soft_breaks_visible: false,
            hard_break_markers_visible: false,
            collapsible_headings: true,
            frontmatter_display: crate::frontmatter::FrontmatterDisplayMode::default(),
            frontmatter_view: crate::frontmatter::FrontmatterCardView::default(),
            status_metric: StatusMetric::default(),
            launch_behavior: LaunchBehavior::default(),
            launch_targets_override_session: true,
            presentation: presentation::PresentationSettings::default(),
            persistence_enabled: false,
            #[cfg(not(target_family = "wasm"))]
            session_lock: None,
            state_save_generation: 0,
            pending_close: None,
            allow_window_close: false,
            #[cfg(not(target_family = "wasm"))]
            last_window_state: None,
            #[cfg(not(target_family = "wasm"))]
            recent_files: Vec::new(),
            #[cfg(not(target_family = "wasm"))]
            recent_directories: Vec::new(),
            #[cfg(not(target_family = "wasm"))]
            file_watcher,
            #[cfg(not(target_family = "wasm"))]
            _file_watch_task: file_watch_task,
            _directory_watch_task: None,
            #[cfg(not(target_family = "wasm"))]
            theme_directory_watcher,
            #[cfg(not(target_family = "wasm"))]
            _theme_watch_task: theme_watch_task,
            #[cfg(not(target_family = "wasm"))]
            _ipc_server: None,
            #[cfg(not(target_family = "wasm"))]
            _ipc_task: None,
            #[cfg(not(target_family = "wasm"))]
            _window_bounds_subscription: None,
            #[cfg(not(target_family = "wasm"))]
            _app_quit_subscription: None,
            _theme_subscription: theme_subscription,
            _appearance_subscription: appearance_subscription,
        };
        if let Some(source) = source {
            let mut tab = DocumentTab::new_untitled(
                app.allocate_tab_id(),
                "Untitled",
                source,
                false,
                app.book_index.clone(),
                app.active_directory.clone(),
                context,
            );
            tab.set_link_activated_handler(context, |app, href, context| {
                app.handle_editor_link_activated(href, context);
            });
            app.tabs.push(tab);
        }
        app.focus_active_editor(window, context);
        app
    }

    /// Attaches a per-process IPC server guard and foreground dispatch task to this window.
    #[cfg(not(target_family = "wasm"))]
    pub fn attach_ipc_server(&mut self, guard: IpcServerGuard, task: Task<()>) {
        self._ipc_server = Some(guard);
        self._ipc_task = Some(task);
    }

    /// Executes a programmatic host app action, preserving the editor's outcome for delegated commands.
    ///
    /// Programmatic dispatch enforces workspace, chrome, and editable-setting policy while bypassing
    /// user-only `disabled_commands`.
    pub fn dispatch_command(
        &mut self,
        command: AppCommand,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        self.dispatch_command_with_source(command, CommandSource::Programmatic, context)
    }

    /// Executes a user-initiated app action, enforcing `disabled_commands` in addition to session policy.
    pub fn dispatch_user_command(
        &mut self,
        command: AppCommand,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        self.dispatch_command_with_source(command, CommandSource::User, context)
    }

    fn dispatch_command_with_source(
        &mut self,
        command: AppCommand,
        source: CommandSource,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let allowed = match source {
            CommandSource::User => self.policy.allows_user_command(&command),
            CommandSource::Programmatic => self.policy.allows_command(&command),
        };
        if !allowed {
            return CommandOutcome::RejectedByPolicy;
        }
        let persist_settings = matches!(
            command,
            AppCommand::AssignTheme { .. }
                | AppCommand::SetThemeSelection(_)
                | AppCommand::SetFooterVisible(_)
                | AppCommand::SetAlwaysShowTabBar(_)
                | AppCommand::SetWindowDecorations(_)
                | AppCommand::SetSoftBreaksVisible(_)
                | AppCommand::SetHardBreakMarkersVisible(_)
                | AppCommand::SetCollapsibleHeadings(_)
                | AppCommand::SetFrontmatterDisplay(_)
                | AppCommand::SetFrontmatterView(_)
                | AppCommand::SetLaunchBehavior(_)
                | AppCommand::SetLaunchTargetsOverrideSession(_)
                | AppCommand::SetStatusMetric(_)
                | AppCommand::CycleStatusMetric
                | AppCommand::SetLayoutMode(_)
                | AppCommand::SetPageSize(_)
                | AppCommand::SetMargins(_)
                | AppCommand::SetLineSpacing(_)
                | AppCommand::SetParagraphSpacing(_)
                | AppCommand::SetParagraphAlign(_)
                | AppCommand::SetParagraphFontSize(_)
                | AppCommand::SetHeadingFontSize { .. }
                | AppCommand::SetEditorFontFamily(_)
                | AppCommand::SetUiFontFamily(_)
                | AppCommand::SetUiFontSize(_)
                | AppCommand::ResetSettings
        );
        let persist_keymap = matches!(
            command,
            AppCommand::SetKeybinding { .. }
                | AppCommand::ResetKeybinding(_)
                | AppCommand::ResetKeymap
        );
        let persist_state = matches!(
            command,
            AppCommand::SetSourceRevealed(_)
                | AppCommand::SetReadOnly(_)
                | AppCommand::NewTab
                | AppCommand::OpenDocument { .. }
                | AppCommand::OpenBinaryNotice { .. }
                | AppCommand::SaveDocument
                | AppCommand::ReloadFromDisk(_)
                | AppCommand::SelectTab(_)
                | AppCommand::CloseTab(_)
                | AppCommand::ForceCloseTab(_)
                | AppCommand::PromotePreviewTab(_)
                | AppCommand::SetSidebarOpen(_)
                | AppCommand::SetSidebarPanel(_)
                | AppCommand::OpenDirectory(_)
                | AppCommand::CloseDirectory
                | AppCommand::ToggleDirectoryEntry(_)
                | AppCommand::OpenEntry { .. }
        ) || {
            #[cfg(not(target_family = "wasm"))]
            {
                matches!(command, AppCommand::OpenFilePath { .. })
            }
            #[cfg(target_family = "wasm")]
            {
                false
            }
        };
        let is_editor_command = matches!(command, AppCommand::Editor(_));

        let outcome = self.execute_command(command, source, context);
        if outcome == CommandOutcome::Executed {
            if persist_settings {
                self.persist_settings_now(context);
            }
            if persist_keymap && self.persistence_enabled {
                persistence::save_keymap_async(keymap::current_config(context));
            }
            if persist_state {
                self.persist_state_now(context);
            } else if is_editor_command {
                self.schedule_state_save(context);
            }
        }
        outcome
    }

    fn execute_command(
        &mut self,
        command: AppCommand,
        source: CommandSource,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        match command {
            AppCommand::ImportThemeJson(json) => {
                let outcome = theme_settings::import(&json, self.persistence_enabled, context);
                if outcome == CommandOutcome::Executed {
                    context.notify();
                }
                outcome
            }
            #[cfg(not(target_family = "wasm"))]
            AppCommand::OpenThemeDirectory => match persistence::ensure_themes_dir() {
                Ok(path) => {
                    self.sync_theme_directory_watcher();
                    if theme_settings::reload_directory_themes(context) {
                        context.notify();
                    }
                    context.open_with_system(&path);
                    CommandOutcome::Executed
                }
                Err(error) => {
                    eprintln!("richmark: failed to prepare themes directory: {error}");
                    CommandOutcome::RejectedByPolicy
                }
            },
            AppCommand::AssignTheme { mode, name } => {
                let outcome = theme_settings::assign(mode, &name, context);
                if outcome == CommandOutcome::Executed {
                    context.notify();
                }
                outcome
            }
            AppCommand::SetThemeSelection(selection) => {
                let outcome = theme_settings::set_selection(selection, context);
                if outcome == CommandOutcome::Executed {
                    context.notify();
                }
                outcome
            }
            AppCommand::ResetSettings => {
                let defaults = persistence::AppSettings::default();
                let mut changed =
                    theme_settings::reset_to_defaults(context) == CommandOutcome::Executed;

                if self.footer_visible != defaults.footer_visible {
                    self.footer_visible = defaults.footer_visible;
                    changed = true;
                }
                if self.always_show_tab_bar != defaults.always_show_tab_bar {
                    self.always_show_tab_bar = defaults.always_show_tab_bar;
                    changed = true;
                }
                if self.window_decorations != defaults.window_decorations {
                    self.window_decorations = defaults.window_decorations;
                    changed = true;
                }
                if self.soft_breaks_visible != defaults.soft_breaks_visible {
                    self.soft_breaks_visible = defaults.soft_breaks_visible;
                    for tab in &self.tabs {
                        tab.set_soft_breaks_visible(defaults.soft_breaks_visible, context);
                    }
                    changed = true;
                }
                if self.hard_break_markers_visible != defaults.hard_break_markers_visible {
                    self.hard_break_markers_visible = defaults.hard_break_markers_visible;
                    for tab in &self.tabs {
                        tab.set_hard_break_markers_visible(
                            defaults.hard_break_markers_visible,
                            context,
                        );
                    }
                    changed = true;
                }
                if self.collapsible_headings != defaults.collapsible_headings {
                    self.collapsible_headings = defaults.collapsible_headings;
                    for tab in &mut self.tabs {
                        tab.set_collapsible_headings(defaults.collapsible_headings, context);
                    }
                    changed = true;
                }
                if self.frontmatter_display != defaults.frontmatter_display {
                    self.frontmatter_display = defaults.frontmatter_display;
                    for tab in &self.tabs {
                        tab.set_frontmatter_display(defaults.frontmatter_display, context);
                    }
                    changed = true;
                }
                if self.frontmatter_view != defaults.frontmatter_view {
                    self.frontmatter_view = defaults.frontmatter_view;
                    for tab in &self.tabs {
                        tab.set_frontmatter_view(defaults.frontmatter_view, context);
                    }
                    changed = true;
                }
                if self.status_metric != defaults.status_metric {
                    self.status_metric = defaults.status_metric;
                    changed = true;
                }
                if self.launch_behavior != defaults.launch_behavior {
                    self.launch_behavior = defaults.launch_behavior;
                    changed = true;
                }
                if self.launch_targets_override_session != defaults.launch_targets_override_session
                {
                    self.launch_targets_override_session = defaults.launch_targets_override_session;
                    changed = true;
                }
                if self.presentation != defaults.presentation {
                    self.presentation = defaults.presentation;
                    theme_settings::set_ui_font_overrides(
                        self.presentation.ui_font_family.clone(),
                        self.presentation.ui_font_size_px,
                        context,
                    );
                    for tab in &self.tabs {
                        tab.apply_presentation(&self.presentation, context);
                    }
                    changed = true;
                }

                if changed {
                    context.notify();
                    CommandOutcome::Executed
                } else {
                    CommandOutcome::NoOp
                }
            }
            AppCommand::SetKeybinding { action_id, keys } => {
                let outcome = keymap::set_action_bindings(&action_id, keys, context);
                if outcome == CommandOutcome::Executed {
                    context.notify();
                }
                outcome
            }
            AppCommand::ResetKeybinding(action_id) => {
                let outcome = keymap::reset_action_binding(&action_id, context);
                if outcome == CommandOutcome::Executed {
                    context.notify();
                }
                outcome
            }
            AppCommand::ResetKeymap => {
                let outcome = keymap::reset_all_bindings(context);
                if outcome == CommandOutcome::Executed {
                    context.notify();
                }
                outcome
            }
            #[cfg(not(target_family = "wasm"))]
            AppCommand::OpenKeymapFile => {
                let config = keymap::current_config(context);
                match persistence::ensure_keymap_file(&config) {
                    Ok(path) => {
                        context.open_with_system(&path);
                        CommandOutcome::Executed
                    }
                    Err(error) => {
                        eprintln!("richmark: failed to prepare keymap file: {error}");
                        CommandOutcome::RejectedByPolicy
                    }
                }
            }
            AppCommand::SetSourceRevealed(revealed) => match self.query(SourceRevealed, context) {
                None => CommandOutcome::Unsupported,
                Some(current) if current == revealed => CommandOutcome::NoOp,
                Some(_) => {
                    let Some(tab) = self.tabs.get(self.active_tab_index) else {
                        return CommandOutcome::Unsupported;
                    };
                    tab.set_source_revealed(revealed, &self.presentation, context);
                    context.notify();
                    CommandOutcome::Executed
                }
            },
            AppCommand::SetReadOnly(read_only) => {
                let Some(tab) = self.tabs.get_mut(self.active_tab_index) else {
                    return CommandOutcome::Unsupported;
                };
                if tab.is_binary() {
                    return CommandOutcome::Unsupported;
                }
                if tab.set_read_only(read_only, context) {
                    context.notify();
                    CommandOutcome::Executed
                } else {
                    CommandOutcome::NoOp
                }
            }
            AppCommand::NewTab => {
                let title = if self.tabs.is_empty() {
                    "Untitled".to_owned()
                } else {
                    let title = format!("Untitled {}", self.next_untitled_number);
                    self.next_untitled_number += 1;
                    title
                };
                let tab = self.new_untitled_tab(title, context);
                self.tabs.push(tab);
                self.active_tab_index = self.tabs.len() - 1;
                context.notify();
                CommandOutcome::Executed
            }
            AppCommand::OpenDocument {
                title,
                source,
                path,
            } => {
                let normalized_title = if title.trim().is_empty() {
                    let fallback = format!("Untitled {}", self.next_untitled_number);
                    self.next_untitled_number += 1;
                    fallback
                } else {
                    title
                };
                self.open_document(normalized_title, path, source, context);
                CommandOutcome::Executed
            }
            AppCommand::OpenBinaryNotice { title, path } => {
                let normalized_title = if title.trim().is_empty() {
                    "Binary File".to_owned()
                } else {
                    title
                };
                let location = path.map(crate::storage::DocumentLocation::standalone_native);
                self.open_binary_tab(normalized_title, location, false, context);
                CommandOutcome::Executed
            }
            #[cfg(not(target_family = "wasm"))]
            AppCommand::OpenInDefaultApp(path) => {
                context.open_with_system(&path);
                CommandOutcome::Executed
            }
            AppCommand::SaveDocument => self.save_document(None, context),
            AppCommand::SaveDocumentAs => self.prompt_save_document(None, context),
            AppCommand::ExportDocument => self.export_document(context),
            AppCommand::ClearWebStorage => self.clear_web_storage(context),
            AppCommand::ExternalFileChanged { tab_id, source } => {
                let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id() == tab_id) else {
                    return CommandOutcome::NoOp;
                };
                let updated_vfs = self.open_directory.as_ref().and_then(|dir| {
                    tab.location()
                        .and_then(|loc| loc.relative_to(dir.location()))
                        .filter(|path| !path.is_root())
                });
                let updated_source = source.clone();
                if tab.apply_external_change(source, context) {
                    if let Some(vfs) = updated_vfs {
                        self.update_book_index_note(&vfs, &updated_source, context);
                    }
                    context.notify();
                    CommandOutcome::Executed
                } else {
                    CommandOutcome::NoOp
                }
            }
            AppCommand::ReloadFromDisk(tab_id) => self.reload_tab_from_disk(tab_id, context),
            AppCommand::DismissExternalChange(tab_id) => {
                let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id() == tab_id) else {
                    return CommandOutcome::NoOp;
                };
                if tab.dismiss_external_change() {
                    context.notify();
                    CommandOutcome::Executed
                } else {
                    CommandOutcome::NoOp
                }
            }
            AppCommand::SelectTab(index) => {
                if index >= self.tabs.len() {
                    return CommandOutcome::Unsupported;
                }
                if self.active_tab_index == index {
                    return CommandOutcome::NoOp;
                }
                self.active_tab_index = index;
                context.notify();
                CommandOutcome::Executed
            }
            AppCommand::CloseTab(tab_id) | AppCommand::ForceCloseTab(tab_id) => {
                self.close_tab_immediately(tab_id, context)
            }
            AppCommand::RequestCloseWindow | AppCommand::DiscardAndCloseWindow => {
                CommandOutcome::Unsupported
            }
            AppCommand::SaveAndClose {
                save_tab_ids,
                close_tab_id,
                close_window,
            } => self.start_save_and_close(save_tab_ids, close_tab_id, close_window, context),
            AppCommand::PromotePreviewTab(tab_id) => {
                let Some(tab) = self.tabs.iter().find(|tab| tab.id() == tab_id) else {
                    return CommandOutcome::NoOp;
                };
                if tab.promote_preview() {
                    context.notify();
                    CommandOutcome::Executed
                } else {
                    CommandOutcome::NoOp
                }
            }
            AppCommand::SetSidebarOpen(open) => {
                if self.sidebar_open == open {
                    return CommandOutcome::NoOp;
                }
                self.sidebar_open = open;
                context.notify();
                CommandOutcome::Executed
            }
            AppCommand::SetSidebarPanel(panel) => {
                if self.sidebar_panel == panel {
                    return CommandOutcome::NoOp;
                }
                self.sidebar_panel = panel;
                context.notify();
                CommandOutcome::Executed
            }
            AppCommand::OpenDirectory(location) => {
                self.open_directory_location(location, true, Vec::new(), context)
            }
            AppCommand::CloseDirectory => self.close_directory(context),
            AppCommand::RefreshDirectory => self.refresh_directory(context),
            AppCommand::ToggleDirectoryEntry(path) => self.toggle_directory_entry(path, context),
            AppCommand::CreateDirectoryFile { parent, name } => {
                self.create_directory_file(parent, name, context)
            }
            AppCommand::CreateDirectoryFolder { parent, name } => {
                self.create_directory_folder(parent, name, context)
            }
            AppCommand::RenameDirectoryEntry { path, new_name } => {
                self.rename_directory_entry(path, new_name, context)
            }
            AppCommand::MoveDirectoryEntry { from, to_parent } => {
                self.move_directory_entry(from, to_parent, context)
            }
            AppCommand::DuplicateDirectoryEntry(path) => {
                self.duplicate_directory_entry(path, context)
            }
            AppCommand::DeleteDirectoryEntry(path) => self.delete_directory_entry(path, context),
            #[cfg(not(target_family = "wasm"))]
            AppCommand::RevealInFileManager(path) => self.reveal_in_file_manager(path, context),
            AppCommand::CopyPathToClipboard { path, relative } => {
                self.copy_path_to_clipboard(path, relative, context)
            }
            AppCommand::ExpandAllDirectories(path) => self.expand_all_directories(path, context),
            AppCommand::CollapseAllDirectories(path) => {
                self.collapse_all_directories(path, context)
            }
            AppCommand::OpenEntry { path, preview } => self.open_entry(path, preview, context),
            #[cfg(not(target_family = "wasm"))]
            AppCommand::OpenFilePath { path, preview } => {
                self.open_file_path(path, preview, context)
            }
            AppCommand::SetFooterVisible(visible) => {
                if self.footer_visible == visible {
                    return CommandOutcome::NoOp;
                }
                self.footer_visible = visible;
                context.notify();
                CommandOutcome::Executed
            }
            AppCommand::SetAlwaysShowTabBar(visible) => {
                if self.always_show_tab_bar == visible {
                    return CommandOutcome::NoOp;
                }
                self.always_show_tab_bar = visible;
                context.notify();
                CommandOutcome::Executed
            }
            AppCommand::SetWindowDecorations(mode) => {
                if self.window_decorations == mode {
                    return CommandOutcome::NoOp;
                }
                self.window_decorations = mode;
                context.notify();
                CommandOutcome::Executed
            }
            AppCommand::SetSoftBreaksVisible(visible) => {
                if self.soft_breaks_visible == visible {
                    return CommandOutcome::NoOp;
                }
                self.soft_breaks_visible = visible;
                for tab in &self.tabs {
                    tab.set_soft_breaks_visible(visible, context);
                }
                context.notify();
                CommandOutcome::Executed
            }
            AppCommand::SetHardBreakMarkersVisible(visible) => {
                if self.hard_break_markers_visible == visible {
                    return CommandOutcome::NoOp;
                }
                self.hard_break_markers_visible = visible;
                for tab in &self.tabs {
                    tab.set_hard_break_markers_visible(visible, context);
                }
                context.notify();
                CommandOutcome::Executed
            }
            AppCommand::SetCollapsibleHeadings(enabled) => {
                if self.collapsible_headings == enabled {
                    return CommandOutcome::NoOp;
                }
                self.collapsible_headings = enabled;
                for tab in &mut self.tabs {
                    tab.set_collapsible_headings(enabled, context);
                }
                context.notify();
                CommandOutcome::Executed
            }
            AppCommand::SetFrontmatterDisplay(display) => {
                if self.frontmatter_display == display {
                    return CommandOutcome::NoOp;
                }
                self.frontmatter_display = display;
                for tab in &self.tabs {
                    tab.set_frontmatter_display(display, context);
                }
                context.notify();
                CommandOutcome::Executed
            }
            AppCommand::SetFrontmatterView(view_mode) => {
                if self.frontmatter_view == view_mode {
                    return CommandOutcome::NoOp;
                }
                self.frontmatter_view = view_mode;
                for tab in &self.tabs {
                    tab.set_frontmatter_view(view_mode, context);
                }
                context.notify();
                CommandOutcome::Executed
            }
            AppCommand::SetLaunchBehavior(behavior) => {
                if self.launch_behavior == behavior {
                    return CommandOutcome::NoOp;
                }
                self.launch_behavior = behavior;
                context.notify();
                CommandOutcome::Executed
            }
            AppCommand::SetLaunchTargetsOverrideSession(override_session) => {
                if self.launch_targets_override_session == override_session {
                    return CommandOutcome::NoOp;
                }
                self.launch_targets_override_session = override_session;
                context.notify();
                CommandOutcome::Executed
            }
            AppCommand::SetStatusMetric(metric) => {
                if self.status_metric == metric {
                    return CommandOutcome::NoOp;
                }
                self.status_metric = metric;
                context.notify();
                CommandOutcome::Executed
            }
            AppCommand::CycleStatusMetric => {
                self.status_metric = self.status_metric.next();
                context.notify();
                CommandOutcome::Executed
            }
            AppCommand::SetLayoutMode(mode) => {
                self.update_presentation(context, |p| p.layout_mode = mode)
            }
            AppCommand::SetPageSize(page_size) => {
                self.update_presentation(context, |p| p.page_size = page_size)
            }
            AppCommand::SetMargins(margins) => {
                self.update_presentation(context, |p| p.margins_pt = margins)
            }
            AppCommand::SetLineSpacing(spacing) => {
                self.update_presentation(context, |p| p.line_spacing = spacing)
            }
            AppCommand::SetParagraphSpacing(spacing_pt) => {
                self.update_presentation(context, |p| p.paragraph_spacing_pt = spacing_pt)
            }
            AppCommand::SetParagraphAlign(align) => {
                self.update_presentation(context, |p| p.paragraph_align = align)
            }
            AppCommand::SetParagraphFontSize(size_pt) => {
                self.update_presentation(context, |p| p.paragraph_font_size_pt = size_pt)
            }
            AppCommand::SetHeadingFontSize { level, size_pt } => {
                if !(1..=6).contains(&level) {
                    return CommandOutcome::RejectedByPolicy;
                }
                self.update_presentation(context, |p| {
                    p.heading_sizes_pt[usize::from(level - 1)] = size_pt;
                })
            }
            AppCommand::SetEditorFontFamily(family) => {
                self.update_presentation(context, |p| p.editor_font_family = family)
            }
            AppCommand::SetUiFontFamily(family) => {
                self.update_presentation(context, |p| p.ui_font_family = family)
            }
            AppCommand::SetUiFontSize(size_px) => {
                self.update_presentation(context, |p| p.ui_font_size_px = size_px)
            }
            AppCommand::JumpToOffset(offset) => {
                let Some(view) = self.active_tab().and_then(DocumentTab::document_view) else {
                    return CommandOutcome::Unsupported;
                };
                view.update(context, |view, view_context| {
                    view.jump_to_source(offset, view_context);
                });
                context.notify();
                CommandOutcome::Executed
            }
            AppCommand::ActivateLink(href) => self.activate_link_command(href, source, context),
            AppCommand::CreateBookNote {
                path,
                relative_path,
            } => self.create_book_note(path, relative_path, context),
            AppCommand::NavigateBack => self.navigate_back(context),
            AppCommand::NavigateForward => self.navigate_forward(context),
            AppCommand::Editor(command) => {
                let Some(view) = self.active_tab().and_then(DocumentTab::document_view) else {
                    return CommandOutcome::Unsupported;
                };
                view.update(context, |view, view_context| match source {
                    CommandSource::User => view.dispatch_command(command, view_context),
                    CommandSource::Programmatic => {
                        view.dispatch_programmatic_command(command, view_context)
                    }
                })
            }
        }
    }

    /// Executes a programmatic host app command and updates editor focus when the active tab changes.
    pub fn dispatch_command_in_window(
        &mut self,
        command: AppCommand,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        self.dispatch_command_in_window_with_source(
            command,
            CommandSource::Programmatic,
            window,
            context,
        )
    }

    /// Executes a user-initiated app command and updates editor focus when the active tab changes.
    pub fn dispatch_user_command_in_window(
        &mut self,
        command: AppCommand,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        self.dispatch_command_in_window_with_source(command, CommandSource::User, window, context)
    }

    fn dispatch_command_in_window_with_source(
        &mut self,
        command: AppCommand,
        source: CommandSource,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let allowed = match source {
            CommandSource::User => self.policy.allows_user_command(&command),
            CommandSource::Programmatic => self.policy.allows_command(&command),
        };
        if !allowed {
            return CommandOutcome::RejectedByPolicy;
        }
        match command {
            AppCommand::CloseTab(tab_id) => {
                if let Some(outcome) = self.request_close_tab(tab_id, window, context) {
                    return outcome;
                }
            }
            AppCommand::RequestCloseWindow => {
                return self.request_close_window(window, context);
            }
            AppCommand::DiscardAndCloseWindow => {
                return self.discard_and_close_window(window, context);
            }
            AppCommand::SaveDocument => {
                return self.save_document(Some(window), context);
            }
            AppCommand::SaveDocumentAs => {
                return self.prompt_save_document(Some(window), context);
            }
            _ => {}
        }

        let always_focus = matches!(command, AppCommand::JumpToOffset(_));
        let focus_on_execute = matches!(
            command,
            AppCommand::NewTab
                | AppCommand::OpenDocument { .. }
                | AppCommand::OpenBinaryNotice { .. }
                | AppCommand::OpenEntry { preview: false, .. }
                | AppCommand::ReloadFromDisk(_)
                | AppCommand::SelectTab(_)
                | AppCommand::CloseTab(_)
                | AppCommand::ForceCloseTab(_)
                | AppCommand::PromotePreviewTab(_)
        ) || matches!(
            &command,
            AppCommand::ActivateLink(href) if href.starts_with('#')
        );
        #[cfg(not(target_family = "wasm"))]
        let focus_on_execute =
            focus_on_execute || matches!(command, AppCommand::OpenFilePath { preview: false, .. });
        if always_focus {
            self.focus_active_editor(window, context);
        }
        let outcome = self.dispatch_command_with_source(command, source, context);
        if always_focus || (focus_on_execute && outcome == CommandOutcome::Executed) {
            self.focus_active_editor(window, context);
        }
        outcome
    }

    pub(super) fn close_tab_immediately(
        &mut self,
        tab_id: u64,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(closed_index) = self.tabs.iter().position(|tab| tab.id() == tab_id) else {
            return CommandOutcome::NoOp;
        };

        #[cfg(not(target_family = "wasm"))]
        if let Some(watcher) = self.file_watcher.as_mut() {
            watcher.unwatch_tab(tab_id);
        }

        let previous_count = self.tabs.len();
        self.tabs.remove(closed_index);
        self.active_tab_index =
            next_active_index_after_close(previous_count, self.active_tab_index, closed_index);
        if self.tabs.is_empty() {
            self.next_untitled_number = 2;
        }
        context.notify();
        CommandOutcome::Executed
    }

    /// Opens the modal settings dialog for configuring application preferences.
    pub fn open_settings(&mut self, window: &mut Window, context: &mut Context<Self>) {
        if !self.policy.allows_settings_dialog() {
            return;
        }
        #[cfg(not(target_family = "wasm"))]
        {
            if self.policy.book.is_none() {
                self.sync_theme_directory_watcher();
                if theme_settings::reload_directory_themes(context) {
                    context.notify();
                }
            }
        }
        let app = context.entity().downgrade();
        window.defer(context, move |window, context| {
            crate::chrome::open_settings_dialog(app, window, context);
        });
    }

    /// Opens the modal keymap dialog for viewing and customizing keyboard shortcuts.
    pub fn open_keymap(&mut self, window: &mut Window, context: &mut Context<Self>) {
        if self.policy.allows_keymap_dialog() {
            crate::chrome::open_keymap_dialog(context.entity().downgrade(), window, context);
        }
    }

    /// Opens the modal command launcher palette.
    pub fn open_command_launcher(&mut self, window: &mut Window, context: &mut Context<Self>) {
        if !self.policy.allows_command_palette() {
            return;
        }
        crate::chrome::open_command_launcher(context.entity().downgrade(), window, context);
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn sync_theme_directory_watcher(&mut self) {
        if let Some(watcher) = self.theme_directory_watcher.as_mut() {
            watcher.sync();
        }
    }
}

impl RichmarkApp {
    /// Evaluates a read-only query against the current app and editor state.
    pub fn query<Q: AppQuery>(&self, query: Q, context: &App) -> Q::Output {
        query.execute(self, context)
    }

    pub(crate) fn tabs(&self) -> &[DocumentTab] {
        &self.tabs
    }

    pub(crate) fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    pub(crate) fn active_tab_index(&self) -> usize {
        self.active_tab_index
    }

    pub(crate) fn active_tab_id(&self) -> Option<u64> {
        self.active_tab().map(DocumentTab::id)
    }

    pub(crate) fn active_tab_is_read_only(&self) -> bool {
        self.active_tab().is_some_and(DocumentTab::is_read_only)
    }

    pub(crate) fn active_window_title(&self, context: &App) -> SharedString {
        self.active_tab()
            .map(|tab| tab.window_title(context))
            .unwrap_or_else(|| SharedString::from("Richmark"))
    }

    pub(crate) fn sidebar_open(&self) -> bool {
        self.policy.ui.sidebar.is_available() && self.sidebar_open
    }

    pub(crate) fn sidebar_panel(&self) -> SidebarPanel {
        self.policy
            .ui
            .sidebar
            .resolve_panel(self.sidebar_panel)
            .unwrap_or(self.sidebar_panel)
    }

    /// Returns the resolved chrome customization configuration for this window.
    pub fn ui_options(&self) -> crate::UiOptions {
        self.policy.ui
    }

    /// Returns the sorted list of command identifiers currently disabled for user input.
    pub fn disabled_commands(&self) -> Vec<String> {
        self.policy.disabled_commands().iter().cloned().collect()
    }

    pub(crate) fn sync_disabled_commands_to_tabs(&self, context: &mut Context<Self>) {
        let disabled = self.policy.disabled_commands();
        for tab in &self.tabs {
            tab.set_disabled_commands(disabled, context);
        }
    }

    pub(crate) fn open_directory(&self) -> Option<&OpenDirectory> {
        self.open_directory.as_ref()
    }

    pub(crate) fn storage_usage(&self) -> Option<StorageUsage> {
        self.storage_usage
    }

    /// Relative `VfsPath` of the active tab inside the currently open directory, if any.
    pub(crate) fn active_tab_vfs_path(&self) -> Option<crate::storage::VfsPath> {
        let directory = self.open_directory.as_ref()?;
        let location = self.active_tab()?.location()?;
        location
            .relative_to(directory.location())
            .filter(|path| !path.is_root())
    }

    pub(crate) fn footer_visible(&self) -> bool {
        self.policy.ui.footer.visible && self.footer_visible
    }

    pub(crate) fn always_show_tab_bar(&self) -> bool {
        match self.policy.ui.tab_bar {
            crate::TabBarMode::Auto => self.always_show_tab_bar,
            crate::TabBarMode::Always => true,
            crate::TabBarMode::Hidden => false,
        }
    }

    pub(crate) fn window_decorations(&self) -> WindowDecorationsMode {
        self.window_decorations
    }

    pub(crate) fn soft_breaks_visible(&self) -> bool {
        self.soft_breaks_visible
    }

    pub(crate) fn hard_break_markers_visible(&self) -> bool {
        self.hard_break_markers_visible
    }

    pub(crate) fn collapsible_headings(&self) -> bool {
        self.collapsible_headings
    }

    pub(crate) fn frontmatter_display(&self) -> crate::frontmatter::FrontmatterDisplayMode {
        self.frontmatter_display
    }

    pub(crate) fn frontmatter_view(&self) -> crate::frontmatter::FrontmatterCardView {
        self.frontmatter_view
    }

    pub(crate) fn status_metric(&self) -> StatusMetric {
        self.status_metric
    }

    pub(crate) fn launch_behavior(&self) -> LaunchBehavior {
        self.launch_behavior
    }

    pub(crate) fn launch_targets_override_session(&self) -> bool {
        self.launch_targets_override_session
    }

    pub(crate) fn presentation(&self) -> &presentation::PresentationSettings {
        &self.presentation
    }

    fn update_presentation(
        &mut self,
        context: &mut Context<Self>,
        mutate: impl FnOnce(&mut presentation::PresentationSettings),
    ) -> CommandOutcome {
        let mut next = self.presentation.clone();
        mutate(&mut next);
        let next = next.normalized();
        if next == self.presentation {
            return CommandOutcome::NoOp;
        }
        let ui_font_changed = next.ui_font_family != self.presentation.ui_font_family
            || next.ui_font_size_px != self.presentation.ui_font_size_px;
        self.presentation = next;
        if ui_font_changed {
            theme_settings::set_ui_font_overrides(
                self.presentation.ui_font_family.clone(),
                self.presentation.ui_font_size_px,
                context,
            );
        }
        for tab in &self.tabs {
            tab.apply_presentation(&self.presentation, context);
        }
        context.notify();
        CommandOutcome::Executed
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn recent_files(&self) -> &[PathBuf] {
        &self.recent_files
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn recent_directories(&self) -> &[PathBuf] {
        &self.recent_directories
    }

    pub(crate) fn tab_scroll_handle(&self) -> &ScrollHandle {
        &self.tab_scroll_handle
    }

    pub(crate) fn active_document_stats(&self, context: &App) -> DocumentStats {
        self.active_tab()
            .map(|tab| tab.stats(context))
            .unwrap_or_default()
    }

    pub(crate) fn active_outline_headings(&self, context: &App) -> Vec<OutlineHeading> {
        self.active_tab()
            .map(|tab| tab.outline_headings(context))
            .unwrap_or_default()
    }

    pub(crate) fn active_tab_is_binary(&self) -> bool {
        self.active_tab().is_some_and(DocumentTab::is_binary)
    }

    pub(crate) fn active_external_change_pending(&self) -> bool {
        self.active_tab()
            .is_some_and(DocumentTab::has_external_change)
    }

    pub(crate) fn active_cursor_byte_offset(&self, context: &App) -> usize {
        self.active_tab()
            .map(|tab| tab.cursor_byte_offset(context))
            .unwrap_or(0)
    }

    pub(crate) fn editor<'a>(&self, context: &'a App) -> Option<&'a RichDocumentView> {
        self.active_tab()
            .and_then(DocumentTab::document_view)
            .map(|view| view.read(context))
    }

    pub(crate) fn active_tab(&self) -> Option<&DocumentTab> {
        self.tabs.get(self.active_tab_index)
    }

    pub(super) fn allocate_tab_id(&mut self) -> u64 {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        id
    }

    fn new_untitled_tab(
        &mut self,
        title: impl Into<SharedString>,
        context: &mut Context<Self>,
    ) -> DocumentTab {
        let mut tab = DocumentTab::new_untitled(
            self.allocate_tab_id(),
            title,
            String::new(),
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
        tab
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    fn focus_active_editor(&self, window: &mut Window, context: &mut Context<Self>) {
        if let Some(view) = self.active_tab().and_then(DocumentTab::document_view) {
            let focus_handle = view.read(context).focus_handle.clone();
            window.focus(&focus_handle, context);
        } else {
            window.focus(&self.focus_handle, context);
        }
    }
}
