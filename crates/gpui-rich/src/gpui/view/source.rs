//! Source-backed editing integration on [`RichDocumentView`].

use super::*;
use crate::model::decoration::DecorationWriter;
use crate::model::inline::StyleSpan;
use crate::model::selection::PathSegment;
use crate::model::source::{
    SourceBias, SourceBlockInteraction, SourceBlockMapping, SourceBuffer, SourceChangeSet,
    SourceEdit, SourceEditError, SourceInlinePresentation, SourceLinePresentation,
    SourcePresentation, SourceRichPresentation, SourceTextMap,
};
use smallvec::smallvec;

#[derive(Clone, Copy)]
struct SourceSelection {
    anchor: usize,
    focus: usize,
    affinity: Affinity,
}

impl SourceSelection {
    fn caret(offset: usize) -> Self {
        Self {
            anchor: offset,
            focus: offset,
            affinity: Affinity::Downstream,
        }
    }

    fn range(self) -> Range<usize> {
        self.anchor.min(self.focus)..self.anchor.max(self.focus)
    }

    fn mapped(self, change: &SourceChangeSet) -> Self {
        let map = |offset| {
            change
                .map_offset(offset, SourceBias::After)
                .unwrap_or_else(|| {
                    change
                        .changes
                        .iter()
                        .find(|edit| edit.old.contains(&offset))
                        .map_or(offset, |edit| edit.new.end)
                })
        };
        Self {
            anchor: map(self.anchor),
            focus: map(self.focus),
            ..self
        }
    }
}

struct HistoryEntry {
    edits: Vec<SourceEdit>,
    selection: Option<SourceSelection>,
}

struct SourcePreview {
    lines: Range<usize>,
    block: BlockNode,
    interaction: SourceBlockInteraction,
    mapping: SourceBlockMapping,
    text_leaf_ids: Vec<BlockId>,
    projected: bool,
}

impl SourcePreview {
    fn active_text(&self) -> bool {
        self.projected
            && matches!(
                self.mapping,
                SourceBlockMapping::Text(_) | SourceBlockMapping::TextLeaves(_)
            )
    }

    fn leaf_at_offset(&self, offset: usize) -> Option<(BlockId, &SourceTextMap)> {
        let SourceBlockMapping::TextLeaves(maps) = &self.mapping else {
            return None;
        };
        let index = maps.partition_point(|map| map.source.end < offset);
        Some((*self.text_leaf_ids.get(index)?, maps.get(index)?))
    }

    fn leaf_map(&self, id: BlockId) -> Option<&SourceTextMap> {
        let SourceBlockMapping::TextLeaves(maps) = &self.mapping else {
            return None;
        };
        maps.get(self.text_leaf_ids.binary_search(&id).ok()?)
    }
}

pub(super) struct SourceView {
    buffer: SourceBuffer,
    provider: Option<Box<dyn SourcePresentation>>,
    presentation: Vec<SourceLinePresentation>,
    inline_styles: Vec<SourceInlinePresentation>,
    hidden_lines: Vec<Range<usize>>,
    protected_hidden_lines: Vec<Range<usize>>,
    active_protected_hidden_lines: Vec<Range<usize>>,
    previews: Vec<SourcePreview>,
    preview_selection: Option<(BlockId, BlockId)>,
    previews_dirty: bool,
    projection_stale: bool,
    reveal_all: bool,
    revealed_by_focus: Option<BlockId>,
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
}

