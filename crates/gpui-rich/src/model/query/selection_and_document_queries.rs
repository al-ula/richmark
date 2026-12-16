use super::*;

/// Dynamically dispatched document export query over a [`DynamicDocumentCodec`].
#[derive(Clone, Copy)]
pub struct ExportDocumentDynamic<'codec>(pub &'codec dyn DynamicDocumentCodec);

impl ModelQuery for ExportDocumentDynamic<'_> {
    const ID: &'static str = "rich.query.export_document_dynamic";
    type Output = Result<String, CodecError>;

    fn execute(self, context: &ModelQueryContext<'_>) -> Self::Output {
        self.0.encode_raw(context.document())
    }
}

pub(super) struct ModelClipboardFormatter<'document> {
    pub(super) document: &'document Document,
    pub(super) note_numbers: OnceCell<HashMap<AnchorId, u32>>,
}

impl<'document> ModelClipboardFormatter<'document> {
    pub(super) fn new(document: &'document Document) -> Self {
        Self {
            document,
            note_numbers: OnceCell::new(),
        }
    }

    pub(super) fn footnote_label(&self, kind: &str, data: &CustomPayload) -> Option<String> {
        let id = footnote_reference_id_from_payload(kind, data)?;
        let numbers = self
            .note_numbers
            .get_or_init(|| self.document.anchors.footnote_number_map(self.document));
        Some(
            numbers
                .get(&id)
                .map_or_else(|| "[?]".to_owned(), |number| format!("[{number}]")),
        )
    }
}

impl ClipboardCustomFormatter for ModelClipboardFormatter<'_> {
    fn plain_text_block(
        &self,
        shape: crate::model::block::BlockShapeKind,
        kind: &str,
        data: &CustomPayload,
    ) -> Option<String> {
        DefaultClipboardFormatter.plain_text_block(shape, kind, data)
    }

    fn html_block(
        &self,
        shape: crate::model::block::BlockShapeKind,
        kind: &str,
        data: &CustomPayload,
    ) -> Option<String> {
        DefaultClipboardFormatter.html_block(shape, kind, data)
    }

    fn plain_text_inline(&self, kind: &str, data: &CustomPayload) -> Option<String> {
        if matches!(kind, DROPDOWN_KIND | VARIABLE_KIND | PLACEHOLDER_KIND) {
            let json = data.to_json().ok()?;
            return Some(self.document.components.inline_fallback(kind, &json));
        }
        self.footnote_label(kind, data)
    }

    fn html_inline(&self, kind: &str, data: &CustomPayload) -> Option<String> {
        self.footnote_label(kind, data)
            .map(|label| format!("<sup>{label}</sup>"))
    }
}

pub(super) fn collect_outline_entries(
    block: &BlockNode,
    visible: bool,
    out: &mut Vec<OutlineEntry>,
) {
    match &block.kind {
        BlockKind::Text { content, .. } => {
            if let Some(heading) = block.kind.heading_data() {
                let text = content.text.replace(OBJECT_REPLACEMENT_CHAR, "");
                out.push(OutlineEntry {
                    block_id: block.id,
                    level: heading.level,
                    text,
                    collapsed: heading.collapsed,
                    visible,
                });
            }
        }
        BlockKind::Container { children, .. } => {
            for child in children {
                collect_outline_entries(child, visible, out);
            }
        }
        BlockKind::Grid { table, .. } => {
            for row in &table.rows {
                for cell in &row.cells {
                    for child in &cell.blocks {
                        collect_outline_entries(child, visible, out);
                    }
                }
            }
        }
        BlockKind::Leaf { .. } => {}
    }
}

pub(super) fn collect_document_stats(blocks: &[BlockNode], stats: &mut DocumentStatsSnapshot) {
    for block in blocks {
        stats.block_count += 1;
        match &block.kind {
            BlockKind::Text { content, .. } => {
                stats.leaf_block_count += 1;
                if block.kind.heading_data().is_some() {
                    stats.heading_count += 1;
                }
                count_text_stats(&content.text, stats);
            }
            BlockKind::Container { children, .. } => {
                collect_document_stats(children, stats);
            }
            BlockKind::Grid { table, .. } => {
                stats.table_count += 1;
                for row in &table.rows {
                    for cell in &row.cells {
                        collect_document_stats(&cell.blocks, stats);
                    }
                }
            }
            BlockKind::Leaf { .. } => {
                stats.leaf_block_count += 1;
            }
        }
    }
}

fn count_text_stats(text: &str, stats: &mut DocumentStatsSnapshot) {
    let mut in_word = false;
    for character in text.chars() {
        if character == OBJECT_REPLACEMENT_CHAR {
            in_word = false;
            continue;
        }
        stats.char_count += 1;
        if character.is_whitespace() {
            in_word = false;
        } else if !in_word {
            stats.word_count += 1;
            in_word = true;
        }
    }
}

