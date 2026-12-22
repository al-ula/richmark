use crate::RichmarkApp;
use crate::app::{commands::AppCommand, persistence};
use crate::directory_tree::OpenDirectory;
use crate::options::{PreparedRichmarkOptions, PreparedWorkspace};
use crate::storage::{DocumentLocation, StorageRegistry};
use gpui_kit::{Context, Window};
use std::sync::Arc;

impl RichmarkApp {
    /// Creates an app window using prepared host configuration.
    pub fn new_configured(
        options: PreparedRichmarkOptions,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> Self {
        let mut app = match options.workspace {
            PreparedWorkspace::Standalone => {
                let mut settings = persistence::load_settings();
                for command in &options.initial_settings {
                    match command {
                        AppCommand::SetLaunchBehavior(behavior) => {
                            settings.launch_behavior = *behavior
                        }
                        AppCommand::SetLaunchTargetsOverrideSession(override_session) => {
                            settings.launch_targets_override_session = *override_session;
                        }
                        _ => {}
                    }
                }
                let state = persistence::load_state();
                persistence::apply_persisted_themes_and_settings(&settings, context);
                Self::new_persisted_with_policy(settings, state, options.policy, window, context)
            }
            _ => {
                let mut app = Self::from_source(String::new(), window, context);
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
        for command in options.initial_settings {
            app.execute_command(command, context);
        }
        app.focus_active_editor(window, context);
        app
    }
}
