//! Source-backed editing integration on [`RichDocumentView`].

use super::*;
use crate::model::inline::StyleSpan;
use crate::model::source::{
    SourceBias, SourceBuffer, SourceChangeSet, SourceEdit, SourceEditError,
    SourceInlinePresentation, SourceLinePresentation, SourcePresentation, SourceRichPresentation,
};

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
    projected: bool,
}

pub(super) struct SourceView {
    buffer: SourceBuffer,
    provider: Option<Box<dyn SourcePresentation>>,
    presentation: Vec<SourceLinePresentation>,
    inline_styles: Vec<SourceInlinePresentation>,
    previews: Vec<SourcePreview>,
    preview_selection: Option<(BlockId, BlockId)>,
    previews_dirty: bool,
    reveal_all: bool,
    revealed_by_focus: Option<BlockId>,
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
}

impl SourceView {
    fn project(&mut self, change: Option<&SourceChangeSet>, document: &mut Document) {
        let SourceRichPresentation {
            lines,
            mut inline_styles,
            mut blocks,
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
            entry.hidden.sort_by_key(|range| (range.start, range.end));
            let mut boundaries = text
                .grapheme_indices(true)
                .map(|(offset, _)| offset)
                .chain(std::iter::once(text.len()))
                .peekable();
            let mut end = None;
            entry.hidden.retain_mut(|range| {
                if range.start >= range.end || end.is_some_and(|previous| previous > range.start) {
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
                end = Some(range.end);
                true
            });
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
                end = entry.lines.end;
                visit_preview_children(&mut entry.block, &mut |id| *id = document.alloc_block_id());
                Some(SourcePreview {
                    lines: entry.lines,
                    block: entry.block,
                    projected: false,
                })
            })
            .collect();
        self.previews_dirty = true;
    }