impl SourceView {
    fn project(&mut self, change: Option<&SourceChangeSet>, document: &mut Document) {
        if self.reveal_all {
            self.presentation.clear();
            self.inline_styles.clear();
            self.hidden_lines.clear();
            self.protected_hidden_lines.clear();
            self.active_protected_hidden_lines.clear();
            self.previews.clear();
            self.preview_selection = None;
            self.previews_dirty = false;
            self.projection_stale = true;
            return;
        }
        self.projection_stale = false;
        let SourceRichPresentation {
            lines,
            mut inline_styles,
            mut blocks,
            mut hidden_lines,
            mut protected_hidden_lines,
        } = self
            .provider
            .as_mut()
            .map_or_else(SourceRichPresentation::default, |provider| {
                provider.project_rich(&self.buffer, change)
            });
        self.presentation = lines;
        self.presentation.sort_by_key(|entry| entry.line);
        self.presentation.dedup_by_key(|entry| entry.line);
        self.presentation.retain_mut(|entry| {
            let Some(line) = self.buffer.lines().get(entry.line) else {
                return false;
            };
            let text = &self.buffer.text()[line.clone()];
            retain_hidden_ranges(text, &mut entry.hidden);
            true
        });

        inline_styles.sort_by_key(|entry| entry.line);
        inline_styles.dedup_by_key(|entry| entry.line);
        inline_styles.retain_mut(|entry| {
            let Some(line) = self.buffer.lines().get(entry.line) else {
                return false;
            };
            let text = &self.buffer.text()[line.clone()];
            let mut end = 0;
            entry.spans.retain(|span| {
                let range = &span.range;
                if range.start < end || range.is_empty() || text.get(range.clone()).is_none() {
                    return false;
                }
                end = range.end;
                true
            });
            !entry.spans.is_empty()
        });
        self.inline_styles = inline_styles;

        blocks.sort_by_key(|entry| entry.lines.start);
        let mut end = 0;
        self.previews = blocks
            .into_iter()
            .filter_map(|mut entry| {
                if entry.lines.start < end
                    || entry.lines.is_empty()
                    || entry.lines.end > self.buffer.lines().len()
                {
                    return None;
                }
                let mut text_leaf_ids = Vec::new();
                if let SourceBlockMapping::Text(mapping) = &mut entry.mapping {
                    let text = &entry.block.kind.inline_content()?.text;
                    let first = self.buffer.lines().get(entry.lines.start)?;
                    let last = self.buffer.lines().get(entry.lines.end - 1)?;
                    if mapping.source != (first.start..last.end)
                        || !mapping.matches_text(self.buffer.text(), text)
                    {
                        return None;
                    }
                    retain_hidden_ranges(text, &mut mapping.hidden);
                }
                visit_preview_children(&mut entry.block, &mut |id| *id = document.alloc_block_id());
                if let SourceBlockMapping::TextLeaves(maps) = &mut entry.mapping {
                    let first = self.buffer.lines().get(entry.lines.start)?;
                    let last = self.buffer.lines().get(entry.lines.end - 1)?;
                    if entry.interaction != SourceBlockInteraction::Interactive
                        || entry.block.kind.inline_content().is_some()
                        || maps.first()?.source.start != first.start
                        || maps.last()?.source.end != last.end
                        || maps
                            .windows(2)
                            .any(|pair| pair[0].source.end >= pair[1].source.start)
                    {
                        return None;
                    }
                    let mut remaining = maps.iter_mut();
                    let valid = visit_text_leaves(&entry.block, &mut |id, text| {
                        let Some(map) = remaining.next() else {
                            return false;
                        };
                        if !map.matches_text(self.buffer.text(), text) {
                            return false;
                        }
                        retain_hidden_ranges(text, &mut map.hidden);
                        text_leaf_ids.push(id);
                        true
                    });
                    if !valid || remaining.next().is_some() {
                        return None;
                    }
                }
                end = entry.lines.end;
                Some(SourcePreview {
                    lines: entry.lines,
                    block: entry.block,
                    interaction: entry.interaction,
                    mapping: entry.mapping,
                    text_leaf_ids,
                    projected: false,
                })
            })
            .collect();
        self.previews_dirty = true;
        hidden_lines.sort_unstable_by_key(|range| range.start);
        let mut previous_end = 0;
        hidden_lines.retain(|range| {
            if range.is_empty()
                || range.start <= previous_end
                || range.end >= self.buffer.lines().len()
                || self
                    .previews
                    .get(
                        self.previews
                            .partition_point(|preview| preview.lines.end <= range.start),
                    )
                    .is_some_and(|preview| preview.lines.start < range.end)
            {
                return false;
            }
            previous_end = range.end;
            true
        });
        self.hidden_lines = hidden_lines;
        protected_hidden_lines.sort_unstable_by_key(|range| range.start);
        let mut protected_end = 0;
        let line_count = self.buffer.lines().len();
        protected_hidden_lines.retain(|range| {
            if range.is_empty()
                || range.start < protected_end
                || range.end > line_count
                || self
                    .previews
                    .get(
                        self.previews
                            .partition_point(|preview| preview.lines.end <= range.start),
                    )
                    .is_some_and(|preview| preview.lines.start < range.end)
                || self
                    .hidden_lines
                    .get(
                        self.hidden_lines
                            .partition_point(|hidden| hidden.end <= range.start),
                    )
                    .is_some_and(|hidden| hidden.start < range.end)
            {
                return false;
            }
            protected_end = range.end;
            true
        });
        let hidden_total: usize = self
            .hidden_lines
            .iter()
            .chain(&protected_hidden_lines)
            .map(Range::len)
            .sum();
        if hidden_total >= line_count {
            protected_hidden_lines.clear();
        }
        self.protected_hidden_lines = protected_hidden_lines;
        self.active_protected_hidden_lines.clear();
    }

