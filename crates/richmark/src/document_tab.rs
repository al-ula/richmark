//! Per-tab document state, editor initialization, and live document statistics.

use crate::flowchart::FlowchartBackend;
use crate::markdown_source::MarkdownSourcePresentation;
use crate::slash_commands::SlashCommandProvider;
use crate::table_picker::TablePickerExtension;
use gpui_kit::{App, AppContext as _, Context, Entity, SharedString, Subscription};
use gpui_rich::gpui::{
    extension::ExtensionRegistrationError,
    extensions::mermaid::MermaidExtension,
    view::{ConfigChange, RichDocumentView, ThemeSource, ViewConfigPatch},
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
    saved_source: String,
    #[cfg(not(target_family = "wasm"))]
    save_generation: u64,
    pending_external_source: Option<String>,
    dismissed_external_source: Option<String>,
    document_view: Entity<RichDocumentView>,
    hard_break_markers: Rc<Cell<bool>>,
    _observer: Subscription,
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
                ViewConfigPatch::new().with_theme(ConfigChange::Set(ThemeSource::FollowApp)),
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

        Self {
            id,
            title: title.into(),
            path,
            is_untitled: false,
            saved_source,
            #[cfg(not(target_family = "wasm"))]
            save_generation: 0,
            pending_external_source: None,
            dismissed_external_source: None,
            document_view,
            hard_break_markers,
            _observer: observer,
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

/// Extracts Markdown ATX headings (`#` through `######`) outside fenced code blocks.
pub fn extract_outline_headings(source: &str) -> Vec<OutlineHeading> {
    let mut headings = Vec::new();
    let mut active_fence: Option<(char, usize)> = None;
    let mut offset = 0usize;

    for raw_line in source.split_inclusive('\n') {
        let line = raw_line.trim_end_matches(['\r', '\n']);
        let trimmed_start = line.trim_start_matches(' ');
        let leading_spaces = line.len().saturating_sub(trimmed_start.len());

        if leading_spaces <= 3 {
            if let Some((fence_char, fence_len)) = active_fence {
                let run_len = trimmed_start
                    .chars()
                    .take_while(|character| *character == fence_char)
                    .count();
                if run_len >= fence_len && trimmed_start[run_len..].trim().is_empty() {
                    active_fence = None;
                }
                offset += raw_line.len();
                continue;
            }

            if let Some(first_char) = trimmed_start.chars().next()
                && (first_char == '`' || first_char == '~')
            {
                let run_len = trimmed_start
                    .chars()
                    .take_while(|character| *character == first_char)
                    .count();
                if run_len >= 3 {
                    active_fence = Some((first_char, run_len));
                    offset += raw_line.len();
                    continue;
                }
            }

            if let Some((level, text, text_start_in_trimmed)) = parse_atx_heading(trimmed_start) {
                headings.push(OutlineHeading {
                    level,
                    text: SharedString::from(text),
                    line_offset: offset,
                    content_offset: offset + leading_spaces + text_start_in_trimmed,
                });
            }
        }

        offset += raw_line.len();
    }

    headings
}

fn parse_atx_heading(trimmed: &str) -> Option<(u8, String, usize)> {
    let hashes = trimmed.bytes().take_while(|byte| *byte == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }

    let rest = trimmed.get(hashes..)?;
    if !rest.is_empty() && !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }

    let leading_ws = rest
        .bytes()
        .take_while(|byte| *byte == b' ' || *byte == b'\t')
        .count();
    let content = rest.get(leading_ws..)?.trim_end_matches([' ', '\t']);
    let without_closing_hashes = strip_closing_atx_hashes(content);
    let label = strip_inline_markdown(without_closing_hashes);
    let label = label.trim();
    if label.is_empty() {
        return None;
    }

    Some((hashes as u8, label.to_string(), hashes + leading_ws))
}

fn strip_closing_atx_hashes(content: &str) -> &str {
    let without_hashes = content.trim_end_matches('#');
    if without_hashes.len() == content.len() {
        return content;
    }
    if without_hashes.is_empty() {
        return "";
    }
    if without_hashes.ends_with([' ', '\t']) {
        without_hashes.trim_end_matches([' ', '\t'])
    } else {
        content
    }
}

fn strip_inline_markdown(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut index = 0usize;

    while index < bytes.len() {
        let Some(byte) = bytes.get(index).copied() else {
            break;
        };

        if byte == b'\\'
            && let Some(next_byte) = bytes.get(index + 1).copied()
            && next_byte.is_ascii_punctuation()
        {
            output.push(char::from(next_byte));
            index += 2;
            continue;
        }

        if byte == b'`' {
            let ticks = bytes
                .get(index..)
                .map(|slice| {
                    slice
                        .iter()
                        .take_while(|candidate| **candidate == b'`')
                        .count()
                })
                .unwrap_or(1);
            if let Some((inner, after_close)) = find_matching_backticks(input, index + ticks, ticks)
            {
                let trimmed = if inner.len() >= 2
                    && inner.starts_with(' ')
                    && inner.ends_with(' ')
                    && inner.bytes().any(|candidate| candidate != b' ')
                {
                    inner.get(1..inner.len() - 1).unwrap_or(inner)
                } else {
                    inner
                };
                output.push_str(trimmed);
                index = after_close;
                continue;
            }
            if let Some(run) = input.get(index..index + ticks) {
                output.push_str(run);
            }
            index += ticks;
            continue;
        }

        let link_open = if byte == b'!' && bytes.get(index + 1) == Some(&b'[') {
            Some(index + 1)
        } else if byte == b'[' {
            Some(index)
        } else {
            None
        };
        if let Some(open_bracket) = link_open
            && let Some((label, after_link)) = parse_inline_link(input, open_bracket)
        {
            output.push_str(&strip_inline_markdown(label));
            index = after_link;
            continue;
        }

        if let Some((delimiter, is_underscore)) = match_emphasis_delimiter(bytes, index)
            && let Some((inner, after_close)) =
                find_closing_delimiter(input, index, delimiter, is_underscore)
        {
            output.push_str(&strip_inline_markdown(inner));
            index = after_close;
            continue;
        }

        let Some(character) = input.get(index..).and_then(|slice| slice.chars().next()) else {
            break;
        };
        output.push(character);
        index += character.len_utf8();
    }

    output
}

fn find_matching_backticks(input: &str, start: usize, ticks: usize) -> Option<(&str, usize)> {
    let bytes = input.as_bytes();
    let mut cursor = start;
    while cursor < bytes.len() {
        if bytes.get(cursor) == Some(&b'`') {
            let run = bytes
                .get(cursor..)
                .map(|slice| {
                    slice
                        .iter()
                        .take_while(|candidate| **candidate == b'`')
                        .count()
                })
                .unwrap_or(0);
            if run == ticks {
                let inner = input.get(start..cursor)?;
                return Some((inner, cursor + run));
            }
            cursor += run.max(1);
        } else {
            cursor += 1;
        }
    }
    None
}

fn parse_inline_link(input: &str, open_bracket: usize) -> Option<(&str, usize)> {
    let bytes = input.as_bytes();
    let mut cursor = open_bracket + 1;
    let mut depth = 1usize;

    while cursor < bytes.len() {
        match bytes.get(cursor).copied() {
            Some(b'\\') => cursor += 2,
            Some(b'[') => {
                depth += 1;
                cursor += 1;
            }
            Some(b']') => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
                cursor += 1;
            }
            _ => cursor += 1,
        }
    }

    if depth != 0 || bytes.get(cursor + 1) != Some(&b'(') {
        return None;
    }

    let label = input.get(open_bracket + 1..cursor)?;
    let mut dest_cursor = cursor + 2;
    let mut paren_depth = 1usize;
    while dest_cursor < bytes.len() {
        match bytes.get(dest_cursor).copied() {
            Some(b'\\') => dest_cursor += 2,
            Some(b'(') => {
                paren_depth += 1;
                dest_cursor += 1;
            }
            Some(b')') => {
                paren_depth -= 1;
                if paren_depth == 0 {
                    return Some((label, dest_cursor + 1));
                }
                dest_cursor += 1;
            }
            _ => dest_cursor += 1,
        }
    }

    None
}

