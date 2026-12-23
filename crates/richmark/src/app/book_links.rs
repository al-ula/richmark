//! App-level book indexing, wikilink/local link activation, note creation, rename rewriting,
//! and back/forward navigation history across all storage backends.

mod navigation;
mod rename;

use crate::RichmarkApp;
use crate::book::{BacklinkEntry, BookIndex, LocalLinkResolution};
use crate::document_tab::DocumentTab;
use crate::markdown::codec::{decode_wikilink_href, split_wikilink_target};
use crate::storage::{VfsPath, WriteCondition};
use gpui_kit::component::{WindowExt as _, notification::Notification};
use gpui_kit::{App, Context, SharedString};
use gpui_rich::model::command::{CommandOutcome, CommandSource, RichCommand};
use std::sync::Arc;

struct WikilinkErrorToast;

#[derive(Clone, Debug)]
pub(crate) enum OpenDestination {
    Heading(String),
    SourceOffset(usize),
}

impl RichmarkApp {
    /// Returns incoming backlinks targeting the active document inside the open book.
    pub(crate) fn active_backlinks(&self) -> Vec<BacklinkEntry> {
        let Some(index) = self.book_index.get() else {
            return Vec::new();
        };
        let Some(active_location) = self.active_tab().and_then(DocumentTab::location) else {
            return Vec::new();
        };
        let Some(vfs_path) = index.relative_path_for(active_location) else {
            return Vec::new();
        };
        index.backlinks(&vfs_path).to_vec()
    }

    /// Rebuilds the recursive [`BookIndex`] asynchronously from the currently active backend.
    pub(crate) fn refresh_book_index(&mut self, context: &mut Context<Self>) {
        let Some(directory) = self.open_directory.as_ref() else {
            self.book_index.set(None);
            self.notify_all_editor_views(context);
            return;
        };

        let backend = Arc::clone(directory.backend());
        let expected_location = directory.location().clone();
        context
            .spawn(async move |weak_app, async_app| {
                let index = match BookIndex::scan_backend(backend).await {
                    Ok(index) => index,
                    Err(error) => {
                        #[cfg(not(target_family = "wasm"))]
                        eprintln!("richmark: failed to index book: {error}");
                        #[cfg(target_family = "wasm")]
                        log::error!("richmark: failed to index book: {error}");
                        return;
                    }
                };

                let _ = weak_app.update(async_app, |app, context| {
                    let still_matches = app
                        .open_directory
                        .as_ref()
                        .is_some_and(|directory| directory.location() == &expected_location);
                    if !still_matches {
                        return;
                    }
                    app.book_index.set(Some(Arc::new(index)));
                    for tab in &app.tabs {
                        if let Some(view) = tab.document_view() {
                            view.update(context, |view, view_context| {
                                view.clear_asset_cache(view_context);
                            });
                        }
                    }
                    app.notify_all_editor_views(context);
                    context.notify();
                });
            })
            .detach();
    }

    /// Incrementally updates a single note inside the active [`BookIndex`] snapshot.
    pub(crate) fn update_book_index_note(
        &mut self,
        path: &VfsPath,
        source: &str,
        context: &mut Context<Self>,
    ) {
        let Some(current) = self.book_index.get() else {
            return;
        };
        if path.is_root() {
            return;
        }
        let expected_location = current.storage().clone();
        let owned_path = path.clone();
        let owned_source = source.to_owned();
        context
            .spawn(async move |weak_app, async_app| {
                #[cfg(not(target_family = "wasm"))]
                let updated = async_app
                    .background_executor()
                    .spawn(async move { current.with_updated_note(&owned_path, &owned_source) })
                    .await;
                #[cfg(target_family = "wasm")]
                let updated = current.with_updated_note(&owned_path, &owned_source);

                let _ = weak_app.update(async_app, |app, context| {
                    let still_matches = app
                        .open_directory
                        .as_ref()
                        .is_some_and(|directory| directory.location() == &expected_location);
                    if !still_matches {
                        return;
                    }
                    app.book_index.set(Some(Arc::new(updated)));
                    app.notify_all_editor_views(context);
                    context.notify();
                });
            })
            .detach();
    }

