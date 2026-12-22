//! App-level book indexing, wikilink/local link activation, note creation, rename rewriting,
//! and back/forward navigation history.

mod navigation;
#[cfg(not(target_family = "wasm"))]
mod rename;

use crate::RichmarkApp;
use crate::book::BacklinkEntry;
#[cfg(not(target_family = "wasm"))]
use crate::book::{BookIndex, LocalLinkResolution};
#[cfg(not(target_family = "wasm"))]
use crate::directory_tree::normalize_path;
use crate::document_tab::DocumentTab;
use crate::markdown::codec::{decode_wikilink_href, split_wikilink_target};
use gpui_kit::component::{WindowExt as _, notification::Notification};
use gpui_kit::{App, Context, SharedString};
use gpui_rich::model::command::{CommandOutcome, RichCommand};
#[cfg(not(target_family = "wasm"))]
use std::fs::OpenOptions;
#[cfg(not(target_family = "wasm"))]
use std::path::{Path, PathBuf};
#[cfg(not(target_family = "wasm"))]
use std::sync::Arc;

struct WikilinkErrorToast;

#[cfg(not(target_family = "wasm"))]
#[derive(Clone, Debug)]
pub(crate) enum OpenDestination {
    Heading(String),
    SourceOffset(usize),
}

impl RichmarkApp {
    /// Returns incoming backlinks targeting the active document inside the open book.
    pub(crate) fn active_backlinks(&self) -> Vec<BacklinkEntry> {
        #[cfg(not(target_family = "wasm"))]
        {
            let Some(path) = self.active_tab_canonical_path() else {
                return Vec::new();
            };
            let Some(index) = self.book_index.get() else {
                return Vec::new();
            };
            index.backlinks(&path).to_vec()
        }
        #[cfg(target_family = "wasm")]
        {
            Vec::new()
        }
    }

    /// Rebuilds the recursive [`BookIndex`] asynchronously from the currently open directory root.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn refresh_book_index(&mut self, context: &mut Context<Self>) {
        let Some(root) = self
            .open_directory
            .as_ref()
            .map(|directory| directory.root().to_path_buf())
        else {
            self.book_index.set(None);
            self.notify_all_editor_views(context);
            return;
        };

