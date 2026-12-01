//! Root application view combining window chrome, multi-tab management, and source-preserving editors.
//!
//! App chrome uses the active gpui-kit theme; each tab's editor uses its gpui-rich projection.

#[cfg(not(target_family = "wasm"))]
use crate::app_commands::SaveAs;
use crate::app_commands::{AppCommand, AppQuery, RICHMARK_KEY_CONTEXT, Save, SourceRevealed};
use crate::chrome::{
    render_external_change_ribbon, render_footer_bar, render_sidebar, render_tab_bar,
    render_title_bar,
};
use crate::document_tab::{
    DocumentStats, DocumentTab, OutlineHeading, StatusMetric, next_active_index_after_close,
};
#[cfg(not(target_family = "wasm"))]
use crate::file_watcher::FileWatcher;
use crate::theme_settings;
use gpui_kit::base::FocusableExt as _;
use gpui_kit::base::Theme as BaseTheme;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::{WindowExt as _, notification::Notification};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyWindowHandle, App, Context, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, ScrollHandle, SharedString, Styled as _, Subscription, Window, div,
};
#[cfg(not(target_family = "wasm"))]
use gpui_kit::{AppContext as _, Task};
use gpui_rich::gpui::view::{RichDocumentView, RichEditor};
use gpui_rich::model::command::CommandOutcome;
use std::path::PathBuf;
#[cfg(not(target_family = "wasm"))]
use std::{io::Write as _, path::Path};

/// Main Richmark window view containing the title bar, auto-hiding tab strip, sidebar,
/// active Markdown editor, and footer status bar.
pub struct RichmarkApp {
    window: AnyWindowHandle,
    focus_handle: FocusHandle,
    tabs: Vec<DocumentTab>,
    active_tab_index: usize,
    next_tab_id: u64,
    next_untitled_number: usize,
    tab_scroll_handle: ScrollHandle,
    sidebar_open: bool,
    footer_visible: bool,
    soft_breaks_visible: bool,
    hard_break_markers_visible: bool,
    status_metric: StatusMetric,
    #[cfg(not(target_family = "wasm"))]
    file_watcher: Option<FileWatcher>,
    #[cfg(not(target_family = "wasm"))]
    _file_watch_task: Option<Task<()>>,
    _theme_subscription: Subscription,
    _appearance_subscription: Subscription,
}

impl RichmarkApp {
    /// Creates a new [`RichmarkApp`] initialized with a single empty `"Untitled"` tab.
    pub fn new(window: &mut Window, context: &mut Context<Self>) -> Self {
        Self::from_source(String::new(), window, context)
    }

