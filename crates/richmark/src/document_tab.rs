//! Per-tab document state, editor initialization, and live document statistics.

use crate::flowchart::FlowchartMermaidBackend;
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
    saved_source: String,
    document_view: Entity<RichDocumentView>,
    _observer: Subscription,
}

impl DocumentTab {
    /// Creates a new document tab initialized with `title` and exact UTF-8 `source`.
    pub fn new<V: 'static>(
        id: u64,
        title: impl Into<SharedString>,
        source: String,
        show_soft_breaks: bool,
        context: &mut Context<V>,
    ) -> Self {
        let saved_source = source.clone();
        let document_view = context.new(|view_context| {
            let mut view = RichDocumentView::new_source(SourceBuffer::new(source), view_context);
            view.configure(
                ViewConfigPatch::new().with_theme(ConfigChange::Set(ThemeSource::FollowApp)),
                view_context,
            );
            view.set_source_presentation(
                Some(Box::new(
                    MarkdownSourcePresentation::default()
                        .with_visible_soft_breaks(show_soft_breaks),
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
            saved_source,
            document_view,
            _observer: observer,
        }
    }

    pub(crate) fn set_soft_breaks_visible<V: 'static>(
        &self,
        visible: bool,
        context: &mut Context<V>,
    ) {
        self.document_view.update(context, |view, view_context| {
            view.set_source_presentation(
                Some(Box::new(
                    MarkdownSourcePresentation::default().with_visible_soft_breaks(visible),
                )),
                view_context,
            );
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

    /// Underlying editor entity for this tab.
    pub fn document_view(&self) -> &Entity<RichDocumentView> {
        &self.document_view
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
    let content = rest.get(leading_ws..)?.trim_end();
    let stripped = content.trim_end_matches('#').trim_end();
    let label = if stripped.is_empty() {
        content
    } else {
        stripped
    };
    if label.is_empty() {
        return None;
    }

    Some((hashes as u8, label.to_string(), hashes + leading_ws))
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
    let mermaid = MermaidExtension::with_backend(FlowchartMermaidBackend);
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
        DocumentStats, compute_document_stats, extract_outline_headings,
        next_active_index_after_close,
    };

    #[test]
    fn outline_extracts_headings_and_skips_fenced_code() {
        let source = "# Intro\nText\n```md\n# Not a heading\n```\n## Section Two ##\n### Deep";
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
        assert_eq!(headings[2].text.as_ref(), "Deep");
        assert_eq!(
            source.get(headings[2].content_offset..headings[2].content_offset + 4),
            Some("Deep")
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
