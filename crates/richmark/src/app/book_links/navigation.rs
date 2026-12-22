//! Link navigation history and destination jumping across tabs and book notes.

use super::OpenDestination;
use crate::RichmarkApp;
use crate::book::NavigationLocation;
use crate::document_tab::{DocumentTab, decode_text_bytes, resolve_heading_anchor_offset};
use crate::storage::DocumentLocation;
use gpui_kit::{App, Context};
use gpui_rich::model::command::CommandOutcome;
use std::sync::Arc;

impl RichmarkApp {
    pub(super) fn jump_to_anchor_in_active_tab(
        &mut self,
        fragment: &str,
        record_history: bool,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(tab) = self.active_tab() else {
            return CommandOutcome::Unsupported;
        };
        let Some(offset) = tab
            .source(context)
            .and_then(|source| resolve_heading_anchor_offset(source, fragment))
        else {
            return CommandOutcome::NoOp;
        };
        if record_history {
            self.record_current_navigation_location(context);
        }
        let Some(view) = self.active_tab().and_then(DocumentTab::document_view) else {
            return CommandOutcome::Unsupported;
        };
        view.update(context, |view, view_context| {
            view.jump_to_source(offset, view_context);
        });
        context.notify();
        CommandOutcome::Executed
    }

    fn current_navigation_location(&self, context: &App) -> Option<NavigationLocation> {
        let tab = self.active_tab()?;
        Some(NavigationLocation {
            location: tab.location().cloned(),
            tab_id: Some(tab.id()),
            source_offset: tab.cursor_byte_offset(context),
        })
    }

    pub(super) fn record_current_navigation_location(&mut self, context: &App) {
        if let Some(location) = self.current_navigation_location(context) {
            self.navigation_history.record_jump(location);
        }
    }

    /// Jumps back to the previously recorded link navigation location.
    pub(crate) fn navigate_back(&mut self, context: &mut Context<Self>) -> CommandOutcome {
        let Some(current) = self.current_navigation_location(context) else {
            return CommandOutcome::NoOp;
        };
        let Some(target) = self.navigation_history.go_back(current) else {
            return CommandOutcome::NoOp;
        };
        self.jump_to_navigation_location(target, context)
    }

    /// Jumps forward to the next recorded link navigation location.
    pub(crate) fn navigate_forward(&mut self, context: &mut Context<Self>) -> CommandOutcome {
        let Some(current) = self.current_navigation_location(context) else {
            return CommandOutcome::NoOp;
        };
        let Some(target) = self.navigation_history.go_forward(current) else {
            return CommandOutcome::NoOp;
        };
        self.jump_to_navigation_location(target, context)
    }

    fn jump_to_navigation_location(
        &mut self,
        location: NavigationLocation,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        if let Some(doc_location) = location.location {
            return self.open_location_at_destination(
                doc_location,
                Some(OpenDestination::SourceOffset(location.source_offset)),
                false,
                context,
            );
        }

        if let Some(tab_id) = location.tab_id
            && let Some(index) = self.tabs.iter().position(|tab| tab.id() == tab_id)
        {
            self.active_tab_index = index;
            if let Some(view) = self.tabs.get(index).and_then(DocumentTab::document_view) {
                view.update(context, |view, view_context| {
                    view.jump_to_source(location.source_offset, view_context);
                });
            }
            context.notify();
            return CommandOutcome::Executed;
        }

        CommandOutcome::NoOp
    }