    fn preview_at_line(&self, line: usize) -> Option<&SourcePreview> {
        let index = self
            .previews
            .partition_point(|preview| preview.lines.end <= line);
        self.previews
            .get(index)
            .filter(|preview| preview.lines.contains(&line))
    }

    fn line_presentation(&self, index: usize) -> Option<&SourceLinePresentation> {
        let at = self
            .presentation
            .binary_search_by_key(&index, |entry| entry.line)
            .ok()?;
        self.presentation.get(at)
    }
}

fn retain_hidden_ranges(text: &str, ranges: &mut Vec<Range<usize>>) {
    if ranges.is_empty() {
        return;
    }
    ranges.sort_by_key(|range| (range.start, range.end));
    if text.is_ascii() {
        let bytes = text.as_bytes();
        let is_ascii_boundary = |offset: usize| -> bool {
            offset <= bytes.len()
                && !(offset > 0
                    && offset < bytes.len()
                    && bytes[offset - 1] == b'\r'
                    && bytes[offset] == b'\n')
        };
        let mut end = 0;
        ranges.retain(|range| {
            if range.is_empty()
                || end > range.start
                || !is_ascii_boundary(range.start)
                || !is_ascii_boundary(range.end)
            {
                return false;
            }
            end = range.end;
            true
        });
        return;
    }
    let mut boundaries = text
        .grapheme_indices(true)
        .map(|(offset, _)| offset)
        .chain(std::iter::once(text.len()))
        .peekable();
    let mut end = 0;
    ranges.retain(|range| {
        if range.is_empty() || end > range.start {
            return false;
        }
        let mut candidate = boundaries.clone();
        let mut is_boundary = |target| {
            while candidate.peek().is_some_and(|&offset| offset < target) {
                candidate.next();
            }
            candidate.peek() == Some(&target)
        };
        if !is_boundary(range.start) || !is_boundary(range.end) {
            return false;
        }
        boundaries = candidate;
        end = range.end;
        true
    });
}

fn visit_preview_children(block: &mut BlockNode, visit: &mut impl FnMut(&mut BlockId)) {
    if let Some(blocks) = block.kind.children_mut() {
        for block in blocks {
            visit(&mut block.id);
            visit_preview_children(block, visit);
        }
    } else if let Some(table) = block.kind.table_block_mut() {
        for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
            visit(&mut cell.id);
            for block in &mut cell.blocks {
                visit(&mut block.id);
                visit_preview_children(block, visit);
            }
        }
    }
}

fn visit_text_leaves(block: &BlockNode, visit: &mut impl FnMut(BlockId, &str) -> bool) -> bool {
    if let Some(content) = block.kind.inline_content() {
        visit(block.id, &content.text)
    } else if let Some(children) = block.kind.children() {
        children.iter().all(|child| visit_text_leaves(child, visit))
    } else if let Some(table) = block.kind.table_block() {
        table
            .rows
            .iter()
            .flat_map(|row| &row.cells)
            .flat_map(|cell| &cell.blocks)
            .all(|child| visit_text_leaves(child, visit))
    } else {
        true
    }
}

fn swap_preview(block: &mut BlockNode, preview: &mut SourcePreview) {
    std::mem::swap(&mut block.kind, &mut preview.block.kind);
    std::mem::swap(&mut block.style, &mut preview.block.style);
    block.bump_version();
    preview.projected = !preview.projected;
}

