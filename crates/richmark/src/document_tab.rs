//! Per-tab document state, editor initialization, and live document statistics.

use crate::flowchart::FlowchartBackend;
use crate::markdown::source::MarkdownSourcePresentation;
use crate::pickers::footnote::FootnotePickerExtension;
use crate::pickers::media::MediaPickerExtension;
use crate::pickers::table::TablePickerExtension;
use crate::slash_commands::RichmarkSlashExtension;
use gpui_kit::{App, AppContext as _, Context, Entity, SharedString, Subscription};
use gpui_rich::gpui::{
    extension::ExtensionRegistrationError,
    extensions::{mermaid::MermaidExtension, syntax::SyntaxHighlightExtension},
    view::{
        ConfigChange, LinkActivation, RichDocumentEvent, RichDocumentView, ThemeSource,
        ViewConfigPatch,
    },
};
use gpui_rich::model::source::SourceBuffer;
use std::path::{Path, PathBuf};
use std::{cell::Cell, rc::Rc};

/// Decision taken when a watched document's contents change on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternalChangeDecision {
    /// Disk contents match the active state or were already dismissed.
    NoOp,
    /// Document has no unsaved edits, so replace the editor buffer directly.
    AutoReload,
    /// Disk contents now match the user's edited buffer; clear dirty and conflict state.
    SyncClean,
    /// Disk contents reverted to the original saved snapshot; clear any pending conflict.
    ClearConflict,
    /// Document has unsaved edits that diverge from disk; show the conflict warning ribbon.
    ShowConflict,
}

/// Evaluates how an external disk update should affect a tab based on its current state.
pub fn decide_external_change(
    saved_source: &str,
    current_source: &str,
    disk_source: &str,
    pending_external_source: Option<&str>,
    dismissed_external_source: Option<&str>,
) -> ExternalChangeDecision {
    let is_dirty = current_source != saved_source;
    if !is_dirty {
        if disk_source == saved_source {
            if pending_external_source.is_some() {
                return ExternalChangeDecision::ClearConflict;
            }
            return ExternalChangeDecision::NoOp;
        }
        return ExternalChangeDecision::AutoReload;
    }

    if disk_source == current_source {
        return ExternalChangeDecision::SyncClean;
    }
    if disk_source == saved_source {
        if pending_external_source.is_some() {
            return ExternalChangeDecision::ClearConflict;
        }
        return ExternalChangeDecision::NoOp;
    }
    if dismissed_external_source == Some(disk_source) {
        return ExternalChangeDecision::NoOp;
    }
    if pending_external_source == Some(disk_source) {
        return ExternalChangeDecision::NoOp;
    }

    ExternalChangeDecision::ShowConflict
}

/// A Markdown heading entry shown in the document outline sidebar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineHeading {
    /// Heading depth from 1 (`#`) to 6 (`######`).
    pub level: u8,
    /// Display text of the heading without leading or trailing `#` markers.
    pub text: SharedString,
    /// Byte offset of the heading line start inside the active `SourceBuffer`.
    pub line_offset: usize,
    /// Byte offset of the heading text start right after the `#` marker and space.
    pub content_offset: usize,
}

/// Live cursor and size statistics computed from the active document's source buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(target_family = "wasm", derive(serde::Serialize))]
pub struct DocumentStats {
    /// One-based line number of the active cursor.
    pub line: usize,
    /// One-based Unicode scalar column of the active cursor.
    pub column: usize,
    /// Whitespace-delimited word count.
    pub words: usize,
    /// Unicode scalar character count.
    pub characters: usize,
}

impl Default for DocumentStats {
    fn default() -> Self {
        Self {
            line: 1,
            column: 1,
            words: 0,
            characters: 0,
        }
    }
}

/// Which document metric is shown in the footer status bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusMetric {
    /// Show whitespace-delimited word count.
    #[default]
    Words,
    /// Show Unicode scalar character count.
    Characters,
    /// Show both word and character counts.
    WordsAndCharacters,
}

impl StatusMetric {
    /// Advances to the next display mode in the cycle.
    pub fn next(self) -> Self {
        match self {
            Self::Words => Self::Characters,
            Self::Characters => Self::WordsAndCharacters,
            Self::WordsAndCharacters => Self::Words,
        }
    }

    /// Formats `stats` according to the active metric mode.
    pub fn format(self, stats: DocumentStats) -> String {
        match self {
            Self::Words => {
                let unit = if stats.words == 1 { "word" } else { "words" };
                format!("{} {unit}", stats.words)
            }
            Self::Characters => {
                let unit = if stats.characters == 1 {
                    "char"
                } else {
                    "chars"
                };
                format!("{} {unit}", stats.characters)
            }
            Self::WordsAndCharacters => format!("{}w · {}c", stats.words, stats.characters),
        }
    }
}

