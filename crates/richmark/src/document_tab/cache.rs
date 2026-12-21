//! Per-revision cached metadata for [`super::DocumentTab`] (`is_dirty`, word/char counts, outline).

use super::metadata::{clamp_to_char_boundary, extract_outline_headings};
use super::types::{DocumentStats, OutlineHeading};
use crate::frontmatter::strip_frontmatter_str;
use gpui_rich::model::source::SourceBuffer;
use std::cell::RefCell;

#[derive(Default)]
pub(super) struct DocumentTabCache {
    dirty: Option<(u64, bool)>,
    counts: Option<(u64, usize, usize)>,
    outline: Option<(u64, Vec<OutlineHeading>)>,
}

impl DocumentTabCache {
    pub(super) fn invalidate_saved(&mut self) {
        self.dirty = None;
    }

    pub(super) fn is_dirty(&mut self, buffer: &SourceBuffer, saved_source: &str) -> bool {
        let revision = buffer.revision();
        if let Some((cached_revision, dirty)) = self.dirty
            && cached_revision == revision
        {
            return dirty;
        }
        let text = buffer.text();
        let dirty = text.len() != saved_source.len() || text != saved_source;
        self.dirty = Some((revision, dirty));
        dirty
    }

    pub(super) fn stats(&mut self, buffer: &SourceBuffer, cursor_offset: usize) -> DocumentStats {
        let revision = buffer.revision();
        let (words, characters) = match self.counts {
            Some((cached_revision, words, characters)) if cached_revision == revision => {
                (words, characters)
            }
            _ => {
                let body = strip_frontmatter_str(buffer.text());
                let words = body.split_whitespace().count();
                let characters = body.chars().count();
                self.counts = Some((revision, words, characters));
                (words, characters)
            }
        };

        let clamped = clamp_to_char_boundary(buffer.text(), cursor_offset);
        let (line, column) = match buffer.line_position(clamped) {
            Some((line_index, local_byte)) => {
                let line_slice = buffer
                    .lines()
                    .get(line_index)
                    .and_then(|range| buffer.text().get(range.start..clamped.min(range.end)))
                    .unwrap_or("");
                let column_chars = line_slice
                    .chars()
                    .filter(|&character| character != '\r')
                    .count();
                let _ = local_byte;
                (line_index + 1, column_chars + 1)
            }
            None => (1, 1),
        };

        DocumentStats {
            line,
            column,
            words,
            characters,
        }
    }

    pub(super) fn outline_headings(&mut self, buffer: &SourceBuffer) -> Vec<OutlineHeading> {
        let revision = buffer.revision();
        if let Some((cached_revision, headings)) = &self.outline
            && *cached_revision == revision
        {
            return headings.clone();
        }
        let headings = extract_outline_headings(buffer.text());
        self.outline = Some((revision, headings.clone()));
        headings
    }
}

pub(super) struct CachedTabMetrics {
    inner: RefCell<DocumentTabCache>,
}

impl Default for CachedTabMetrics {
    fn default() -> Self {
        Self {
            inner: RefCell::new(DocumentTabCache::default()),
        }
    }
}

impl CachedTabMetrics {
    pub(super) fn invalidate_saved(&self) {
        self.inner.borrow_mut().invalidate_saved();
    }

    pub(super) fn is_dirty(&self, buffer: &SourceBuffer, saved_source: &str) -> bool {
        self.inner.borrow_mut().is_dirty(buffer, saved_source)
    }

    pub(super) fn stats(&self, buffer: &SourceBuffer, cursor_offset: usize) -> DocumentStats {
        self.inner.borrow_mut().stats(buffer, cursor_offset)
    }

    pub(super) fn outline_headings(&self, buffer: &SourceBuffer) -> Vec<OutlineHeading> {
        self.inner.borrow_mut().outline_headings(buffer)
    }
}