fn source_inline(text: &str, spans: &[StyleSpan]) -> InlineContent {
    let mut content = InlineContent::empty();
    let mut end = 0;
    for span in spans {
        content.push_text(&text[end..span.range.start], InlineStyle::default());
        content.push_text(&text[span.range.clone()], span.style.clone());
        end = span.range.end;
    }
    content.push_text(&text[end..], InlineStyle::default());
    content
}

mod commands;
mod editing;
mod positions;
mod previews_and_history;
impl RichDocumentView {
    /// Opens exact UTF-8 text in the document editor. Save with `source_buffer().text()` rather
    /// than exporting the derived rich document. Start with plain text or attach a presentation.
    pub fn new_source(source: SourceBuffer, cx: &mut Context<Self>) -> Self {
        let mut view = Self::new_with_config(
            Document::new(),
            ViewConfig {
                policy: InteractionPolicy::editable(),
                ..ViewConfig::default()
            },
            cx,
        );
        view.set_source_buffer(source, cx);
        view
    }

    /// Replaces the exact source buffer, keeping the presentation provider and clearing history.
    pub fn set_source_buffer(&mut self, source: SourceBuffer, cx: &mut Context<Self>) {
        let provider = self
            .source
            .as_mut()
            .and_then(|source| source.provider.take());
        let mut document = Document::new();
        document.config = self.document.config.clone();
        document.stylesheet = self.document.stylesheet.clone();
        self.replace_document(document, cx);
        let mut source = Box::new(SourceView {
            buffer: source,
            provider,
            presentation: Vec::new(),
            reveal_all: false,
            revealed_by_focus: None,
            inline_styles: Vec::new(),
            hidden_lines: Vec::new(),
            protected_hidden_lines: Vec::new(),
            active_protected_hidden_lines: Vec::new(),
            previews: Vec::new(),
            preview_selection: None,
            previews_dirty: false,
            projection_stale: false,
            undo: Vec::new(),
            redo: Vec::new(),
        });
        if source.provider.is_some() {
            source.project(None, &mut self.document);
        }
        self.source = Some(source);
        self.sync_source_lines();
        self.refresh_source_reveal();
        self.resync_layout_with_anchor(None);
        self.schedule_background_premeasurement(cx);
        cx.notify();
    }

    /// Authoritative file text and edit revision; the rich block tree is a derived display only.
    pub fn source_buffer(&self) -> Option<&SourceBuffer> {
        self.source.as_ref().map(|source| &source.buffer)
    }

    pub(crate) fn collect_source_text_decorations(
        &self,
        block: &BlockNode,
        writer: &mut DecorationWriter<'_>,
    ) {
        let Some(source) = self.source.as_ref().filter(|source| !source.reveal_all) else {
            return;
        };
        let Some(preview) = self
            .document
            .top_level_index(block.id)
            .and_then(|line| source.preview_at_line(line))
            .filter(|preview| preview.projected)
        else {
            return;
        };
        if let Some(provider) = &source.provider
            && let SourceBlockMapping::Text(mapping) = &preview.mapping
        {
            provider.decorate_text(&source.buffer, mapping, block, writer);
        }
    }

    pub(super) fn source_history_lengths(&self) -> Option<(usize, usize)> {
        let source = self.source.as_ref()?;
        Some((source.undo.len(), source.redo.len()))
    }

    /// Installs a presentation provider without editing the source or affecting its history.
    pub fn set_source_presentation(
        &mut self,
        provider: Option<Box<dyn SourcePresentation>>,
        cx: &mut Context<Self>,
    ) {
        let saved_selection = self.current_source_selection();
        self.discard_source_previews();
        let Some(source) = &mut self.source else {
            return;
        };
        source.provider = provider;
        source.project(None, &mut self.document);
        let scroll = self.flow.capture_anchor(self.scroll_y);
        self.sync_source_lines();
        self.refresh_source_previews();
        if let Some(selection) = saved_selection
            && let (Some(anchor), Some(focus)) = (
                self.source_doc_pos(selection.anchor),
                self.source_doc_pos(selection.focus),
            )
        {
            self.update_selection(
                Some(DocumentSelection::Text {
                    anchor,
                    focus,
                    affinity: selection.affinity,
                    goal_x: None,
                    stored_marks: None,
                }),
                cx,
            );
        }
        self.refresh_source_reveal();
        self.resync_layout_with_anchor(scroll);
        self.schedule_background_premeasurement(cx);
        cx.notify();
    }
}