/// An open Markdown document tab with its own source-preserving editor view.
pub struct DocumentTab {
    id: u64,
    title: SharedString,
    path: Option<PathBuf>,
    is_untitled: bool,
    is_preview: Cell<bool>,
    saved_source: String,
    #[cfg(not(target_family = "wasm"))]
    save_generation: u64,
    pending_external_source: Option<String>,
    dismissed_external_source: Option<String>,
    document_view: Entity<RichDocumentView>,
    hard_break_markers: Rc<Cell<bool>>,
    _observer: Subscription,
    _link_subscription: Subscription,
}

impl DocumentTab {
    /// Creates a new document tab initialized with `title`, optional filesystem `path`, and exact UTF-8 `source`.
    pub fn new<V: 'static>(
        id: u64,
        title: impl Into<SharedString>,
        path: Option<PathBuf>,
        source: String,
        show_soft_breaks: bool,
        context: &mut Context<V>,
    ) -> Self {
        let saved_source = source.clone();
        let hard_break_markers = Rc::new(Cell::new(false));
        let document_view = context.new(|view_context| {
            let mut view = RichDocumentView::new_source(SourceBuffer::new(source), view_context);
            view.configure(
                ViewConfigPatch::new()
                    .with_theme(ConfigChange::Set(ThemeSource::FollowApp))
                    .with_link_activation(ConfigChange::Set(LinkActivation::SingleClick)),
                view_context,
            );
            view.set_source_presentation(
                Some(Box::new(
                    MarkdownSourcePresentation::default()
                        .with_visible_soft_breaks(show_soft_breaks)
                        .with_hard_break_markers(Rc::clone(&hard_break_markers)),
                )),
                view_context,
            );
            configure_document_view(&mut view, view_context);
            view.select_source(0, 0, view_context);
            view
        });

        let observer = context.observe(&document_view, |_app, _view, app_context| {
            app_context.notify();
        });
        let link_subscription = context.subscribe(
            &document_view,
            |_app, view, event: &RichDocumentEvent, app_context| {
                if let RichDocumentEvent::LinkActivated { href } = event
                    && href.starts_with('#')
                {
                    let target_offset = view
                        .read(app_context)
                        .source_buffer()
                        .and_then(|buffer| resolve_heading_anchor_offset(buffer.text(), href));
                    if let Some(offset) = target_offset {
                        view.update(app_context, |editor, editor_context| {
                            editor.jump_to_source(offset, editor_context);
                        });
                        app_context.notify();
                    }
                }
            },
        );

        Self {
            id,
            title: title.into(),
            path,
            is_untitled: false,
            is_preview: Cell::new(false),
            saved_source,
            #[cfg(not(target_family = "wasm"))]
            save_generation: 0,
            pending_external_source: None,
            dismissed_external_source: None,
            document_view,
            hard_break_markers,
            _observer: observer,
            _link_subscription: link_subscription,
        }
    }

    pub(crate) fn new_untitled<V: 'static>(
        id: u64,
        title: impl Into<SharedString>,
        source: String,
        show_soft_breaks: bool,
        context: &mut Context<V>,
    ) -> Self {
        let mut tab = Self::new(id, title, None, source, show_soft_breaks, context);
        tab.is_untitled = true;
        tab
    }

    pub(crate) fn is_empty_untitled(&self, context: &App) -> bool {
        self.is_untitled && self.source(context).is_some_and(str::is_empty)
    }

    /// Returns whether this tab is currently a preview tab, automatically promoting it
    /// to permanent once local edits occur.
    pub fn is_preview(&self, context: &App) -> bool {
        if self.is_preview.get() && self.is_dirty(context) {
            self.is_preview.set(false);
        }
        self.is_preview.get()
    }

    pub(crate) fn set_preview(&self, preview: bool) {
        self.is_preview.set(preview);
    }

    /// Promotes a preview tab to a permanent tab. Returns `true` if its state changed.
    pub(crate) fn promote_preview(&self) -> bool {
        self.is_preview.replace(false)
    }

    pub(crate) fn set_soft_breaks_visible<V: 'static>(
        &self,
        visible: bool,
        context: &mut Context<V>,
    ) {
        self.document_view.update(context, |view, view_context| {
            view.set_source_presentation(
                Some(Box::new(
                    MarkdownSourcePresentation::default()
                        .with_visible_soft_breaks(visible)
                        .with_hard_break_markers(Rc::clone(&self.hard_break_markers)),
                )),
                view_context,
            );
        });
    }

    pub(crate) fn set_hard_break_markers_visible<V: 'static>(
        &self,
        visible: bool,
        context: &mut Context<V>,
    ) {
        if self.hard_break_markers.replace(visible) != visible {
            self.document_view.update(context, |_, cx| cx.notify());
        }
    }

    pub(crate) fn set_source_revealed<V: 'static>(&self, revealed: bool, context: &mut Context<V>) {
        self.document_view.update(context, |view, view_context| {
            view.reveal_source(revealed, view_context);
            crate::app::syntax_theme::apply_source_mode_presentation(view, revealed, view_context);
        });
    }

    /// Stable identifier for this tab within the current window session.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Base document title without dirty prefix or app suffix.
    pub fn title(&self) -> &SharedString {
        &self.title
    }

    /// Filesystem path associated with this document tab, if opened from disk.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub(crate) fn suggested_save_name(&self) -> String {
        let name = Path::new(self.title.as_ref())
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("Untitled");
        if Path::new(name).extension().is_some() {
            name.to_owned()
        } else {
            format!("{name}.md")
        }
    }

    pub(crate) fn source<'a>(&self, context: &'a App) -> Option<&'a str> {
        self.document_view
            .read(context)
            .source_buffer()
            .map(|buffer| buffer.text())
    }

    pub(crate) fn record_saved_source(&mut self, source: String) {
        self.is_untitled = false;
        self.saved_source = source;
        self.pending_external_source = None;
        self.dismissed_external_source = None;
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn record_saved_path(&mut self, path: PathBuf, source: String) {
        if self.path.as_ref() != Some(&path) {
            if let Some(name) = path.file_name() {
                self.title = SharedString::from(name.to_string_lossy().into_owned());
            }
            self.path = Some(path);
        }
        self.save_generation += 1;
        self.record_saved_source(source);
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn save_generation(&self) -> u64 {
        self.save_generation
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn can_overwrite(&self, disk_source: &str) -> bool {
        disk_source == self.saved_source
            || self.dismissed_external_source.as_deref() == Some(disk_source)
    }

    /// Underlying editor entity for this tab.
    pub fn document_view(&self) -> &Entity<RichDocumentView> {
        &self.document_view
    }

    /// Returns whether the document has an unresolved external disk modification.
    pub fn has_external_change(&self) -> bool {
        self.pending_external_source.is_some()
    }

    /// Applies an external disk update, auto-reloading clean buffers or flagging a conflict.
    ///
    /// Returns `true` when the tab's visible state or buffer changed.
    pub fn apply_external_change<V: 'static>(
        &mut self,
        disk_source: String,
        context: &mut Context<V>,
    ) -> bool {
        let current_source = self
            .document_view
            .read(context)
            .source_buffer()
            .map(|buffer| buffer.text().to_string())
            .unwrap_or_default();

        match decide_external_change(
            &self.saved_source,
            &current_source,
            &disk_source,
            self.pending_external_source.as_deref(),
            self.dismissed_external_source.as_deref(),
        ) {
            ExternalChangeDecision::NoOp => false,
            ExternalChangeDecision::AutoReload => {
                self.replace_source(disk_source, context);
                true
            }
            ExternalChangeDecision::SyncClean => {
                self.record_saved_source(disk_source);
                true
            }
            ExternalChangeDecision::ClearConflict => {
                self.pending_external_source = None;
                self.dismissed_external_source = None;
                true
            }
            ExternalChangeDecision::ShowConflict => {
                self.pending_external_source = Some(disk_source);
                self.dismissed_external_source = None;
                true
            }
        }
    }

    /// Replaces the tab's buffer with the latest external disk contents, discarding local edits.
    ///
    /// Returns `true` when a reload was performed.
    pub fn reload_from_disk<V: 'static>(&mut self, context: &mut Context<V>) -> bool {
        #[cfg(not(target_family = "wasm"))]
        let disk_source = self
            .path
            .as_deref()
            .and_then(|path| match std::fs::read_to_string(path) {
                Ok(contents) => Some(contents),
                Err(error) => {
                    eprintln!("richmark: failed to reload {}: {error}", path.display());
                    None
                }
            })
            .or_else(|| self.pending_external_source.take());

        #[cfg(target_family = "wasm")]
        let disk_source = self.pending_external_source.take();

        let Some(source) = disk_source else {
            return false;
        };

        self.replace_source(source, context);
        true
    }

    /// Dismisses the pending external change warning ribbon while keeping local unsaved edits.
    ///
    /// Returns `true` if a pending warning was dismissed.
    pub fn dismiss_external_change(&mut self) -> bool {
        let Some(pending) = self.pending_external_source.take() else {
            return false;
        };
        self.dismissed_external_source = Some(pending);
        true
    }

    fn replace_source<V: 'static>(&mut self, source: String, context: &mut Context<V>) {
        self.record_saved_source(source.clone());

        self.document_view.update(context, |view, view_context| {
            let was_revealed = view.source_syntax_revealed().unwrap_or(false);
            let previous_cursor = view.source_selection().map(|range| range.end).unwrap_or(0);
            let clamped_cursor = clamp_to_char_boundary(&source, previous_cursor);

            view.set_source_buffer(SourceBuffer::new(source), view_context);
            if was_revealed {
                view.reveal_source(true, view_context);
                crate::app::syntax_theme::apply_source_mode_presentation(view, true, view_context);
            }
            view.select_source(clamped_cursor, clamped_cursor, view_context);
        });
    }

    /// Returns whether the current buffer differs from the last saved or opened snapshot.
    pub fn is_dirty(&self, context: &App) -> bool {
        self.document_view
            .read(context)
            .source_buffer()
            .is_some_and(|buffer| buffer.text() != self.saved_source)
    }

    /// Tab label, prefixed with `*` when the document has unsaved edits.
    pub fn display_title(&self, context: &App) -> SharedString {
        if self.is_dirty(context) {
            SharedString::from(format!("*{}", self.title))
        } else {
            self.title.clone()
        }
    }

    /// Window title bar string formatted as `<display_title> - Richmark`.
    pub fn window_title(&self, context: &App) -> SharedString {
        SharedString::from(format!("{} - Richmark", self.display_title(context)))
    }

    /// Computes live cursor and word/character statistics from the current source buffer.
    pub fn stats(&self, context: &App) -> DocumentStats {
        let view = self.document_view.read(context);
        let Some(buffer) = view.source_buffer() else {
            return DocumentStats::default();
        };
        let cursor_offset = view.source_selection().map(|range| range.end).unwrap_or(0);
        compute_document_stats(buffer.text(), cursor_offset)
    }

    /// Extracts ATX headings from the current source buffer for outline navigation.
    pub fn outline_headings(&self, context: &App) -> Vec<OutlineHeading> {
        let view = self.document_view.read(context);
        let Some(buffer) = view.source_buffer() else {
            return Vec::new();
        };
        extract_outline_headings(buffer.text())
    }

    /// Returns the active cursor's byte offset inside the source buffer.
    pub fn cursor_byte_offset(&self, context: &App) -> usize {
        self.document_view
            .read(context)
            .source_selection()
            .map(|range| range.end)
            .unwrap_or(0)
    }
}