fn match_emphasis_delimiter(bytes: &[u8], index: usize) -> Option<(&'static str, bool)> {
    let slice = bytes.get(index..)?;
    if slice.starts_with(b"**") {
        Some(("**", false))
    } else if slice.starts_with(b"__") {
        Some(("__", true))
    } else if slice.starts_with(b"~~") {
        Some(("~~", false))
    } else if slice.starts_with(b"*") {
        Some(("*", false))
    } else if slice.starts_with(b"_") {
        Some(("_", true))
    } else {
        None
    }
}

fn is_word_char_before(input: &str, index: usize) -> bool {
    input
        .get(..index)
        .and_then(|prefix| prefix.chars().next_back())
        .is_some_and(char::is_alphanumeric)
}

fn is_word_char_at(input: &str, index: usize) -> bool {
    input
        .get(index..)
        .and_then(|suffix| suffix.chars().next())
        .is_some_and(char::is_alphanumeric)
}

fn find_closing_delimiter<'a>(
    input: &'a str,
    open_index: usize,
    delimiter: &str,
    is_underscore: bool,
) -> Option<(&'a str, usize)> {
    if is_underscore && is_word_char_before(input, open_index) {
        return None;
    }

    let start = open_index + delimiter.len();
    let delimiter_bytes = delimiter.as_bytes();
    let bytes = input.as_bytes();
    if bytes.get(start).is_none_or(u8::is_ascii_whitespace) {
        return None;
    }

    let mut cursor = start;
    while cursor + delimiter_bytes.len() <= bytes.len() {
        if bytes.get(cursor) == Some(&b'\\') {
            cursor += 2;
            continue;
        }
        if bytes.get(cursor) == Some(&b'`') {
            let ticks = bytes
                .get(cursor..)
                .map(|slice| {
                    slice
                        .iter()
                        .take_while(|candidate| **candidate == b'`')
                        .count()
                })
                .unwrap_or(1);
            if let Some((_, after_close)) = find_matching_backticks(input, cursor + ticks, ticks) {
                cursor = after_close;
                continue;
            }
            cursor += ticks;
            continue;
        }
        if bytes
            .get(cursor..)
            .is_some_and(|slice| slice.starts_with(delimiter_bytes))
        {
            let before_close = bytes.get(cursor.saturating_sub(1)).copied();
            let after_close = cursor + delimiter_bytes.len();
            let valid_close = cursor > start
                && !before_close.is_some_and(|byte| byte.is_ascii_whitespace())
                && (!is_underscore || !is_word_char_at(input, after_close));
            if valid_close {
                let inner = input.get(start..cursor)?;
                return Some((inner, after_close));
            }
        }
        cursor += 1;
    }

    None
}