        let expected_root = root.clone();
        context
            .spawn(async move |weak_app, async_app| {
                let scanned = async_app
                    .background_executor()
                    .spawn(async move { BookIndex::scan_directory(&root) })
                    .await;

                let index = match scanned {
                    Ok(index) => index,
                    Err(error) => {
                        eprintln!(
                            "richmark: failed to index book at {}: {error}",
                            expected_root.display()
                        );
                        return;
                    }
                };

                if let Err(error) = weak_app.update(async_app, |app, context| {
                    let still_matches = app
                        .open_directory
                        .as_ref()
                        .is_some_and(|directory| directory.root() == expected_root.as_path());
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
                }) {
                    eprintln!("richmark: could not apply book index update: {error}");
                }
            })
            .detach();
    }

    /// Incrementally updates a single note inside the active [`BookIndex`] snapshot on a
    /// background thread so saving never clones the full index on the UI thread.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn update_book_index_note(
        &mut self,
        path: &Path,
        source: &str,
        context: &mut Context<Self>,
    ) {
        let Some(current) = self.book_index.get() else {
            return;
        };
        let normalized = normalize_path(path);
        if !normalized.starts_with(current.root()) {
            return;
        }
        let expected_root = current.root().to_path_buf();
        let owned_source = source.to_owned();
        context
            .spawn(async move |weak_app, async_app| {
                let updated = async_app
                    .background_executor()
                    .spawn(async move { current.with_updated_note(&normalized, &owned_source) })
                    .await;
                if let Err(error) = weak_app.update(async_app, |app, context| {
                    let still_matches = app
                        .open_directory
                        .as_ref()
                        .is_some_and(|directory| directory.root() == expected_root.as_path());
                    if !still_matches {
                        return;
                    }
                    app.book_index.set(Some(Arc::new(updated)));
                    app.notify_all_editor_views(context);
                    context.notify();
                }) {
                    eprintln!("richmark: could not apply incremental book index update: {error}");
                }
            })
            .detach();
    }

    #[cfg(not(target_family = "wasm"))]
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
        self.activate_link_internal(href, false, context)
    }

    /// Handles an explicit `AppCommand::ActivateLink` invocation (including external URIs).
    pub(crate) fn activate_link_command(
        &mut self,
        href: String,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        self.activate_link_internal(href, true, context)
    }

    fn activate_link_internal(
        &mut self,
        href: String,
        forward_external: bool,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let trimmed = href.trim();
        if trimmed.is_empty() {
            return CommandOutcome::NoOp;
        }

        if let Some(wiki_target) = decode_wikilink_href(trimmed) {
            return self.activate_wikilink(wiki_target.to_owned(), context);
        }

        if trimmed.starts_with('#') {
            return self.jump_to_anchor_in_active_tab(trimmed, true, context);
        }

        #[cfg(not(target_family = "wasm"))]
        if let Some(index) = self.book_index.get() {
            let active_path = self.active_tab_canonical_path();
            if let Some(LocalLinkResolution::Note { path, heading }) =
                index.resolve_local_href(trimmed, active_path.as_deref())
            {
                self.record_current_navigation_location(context);
                return self.open_file_path_at_destination(
                    path,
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
            return view.update(context, |view, view_context| {
                view.dispatch_command(RichCommand::OpenLink(href), view_context)
            });
        }

        CommandOutcome::NoOp
    }

    fn activate_wikilink(
        &mut self,
        raw_target: String,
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

        #[cfg(target_family = "wasm")]
        {
            let _ = raw_target;
            self.report_wikilink_error(
                "Open a folder in the desktop app to follow wikilinks.",
                context,
            );
            CommandOutcome::Cancelled
        }

        #[cfg(not(target_family = "wasm"))]
        {
            let Some(index) = self.book_index.get() else {
                self.report_wikilink_error(
                    "Open a folder to follow wikilinks to other notes.",
                    context,
                );
                return CommandOutcome::Cancelled;
            };
            let active_path = self.active_tab_canonical_path();
            let Some(active_file) = active_path
                .as_deref()
                .filter(|path| index.contains_path(path))
            else {
                let message = if active_path.is_some() {
                    "This file is outside the open folder."
                } else {
                    "Save this file in the open folder to follow wikilinks."
                };
                self.report_wikilink_error(message, context);
                return CommandOutcome::Cancelled;
            };
            match index.resolve_local_href(&format!("wikilink:{raw_target}"), Some(active_file)) {
                Some(LocalLinkResolution::SameDocumentAnchor(anchor)) => {
                    self.jump_to_anchor_in_active_tab(&anchor, true, context)
                }
                Some(LocalLinkResolution::Note { path, heading }) => {
                    self.record_current_navigation_location(context);
                    self.open_file_path_at_destination(
                        path,
                        heading.map(OpenDestination::Heading),
                        false,
                        context,
                    )
                }
                Some(LocalLinkResolution::MissingWikilink {
                    planned: Some(planned),
                    ..
                }) => {
                    self.prompt_create_book_note(
                        planned.absolute_path,
                        planned.relative_path,
                        context,
                    );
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
    }

    #[cfg(not(target_family = "wasm"))]
    fn prompt_create_book_note(
        &self,
        absolute_path: PathBuf,
        relative_path: String,
        context: &mut Context<Self>,
    ) {
        let window = self.window;
        let weak_app = context.entity().downgrade();
        context.defer(move |application| {
            if let Err(error) = window.update(application, |_, window, application| {
                crate::chrome::open_create_note_dialog(
                    weak_app.clone(),
                    absolute_path,
                    relative_path,
                    window,
                    application,
                );
            }) {
                eprintln!("richmark: could not open create-note dialog: {error}");
            }
        });
    }

    /// Creates a missing note strictly inside the open directory root and opens it in a permanent tab.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn create_book_note(
        &mut self,
        path: PathBuf,
        relative_path: String,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(root) = self
            .open_directory
            .as_ref()
            .map(|directory| directory.root().to_path_buf())
        else {
            self.report_info("Open a folder to create a wikilink note.", context);
            return CommandOutcome::Cancelled;
        };

        let normalized_target = normalize_path(&path);
        if !normalized_target.starts_with(&root) {
            self.report_error(
                format!("Cannot create {relative_path} outside the open folder."),
                context,
            );
            return CommandOutcome::Cancelled;
        }

        if let Some(parent) = path.parent()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            self.report_error(
                format!("Could not create folder for {relative_path}: {error}"),
                context,
            );
            return CommandOutcome::Cancelled;
        }

        if !path.exists()
            && let Err(error) = OpenOptions::new().write(true).create_new(true).open(&path)
        {
            self.report_error(
                format!("Could not create {relative_path}: {error}"),
                context,
            );
            return CommandOutcome::Cancelled;
        }

        if let Some(directory) = self.open_directory.as_mut() {
            directory.refresh();
            let watched = directory.watched_directories();
            if let Some(watcher) = self.directory_watcher.as_mut() {
                watcher.sync_directories(&watched);
            }
        }
        self.update_book_index_note(&path, "", context);
        self.record_current_navigation_location(context);
        self.open_file_path(path, false, context)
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

    #[cfg(not(target_family = "wasm"))]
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
