//! Confirmation and sequential save coordination when closing modified tabs or windows.

use crate::RichmarkApp;
use crate::chrome::{UnsavedDocumentEntry, open_multi_close_dialog, open_single_close_dialog};
use crate::document_tab::DocumentTab;
use gpui_kit::{App, Context, SharedString, Window};
use gpui_rich::model::command::CommandOutcome;
use std::collections::VecDeque;

const MAX_SNIPPET_CHARS: usize = 28;

/// Queued save-then-close sequence triggered from a close confirmation dialog.
#[derive(Clone, Debug)]
pub(super) struct PendingCloseSequence {
    remaining_save_tab_ids: VecDeque<u64>,
    close_tab_id: Option<u64>,
    close_window: bool,
}

impl RichmarkApp {
    /// Intercepts tab close when the target tab has unsaved edits, opening a confirmation dialog.
    pub(super) fn request_close_tab(
        &mut self,
        tab_id: u64,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> Option<CommandOutcome> {
        let tab = self.tabs.iter().find(|tab| tab.id() == tab_id)?;
        if !tab.is_dirty(context) {
            return None;
        }
        let entry = self.build_unsaved_entry(tab, context);
        open_single_close_dialog(context.entity().downgrade(), entry, false, window, context);
        Some(CommandOutcome::Executed)
    }

    /// Checks for modified tabs when the user requests closing the window.
    pub(super) fn request_close_window(
        &mut self,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        if self.pending_close.is_some() {
            return CommandOutcome::NoOp;
        }
        let dirty_entries = self.dirty_document_entries(context);
        match dirty_entries.len() {
            0 => {
                self.finish_close_window_now(window, context);
                CommandOutcome::Executed
            }
            1 => {
                if let Some(entry) = dirty_entries.into_iter().next() {
                    open_single_close_dialog(
                        context.entity().downgrade(),
                        entry,
                        true,
                        window,
                        context,
                    );
                }
                CommandOutcome::Executed
            }
            _ => {
                open_multi_close_dialog(
                    context.entity().downgrade(),
                    dirty_entries,
                    window,
                    context,
                );
                CommandOutcome::Executed
            }
        }
    }

    /// Window close guard invoked by GPUI's `on_window_should_close`.
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn handle_window_should_close(
        &mut self,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> bool {
        if self.allow_window_close {
            self.persist_clean_shutdown_state(context);
            return true;
        }
        let dirty_entries = self.dirty_document_entries(context);
        if dirty_entries.is_empty() {
            self.allow_window_close = true;
            self.persist_clean_shutdown_state(context);
            return true;
        }
        self.request_close_window(window, context);
        false
    }

    /// Discards unsaved changes across all tabs and closes the window.
    pub(super) fn discard_and_close_window(
        &mut self,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        self.pending_close = None;
        self.finish_close_window_now(window, context);
        CommandOutcome::Executed
    }

    /// Starts saving `save_tab_ids` in order, then closes `close_tab_id` or the window.
    pub(super) fn start_save_and_close(
        &mut self,
        save_tab_ids: Vec<u64>,
        close_tab_id: Option<u64>,
        close_window: bool,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        self.pending_close = Some(PendingCloseSequence {
            remaining_save_tab_ids: save_tab_ids.into(),
            close_tab_id,
            close_window,
        });
        self.continue_pending_close(context);
        CommandOutcome::Executed
    }

    /// Cancels any active save-then-close sequence after a save failure or Save As cancel.
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn abort_pending_close(&mut self) {
        self.pending_close = None;
    }

    /// Advances the active save-then-close sequence to the next dirty tab or final close step.
    pub(super) fn continue_pending_close(&mut self, context: &mut Context<Self>) {
        loop {
            let next_tab_id = self
                .pending_close
                .as_mut()
                .and_then(|pending| pending.remaining_save_tab_ids.pop_front());

            let Some(tab_id) = next_tab_id else {
                let Some(pending) = self.pending_close.take() else {
                    return;
                };
                if pending.close_window {
                    self.finish_close_window_async(context);
                } else if let Some(target_tab_id) = pending.close_tab_id {
                    self.close_tab_immediately(target_tab_id, context);
                    self.persist_state_now(context);
                    let window_handle = self.window;
                    let weak_app = context.entity().downgrade();
                    context.defer(move |application| {
                        let result =
                            window_handle.update(application, |_root, window, application| {
                                if let Some(app_entity) = weak_app.upgrade() {
                                    app_entity.update(application, |app, context| {
                                        app.focus_active_editor(window, context);
                                    });
                                }
                            });
                        if let Err(error) = result {
                            #[cfg(not(target_family = "wasm"))]
                            eprintln!("richmark: failed to focus editor after close: {error}");
                            #[cfg(target_family = "wasm")]
                            log::warn!("richmark: failed to focus editor after close: {error}");
                        }
                    });
                }
                return;
            };

            let Some(tab) = self.tabs.iter().find(|tab| tab.id() == tab_id) else {
                continue;
            };
            if tab.is_binary() || !tab.is_dirty(context) {
                continue;
            }

            #[cfg(target_family = "wasm")]
            {
                if self.save_tab_wasm(tab_id, context) != CommandOutcome::Executed {
                    self.pending_close = None;
                    return;
                }
            }

            #[cfg(not(target_family = "wasm"))]
            {
                let outcome = match tab.path().map(std::path::Path::to_path_buf) {
                    Some(path) => self.save_to_path(tab_id, path, true, context),
                    None => self.prompt_save_tab(tab_id, context),
                };
                if outcome != CommandOutcome::Executed {
                    self.pending_close = None;
                }
                return;
            }
        }
    }

    fn finish_close_window_now(&mut self, window: &mut Window, context: &mut Context<Self>) {
        #[cfg(not(target_family = "wasm"))]
        {
            self.allow_window_close = true;
            self.persist_clean_shutdown_state(context);
            window.remove_window();
        }
        #[cfg(target_family = "wasm")]
        {
            let _ = window;
            self.reset_web_workspace_to_untitled(context);
        }
    }

    fn finish_close_window_async(&mut self, context: &mut Context<Self>) {
        #[cfg(not(target_family = "wasm"))]
        {
            self.allow_window_close = true;
            self.persist_clean_shutdown_state(context);
            let window_handle = self.window;
            context.defer(move |application| {
                if let Err(error) = window_handle.update(application, |_root, window, _| {
                    window.remove_window();
                }) {
                    eprintln!("richmark: failed to close window after saving: {error}");
                }
            });
        }
        #[cfg(target_family = "wasm")]
        {
            self.reset_web_workspace_to_untitled(context);
        }
    }

    #[cfg(target_family = "wasm")]
    fn reset_web_workspace_to_untitled(&mut self, context: &mut Context<Self>) {
        let replacement = self.new_untitled_tab("Untitled", context);
        self.tabs.clear();
        self.tabs.push(replacement);
        self.active_tab_index = 0;
        self.next_untitled_number = 2;
        self.allow_window_close = false;
        self.persist_state_now(context);
        context.notify();
    }

    fn dirty_document_entries(&self, context: &App) -> Vec<UnsavedDocumentEntry> {
        self.tabs
            .iter()
            .filter(|tab| tab.is_dirty(context))
            .map(|tab| self.build_unsaved_entry(tab, context))
            .collect()
    }

    fn build_unsaved_entry(&self, tab: &DocumentTab, context: &App) -> UnsavedDocumentEntry {
        let title = if tab.path().is_some() {
            tab.title().clone()
        } else {
            format_untitled_title(
                tab.title().as_ref(),
                tab.source(context).unwrap_or_default(),
            )
        };

        let location = match tab.path() {
            Some(path) => {
                #[cfg(not(target_family = "wasm"))]
                let display_path = self
                    .open_directory
                    .as_ref()
                    .and_then(|directory| path.strip_prefix(directory.root()).ok())
                    .unwrap_or(path);
                #[cfg(target_family = "wasm")]
                let display_path = path;
                SharedString::from(display_path.display().to_string())
            }
            None => SharedString::from("Unsaved"),
        };

        UnsavedDocumentEntry {
            tab_id: tab.id(),
            title,
            location,
        }
    }
}

fn format_untitled_title(base_title: &str, source: &str) -> SharedString {
    match extract_untitled_snippet(source) {
        Some(snippet) => SharedString::from(format!("{base_title} ({snippet})")),
        None => SharedString::from(base_title.to_owned()),
    }
}

fn extract_untitled_snippet(source: &str) -> Option<String> {
    let first_line = source
        .lines()
        .map(|line| {
            line.trim()
                .trim_start_matches(['#', '*', '-', '+', '>', '`', ' '])
                .trim()
        })
        .find(|line| !line.is_empty())?;

    let mut snippet = String::new();
    let mut chars = first_line.chars();
    for _ in 0..MAX_SNIPPET_CHARS {
        let Some(character) = chars.next() else {
            return Some(snippet);
        };
        snippet.push(character);
    }
    if chars.next().is_some() {
        let trimmed = snippet.trim_end();
        Some(format!("{trimmed}..."))
    } else {
        Some(snippet)
    }
}

#[cfg(test)]
mod tests {
    use super::{extract_untitled_snippet, format_untitled_title};

    #[test]
    fn untitled_snippet_strips_markdown_prefix_and_truncates() {
        assert_eq!(
            extract_untitled_snippet("\n\n## Meeting notes\nBody"),
            Some("Meeting notes".to_owned())
        );
        assert_eq!(extract_untitled_snippet("   \n  "), None);
        assert_eq!(
            format_untitled_title(
                "Untitled",
                "# A very long heading title that exceeds twenty eight characters"
            ),
            "Untitled (A very long heading title th...)"
        );
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn window_close_requires_clean_files_and_clears_recovery_on_clean_shutdown() {
        use crate::RichmarkApp;
        use crate::app::commands::AppCommand;
        use gpui_kit::component::WindowExt as _;
        use gpui_kit::{App, AppContext as _, WindowOptions};
        use gpui_rich::model::command::{CommandOutcome, RichCommand};
        use std::path::PathBuf;

        let (finished, result) = std::sync::mpsc::channel();
        gpui_kit::platform::headless().run(move |application: &mut App| {
            gpui_kit::init(application);
            crate::register_bundled_themes(application);
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let (clean_window, clean_app) =
                    gpui_kit::open_window(WindowOptions::default(), application, |window, cx| {
                        cx.new(|view_cx| RichmarkApp::from_source(String::new(), window, view_cx))
                    })
                    .expect("open clean window");

                clean_window
                    .update(application, |_, window, application| {
                        let should_close = clean_app.update(application, |app, context| {
                            app.handle_window_should_close(window, context)
                        });
                        assert!(should_close);
                        assert!(!window.has_active_dialog(application));
                        assert!(clean_app.read(application).allow_window_close);
                    })
                    .expect("verify clean close");

                let (dirty_window, dirty_app) =
                    gpui_kit::open_window(WindowOptions::default(), application, |window, cx| {
                        cx.new(|view_cx| RichmarkApp::from_source(String::new(), window, view_cx))
                    })
                    .expect("open dirty window");

                let note_path = PathBuf::from("/tmp/richmark-close-test.md");
                dirty_window
                    .update(application, |_, window, application| {
                        dirty_app.update(application, |app, context| {
                            assert_eq!(
                                app.dispatch_command_in_window(
                                    AppCommand::OpenDocument {
                                        title: "richmark-close-test.md".to_owned(),
                                        source: "Initial".to_owned(),
                                        path: Some(note_path.clone()),
                                    },
                                    window,
                                    context,
                                ),
                                CommandOutcome::Executed,
                            );
                            assert_eq!(
                                app.dispatch_command_in_window(
                                    AppCommand::Editor(RichCommand::InsertText(" edit".to_owned())),
                                    window,
                                    context,
                                ),
                                CommandOutcome::Executed,
                            );
                            assert_eq!(
                                app.dispatch_command_in_window(AppCommand::NewTab, window, context),
                                CommandOutcome::Executed,
                            );
                            assert_eq!(
                                app.dispatch_command_in_window(
                                    AppCommand::Editor(RichCommand::InsertText(
                                        "Unsaved draft".to_owned(),
                                    )),
                                    window,
                                    context,
                                ),
                                CommandOutcome::Executed,
                            );

                            // Active session writes recovery snapshots for crash recovery.
                            let crash_plan = app.collect_native_state_plan(context, true);
                            assert_eq!(crash_plan.save_snapshots.len(), 2);
                            assert_eq!(crash_plan.active_recovery_ids.len(), 2);
                            assert_eq!(crash_plan.state.tabs.len(), 2);
                            assert!(
                                crash_plan
                                    .state
                                    .tabs
                                    .iter()
                                    .all(|tab| tab.recovery_id.is_some())
                            );

                            // Window close must refuse while dirty files remain and open the dialog.
                            assert!(!app.handle_window_should_close(window, context));
                            assert!(!app.allow_window_close);
                        });
                        assert!(window.has_active_dialog(application));
                        window.close_dialog(application);

                        // RequestCloseWindow (used by Linux TitleBar close button) also prompts.
                        dirty_app.update(application, |app, context| {
                            assert_eq!(
                                app.dispatch_command_in_window(
                                    AppCommand::RequestCloseWindow,
                                    window,
                                    context,
                                ),
                                CommandOutcome::Executed,
                            );
                            assert!(!app.allow_window_close);
                        });
                        assert!(window.has_active_dialog(application));
                        window.close_dialog(application);

                        // Discarding on close approves shutdown and strips all recovery snapshots.
                        dirty_app.update(application, |app, context| {
                            assert_eq!(
                                app.dispatch_command_in_window(
                                    AppCommand::DiscardAndCloseWindow,
                                    window,
                                    context,
                                ),
                                CommandOutcome::Executed,
                            );
                            assert!(app.allow_window_close);

                            let shutdown_plan =
                                app.collect_native_state_plan(context, !app.allow_window_close);
                            assert!(shutdown_plan.save_snapshots.is_empty());
                            assert!(shutdown_plan.active_recovery_ids.is_empty());
                            assert_eq!(shutdown_plan.remove_snapshot_ids.len(), 2);
                            assert_eq!(shutdown_plan.state.tabs.len(), 1);
                            assert_eq!(shutdown_plan.state.tabs[0].path, Some(note_path));
                            assert_eq!(shutdown_plan.state.tabs[0].recovery_id, None);
                        });
                    })
                    .expect("verify dirty close and clean shutdown");
            }));
            finished.send(outcome).expect("report headless test result");
            application
                .spawn(async move |application| {
                    application.update(|application| application.quit());
                })
                .detach();
        });
        if let Err(failure) = result.recv().expect("headless test result") {
            std::panic::resume_unwind(failure);
        }
    }
}
