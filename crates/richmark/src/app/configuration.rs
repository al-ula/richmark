use crate::RichmarkApp;
use crate::app::{commands::AppCommand, persistence};
use crate::directory_tree::OpenDirectory;
use crate::options::{PreparedRichmarkOptions, PreparedWorkspace, UiPatch, UiStateUpdate};
use crate::storage::{DocumentLocation, StorageRegistry};
use gpui_kit::{Context, Window};
use gpui_rich::model::command::CommandSource;
use std::sync::Arc;

impl RichmarkApp {
    /// Creates an app window using prepared host configuration.
    pub fn new_configured(
        options: PreparedRichmarkOptions,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> Self {
        let startup_behavior =
            options
                .initial_settings
                .iter()
                .rev()
                .find_map(|command| match command {
                    AppCommand::SetLaunchBehavior(behavior) => Some(*behavior),
                    _ => None,
                });
        let mut app = match options.workspace {
            PreparedWorkspace::Standalone => {
                let mut settings = persistence::load_settings();
                if let Some(behavior) = startup_behavior {
                    settings.launch_behavior = behavior;
                }
                for command in &options.initial_settings {
                    if let AppCommand::SetLaunchTargetsOverrideSession(override_session) = command {
                        settings.launch_targets_override_session = *override_session;
                    }
                }
                let state = persistence::load_state();
                persistence::apply_persisted_themes_and_settings(&settings, context);
                Self::new_persisted_with_policy(settings, state, options.policy, window, context)
            }
            _ => {
                let mut app =
                    Self::new_at_launch(startup_behavior.unwrap_or_default(), window, context);
                app.policy = options.policy;
                app
            }
        };
        match options.workspace {
            PreparedWorkspace::Standalone => {}
            PreparedWorkspace::Memory => app.initialize_memory_workspace(context),
            PreparedWorkspace::Bound {
                backend,
                entries,
                initial_document,
            } => {
                app.storage_registry = StorageRegistry::bound(Arc::clone(&backend));
                let directory = OpenDirectory::from_root_entries(backend, entries);
                let location = directory.location().clone();
                app.apply_open_directory(directory, None, false, context);
                if let Some(document) = initial_document {
                    let title = document.path.file_name().unwrap_or("Untitled").to_owned();
                    app.open_document_with_preview(
                        title,
                        Some(DocumentLocation::entry(location, document.path)),
                        document.source,
                        document.revision,
                        false,
                        document.read_only,
                        context,
                    );
                }
            }
        }
        app.apply_ui_state(options.initial_ui_state);
        for command in options.initial_settings {
            app.execute_command(command, CommandSource::Programmatic, context);
        }
        app.reconcile_ui_state();
        app.sync_disabled_commands_to_tabs(context);
        app.focus_active_editor(window, context);
        app
    }

    /// Updates chrome visibility and feature customization at runtime.
    pub fn update_ui(&mut self, patch: UiPatch, context: &mut Context<Self>) {
        let state = self.policy.ui.apply_patch(patch);
        self.apply_ui_state(state);
        self.reconcile_ui_state();
        context.notify();
    }

    /// Replaces the set of user-disabled command identifiers at runtime and syncs open tabs.
    pub fn set_disabled_commands(
        &mut self,
        commands: impl IntoIterator<Item = String>,
        context: &mut Context<Self>,
    ) {
        self.policy.set_disabled_commands(commands);
        self.sync_disabled_commands_to_tabs(context);
        context.notify();
    }

    fn apply_ui_state(&mut self, state: UiStateUpdate) {
        if let Some(panel) = state.sidebar_panel
            && self.policy.ui.sidebar.allows_panel(panel)
        {
            self.sidebar_panel = panel;
        }
        if let Some(open) = state.sidebar_open {
            self.sidebar_open = open && self.policy.ui.sidebar.is_available();
        }
        if state.footer_visible == Some(true) {
            self.footer_visible = true;
        }
    }

    fn reconcile_ui_state(&mut self) {
        if !self.policy.ui.sidebar.is_available() {
            self.sidebar_open = false;
        } else if let Some(resolved) = self.policy.ui.sidebar.resolve_panel(self.sidebar_panel) {
            self.sidebar_panel = resolved;
        }
    }
}