    pub(crate) fn notify_all_editor_views(&self, context: &mut Context<Self>) {
        for tab in &self.tabs {
            if let Some(view) = tab.document_view() {
                view.update(context, |_view, view_context| {
                    view_context.notify();
                });
            }
        }
    }

    /// Handles a link activated directly inside an editor view (does not re-dispatch
    /// `RichCommand::OpenLink` for external URIs, since `gpui-rich` already handles those).
    pub(crate) fn handle_editor_link_activated(
        &mut self,
        href: String,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        if !self.policy.allows_user_command_id("richmark.activate_link") {
            return CommandOutcome::RejectedByPolicy;
        }
        self.activate_link_internal(href, false, CommandSource::User, context)
    }

    /// Handles an explicit `AppCommand::ActivateLink` invocation (including external URIs).
    pub(crate) fn activate_link_command(
        &mut self,
        href: String,
        source: CommandSource,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        self.activate_link_internal(href, true, source, context)
    }

    fn activate_link_internal(
        &mut self,
        href: String,
        forward_external: bool,
        source: CommandSource,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let trimmed = href.trim();
        if trimmed.is_empty() {
            return CommandOutcome::NoOp;
        }

        if let Some(wiki_target) = decode_wikilink_href(trimmed) {
            return self.activate_wikilink(wiki_target.to_owned(), source, context);
        }

        if trimmed.starts_with('#') {
            return self.jump_to_anchor_in_active_tab(trimmed, true, context);
        }

        if let Some(index) = self.book_index.get() {
            let active_vfs = self
                .active_tab()
                .and_then(DocumentTab::location)
                .and_then(|loc| index.relative_path_for(loc));
            if let Some(LocalLinkResolution::Note { path, heading }) =
                index.resolve_local_href(trimmed, active_vfs.as_ref())
            {
                self.record_current_navigation_location(context);
                let target_location = index.document_location(&path);
                return self.open_location_at_destination(
                    target_location,
                    heading.map(OpenDestination::Heading),
                    false,
                    context,
                );
            }
        }

        if forward_external {
            let Some(view) = self.active_tab().and_then(DocumentTab::document_view) else {
                return CommandOutcome::Unsupported;
            };
            return view.update(context, |view, view_context| match source {
                CommandSource::User => {
                    view.dispatch_command(RichCommand::OpenLink(href), view_context)
                }
                CommandSource::Programmatic => {
                    view.dispatch_programmatic_command(RichCommand::OpenLink(href), view_context)
                }
            });
        }

        CommandOutcome::NoOp
    }

    fn activate_wikilink(
        &mut self,
        raw_target: String,
        source: CommandSource,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let (note_part, heading_part) = split_wikilink_target(&raw_target);
        if note_part.is_empty() {
            let Some(heading) = heading_part else {
                return CommandOutcome::NoOp;
            };
            let fragment = format!("#{heading}");
            return self.jump_to_anchor_in_active_tab(&fragment, true, context);
        }

        let Some(index) = self.book_index.get() else {
            self.report_wikilink_error(
                "Open a folder to follow wikilinks to other notes.",
                context,
            );
            return CommandOutcome::Cancelled;
        };
        let active_location = self.active_tab().and_then(DocumentTab::location);
        let Some(active_vfs) = active_location.and_then(|loc| index.relative_path_for(loc)) else {
            let message = if active_location.is_some() {
                "This file is outside the open folder."
            } else {
                "Save this file in the open folder to follow wikilinks."
            };
            self.report_wikilink_error(message, context);
            return CommandOutcome::Cancelled;
        };
        match index.resolve_local_href(&format!("wikilink:{raw_target}"), Some(&active_vfs)) {
            Some(LocalLinkResolution::SameDocumentAnchor(anchor)) => {
                self.jump_to_anchor_in_active_tab(&anchor, true, context)
            }
            Some(LocalLinkResolution::Note { path, heading }) => {
                self.record_current_navigation_location(context);
                let target_location = index.document_location(&path);
                self.open_location_at_destination(
                    target_location,
                    heading.map(OpenDestination::Heading),
                    false,
                    context,
                )
            }
            Some(LocalLinkResolution::MissingWikilink {
                planned: Some(planned),
                ..
            }) => {
                let create_blocked = self.policy.book.is_some_and(|actions| !actions.create)
                    || (source == CommandSource::User
                        && !self
                            .policy
                            .allows_user_command_id("richmark.create_book_note"));
                if create_blocked {
                    self.report_wikilink_error(
                        format!("Wikilink target \"{raw_target}\" was not found."),
                        context,
                    );
                    return CommandOutcome::RejectedByPolicy;
                }
                self.prompt_create_book_note(planned.path, planned.relative_path, context);
                CommandOutcome::Executed
            }
            Some(LocalLinkResolution::MissingWikilink { planned: None, .. }) | None => {
                self.report_wikilink_error(
                    format!("Wikilink target \"{raw_target}\" is outside the open folder."),
                    context,
                );
                CommandOutcome::Cancelled
            }
        }
    }

