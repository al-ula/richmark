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

#[path = "document_files.rs"]
mod document_files;
#[path = "workspace_window.rs"]
mod workspace_window;
#[cfg(not(target_family = "wasm"))]
use document_files::spawn_file_watch_task;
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
}

#[cfg(all(test, unix, not(target_family = "wasm")))]
mod tests {
    use super::document_files::write_markdown;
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
