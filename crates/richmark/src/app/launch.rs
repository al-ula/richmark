//! Applies native CLI [`LaunchConfig`] to a freshly created [`RichmarkApp`].

use super::commands::{AppCommand, SidebarPanel, ThemeSelection};
use super::files::io::is_path_read_only;
use super::persistence::{self, AppSettings, AppState, SessionLock};
use super::theme_settings;
use crate::RichmarkApp;
use crate::cli::{
    AppearanceOption, LaunchConfig, LaunchFileTarget, SidebarOption, SourceLocation, ViewMode,
};
use crate::document_tab::decode_text_bytes;
use gpui_kit::{AppContext as _, Context, Window};
use std::path::PathBuf;

enum LoadedLaunchTarget {
    FileText {
        path: PathBuf,
        source: String,
        file_read_only: bool,
        location: Option<SourceLocation>,
    },
    FileBinary {
        path: PathBuf,
    },
    FileError {
        path: PathBuf,
        message: String,
    },
    Stdin {
        source: String,
    },
}

impl RichmarkApp {
    /// Creates a new [`RichmarkApp`] and applies startup targets and options from `config`.
    pub fn from_launch_config(
        config: LaunchConfig,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> Self {
        let settings = persistence::load_settings();
        let state = persistence::load_state();
        let session_lock = persistence::try_acquire_session_lock();
        theme_settings::load_persisted_themes_and_settings(&settings, context);
        Self::from_launch_config_with_persistence(
            config,
            settings,
            state,
            session_lock,
            window,
            context,
        )
    }

    /// Creates a new [`RichmarkApp`] using preloaded `settings` and `state`, then applies `config`.
    pub fn from_launch_config_with_persistence(
        config: LaunchConfig,
        settings: AppSettings,
        state: AppState,
        session_lock: Option<SessionLock>,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> Self {
        let restore_plan = persistence::resolve_native_restore_plan(
            settings.launch_behavior,
            settings.launch_targets_override_session,
            !config.files.is_empty(),
            config.directory.is_some(),
        );
        let mut app = Self::new_at_launch(settings.launch_behavior, window, context);
        app.initialize_persistence(settings, state, restore_plan, session_lock, window, context);
        app.apply_launch_config(config, window, context);
        app
    }

    pub(crate) fn apply_launch_config(
        &mut self,
        config: LaunchConfig,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        let appearance = config.appearance.map(|option| match option {
            AppearanceOption::Auto => ThemeSelection::Auto,
            AppearanceOption::Light => ThemeSelection::Light,
            AppearanceOption::Dark => ThemeSelection::Dark,
        });
        if let Err(error) =
            theme_settings::apply_cli_theme(appearance, config.theme.as_deref(), context)
        {
            eprintln!("richmark: {error}");
            self.report_error(error, context);
        }

        if let Some(directory) = config.directory {
            self.dispatch_command(
                AppCommand::OpenDirectory(crate::storage::StorageLocation::Native {
                    path: directory,
                }),
                context,
            );
        }

        if let Some(sidebar) = config.sidebar {
            match sidebar {
                SidebarOption::Outline => {
                    self.dispatch_command(
                        AppCommand::SetSidebarPanel(SidebarPanel::Outline),
                        context,
                    );
                    self.dispatch_command(AppCommand::SetSidebarOpen(true), context);
                }
                SidebarOption::Files => {
                    self.dispatch_command(
                        AppCommand::SetSidebarPanel(SidebarPanel::Files),
                        context,
                    );
                    self.dispatch_command(AppCommand::SetSidebarOpen(true), context);
                }
                SidebarOption::Off => {
                    self.dispatch_command(AppCommand::SetSidebarOpen(false), context);
                }
            }
        }

        if config.files.is_empty() {
            if let Some(view_mode) = config.view_mode {
                self.dispatch_command(
                    AppCommand::SetSourceRevealed(view_mode == ViewMode::Source),
                    context,
                );
            }
            if config.read_only {
                self.dispatch_command(AppCommand::SetReadOnly(true), context);
            }
            return;
        }

        let files = config.files;
        let force_read_only = config.read_only;
        let view_mode = config.view_mode;
        let window_handle = window.window_handle();

        context
            .spawn(async move |weak_app, async_app| {
                let loaded_targets = async_app
                    .background_executor()
                    .spawn(async move { load_launch_targets(files) })
                    .await;

                let update_result =
                    async_app.update_window(window_handle, |_root, window, application| {
                        let Some(app_entity) = weak_app.upgrade() else {
                            return;
                        };
                        app_entity.update(application, |app, context| {
                            app.apply_loaded_launch_targets(
                                loaded_targets,
                                force_read_only,
                                view_mode,
                                window,
                                context,
                            );
                        });
                    });
                if let Err(error) = update_result {
                    eprintln!("richmark: failed to apply startup files: {error}");
                }
            })
            .detach();
    }

    fn apply_loaded_launch_targets(
        &mut self,
        targets: Vec<LoadedLaunchTarget>,
        force_read_only: bool,
        view_mode: Option<ViewMode>,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        let mut first_opened_index: Option<usize> = None;

        for target in targets {
            match target {
                LoadedLaunchTarget::FileText {
                    path,
                    source,
                    file_read_only,
                    location,
                } => {
                    let target_location = self.location_for_native_path(path.clone());
                    let existing_index = self.tabs.iter().position(|tab| {
                        tab.location()
                            .is_some_and(|existing| existing.same_document(&target_location))
                    });

                    if let Some(index) = existing_index {
                        self.active_tab_index = index;
                    } else {
                        let title = file_title_for_path(&path);
                        self.open_document_with_preview(
                            title,
                            Some(target_location),
                            source,
                            None,
                            false,
                            file_read_only || force_read_only,
                            context,
                        );
                    }
                    first_opened_index.get_or_insert(self.active_tab_index);
                    self.apply_launch_tab_overrides(view_mode, force_read_only, location, context);
                }
                LoadedLaunchTarget::FileBinary { path } => {
                    let target_location = self.location_for_native_path(path.clone());
                    let existing_index = self.tabs.iter().position(|tab| {
                        tab.location()
                            .is_some_and(|existing| existing.same_document(&target_location))
                    });
                    if let Some(index) = existing_index {
                        self.active_tab_index = index;
                    } else {
                        let title = file_title_for_path(&path);
                        self.open_binary_tab(title, Some(target_location), false, context);
                        self.record_recent_file(path);
                    }
                    first_opened_index.get_or_insert(self.active_tab_index);
                }
                LoadedLaunchTarget::FileError { path, message } => {
                    let error = format!("Could not open {}: {message}", path.display());
                    eprintln!("richmark: {error}");
                    self.report_error(error, context);
                }
                LoadedLaunchTarget::Stdin { source } => {
                    self.open_document_with_preview(
                        "stdin",
                        None,
                        source,
                        None,
                        false,
                        force_read_only,
                        context,
                    );
                    first_opened_index.get_or_insert(self.active_tab_index);
                    self.apply_launch_tab_overrides(view_mode, force_read_only, None, context);
                }
            }
        }

        if let Some(target_index) = first_opened_index {
            self.active_tab_index = target_index;
            self.focus_active_editor(window, context);
            context.notify();
            self.persist_state_now(context);
        }
    }

    fn apply_launch_tab_overrides(
        &mut self,
        view_mode: Option<ViewMode>,
        force_read_only: bool,
        location: Option<SourceLocation>,
        context: &mut Context<Self>,
    ) {
        if let Some(mode) = view_mode {
            self.dispatch_command(
                AppCommand::SetSourceRevealed(mode == ViewMode::Source),
                context,
            );
        }
        if force_read_only {
            self.dispatch_command(AppCommand::SetReadOnly(true), context);
        }
        if let Some(location) = location
            && let Some(offset) = self
                .active_tab()
                .and_then(|tab| tab.source(context))
                .map(|source| location.resolve_byte_offset(source))
        {
            self.dispatch_command(AppCommand::JumpToOffset(offset), context);
        }
    }
}

fn load_launch_targets(files: Vec<LaunchFileTarget>) -> Vec<LoadedLaunchTarget> {
    files
        .into_iter()
        .map(|target| match target {
            LaunchFileTarget::Existing { path, location } => match std::fs::read(&path) {
                Ok(bytes) => {
                    let file_read_only = is_path_read_only(&path);
                    match decode_text_bytes(bytes) {
                        Some(source) => LoadedLaunchTarget::FileText {
                            path,
                            source,
                            file_read_only,
                            location,
                        },
                        None => LoadedLaunchTarget::FileBinary { path },
                    }
                }
                Err(error) => LoadedLaunchTarget::FileError {
                    path,
                    message: error.to_string(),
                },
            },
            LaunchFileTarget::NewFile { path, location } => LoadedLaunchTarget::FileText {
                path,
                source: String::new(),
                file_read_only: false,
                location,
            },
            LaunchFileTarget::Stdin { source } => LoadedLaunchTarget::Stdin { source },
        })
        .collect()
}

fn file_title_for_path(path: &std::path::Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("Untitled")
        .to_owned()
}