    fn prompt_create_book_note(
        &self,
        path: VfsPath,
        relative_path: String,
        context: &mut Context<Self>,
    ) {
        let window = self.window;
        let weak_app = context.entity().downgrade();
        context.defer(move |application| {
            if let Err(error) = window.update(application, |_, window, application| {
                crate::chrome::open_create_note_dialog(
                    weak_app.clone(),
                    path,
                    relative_path,
                    window,
                    application,
                );
            }) {
                #[cfg(not(target_family = "wasm"))]
                eprintln!("richmark: could not open create-note dialog: {error}");
                #[cfg(target_family = "wasm")]
                log::error!("richmark: could not open create-note dialog: {error}");
            }
        });
    }

    /// Creates a missing note inside the open directory root and opens it in a permanent tab.
    pub(crate) fn create_book_note(
        &mut self,
        path: VfsPath,
        relative_path: String,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(directory) = self.open_directory.as_ref() else {
            self.report_info("Open a folder to create a wikilink note.", context);
            return CommandOutcome::Cancelled;
        };
        if path.is_root() {
            return CommandOutcome::Cancelled;
        }
        let backend = Arc::clone(directory.backend());
        let expected_location = directory.location().clone();

        context
            .spawn(async move |weak_app, async_app| {
                if let Some(parent) = path.parent()
                    && !parent.is_root()
                    && let Err(error) = backend.create_dir(&parent, true).await
                {
                    let _ = weak_app.update(async_app, |app, context| {
                        app.report_error(
                            format!("Could not create folder for {relative_path}: {error}"),
                            context,
                        );
                    });
                    return;
                }

                if backend.stat(&path).await.is_err()
                    && let Err(error) = backend
                        .write_file(&path, Vec::new(), WriteCondition::CreateNew)
                        .await
                {
                    let _ = weak_app.update(async_app, |app, context| {
                        app.report_error(
                            format!("Could not create {relative_path}: {error}"),
                            context,
                        );
                    });
                    return;
                }

                let _ = weak_app.update(async_app, |app, context| {
                    if app
                        .open_directory
                        .as_ref()
                        .is_some_and(|dir| dir.location() == &expected_location)
                    {
                        app.refresh_directory(context);
                    }
                    app.update_book_index_note(&path, "", context);
                    app.record_current_navigation_location(context);
                    app.open_entry(path, false, context);
                });
            })
            .detach();
        CommandOutcome::Executed
    }

    fn push_notification(&self, notification: Notification, context: &mut App) {
        let window = self.window;
        context.defer(move |context| {
            if let Err(error) = window.update(context, |_, window, context| {
                window.push_notification(notification, context);
            }) {
                #[cfg(not(target_family = "wasm"))]
                eprintln!("richmark: could not show notification: {error}");
                #[cfg(target_family = "wasm")]
                log::error!("richmark: could not show notification: {error}");
            }
        });
    }

    pub(crate) fn report_info(&self, message: impl Into<SharedString>, context: &mut App) {
        self.push_notification(Notification::info(message), context);
    }

    fn report_wikilink_error(&self, message: impl Into<SharedString>, context: &mut App) {
        self.push_notification(
            Notification::error(message).id::<WikilinkErrorToast>(),
            context,
        );
    }
}
