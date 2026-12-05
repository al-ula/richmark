//! Native filesystem watcher for the user themes directory.

use super::reload_directory_themes;
use crate::RichmarkApp;
use async_channel::{Receiver, Sender};
use gpui_kit::{AnyWindowHandle, AppContext as _, Context, Task};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher as _};
use std::path::PathBuf;
use std::time::Duration;

/// Watches the native themes directory (or its parent config directory until created)
/// and notifies the app whenever theme JSON files are added, modified, or removed.
pub(crate) struct ThemeDirectoryWatcher {
    watcher: RecommendedWatcher,
    themes_directory: PathBuf,
    watching_themes_directory: bool,
    watching_parent_directory: Option<PathBuf>,
}

impl ThemeDirectoryWatcher {
    pub(crate) fn new(themes_directory: PathBuf) -> notify::Result<(Self, Receiver<()>)> {
        let (sender, receiver) = async_channel::unbounded();
        let watcher = create_theme_watcher(sender)?;
        let mut instance = Self {
            watcher,
            themes_directory,
            watching_themes_directory: false,
            watching_parent_directory: None,
        };
        instance.sync();
        Ok((instance, receiver))
    }

    pub(crate) fn sync(&mut self) {
        if self.themes_directory.is_dir() {
            if !self.watching_themes_directory {
                match self
                    .watcher
                    .watch(&self.themes_directory, RecursiveMode::NonRecursive)
                {
                    Ok(()) => {
                        self.watching_themes_directory = true;
                        if let Some(parent_directory) = self.watching_parent_directory.take()
                            && let Err(error) = self.watcher.unwatch(&parent_directory)
                        {
                            eprintln!(
                                "richmark: failed to unwatch {}: {error}",
                                parent_directory.display()
                            );
                        }
                    }
                    Err(error) => {
                        eprintln!(
                            "richmark: failed to watch themes directory {}: {error}",
                            self.themes_directory.display()
                        );
                    }
                }
            }
            return;
        }

        if self.watching_themes_directory {
            self.watching_themes_directory = false;
            if let Err(error) = self.watcher.unwatch(&self.themes_directory) {
                eprintln!(
                    "richmark: failed to unwatch themes directory {}: {error}",
                    self.themes_directory.display()
                );
            }
        }

        if self.watching_parent_directory.is_none()
            && let Some(parent_directory) = self.themes_directory.parent()
            && parent_directory.is_dir()
        {
            match self
                .watcher
                .watch(parent_directory, RecursiveMode::NonRecursive)
            {
                Ok(()) => {
                    self.watching_parent_directory = Some(parent_directory.to_path_buf());
                }
                Err(error) => {
                    eprintln!(
                        "richmark: failed to watch config directory {}: {error}",
                        parent_directory.display()
                    );
                }
            }
        }
    }
}

fn create_theme_watcher(sender: Sender<()>) -> notify::Result<RecommendedWatcher> {
    notify::recommended_watcher(
        move |event_result: notify::Result<Event>| match event_result {
            Ok(event) => {
                if is_relevant_theme_event(&event.kind)
                    && let Err(error) = sender.try_send(())
                    && !error.is_closed()
                {
                    eprintln!("richmark: failed to forward theme watch event: {error}");
                }
            }
            Err(error) => {
                eprintln!("richmark: theme watcher error: {error}");
            }
        },
    )
}

fn is_relevant_theme_event(kind: &EventKind) -> bool {
    matches!(
        kind,
        EventKind::Create(_)
            | EventKind::Modify(_)
            | EventKind::Remove(_)
            | EventKind::Any
            | EventKind::Other
    )
}

pub(crate) fn spawn_theme_watch_task(
    receiver: Receiver<()>,
    window_handle: AnyWindowHandle,
    context: &mut Context<RichmarkApp>,
) -> Task<()> {
    context.spawn(async move |weak_app, async_app| {
        while receiver.recv().await.is_ok() {
            async_app
                .background_executor()
                .timer(Duration::from_millis(80))
                .await;
            while receiver.try_recv().is_ok() {}

            let update_result =
                async_app.update_window(window_handle, |_root, window, application| {
                    let Some(entity) = weak_app.upgrade() else {
                        return;
                    };
                    entity.update(application, |app, app_context| {
                        app.sync_theme_directory_watcher();
                        if reload_directory_themes(app_context) {
                            app_context.notify();
                            window.refresh();
                        }
                    });
                });
            if update_result.is_err() {
                break;
            }
        }
    })
}