    /// Opens `location` (or focuses an already-open tab) and jumps to `destination` once loaded.
    pub(crate) fn open_location_at_destination(
        &mut self,
        location: DocumentLocation,
        destination: Option<OpenDestination>,
        preview: bool,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        if let Some(existing_index) = self.tabs.iter().position(|tab| {
            tab.location()
                .is_some_and(|existing| existing.same_document(&location))
        }) {
            if !preview && let Some(tab) = self.tabs.get(existing_index) {
                tab.promote_preview();
            }
            self.active_tab_index = existing_index;
            if let Some(dest) = destination {
                self.apply_open_destination_to_active_tab(dest, context);
            }
            context.notify();
            return CommandOutcome::Executed;
        }

        if let Some(directory) = self.open_directory.as_ref()
            && let Some(vfs_path) = location.relative_to(directory.location())
            && !vfs_path.is_root()
        {
            let backend = Arc::clone(directory.backend());
            let target_location =
                DocumentLocation::entry(directory.location().clone(), vfs_path.clone());
            context
                .spawn(async move |weak_app, async_app| {
                    let result = backend.read_file(&vfs_path).await;
                    let _ = weak_app.update(async_app, |app, context| {
                        if let Some(existing_index) = app.tabs.iter().position(|tab| {
                            tab.location()
                                .is_some_and(|existing| existing.same_document(&target_location))
                        }) {
                            if !preview && let Some(tab) = app.tabs.get(existing_index) {
                                tab.promote_preview();
                            }
                            app.active_tab_index = existing_index;
                            if let Some(dest) = destination {
                                app.apply_open_destination_to_active_tab(dest, context);
                            }
                            context.notify();
                            return;
                        }

                        let loaded = match result {
                            Ok(loaded) => loaded,
                            Err(error) => {
                                app.report_error(
                                    format!(
                                        "Could not open {}: {error}",
                                        vfs_path.display_or_root()
                                    ),
                                    context,
                                );
                                return;
                            }
                        };
                        let title = vfs_path.file_name().unwrap_or("Untitled").to_owned();
                        match decode_text_bytes(loaded.bytes) {
                            Some(source) => {
                                app.open_document_with_preview(
                                    title,
                                    Some(target_location),
                                    source,
                                    loaded.metadata.revision,
                                    preview,
                                    loaded.metadata.read_only,
                                    context,
                                );
                                if let Some(dest) = destination {
                                    app.apply_open_destination_to_active_tab(dest, context);
                                }
                            }
                            None => {
                                app.open_binary_tab(title, Some(target_location), preview, context);
                            }
                        }
                        app.persist_state_now(context);
                    });
                })
                .detach();
            return CommandOutcome::Executed;
        }

        #[cfg(not(target_family = "wasm"))]
        if let Some(path) = location.native_path() {
            let read_path = path.clone();
            context
                .spawn(async move |weak_app, async_app| {
                    let result = async_app
                        .background_executor()
                        .spawn(async move {
                            let bytes = std::fs::read(&read_path)?;
                            let read_only = super::super::files::io::is_path_read_only(&read_path);
                            Ok::<(Vec<u8>, bool), std::io::Error>((bytes, read_only))
                        })
                        .await;

                    if let Err(error) = weak_app.update(async_app, |app, context| {
                        let (bytes, read_only) = match result {
                            Ok(loaded) => loaded,
                            Err(error) => {
                                app.report_error(
                                    format!("Could not open {}: {error}", path.display()),
                                    context,
                                );
                                return;
                            }
                        };
                        let title = path
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or("Untitled")
                            .to_owned();
                        match decode_text_bytes(bytes) {
                            Some(source) => {
                                app.open_document_with_preview(
                                    title,
                                    Some(location),
                                    source,
                                    None,
                                    preview,
                                    read_only,
                                    context,
                                );
                                if let Some(dest) = destination {
                                    app.apply_open_destination_to_active_tab(dest, context);
                                }
                            }
                            None => {
                                app.open_binary_tab(title, Some(location), preview, context);
                                app.record_recent_file(path);
                            }
                        }
                        app.persist_state_now(context);
                    }) {
                        eprintln!("richmark: could not apply opened file: {error}");
                    }
                })
                .detach();
            return CommandOutcome::Executed;
        }

        CommandOutcome::NoOp
    }

    fn apply_open_destination_to_active_tab(
        &self,
        destination: OpenDestination,
        context: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let target_offset = match destination {
            OpenDestination::SourceOffset(offset) => Some(offset),
            OpenDestination::Heading(heading) => tab
                .source(context)
                .and_then(|source| resolve_heading_anchor_offset(source, &format!("#{heading}"))),
        };
        if let (Some(offset), Some(view)) = (target_offset, tab.document_view()) {
            view.update(context, |editor, editor_context| {
                editor.jump_to_source(offset, editor_context);
            });
        }
    }
}
