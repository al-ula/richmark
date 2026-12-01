use super::*;

pub(super) struct VisibleDecorations {
    pub(super) search_match_highlights: Vec<(Rect, bool)>,
    pub(super) decoration_highlights: Vec<(Rect, RgbaColor)>,
    pub(super) block_decorations: Vec<PrepaintBlockDecoration>,
    pub(super) block_inline_decorations: HashMap<BlockId, Vec<InlineDecoration>>,
    pub(super) decoration_overlays: Vec<PrepaintDecorationOverlay>,
}

pub(super) fn collect_visible_decorations(
    view: &RichDocumentView,
    visible: &[VisibleBlock<GpuiGlyphBackend>],
    table_paint_cells: &TablePaintCells,
    viewport_height: f32,
) -> VisibleDecorations {
    let mut search_match_highlights = Vec::new();
    let mut decoration_highlights = Vec::new();
    let mut block_decorations = Vec::new();
    let mut block_inline_decorations: HashMap<BlockId, Vec<InlineDecoration>> = HashMap::new();
    let mut decoration_overlays = Vec::new();

    let decorate_source = view.source_syntax_revealed() == Some(false);
    if decorate_source
        || !view.decoration_providers.is_empty()
        || !view.navigation.search.matches.is_empty()
    {
        let min_y = view.scroll_y - OVERSCAN_PX;
        let max_y = view.scroll_y + viewport_height + OVERSCAN_PX;
        let stylesheet = view.effective_stylesheet();
        let gutter_width = pt_to_px(
            view.chrome_metrics().decoration_gutter_pt.max(0.0),
            view.zoom,
        );
        let mut collect = |layout: &BlockLayout<GpuiGlyphBackend>, x: f32, y: f32| {
            let block_id = layout.id;
            let paragraph = layout.paragraph();
            let content = layout.content_origin();
            let (text_x, text_y) = (x + content.x, y + content.y);
            if let Some(paragraph) = paragraph {
                for (match_range, is_active) in view.navigation.matches_in_block(block_id) {
                    for rect in paragraph.selection_rects(match_range, false) {
                        search_match_highlights.push((rect.translate(text_x, text_y), is_active));
                    }
                }
            }
            if !decorate_source && view.decoration_providers.is_empty() {
                return;
            }
            let Some(block) = view.document.find_block(block_id) else {
                return;
            };
            let mut writer = DecorationWriter::new(block);
            let context = DecorationContext {
                document: &view.document,
                block,
                selection: view.selection.as_ref(),
            };
            for (_, provider) in &view.decoration_providers {
                provider.collect_decorations(&context, &mut writer);
            }
            if decorate_source {
                view.collect_source_text_decorations(block, &mut writer);
            }
            let mut aggregated = writer.finish();
            if aggregated.is_empty() {
                return;
            }

            let block_font_pt = block
                .style
                .resolved_base_text(&stylesheet, &view.document.config.default_style)
                .font_size_pt;
            let font_size_px = pt_to_px(block_font_pt, view.zoom).max(10.0);
            if let Some(chrome) = aggregated.block.take() {
                let first_line = paragraph.and_then(|paragraph| paragraph.lines.first());
                let label_y = text_y + first_line.map_or(0.0, |line| line.rect.y);
                let placeholder = chrome
                    .empty_placeholder
                    .filter(|_| {
                        !view
                            .ime_preedit
                            .as_ref()
                            .is_some_and(|preedit| preedit.block_id == block_id)
                    })
                    .map(|text| PrepaintPlaceholder {
                        text: text.into(),
                        x: text_x + first_line.map_or(0.0, |line| line.rect.x),
                        y: label_y,
                        font_size_px,
                    });
                block_decorations.push(PrepaintBlockDecoration {
                    block_id,
                    rect: Rect::new(x, y, layout.width, layout.height),
                    highlight: chrome.highlight,
                    outline: chrome.outline,
                    placeholder,
                    gutter: chrome
                        .gutter_label
                        .filter(|_| gutter_width > 0.0)
                        .map(|label| {
                            (
                                Rect::new(
                                    x - gutter_width,
                                    label_y,
                                    gutter_width,
                                    font_size_px * 1.25,
                                ),
                                label,
                            )
                        }),
                });
            }
            let Some(paragraph) = paragraph else {
                return;
            };

            aggregated
                .inline
                .sort_by_key(|decoration| decoration.priority);

            for inline_decoration in &aggregated.inline {
                if let Some(background) = inline_decoration.background {
                    for rect in paragraph.selection_rects(inline_decoration.range(), false) {
                        decoration_highlights.push((rect.translate(text_x, text_y), background));
                    }
                }
            }

            let foreground_or_line: Vec<InlineDecoration> = aggregated
                .inline
                .into_iter()
                .filter(|decoration| {
                    decoration.foreground.is_some()
                        || decoration.underline.is_some()
                        || decoration.strikethrough
                })
                .collect();
            if !foreground_or_line.is_empty() {
                block_inline_decorations.insert(block_id, foreground_or_line);
            }

            for overlay in aggregated.overlays {
                let offset = overlay.offset().get();
                let affinity = overlay.affinity();
                match overlay.kind() {
                    OverlayDecorationKind::GhostText { text, color } => {
                        let anchor_rect = paragraph
                            .caret_rect(offset, affinity)
                            .translate(text_x, text_y);
                        decoration_overlays.push(PrepaintDecorationOverlay::GhostText {
                            anchor_rect,
                            font_size_px,
                            text: text.clone(),
                            color: *color,
                        });
                    }
                    OverlayDecorationKind::RemoteCaret { color, label } => {
                        let caret_rect = paragraph
                            .caret_rect(offset, affinity)
                            .translate(text_x, text_y);
                        decoration_overlays.push(PrepaintDecorationOverlay::RemoteCaret {
                            caret_rect,
                            color: *color,
                            label: label.clone(),
                        });
                    }
                }
            }
        };
        for block in visible {
            visit_visible_decoration_blocks(
                &block.layout,
                block.x,
                block.y,
                min_y..max_y,
                table_paint_cells,
                &mut collect,
            );
        }
    }

    if let Some((preview_block_id, preview_offset, preview_affinity, preview_text)) =
        view.active_completion_inline_preview()
        && let Some(preview_pos) = view
            .document
            .doc_pos_for_block(preview_block_id, preview_offset)
        && let Some(anchor_rect) =
            view.flow
                .caret_rect_in_visible(&preview_pos, preview_affinity, visible)
    {
        let block_font_pt = view
            .document
            .find_block(preview_block_id)
            .map(|block| {
                block
                    .style
                    .resolved_base_text(
                        &view.effective_stylesheet(),
                        &view.document.config.default_style,
                    )
                    .font_size_pt
            })
            .unwrap_or(view.document.config.default_style.font_size_pt);
        decoration_overlays.push(PrepaintDecorationOverlay::GhostText {
            anchor_rect,
            font_size_px: pt_to_px(block_font_pt, view.zoom).max(10.0),
            text: preview_text,
            color: None,
        });
    }
    VisibleDecorations {
        search_match_highlights,
        decoration_highlights,
        block_decorations,
        block_inline_decorations,
        decoration_overlays,
    }
}