    /// Creates a new [`RichmarkApp`] initialized with a single tab containing exact UTF-8 `source`.
    pub fn from_source(
        source: impl Into<String>,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> Self {
        theme_settings::follow_appearance(window.appearance(), context);
        let appearance_subscription = context
            .observe_window_appearance(window, |_, window, context| {
                theme_settings::follow_appearance(window.appearance(), context)
            });

        let initial_tab = DocumentTab::new_untitled(1, "Untitled", source.into(), false, context);
        let initial_focus = initial_tab
            .document_view()
            .read(context)
            .focus_handle
            .clone();
        window.focus(&initial_focus, context);

        let theme_subscription = context.observe_global::<BaseTheme>(|this, context| {
            for tab in &this.tabs {
                tab.document_view().update(context, |_view, view_context| {
                    view_context.notify();
                });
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

        Self {
            window: window.window_handle(),
            focus_handle: context.focus_handle(),
            tabs: vec![initial_tab],
            active_tab_index: 0,
            next_tab_id: 2,
            next_untitled_number: 2,
            tab_scroll_handle: ScrollHandle::new(),
            sidebar_open: false,
            footer_visible: true,
            soft_breaks_visible: false,
            hard_break_markers_visible: false,
            status_metric: StatusMetric::default(),
            #[cfg(not(target_family = "wasm"))]
            file_watcher,
            #[cfg(not(target_family = "wasm"))]
            _file_watch_task: file_watch_task,
            _theme_subscription: theme_subscription,
            _appearance_subscription: appearance_subscription,
        }
    }

    /// Executes an app action, preserving the editor's outcome for delegated commands.
    pub fn dispatch_command(
        &mut self,
        command: AppCommand,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        match command {
            AppCommand::ImportThemeJson(json) => {
                let outcome = theme_settings::import(&json, context);
                if outcome == CommandOutcome::Executed {
                    context.notify();
                }
                outcome
            }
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
            AppCommand::SetSourceRevealed(revealed) => match self.query(SourceRevealed, context) {
                None => CommandOutcome::Unsupported,
                Some(current) if current == revealed => CommandOutcome::NoOp,
                Some(_) => {
                    let Some(tab) = self.active_tab() else {
                        return CommandOutcome::Unsupported;
                    };
                    tab.document_view().update(context, |view, view_context| {
                        view.reveal_source(revealed, view_context);
                    });
                    context.notify();
                    CommandOutcome::Executed
                }
            },
            AppCommand::NewTab => {
                let title = format!("Untitled {}", self.next_untitled_number);
                self.next_untitled_number += 1;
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
            AppCommand::SaveDocument => self.save_document(context),
            #[cfg(not(target_family = "wasm"))]
            AppCommand::SaveDocumentAs => self.prompt_save_document(context),
            AppCommand::ExternalFileChanged { tab_id, source } => {
                let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id() == tab_id) else {
                    return CommandOutcome::NoOp;
                };
                if tab.apply_external_change(source, context) {
                    context.notify();
                    CommandOutcome::Executed
                } else {
                    CommandOutcome::NoOp
                }
            }
            AppCommand::ReloadFromDisk(tab_id) => {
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
            AppCommand::CloseTab(tab_id) => {
                let Some(closed_index) = self.tabs.iter().position(|tab| tab.id() == tab_id) else {
                    return CommandOutcome::NoOp;
                };

                #[cfg(not(target_family = "wasm"))]
                if let Some(watcher) = self.file_watcher.as_mut() {
                    watcher.unwatch_tab(tab_id);
                }

                if self.tabs.len() <= 1 {
                    let replacement = self.new_untitled_tab("Untitled", context);
                    self.tabs.clear();
                    self.tabs.push(replacement);
                    self.active_tab_index = 0;
                    self.next_untitled_number = 2;
                } else {
                    let previous_count = self.tabs.len();
                    self.tabs.remove(closed_index);
                    self.active_tab_index = next_active_index_after_close(
                        previous_count,
                        self.active_tab_index,
                        closed_index,
                    );
                }
                context.notify();
                CommandOutcome::Executed
            }
            AppCommand::SetSidebarOpen(open) => {
                if self.sidebar_open == open {
                    return CommandOutcome::NoOp;
                }
                self.sidebar_open = open;
                context.notify();
                CommandOutcome::Executed
            }
            AppCommand::SetFooterVisible(visible) => {
                if self.footer_visible == visible {
                    return CommandOutcome::NoOp;
                }
                self.footer_visible = visible;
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
            AppCommand::CycleStatusMetric => {
                self.status_metric = self.status_metric.next();
                context.notify();
                CommandOutcome::Executed
            }
            AppCommand::JumpToOffset(offset) => {
                let Some(tab) = self.active_tab() else {
                    return CommandOutcome::Unsupported;
                };
                tab.document_view().update(context, |view, view_context| {
                    view.select_source(offset, offset, view_context);
                });
                context.notify();
                CommandOutcome::Executed
            }
            AppCommand::Editor(command) => {
                let Some(tab) = self.active_tab() else {
                    return CommandOutcome::Unsupported;
                };
                tab.document_view().update(context, |view, view_context| {
                    view.dispatch_command(command, view_context)
                })
            }
        }
    }

    /// Executes an app command and updates editor focus when the active tab changes.
    pub fn dispatch_command_in_window(
        &mut self,
        command: AppCommand,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let always_focus = matches!(command, AppCommand::JumpToOffset(_));
        let focus_on_execute = matches!(
            command,
            AppCommand::NewTab
                | AppCommand::OpenDocument { .. }
                | AppCommand::ReloadFromDisk(_)
                | AppCommand::SelectTab(_)
                | AppCommand::CloseTab(_)
        );
        if always_focus {
            self.focus_active_editor(window, context);
        }
        let outcome = self.dispatch_command(command, context);
        if always_focus || (focus_on_execute && outcome == CommandOutcome::Executed) {
            self.focus_active_editor(window, context);
        }
        outcome
    }

    /// Opens the modal settings dialog for configuring application preferences.
    pub fn open_settings(&self, window: &mut Window, context: &mut Context<Self>) {
        let initial_snapshot = self.query(crate::app_commands::ThemeSettings, context);
        theme_settings::open_settings_dialog(
            context.entity().downgrade(),
            initial_snapshot,
            window,
            context,
        );
    }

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
                    let source = match std::fs::read_to_string(&path) {
                        Ok(contents) => contents,
                        Err(error) => {
                            eprintln!("richmark: failed to read {}: {error}", path.display());
                            return;
                        }
                    };
                    let title = path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("Untitled")
                        .to_string();

                    let update_result =
                        async_app.update_window(window_handle, |_root, window, application| {
                            if let Some(app_entity) = weak_app.upgrade() {
                                app_entity.update(application, |app, context| {
                                    app.dispatch_command_in_window(
                                        AppCommand::OpenDocument {
                                            title,
                                            source,
                                            path: Some(path),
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
    fn save_document(&mut self, context: &mut Context<Self>) -> CommandOutcome {
        let Some(tab) = self.tabs.get_mut(self.active_tab_index) else {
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
    fn save_document(&mut self, context: &mut Context<Self>) -> CommandOutcome {
        let Some(tab) = self.active_tab() else {
            return CommandOutcome::Unsupported;
        };
        match tab.path() {
            Some(path) => self.save_to_path(tab.id(), path.to_path_buf(), true, context),
            None => self.prompt_save_document(context),
        }
    }

    #[cfg(not(target_family = "wasm"))]
    fn prompt_save_document(&mut self, context: &mut Context<Self>) -> CommandOutcome {
        let Some(tab) = self.active_tab() else {
            return CommandOutcome::Unsupported;
        };
        let tab_id = tab.id();
        let name = tab.suggested_save_name();
        let directory = tab
            .path()
            .and_then(Path::parent)
            .filter(|path| path.is_absolute())
            .map_or_else(std::env::current_dir, |path| Ok(path.to_path_buf()));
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
                        app.save_to_path(tab_id, path, false, context);
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => app.report_save_error(
                        format!("Could not open the save dialog: {error}"),
                        context,
                    ),
                    Err(error) => app.report_save_error(
                        format!("The save dialog did not respond: {error}"),
                        context,
                    ),
                }) {
                    eprintln!("richmark: could not apply save dialog result: {error}");
                }
            })
            .detach();
        CommandOutcome::Executed
    }

    #[cfg(not(target_family = "wasm"))]
    fn save_to_path(
        &mut self,
        tab_id: u64,
        path: PathBuf,
        check_disk: bool,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id() == tab_id) else {
            return CommandOutcome::NoOp;
        };
        let Some(source) = tab.source(context) else {
            return CommandOutcome::Unsupported;
        };
        let should_write = if check_disk {
            match std::fs::read_to_string(&path) {
                Ok(disk_source) if disk_source == source => false,
                Ok(disk_source) if !tab.can_overwrite(&disk_source) => {
                    if tab.apply_external_change(disk_source, context) {
                        context.notify();
                    }
                    self.report_save_error(
                        "File changed on disk. Review the changes or use Save As.",
                        context,
                    );
                    return CommandOutcome::Cancelled;
                }
                Ok(_) => true,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
                Err(error) => {
                    self.report_save_error(
                        format!("Could not read {} before saving: {error}", path.display()),
                        context,
                    );
                    return CommandOutcome::Cancelled;
                }
            }
        } else {
            true
        };
        if should_write && let Err(error) = write_markdown(&path, source) {
            self.report_save_error(
                format!("Could not save {}: {error}", path.display()),
                context,
            );
            return CommandOutcome::Cancelled;
        }

        let source = source.to_owned();
        if tab.path() != Some(path.as_path())
            && let Some(watcher) = self.file_watcher.as_mut()
            && let Err(error) = watcher.watch_tab(tab_id, &path)
        {
            eprintln!("richmark: failed to watch {}: {error}", path.display());
        }
        tab.record_saved_path(path, source);
        context.notify();
        CommandOutcome::Executed
    }

    fn report_save_error(&self, message: impl Into<SharedString>, context: &mut App) {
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

    pub(crate) fn active_window_title(&self, context: &App) -> SharedString {
        self.active_tab()
            .map(|tab| tab.window_title(context))
            .unwrap_or_else(|| SharedString::from("Untitled - Richmark"))
    }

    pub(crate) fn sidebar_open(&self) -> bool {
        self.sidebar_open
    }

    pub(crate) fn footer_visible(&self) -> bool {
        self.footer_visible
    }

    pub(crate) fn soft_breaks_visible(&self) -> bool {
        self.soft_breaks_visible
    }

    pub(crate) fn hard_break_markers_visible(&self) -> bool {
        self.hard_break_markers_visible
    }

    pub(crate) fn status_metric(&self) -> StatusMetric {
        self.status_metric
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

    pub(crate) fn active_external_change_pending(&self) -> bool {
        self.active_tab()
            .is_some_and(DocumentTab::has_external_change)
    }

    #[cfg(not(target_family = "wasm"))]
    fn matching_watched_tabs(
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

    pub(crate) fn active_cursor_byte_offset(&self, context: &App) -> usize {
        self.active_tab()
            .map(|tab| tab.cursor_byte_offset(context))
            .unwrap_or(0)
    }

    pub(crate) fn editor<'a>(&self, context: &'a App) -> Option<&'a RichDocumentView> {
        self.active_tab()
            .map(|tab| tab.document_view().read(context))
    }

    fn active_tab(&self) -> Option<&DocumentTab> {
        self.tabs.get(self.active_tab_index)
    }

    fn allocate_tab_id(&mut self) -> u64 {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        id
    }

    fn new_untitled_tab(
        &mut self,
        title: impl Into<SharedString>,
        context: &mut Context<Self>,
    ) -> DocumentTab {
        let tab = DocumentTab::new_untitled(
            self.allocate_tab_id(),
            title,
            String::new(),
            self.soft_breaks_visible,
            context,
        );
        tab.set_hard_break_markers_visible(self.hard_break_markers_visible, context);
        tab
    }

    fn open_document(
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
        let tab = DocumentTab::new(id, title, path, source, self.soft_breaks_visible, context);
        tab.set_hard_break_markers_visible(self.hard_break_markers_visible, context);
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

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    fn focus_active_editor(&self, window: &mut Window, context: &mut Context<Self>) {
        if let Some(tab) = self.active_tab() {
            let focus_handle = tab.document_view().read(context).focus_handle.clone();
            window.focus(&focus_handle, context);
        }
    }
}

impl Render for RichmarkApp {
    fn render(&mut self, _window: &mut Window, context: &mut Context<Self>) -> impl IntoElement {
        let title_bar = render_title_bar(self, context);
        let tab_bar = render_tab_bar(self, context);
        let sidebar = render_sidebar(self, context);
        let external_change_ribbon = render_external_change_ribbon(self, context);
        let footer_bar = render_footer_bar(self, context);
        let active_editor = self
            .active_tab()
            .map(|tab| RichEditor::new(tab.document_view()).focus_ring(false));
        let background = context.theme().background;
        let foreground = context.theme().foreground;

        let root = div()
            .key_context(RICHMARK_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(context.listener(|this, _: &Save, _window, context| {
                this.dispatch_command(AppCommand::SaveDocument, context);
            }));
        #[cfg(not(target_family = "wasm"))]
        let root = root.on_action(context.listener(|this, _: &SaveAs, _window, context| {
            this.dispatch_command(AppCommand::SaveDocumentAs, context);
        }));

        root.flex()
            .flex_col()
            .size_full()
            .bg(background)
            .text_color(foreground)
            .child(title_bar)
            .when_some(tab_bar, |container, bar| container.child(bar))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_row()
                    .when_some(sidebar, |row, panel| row.child(panel))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .size_full()
                            .children(active_editor),
                    ),
            )
            .when_some(external_change_ribbon, |container, ribbon| {
                container.child(ribbon)
            })
            .when_some(footer_bar, |container, bar| container.child(bar))
    }
}

#[cfg(not(target_family = "wasm"))]
fn write_markdown(path: &Path, source: &str) -> std::io::Result<()> {
    // Replace the target, not a symlink the user opened to reach it.
    let resolved_path = match path.canonicalize() {
        Ok(resolved) => Some(resolved),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            match path.symlink_metadata() {
                Err(missing) if missing.kind() == std::io::ErrorKind::NotFound => None,
                Ok(_) => return Err(error),
                Err(error) => return Err(error),
            }
        }
        Err(error) => return Err(error),
    };
    let target = resolved_path.as_deref().unwrap_or(path);
    let directory = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(source.as_bytes())?;
    if resolved_path.is_some() {
        file.as_file()
            .set_permissions(target.metadata()?.permissions())?;
    }
    file.as_file().sync_all()?;
    file.persist(target)?;
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
fn spawn_file_watch_task(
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

#[cfg(all(test, unix, not(target_family = "wasm")))]
mod tests {
    use super::write_markdown;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn save_preserves_a_symlink_and_writes_exact_markdown() -> std::io::Result<()> {
        let directory = tempfile::tempdir()?;
        let target = directory.path().join("original.md");
        let link = directory.path().join("document.md");
        let source = "\u{feff}# Résumé\r\n\r\nA hard break.  \r\nLast line";
        fs::write(&target, "longer old contents\n".repeat(8))?;
        symlink(&target, &link)?;

        write_markdown(&link, source)?;

        assert_eq!(fs::read_link(&link)?, target);
        assert_eq!(fs::read(&target)?, source.as_bytes());
        Ok(())
    }
}