/// Computes one-based line/column and word/character counts from UTF-8 `source` and byte offset.
pub fn compute_document_stats(source: &str, cursor_byte_offset: usize) -> DocumentStats {
    let clamped_offset = clamp_to_char_boundary(source, cursor_byte_offset);
    let prefix = source.get(..clamped_offset).unwrap_or("");

    let mut line = 1usize;
    let mut column = 1usize;
    for character in prefix.chars() {
        if character == '\n' {
            line += 1;
            column = 1;
        } else if character != '\r' {
            column += 1;
        }
    }

    let words = source.split_whitespace().count();
    let characters = source.chars().count();

    DocumentStats {
        line,
        column,
        words,
        characters,
    }
}

/// Computes the next active tab index after removing the tab at `closed_index` from `tab_count`.
pub fn next_active_index_after_close(
    tab_count: usize,
    active_index: usize,
    closed_index: usize,
) -> usize {
    let remaining = tab_count.saturating_sub(1);
    if remaining == 0 {
        return 0;
    }
    if closed_index < active_index {
        active_index.saturating_sub(1)
    } else {
        active_index.min(remaining - 1)
    }
}

fn clamp_to_char_boundary(text: &str, byte_offset: usize) -> usize {
    let mut clamped = byte_offset.min(text.len());
    while clamped > 0 && !text.is_char_boundary(clamped) {
        clamped -= 1;
    }
    clamped
}