fn table_cell_of(pos: &DocPos) -> Option<(BlockId, usize, usize)> {
    pos.path.iter().find_map(|segment| match *segment {
        PathSegment::TableCell { table_id, row, col } => Some((table_id, row, col)),
        PathSegment::Block(_) => None,
    })
}

pub(super) fn first_pos_in_table_cell(
    document: &Document,
    table_id: BlockId,
    cell_coords: (usize, usize),
) -> Option<DocPos> {
    let table = document.find_block(table_id)?.kind.table_block()?;
    let (_, placements, occupancy) = table.resolve_grid();
    let placement_index = occupancy
        .get(cell_coords.0)
        .and_then(|row| row.get(cell_coords.1))
        .and_then(|slot| *slot)?;
    let placement = placements.get(placement_index)?;
    let first_block = table
        .rows
        .get(placement.row_index)?
        .cells
        .get(placement.cell_index)?
        .blocks
        .first()?;
    document.doc_pos_for_block(first_block.id, 0)
}

pub(crate) fn compute_active_table_context(
    document: &Document,
    selection: Option<&DocumentSelection>,
) -> Option<ActiveTableContext> {
    match selection? {
        DocumentSelection::TableCells {
            table_id,
            anchor_cell,
            focus_cell,
        } => {
            let table = document.find_block(*table_id)?.kind.table_block()?;
            let (_, placements, occupancy) = table.resolve_grid();
            let min_row = anchor_cell.0.min(focus_cell.0);
            let min_col = anchor_cell.1.min(focus_cell.1);
            let placement_index = occupancy
                .get(min_row)
                .and_then(|row| row.get(min_col))
                .and_then(|slot| *slot)?;
            let placement = placements.get(placement_index)?;
            Some(ActiveTableContext {
                table_id: *table_id,
                row: placement.row_index,
                visual_col: placement.visual_col,
                cell_index: placement.cell_index,
                can_merge: anchor_cell != focus_cell,
                can_split: placement.colspan > 1 || placement.rowspan > 1,
            })
        }
        DocumentSelection::Text { focus, .. } => {
            let (table_id, row, cell_index) = table_cell_of(focus)?;
            let table = document.find_block(table_id)?.kind.table_block()?;
            let placement = table.placement_for_stored_cell(row, cell_index)?;
            Some(ActiveTableContext {
                table_id,
                row: placement.row_index,
                visual_col: placement.visual_col,
                cell_index: placement.cell_index,
                can_merge: false,
                can_split: placement.colspan > 1 || placement.rowspan > 1,
            })
        }
    }
}

pub(super) fn active_text_selection(
    document: &Document,
    selection: Option<&DocumentSelection>,
) -> Option<(DocPos, DocPos, Option<crate::model::style::InlineStyle>)> {
    match selection? {
        DocumentSelection::Text {
            anchor,
            focus,
            stored_marks,
            ..
        } => Some((anchor.clone(), focus.clone(), stored_marks.clone())),
        DocumentSelection::TableCells {
            table_id,
            anchor_cell,
            ..
        } => {
            let pos = first_pos_in_table_cell(document, *table_id, *anchor_cell)?;
            Some((pos.clone(), pos, None))
        }
    }
}

fn ordered_positions(document: &Document, first: &DocPos, second: &DocPos) -> (DocPos, DocPos) {
    if first.leaf_block_id() == second.leaf_block_id() {
        return if first.offset <= second.offset {
            (first.clone(), second.clone())
        } else {
            (second.clone(), first.clone())
        };
    }
    if let (Some(first_id), Some(second_id)) = (first.leaf_block_id(), second.leaf_block_id())
        && let (Some(first_top), Some(second_top)) = (
            document.top_level_index(first_id),
            document.top_level_index(second_id),
        )
    {
        return if (first_top, first.offset) <= (second_top, second.offset) {
            (first.clone(), second.clone())
        } else {
            (second.clone(), first.clone())
        };
    }
    let leaves = document.collect_leaf_blocks();
    let first_index = first
        .leaf_block_id()
        .and_then(|id| leaves.iter().position(|block| block.id == id))
        .unwrap_or(0);
    let second_index = second
        .leaf_block_id()
        .and_then(|id| leaves.iter().position(|block| block.id == id))
        .unwrap_or(0);
    if (first_index, first.offset) <= (second_index, second.offset) {
        (first.clone(), second.clone())
    } else {
        (second.clone(), first.clone())
    }
}