mod metadata;
#[cfg(test)]
mod tests;

use self::metadata::clamp_to_char_boundary;
pub use self::metadata::{
    compute_document_stats, extract_outline_headings, heading_slug, next_active_index_after_close,
    resolve_heading_anchor_offset,
};

fn log_registration_error(feature: &str, error: &ExtensionRegistrationError) {
    #[cfg(target_family = "wasm")]
    log::error!("richmark: failed to register {feature}: {error}");
    #[cfg(not(target_family = "wasm"))]
    eprintln!("richmark: failed to register {feature}: {error}");
}

pub(crate) fn configure_document_view(
    view: &mut RichDocumentView,
    view_context: &mut Context<RichDocumentView>,
) {
    if let Err(error) = view.install_emoji(view_context) {
        log_registration_error("emoji extension", &error);
    }
    if let Err(error) = view.install_equation(view_context) {
        log_registration_error("equation extension", &error);
    }
    let mermaid = MermaidExtension::builtin().with_flowchart_backend(FlowchartBackend);
    if let Err(error) = view.install_mermaid_with(mermaid, view_context) {
        log_registration_error("mermaid extension", &error);
    }
    if let Err(error) = view.install_extension(TablePickerExtension::new(), view_context) {
        log_registration_error("table picker extension", &error);
    }
    if let Err(error) = view.install_extension(FootnotePickerExtension::new(), view_context) {
        log_registration_error("footnote picker extension", &error);
    }
    if let Err(error) = view.install_extension(MediaPickerExtension::new(), view_context) {
        log_registration_error("media picker extension", &error);
    }
    if let Err(error) = view.install_extension(RichmarkSlashExtension::new(), view_context) {
        log_registration_error("slash command extension", &error);
    }
    let syntax = SyntaxHighlightExtension::syntect().with_source_language("markdown");
    if let Err(error) = view.install_syntax_highlighting_with(syntax, view_context) {
        log_registration_error("syntax highlighting extension", &error);
    }
    view.set_theme_customizer(
        Some(Rc::new(crate::app::syntax_theme::apply_app_syntax_theme)),
        view_context,
    );
}