fn log_registration_error(feature: &str, error: &ExtensionRegistrationError) {
    #[cfg(target_family = "wasm")]
    log::error!("richmark: failed to register {feature}: {error}");
    #[cfg(not(target_family = "wasm"))]
    eprintln!("richmark: failed to register {feature}: {error}");
}

fn configure_document_view(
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
    if let Err(error) = view.register_completion_provider(SlashCommandProvider::new()) {
        log_registration_error("slash command provider", &error);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DocumentStats, ExternalChangeDecision, compute_document_stats, decide_external_change,
        extract_outline_headings, next_active_index_after_close,
    };

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn slash_commands_commit_to_markdown_in_one_undo_step() {
        use super::{
            MarkdownSourcePresentation, RichDocumentView, SourceBuffer, configure_document_view,
        };
        use gpui_kit::{App, AppContext as _, WindowOptions};
        use gpui_rich::gpui::view::{Enter, register_default_keybindings};
        use gpui_rich::model::command::{CommandOutcome, RichCommand};

        let (finished, result) = std::sync::mpsc::channel();
        gpui_kit::platform::headless().run(move |application: &mut App| {
            gpui_kit::init(application);
            register_default_keybindings(application);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let (window, editor) = gpui_kit::open_window(
                    WindowOptions::default(),
                    application,
                    |_, context| {
                        context.new(|context| {
                            let mut editor = RichDocumentView::new_source(
                                SourceBuffer::new(String::new()),
                                context,
                            );
                            editor.set_source_presentation(
                                Some(Box::new(MarkdownSourcePresentation::default())),
                                context,
                            );
                            configure_document_view(&mut editor, context);
                            editor
                        })
                    },
                )
                .expect("open editor");
                for (query, suffix, replacement) in [
                    ("/h2", " café", "## "),
                    ("/code", "", "```\r\n\r\n```"),
                    ("/2x2", "tail", "|   |   |\r\n| --- | --- |\r\n|   |   |\r\n"),
                    (
                        "/mermaid",
                        " suffix",
                        "```mermaid\r\nflowchart LR\r\n    Start[Start] --> Done[Done]\r\n```\r\n",
                    ),
                    (
                        "/flowchart",
                        "",
                        "```flowchart\r\nstart=>start: Start\r\nend=>end: Done\r\nstart->end\r\n```\r\n",
                    ),
                ] {
                    let prefix = "Keep **this**.\r\n\r\n";
                    let original = format!("{prefix}{query}{suffix}");
                    let caret = prefix.len() + query.len();
                    window
                        .update(application, |_, window, application| {
                            let focus = editor.read(application).focus_handle.clone();
                            window.focus(&focus, application);
                            editor.update(application, |editor, context| {
                                editor.set_source_buffer(
                                    SourceBuffer::new(original.clone()),
                                    context,
                                );
                                editor.select_source(caret, caret, context);
                                assert!(editor.trigger_completion(context));
                            });
                            window.draw(application).clear(application);
                            focus.dispatch_action(&Enter, window, application);
                        })
                        .expect("accept completion");
                    editor.update(application, |editor, context| {
                        assert_eq!(
                            editor.source_buffer().expect("source").text(),
                            format!("{prefix}{replacement}{suffix}"),
                        );
                        if query == "/code" {
                            let body_start = prefix.len() + "```\r\n".len();
                            assert_eq!(editor.source_selection(), Some(body_start..body_start));
                        }
                        assert_eq!(
                            editor.dispatch_command(RichCommand::Undo, context),
                            CommandOutcome::Executed,
                        );
                        assert_eq!(editor.source_buffer().expect("source").text(), original);
                        assert_eq!(editor.source_selection(), Some(caret..caret));
                    });
                }
            }));
            finished.send(result).expect("report headless test result");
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

    #[test]
    fn external_change_decision_handles_auto_reload_and_conflicts() {
        // Clean tab auto-reloads on external modification, ignores unchanged disk snapshot.
        assert_eq!(
            decide_external_change("v1", "v1", "v1", None, None),
            ExternalChangeDecision::NoOp
        );
        assert_eq!(
            decide_external_change("v1", "v1", "v2", None, None),
            ExternalChangeDecision::AutoReload
        );

        // Dirty tab shows conflict on diverging disk content, suppresses duplicates and dismissed content.
        assert_eq!(
            decide_external_change("v1", "local", "v2", None, None),
            ExternalChangeDecision::ShowConflict
        );
        assert_eq!(
            decide_external_change("v1", "local", "v2", Some("v2"), None),
            ExternalChangeDecision::NoOp
        );
        assert_eq!(
            decide_external_change("v1", "local", "v2", None, Some("v2")),
            ExternalChangeDecision::NoOp
        );
        // Newer disk change after dismissal re-triggers the conflict ribbon.
        assert_eq!(
            decide_external_change("v1", "local", "v3", None, Some("v2")),
            ExternalChangeDecision::ShowConflict
        );
        // Disk matching local edits clears dirty and conflict state.
        assert_eq!(
            decide_external_change("v1", "local", "local", Some("v2"), None),
            ExternalChangeDecision::SyncClean
        );
        // Disk reverting to original saved snapshot clears pending conflict.
        assert_eq!(
            decide_external_change("v1", "local", "v1", Some("v2"), None),
            ExternalChangeDecision::ClearConflict
        );
    }

    #[test]
    fn outline_extracts_headings_and_skips_fenced_code() {
        let source = "# Intro\nText\n```md\n# Not a heading\n```\n## Section Two ##\n### **Bold** `code` [link](https://example.com) snake_case C#";
        let headings = extract_outline_headings(source);
        assert_eq!(headings.len(), 3);
        assert_eq!(headings[0].level, 1);
        assert_eq!(headings[0].text.as_ref(), "Intro");
        assert_eq!(headings[0].line_offset, 0);
        assert_eq!(headings[0].content_offset, 2);
        assert_eq!(
            source.get(headings[0].content_offset..headings[0].content_offset + 5),
            Some("Intro")
        );
        assert_eq!(headings[1].level, 2);
        assert_eq!(headings[1].text.as_ref(), "Section Two");
        assert_eq!(
            source.get(headings[1].line_offset..headings[1].line_offset + 14),
            Some("## Section Two")
        );
        assert_eq!(
            source.get(headings[1].content_offset..headings[1].content_offset + 11),
            Some("Section Two")
        );
        assert_eq!(headings[2].level, 3);
        assert_eq!(headings[2].text.as_ref(), "Bold code link snake_case C#");
        assert_eq!(
            source.get(headings[2].content_offset..headings[2].content_offset + 8),
            Some("**Bold**")
        );
    }

    #[test]
    fn stats_handle_empty_and_multiline_utf8() {
        assert_eq!(compute_document_stats("", 0), DocumentStats::default());

        let source = "# Héllo\nworld 🌍!";
        // Cursor right after "world " (byte offset past "# Héllo\nworld ").
        let cursor = "# Héllo\nworld ".len();
        assert_eq!(
            compute_document_stats(source, cursor),
            DocumentStats {
                line: 2,
                column: 7,
                words: 4,
                characters: 16,
            }
        );

        // Out-of-bounds and mid-codepoint offsets clamp safely.
        assert_eq!(compute_document_stats(source, 999).line, 2);
        let mid_emoji = source.len() - 2;
        assert_eq!(compute_document_stats(source, mid_emoji).line, 2);
    }

    #[test]
    fn active_tab_index_stays_valid_after_close() {
        // Closing before active shifts left.
        assert_eq!(next_active_index_after_close(3, 2, 0), 1);
        // Closing active last tab clamps to new last tab.
        assert_eq!(next_active_index_after_close(3, 2, 2), 1);
        // Closing active middle tab keeps same slot (next neighbor).
        assert_eq!(next_active_index_after_close(3, 1, 1), 1);
        // Closing after active leaves active unchanged.
        assert_eq!(next_active_index_after_close(3, 0, 2), 0);
        // Closing final tab resets to 0.
        assert_eq!(next_active_index_after_close(1, 0, 0), 0);
    }
}