    fn line_presentation(&self, index: usize) -> Option<&SourceLinePresentation> {
        let at = self
            .presentation
            .binary_search_by_key(&index, |entry| entry.line)
            .ok()?;
        self.presentation.get(at)
    }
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
            previews: Vec::new(),
            preview_selection: None,
            previews_dirty: false,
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
        cx.notify();
    }

    /// Authoritative file text and edit revision; the rich block tree is a derived display only.
    pub fn source_buffer(&self) -> Option<&SourceBuffer> {
        self.source.as_ref().map(|source| &source.buffer)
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
        self.discard_source_previews();
        let Some(source) = &mut self.source else {
            return;
        };
        source.provider = provider;
        source.project(None, &mut self.document);
        let scroll = self.flow.capture_anchor(self.scroll_y);
        self.sync_source_lines();
        self.refresh_source_reveal();
        self.resync_layout_with_anchor(scroll);
        cx.notify();
    }

    /// Switches between projected and raw presentation without creating an undo entry.
    pub fn reveal_source(&mut self, reveal: bool, cx: &mut Context<Self>) {
        let Some(source) = &mut self.source else {
            return;
        };
        if source.reveal_all != reveal {
            source.reveal_all = reveal;
            let scroll = self.flow.capture_anchor(self.scroll_y);
            self.sync_source_lines();
            self.refresh_source_reveal();
            self.resync_layout_with_anchor(scroll);
            cx.notify();
        }
    }

    /// Whether the view is showing the raw source instead of its projection.
    pub fn source_syntax_revealed(&self) -> Option<bool> {
        self.source.as_ref().map(|source| source.reveal_all)
    }

    /// Active source selection as ordered file byte offsets, including hidden bytes and separators.
    pub fn source_selection(&self) -> Option<Range<usize>> {
        self.current_source_selection().map(SourceSelection::range)
    }

    /// Places the native selection at file byte offsets without creating an undo entry.
    pub fn select_source(
        &mut self,
        anchor: usize,
        focus: usize,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let (Some(anchor), Some(focus)) = (self.source_doc_pos(anchor), self.source_doc_pos(focus))
        else {
            return CommandOutcome::NoOp;
        };
        self.dispatch_command(
            RichCommand::SetSelection(Some(Box::new(DocumentSelection::Text {
                anchor,
                focus,
                affinity: Affinity::Downstream,
                goal_x: None,
                stored_marks: None,
            }))),
            cx,
        )
    }

    /// Applies a batch of source edits as one undoable operation. A stale revision is rejected.
    /// Like programmatic rich transactions, this deliberately bypasses the user interaction policy.
    pub fn apply_source_edits(
        &mut self,
        revision: u64,
        edits: Vec<SourceEdit>,
        cx: &mut Context<Self>,
    ) -> Result<bool, SourceEditError> {
        self.edit_source(revision, edits, None, cx)
    }

    fn source_offset(&self, position: &DocPos) -> Option<usize> {
        let buffer = self.source_buffer()?;
        let index = self.document.top_level_index(position.leaf_block_id()?)?;
        let line = buffer.lines().get(index)?;
        let offset = line.start + position.offset.min(line.len());
        buffer.text().is_char_boundary(offset).then_some(offset)
    }

    fn source_doc_pos(&self, offset: usize) -> Option<DocPos> {
        let (index, local) = self.source_buffer()?.line_position(offset)?;
        Some(DocPos::top_level(
            self.document.blocks.get(index)?.id,
            local,
        ))
    }

    pub(super) fn source_line_text(&self, pos: &DocPos) -> Option<&str> {
        let source = self.source_buffer()?;
        let index = self.document.top_level_index(pos.leaf_block_id()?)?;
        source.text().get(source.lines().get(index)?.clone())
    }

    pub(super) fn map_source_canvas_hit(
        &self,
        canvas_y: f32,
        hit: Option<crate::layout::flow::CanvasHitResult>,
    ) -> Option<crate::layout::flow::CanvasHitResult> {
        let Some(source) = self
            .source
            .as_ref()
            .filter(|source| !source.previews.is_empty())
        else {
            return hit;
        };
        let Some(index) = self
            .flow
            .canvas_block_index(canvas_y, self.document.blocks.len())
        else {
            return hit;
        };
        let search = source
            .previews
            .binary_search_by_key(&index, |preview| preview.lines.start);
        if !search.is_ok_and(|index| source.previews[index].projected) {
            return hit;
        }
        if hit
            .as_ref()
            .is_some_and(|hit| hit.code_block_copy.is_some())
        {
            return hit;
        }
        Some(crate::layout::flow::CanvasHitResult {
            pos: DocPos::top_level(self.document.blocks[index].id, 0),
            affinity: Affinity::Downstream,
            hit: crate::layout::line::HitResult {
                offset: 0,
                affinity: Affinity::Downstream,
                inline_object: None,
                link: None,
            },
            toggled_heading: None,
            toggled_checklist: None,
            code_block_copy: None,
            code_block_language: None,
        })
    }

    fn current_source_selection(&self) -> Option<SourceSelection> {
        let DocumentSelection::Text {
            anchor,
            focus,
            affinity,
            ..
        } = self.selection.as_ref()?
        else {
            return None;
        };
        Some(SourceSelection {
            anchor: self.source_offset(anchor)?,
            focus: self.source_offset(focus)?,
            affinity: *affinity,
        })
    }

    fn restore_source_previews(&mut self) {
        let Some(source) = &mut self.source else {
            return;
        };
        for preview in &mut source.previews {
            if preview.projected {
                swap_preview(&mut self.document.blocks[preview.lines.start], preview);
            }
        }
        source.previews_dirty = true;
        self.flow.set_source_hidden_blocks(Vec::new());
    }

    fn discard_source_previews(&mut self) {
        self.restore_source_previews();
        if let Some(source) = &mut self.source {
            for preview in &mut source.previews {
                visit_preview_children(&mut preview.block, &mut |id| {
                    self.flow.cache.invalidate_block(*id);
                });
            }
        }
    }

    fn sync_source_lines(&mut self) -> ChangeSet {
        self.restore_source_previews();
        let Some(source) = &mut self.source else {
            return ChangeSet::default();
        };
        let source_lines = source.buffer.lines();
        let text = source.buffer.text();
        let previous = &self.document.blocks;
        let same_line = |block: &BlockNode, line: &Range<usize>| {
            block
                .kind
                .inline_content()
                .is_some_and(|content| content.text == text[line.clone()])
        };
        let prefix = previous
            .iter()
            .zip(source_lines)
            .take_while(|(block, line)| same_line(block, line))
            .count();
        let suffix = previous[prefix..]
            .iter()
            .rev()
            .zip(source_lines[prefix..].iter().rev())
            .take_while(|(block, line)| same_line(block, line))
            .count();
        let old_end = previous.len() - suffix;
        let new_end = source_lines.len() - suffix;
        let reuse_end = old_end.min(new_end);
        let mut changes = ChangeSet {
            structure_changed: old_end != new_end,
            ..Default::default()
        };
        for (block, line) in self.document.blocks[prefix..reuse_end]
            .iter_mut()
            .zip(&source_lines[prefix..reuse_end])
        {
            let mut content = InlineContent::empty();
            content.push_text(&text[line.clone()], Default::default());
            block.kind = BlockKind::paragraph(content);
            block.bump_version();
            changes.dirty_blocks.push(block.id);
        }
        for block in &self.document.blocks[reuse_end..old_end] {
            self.flow
                .set_source_hidden_ranges(&self.document, block.id, &[]);
            self.flow.cache.invalidate_block(block.id);
        }
        if new_end > reuse_end {
            let added: Vec<_> = source_lines[reuse_end..new_end]
                .iter()
                .map(|line| {
                    let mut content = InlineContent::empty();
                    content.push_text(&text[line.clone()], Default::default());
                    let id = self.document.alloc_block_id();
                    changes.dirty_blocks.push(id);
                    BlockNode::new(id, BlockKind::paragraph(content), BlockStyle::default())
                })
                .collect();
            self.document.blocks.splice(reuse_end..old_end, added);
        } else {
            self.document.blocks.drain(reuse_end..old_end);
        }
        let mut entries = source.presentation.iter().peekable();
        let mut inline_styles = source.inline_styles.iter().peekable();
        for index in 0..self.document.blocks.len() {
            let presentation = entries.next_if(|entry| entry.line == index);
            let block = &mut self.document.blocks[index];
            let style = if source.reveal_all {
                BlockStyle::default()
            } else {
                presentation
                    .map(|entry| entry.style.clone())
                    .unwrap_or_default()
            };
            if block.style != style {
                block.style = style;
                block.bump_version();
            }
            let spans = inline_styles
                .next_if(|entry| entry.line == index)
                .filter(|_| !source.reveal_all)
                .map_or(&[][..], |entry| entry.spans.as_slice());
            let inline_style = InlineStyle::default();
            if let Some(content) = block.kind.inline_content_mut()
                && !content
                    .spans
                    .iter()
                    .filter(|span| span.style != inline_style)
                    .eq(spans.iter())
            {
                *content = source_inline(&content.text, spans);
                block.bump_version();
            }
            let id = block.id;
            let ranges = if source.reveal_all || source.revealed_by_focus == Some(id) {
                &[][..]
            } else {
                presentation.map_or(&[][..], |entry| entry.hidden.as_slice())
            };
            self.flow
                .set_source_hidden_ranges(&self.document, id, ranges);
        }
        changes
    }

    fn refresh_source_previews(&mut self) {
        let Some(source) = &mut self.source else {
            return;
        };
        if source.previews.is_empty() {
            return;
        }
        let selection = match &self.selection {
            Some(DocumentSelection::Text { anchor, focus, .. }) => {
                anchor.leaf_block_id().zip(focus.leaf_block_id())
            }
            _ => None,
        };
        if !source.previews_dirty && source.preview_selection == selection {
            return;
        }
        source.preview_selection = selection;
        let selected_lines = selection.and_then(|(anchor, focus)| {
            let anchor = self.document.top_level_index(anchor)?;
            let focus = self.document.top_level_index(focus)?;
            Some(anchor.min(focus)..anchor.max(focus) + 1)
        });
        source.previews_dirty = false;
        let mut covered = Vec::new();
        let mut changed = false;
        for preview in &mut source.previews {
            let project = !source.reveal_all
                && !selected_lines.as_ref().is_some_and(|selection| {
                    selection.start < preview.lines.end && preview.lines.start < selection.end
                });
            let block = &mut self.document.blocks[preview.lines.start];
            if project != preview.projected {
                swap_preview(block, preview);
                self.flow.cache.invalidate_block(block.id);
                changed = true;
            }
            if project && preview.lines.len() > 1 {
                covered.push(preview.lines.start + 1..preview.lines.end);
            }
        }
        self.flow.set_source_hidden_blocks(covered);
        if changed {
            let scroll = self.flow.capture_anchor(self.scroll_y);
            self.resync_layout_with_anchor(scroll);
        }
    }

    pub(crate) fn refresh_source_reveal(&mut self) {
        self.refresh_source_previews();
        let Some(source) = &mut self.source else {
            return;
        };
        let focus = match &self.selection {
            Some(DocumentSelection::Text { focus, .. }) => Some(focus),
            _ => None,
        };
        let next = self
            .ime_preedit
            .as_ref()
            .map(|preedit| preedit.block_id)
            .or_else(|| {
                let focus = focus?;
                let id = focus.leaf_block_id()?;
                let index = self.document.top_level_index(id)?;
                let line_len = source.buffer.lines().get(index)?.len();
                source
                    .line_presentation(index)?
                    .hidden
                    .iter()
                    .any(|range| {
                        if range.end == line_len && range.start != 0 {
                            range.start < focus.offset && focus.offset <= range.end
                        } else {
                            range.contains(&focus.offset) && (range.start != 0 || focus.offset != 0)
                        }
                    })
                    .then_some(id)
            });
        let previous = std::mem::replace(&mut source.revealed_by_focus, next);
        if previous == next || source.reveal_all {
            return;
        }
        if let Some(previous) = previous
            && let Some(index) = self.document.top_level_index(previous)
        {
            let ranges = source
                .line_presentation(index)
                .map_or(&[][..], |entry| entry.hidden.as_slice());
            self.flow
                .set_source_hidden_ranges(&self.document, previous, ranges);
        }
        if let Some(next) = next {
            self.flow
                .set_source_hidden_ranges(&self.document, next, &[]);
        }
    }

    fn finish_source_edit(
        &mut self,
        change: SourceChangeSet,
        selection: Option<SourceSelection>,
        cx: &mut Context<Self>,
    ) {
        let scroll = self.flow.capture_anchor(self.scroll_y);
        self.ime_preedit = None;
        self.discard_source_previews();
        if let Some(source) = &mut self.source {
            source.project(Some(&change), &mut self.document);
        }
        let changes = self.sync_source_lines();
        let selection = selection.and_then(|selection| {
            Some(DocumentSelection::Text {
                anchor: self.source_doc_pos(selection.anchor)?,
                focus: self.source_doc_pos(selection.focus)?,
                affinity: selection.affinity,
                goal_x: None,
                stored_marks: None,
            })
        });
        self.update_selection(selection, cx);
        self.refresh_source_reveal();
        self.resync_layout_with_anchor(scroll);
        self.pending_reveal = self.active_text_selection().map(|(_, focus, _)| focus);
        self.notify_transaction_applied(changes, cx);
        self.reset_caret_blink(cx);
        cx.emit(RichDocumentEvent::SourceEdited { change });
        cx.notify();
    }

    fn edit_source(
        &mut self,
        revision: u64,
        edits: Vec<SourceEdit>,
        caret_after: Option<usize>,
        cx: &mut Context<Self>,
    ) -> Result<bool, SourceEditError> {
        let previous = self.current_source_selection();
        let source = self
            .source
            .as_mut()
            .ok_or(SourceEditError::NotSourceBacked)?;
        let Some(applied) = source.buffer.apply(revision, edits)? else {
            return Ok(false);
        };
        let next = caret_after
            .map(SourceSelection::caret)
            .or_else(|| previous.map(|selection| selection.mapped(&applied.changes)));
        source.undo.push(HistoryEntry {
            edits: applied.inverse,
            selection: previous,
        });
        source.redo.clear();
        self.finish_source_edit(applied.changes, next, cx);
        Ok(true)
    }

    fn source_history(&mut self, redo: bool, cx: &mut Context<Self>) -> CommandOutcome {
        let previous = self.current_source_selection();
        let Some(source) = &mut self.source else {
            return CommandOutcome::NoOp;
        };
        let (from, to) = if redo {
            (&mut source.redo, &mut source.undo)
        } else {
            (&mut source.undo, &mut source.redo)
        };
        let Some(entry) = from.pop() else {
            return CommandOutcome::NoOp;
        };
        match source.buffer.apply(source.buffer.revision(), entry.edits) {
            Ok(Some(applied)) => {
                to.push(HistoryEntry {
                    edits: applied.inverse,
                    selection: previous,
                });
                self.finish_source_edit(applied.changes, entry.selection, cx);
                CommandOutcome::Executed
            }
            Ok(None) => CommandOutcome::NoOp,
            Err(error) => {
                eprintln!("gpui-rich source history: {error}");
                CommandOutcome::NoOp
            }
        }
    }

    fn source_replace(
        &mut self,
        revision: u64,
        range: Range<usize>,
        text: String,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let caret = range.start + text.len();
        let replaced_selection = !range.is_empty();
        match self.edit_source(revision, vec![SourceEdit { range, text }], Some(caret), cx) {
            Ok(true) => CommandOutcome::Executed,
            Ok(false) if replaced_selection => self.select_source(caret, caret, cx),
            Ok(false) => CommandOutcome::NoOp,
            Err(error) => {
                eprintln!("gpui-rich source edit: {error}");
                CommandOutcome::NoOp
            }
        }
    }

    fn move_source_caret(
        &mut self,
        direction: MoveDirection,
        unit: MoveUnit,
        extend: bool,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(buffer) = self.source_buffer() else {
            return CommandOutcome::NoOp;
        };
        let text = buffer.text();
        let backward = matches!(direction, MoveDirection::Backward | MoveDirection::Up);
        let Some(current) = self.current_source_selection() else {
            let offset = if backward { text.len() } else { 0 };
            return self.select_source(offset, offset, cx);
        };
        let mut affinity = Affinity::Downstream;
        let mut goal_x = None;
        let next = match unit {
            MoveUnit::Grapheme if !extend && current.anchor != current.focus => {
                let range = current.range();
                Some(if backward { range.start } else { range.end })
            }
            MoveUnit::Grapheme => Some(if backward {
                previous_grapheme_boundary(text, current.focus)
            } else {
                next_grapheme_boundary(text, current.focus)
            }),
            MoveUnit::Word => Some(if backward {
                previous_word_boundary(text, current.focus)
            } else {
                next_word_boundary(text, current.focus)
            }),
            MoveUnit::DocumentBoundary => Some(if backward { 0 } else { text.len() }),
            MoveUnit::Paragraph => buffer.line_position(current.focus).and_then(|(line, _)| {
                let adjacent = if backward {
                    line.checked_sub(1)?
                } else {
                    line + 1
                };
                buffer.lines().get(adjacent).map(|range| range.start)
            }),
            MoveUnit::LineBoundary => buffer.line_position(current.focus).and_then(|(line, _)| {
                let line = buffer.lines().get(line)?;
                let cached = self.source_doc_pos(current.focus).and_then(|pos| {
                    self.flow
                        .cached_line_boundary(&pos, current.affinity, !backward)
                });
                Some(if let Some((offset, edge_affinity)) = cached {
                    affinity = edge_affinity;
                    line.start + offset
                } else if backward {
                    line.start
                } else {
                    line.end
                })
            }),
            MoveUnit::Line => buffer
                .line_position(current.focus)
                .and_then(|(line, column)| {
                    let previous_goal = match &self.selection {
                        Some(DocumentSelection::Text { goal_x, .. }) => *goal_x,
                        _ => None,
                    };
                    let adjacent = if backward {
                        line.checked_sub(1)
                    } else {
                        Some(line + 1)
                    };
                    let cached = self.source_doc_pos(current.focus).and_then(|pos| {
                        self.flow.cached_vertical_move(
                            &pos,
                            current.affinity,
                            previous_goal,
                            if backward { -1 } else { 1 },
                            &self.document,
                            f32::from(self.last_viewport_bounds.size.width).max(200.0),
                            self.zoom,
                        )
                    });
                    if let Some((pos, hit_affinity, hit_goal)) = cached {
                        goal_x = Some(hit_goal);
                        if let Some(offset) = self.source_offset(&pos)
                            && buffer.line_position(offset).is_some_and(|(hit_line, _)| {
                                hit_line == line
                                    || (adjacent == Some(hit_line)
                                        && self.flow.is_visible(hit_line)
                                        && self.document.blocks[hit_line].kind.is_paragraph())
                            })
                        {
                            affinity = hit_affinity;
                            return Some(offset);
                        }
                    }
                    let target = buffer.lines().get(adjacent?)?;
                    Some(text.floor_char_boundary(target.start + column.min(target.len())))
                }),
        };
        let Some(next) = next.and_then(|offset| self.source_doc_pos(offset)) else {
            return CommandOutcome::NoOp;
        };
        let anchor = if extend {
            self.source_doc_pos(current.anchor)
                .unwrap_or_else(|| next.clone())
        } else {
            next.clone()
        };
        self.ime_preedit = None;
        let changed = self.update_selection(
            Some(DocumentSelection::Text {
                anchor,
                focus: next,
                affinity,
                goal_x,
                stored_marks: None,
            }),
            cx,
        );
        if changed {
            self.pending_reveal = self.active_text_selection().map(|(_, focus, _)| focus);
            self.reset_caret_blink(cx);
            self.ensure_caret_visible();
            CommandOutcome::Executed
        } else {
            CommandOutcome::NoOp
        }
    }

    pub(super) fn execute_source_command(
        &mut self,
        command: &RichCommand,
        cx: &mut Context<Self>,
    ) -> Option<CommandOutcome> {
        let source = self.source_buffer()?;
        let selection = self.current_source_selection();
        let revision = source.revision();
        let selection_range = || selection.map(SourceSelection::range).unwrap_or(0..0);
        let outcome = match command {
            RichCommand::SelectAll => {
                let anchor = self.source_doc_pos(0)?;
                let focus = self.source_doc_pos(source.text().len())?;
                self.ime_preedit = None;
                if self.update_selection(
                    Some(DocumentSelection::Text {
                        anchor,
                        focus,
                        affinity: Affinity::Downstream,
                        goal_x: None,
                        stored_marks: None,
                    }),
                    cx,
                ) {
                    CommandOutcome::Executed
                } else {
                    CommandOutcome::NoOp
                }
            }
            RichCommand::MoveCaret {
                direction,
                unit,
                extend_selection,
            } if self
                .source
                .as_ref()
                .is_some_and(|source| !source.previews.is_empty()) =>
            {
                self.move_source_caret(*direction, *unit, *extend_selection, cx)
            }
            RichCommand::Undo => self.source_history(false, cx),
            RichCommand::Redo => self.source_history(true, cx),
            RichCommand::InsertText(text) | RichCommand::PasteText(text) => {
                self.source_replace(revision, selection_range(), text.clone(), cx)
            }
            RichCommand::ReplaceText { range, text } => {
                let Some(start) = self.source_offset(&range.start) else {
                    return Some(CommandOutcome::NoOp);
                };
                let Some(end) = self.source_offset(&range.end) else {
                    return Some(CommandOutcome::NoOp);
                };
                self.source_replace(revision, start.min(end)..start.max(end), text.clone(), cx)
            }
            RichCommand::PasteHtml { html, plain_text } => {
                let text = plain_text
                    .clone()
                    .unwrap_or_else(|| ClipboardFragment::from_html(html).to_plain_text());
                self.source_replace(revision, selection_range(), text, cx)
            }
            RichCommand::PasteFragment {
                fragment,
                plain_text,
                ..
            } => {
                let text = plain_text
                    .clone()
                    .unwrap_or_else(|| fragment.to_plain_text());
                self.source_replace(revision, selection_range(), text, cx)
            }
            RichCommand::SplitBlock | RichCommand::InsertSoftBreak => {
                let range = selection_range();
                let line = source
                    .line_position(range.start)
                    .map_or(0, |(line, _)| line);
                let separator = source.line_break_at(line).to_owned();
                self.source_replace(revision, range, separator, cx)
            }
            RichCommand::Delete { direction, unit } => {
                let Some(selection) = selection else {
                    return Some(CommandOutcome::NoOp);
                };
                let mut range = selection.range();
                if range.is_empty() {
                    let offset = range.start;
                    let text = source.text();
                    use input::{
                        next_grapheme_boundary, next_word_boundary, previous_grapheme_boundary,
                        previous_word_boundary,
                    };
                    let backward = matches!(direction, MoveDirection::Backward | MoveDirection::Up);
                    let boundary = match (unit, backward) {
                        (MoveUnit::Word, true) => previous_word_boundary(text, offset),
                        (MoveUnit::Word, false) => next_word_boundary(text, offset),
                        (MoveUnit::LineBoundary, _) => self
                            .source_doc_pos(offset)
                            .and_then(|pos| {
                                let (local, _) = self.flow.cached_line_boundary(
                                    &pos,
                                    selection.affinity,
                                    !backward,
                                )?;
                                Some(offset - pos.offset + local)
                            })
                            .unwrap_or(offset),
                        (MoveUnit::DocumentBoundary, true) => 0,
                        (MoveUnit::DocumentBoundary, false) => text.len(),
                        (_, true) => previous_grapheme_boundary(text, offset),
                        (_, false) => next_grapheme_boundary(text, offset),
                    };
                    range = boundary.min(offset)..boundary.max(offset);
                }
                self.source_replace(revision, range, String::new(), cx)
            }
            RichCommand::Indent => {
                self.source_replace(revision, selection_range(), "\t".into(), cx)
            }
            command if command.is_document_mutation() => {
                let source = self.source.as_mut()?;
                let Some(edits) = source.provider.as_mut().and_then(|provider| {
                    provider.plan_edit(&source.buffer, selection_range(), command)
                }) else {
                    return Some(CommandOutcome::RejectedByPolicy);
                };
                match self.apply_source_edits(revision, edits, cx) {
                    Ok(true) => CommandOutcome::Executed,
                    Ok(false) => CommandOutcome::NoOp,
                    Err(error) => {
                        eprintln!("gpui-rich source extension edit: {error}");
                        CommandOutcome::NoOp
                    }
                }
            }
            _ => return None,
        };
        Some(outcome)
    }
}
