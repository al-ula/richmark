//! App-level book indexing, wikilink/local link activation, note creation, rename rewriting,
//! and back/forward navigation history.

#[cfg(not(target_family = "wasm"))]
mod rename;

use crate::RichmarkApp;
use crate::book::{BacklinkEntry, NavigationLocation};
#[cfg(not(target_family = "wasm"))]
use crate::book::{BookIndex, LocalLinkResolution};
#[cfg(not(target_family = "wasm"))]
use crate::directory_tree::normalize_path;
#[cfg(not(target_family = "wasm"))]
use crate::document_tab::decode_text_bytes;
use crate::document_tab::{DocumentTab, resolve_heading_anchor_offset};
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
                    app.notify_all_editor_views(context);
                    context.notify();
                }) {
                    eprintln!("richmark: could not apply book index update: {error}");
                }
            })
            .detach();
    }

    /// Incrementally updates a single note inside the active [`BookIndex`] snapshot.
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
        let updated = current.with_updated_note(&normalized, source);
        self.book_index.set(Some(Arc::new(updated)));
        self.notify_all_editor_views(context);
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
            self.report_info(
                "Open a folder in the desktop app to follow wikilinks.",
                context,
            );
            CommandOutcome::NoOp
        }

        #[cfg(not(target_family = "wasm"))]
        {
            let Some(index) = self.book_index.get() else {
                self.report_info("Open a folder to follow wikilinks to other notes.", context);
                return CommandOutcome::NoOp;
            };
            let active_path = self.active_tab_canonical_path();
            match index
                .resolve_local_href(&format!("wikilink:{raw_target}"), active_path.as_deref())
            {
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
                    self.report_error(
                        format!("Wikilink target \"{raw_target}\" is outside the open folder."),
                        context,
                    );
                    CommandOutcome::Cancelled
                }
            }
        }
    }

    fn jump_to_anchor_in_active_tab(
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
        #[cfg(not(target_family = "wasm"))]
        let path = tab.path().map(normalize_path);
        #[cfg(target_family = "wasm")]
        let path = tab.path().map(std::path::Path::to_path_buf);
        Some(NavigationLocation {
            path,
            tab_id: Some(tab.id()),
            source_offset: tab.cursor_byte_offset(context),
        })
    }

    fn record_current_navigation_location(&mut self, context: &App) {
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
        #[cfg(not(target_family = "wasm"))]
        if let Some(path) = location.path {
            return self.open_file_path_at_destination(
                path,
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

    /// Opens `path` (or focuses an already-open tab) and jumps to `destination` once loaded.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn open_file_path_at_destination(
        &mut self,
        path: PathBuf,
        destination: Option<OpenDestination>,
        preview: bool,
        context: &mut Context<Self>,
    ) -> CommandOutcome {
        let normalized_target = normalize_path(&path);

        if let Some(existing_index) = self.tabs.iter().position(|tab| {
            tab.path()
                .is_some_and(|tab_path| normalize_path(tab_path) == normalized_target)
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

        let read_path = path.clone();
        context
            .spawn(async move |weak_app, async_app| {
                let result = async_app
                    .background_executor()
                    .spawn(async move {
                        let bytes = std::fs::read(&read_path)?;
                        let read_only = super::files::io::is_path_read_only(&read_path);
                        Ok::<(Vec<u8>, bool), std::io::Error>((bytes, read_only))
                    })
                    .await;

                if let Err(error) = weak_app.update(async_app, |app, context| {
                    if let Some(existing_index) = app.tabs.iter().position(|tab| {
                        tab.path()
                            .is_some_and(|tab_path| normalize_path(tab_path) == normalized_target)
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
                        .to_string();

                    match decode_text_bytes(bytes) {
                        Some(source) => {
                            app.open_document_with_preview(
                                title,
                                Some(path),
                                source,
                                preview,
                                read_only,
                                context,
                            );
                            if let Some(dest) = destination {
                                app.apply_open_destination_to_active_tab(dest, context);
                            }
                        }
                        None => {
                            app.open_binary_tab(title, Some(path.clone()), preview, context);
                            app.record_recent_file(path);
                        }
                    }
                    app.persist_state_now(context);
                }) {
                    eprintln!("richmark: could not apply opened file: {error}");
                }
            })
            .detach();
        CommandOutcome::Executed
    }

    #[cfg(not(target_family = "wasm"))]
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

    pub(crate) fn report_info(&self, message: impl Into<SharedString>, context: &mut App) {
        let window = self.window;
        let message = message.into();
        context.defer(move |context| {
            if let Err(error) = window.update(context, |_, window, context| {
                window.push_notification(Notification::info(message), context);
            }) {
                #[cfg(not(target_family = "wasm"))]
                eprintln!("richmark: could not show info notification: {error}");
                #[cfg(target_family = "wasm")]
                log::error!("richmark: could not show info notification: {error}");
            }
        });
    }
}