pub(super) fn visit_covered_leaf_blocks(
    document: &Document,
    anchor: &DocPos,
    focus: &DocPos,
    mut visitor: impl FnMut(&BlockNode, Range<usize>, Option<bool>) -> bool,
) {
    let (Some(anchor_leaf_id), Some(focus_leaf_id)) =
        (anchor.leaf_block_id(), focus.leaf_block_id())
    else {
        return;
    };
    if anchor_leaf_id == focus_leaf_id {
        if let Some(block) = document.find_block(anchor_leaf_id)
            && let Some(inline) = block.kind.inline_content()
        {
            let start = anchor.offset.min(focus.offset).min(inline.len());
            let end = anchor.offset.max(focus.offset).min(inline.len());
            let _ = visitor(block, start..end, None);
        }
        return;
    }

    // Fast path when both endpoints are top-level blocks: walk only the slice between them.
    if let (Some(anchor_top), Some(focus_top)) = (
        document.top_level_index(anchor_leaf_id),
        document.top_level_index(focus_leaf_id),
    ) {
        let ((start_top, start_offset), (end_top, end_offset)) =
            if (anchor_top, anchor.offset) <= (focus_top, focus.offset) {
                ((anchor_top, anchor.offset), (focus_top, focus.offset))
            } else {
                ((focus_top, focus.offset), (anchor_top, anchor.offset))
            };
        let mut leaves = Vec::new();
        for top_index in start_top..=end_top {
            let Some(top_block) = document.blocks.get(top_index) else {
                continue;
            };
            if let Some(inline) = top_block.kind.inline_content() {
                let inline_len = inline.len();
                let range_start = if top_index == start_top {
                    start_offset.min(inline_len)
                } else {
                    0
                };
                let range_end = if top_index == end_top {
                    end_offset.min(inline_len)
                } else {
                    inline_len
                };
                if !visitor(top_block, range_start..range_end, Some(false)) {
                    return;
                }
            } else {
                leaves.clear();
                collect_block_leaves(top_block, false, &mut leaves);
                for &(leaf, in_quote) in &leaves {
                    let inline_len = leaf.kind.inline_content().map_or(0, |c| c.len());
                    if !visitor(leaf, 0..inline_len, Some(in_quote)) {
                        return;
                    }
                }
            }
        }
        return;
    }

    let leaves = document.collect_leaf_blocks();
    let (Some(anchor_index), Some(focus_index)) = (
        leaves.iter().position(|block| block.id == anchor_leaf_id),
        leaves.iter().position(|block| block.id == focus_leaf_id),
    ) else {
        return;
    };
    let ((start_index, start_offset), (end_index, end_offset)) =
        if (anchor_index, anchor.offset) <= (focus_index, focus.offset) {
            ((anchor_index, anchor.offset), (focus_index, focus.offset))
        } else {
            ((focus_index, focus.offset), (anchor_index, anchor.offset))
        };

    for index in start_index..=end_index {
        let Some(block) = leaves.get(index) else {
            continue;
        };
        let Some(inline) = block.kind.inline_content() else {
            continue;
        };
        let range_start = if index == start_index {
            start_offset.min(inline.len())
        } else {
            0
        };
        let range_end = if index == end_index {
            end_offset.min(inline.len())
        } else {
            inline.len()
        };
        if range_start <= range_end && !visitor(block, range_start..range_end, None) {
            return;
        }
    }
}

fn collect_block_leaves<'doc>(
    block: &'doc BlockNode,
    in_blockquote: bool,
    out: &mut Vec<(&'doc BlockNode, bool)>,
) {
    match &block.kind {
        BlockKind::Text { .. } => out.push((block, in_blockquote)),
        BlockKind::Container { kind, children, .. } => {
            let next_in_quote = in_blockquote || kind.as_ref() == block_kinds::BLOCKQUOTE;
            for child in children {
                collect_block_leaves(child, next_in_quote, out);
            }
        }
        BlockKind::Grid { table, .. } => {
            for row in &table.rows {
                for cell in &row.cells {
                    for child in &cell.blocks {
                        collect_block_leaves(child, in_blockquote, out);
                    }
                }
            }
        }
        BlockKind::Leaf { .. } => {}
    }
}

pub(super) fn resolve_active_inline_style(
    document: &Document,
    anchor: &DocPos,
    focus: &DocPos,
    stored_marks: Option<&crate::model::style::InlineStyle>,
) -> Option<ResolvedTextStyle> {
    let is_collapsed = anchor == focus;
    let pos = if is_collapsed {
        focus.clone()
    } else {
        ordered_positions(document, anchor, focus).0
    };
    let block_id = pos.leaf_block_id()?;
    let block = document.find_block(block_id)?;
    let inline = block.kind.inline_content()?;
    let base_style = block
        .style
        .resolved_base_text(&document.stylesheet, &document.config.default_style);
    let local_style = if is_collapsed {
        stored_marks
            .cloned()
            .unwrap_or_else(|| inline.style_at_caret(pos.offset))
    } else {
        inline.style_at(pos.offset)
    };
    Some(local_style.resolve(&base_style))
}
