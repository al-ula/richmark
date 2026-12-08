use super::*;

#[allow(clippy::too_many_arguments)]
fn layout_source_or_plain_paragraph<S: TextShaper>(
    block_id: BlockId,
    content: &crate::model::inline::InlineContent,
    style: &crate::model::style::BlockStyle,
    sheet: &StyleSheet,
    config: &DocumentLayoutConfig,
    max_width: f32,
    zoom: f32,
    cache: &LayoutCache<S::Backend>,
    shaper: &mut S,
) -> ParagraphLayout<S::Backend> {
    if let Some(ranges) = cache.source_hidden_ranges.get(&block_id) {
        layout_source_paragraph(
            block_id, content, ranges, style, sheet, config, max_width, zoom, shaper,
        )
    } else {
        layout_paragraph_for_block(
            Some(block_id),
            content,
            style,
            sheet,
            config,
            max_width,
            zoom,
            shaper,
        )
    }
}

/// Computes the [`BlockLayout`] for a single [`BlockNode`] within `max_width` at `zoom`.
#[allow(clippy::too_many_arguments)]
pub fn layout_block<S: TextShaper>(
    block: &BlockNode,
    list_marker: Option<&str>,
    sheet: &StyleSheet,
    config: &DocumentLayoutConfig,
    max_width: f32,
    zoom: f32,
    cache: &mut LayoutCache<S::Backend>,
    shaper: &mut S,
) -> BlockLayout<S::Backend> {
    let space_before_px = pt_to_px(block.style.resolved_space_before(sheet), zoom);
    let space_after_px = pt_to_px(block.style.resolved_space_after(sheet), zoom);

    match &block.kind {
        BlockKind::Text {
            kind,
            data,
            content,
        } => match kind.as_ref() {
            block_kinds::PARAGRAPH => {
                let para = layout_source_or_plain_paragraph(
                    block.id,
                    content,
                    &block.style,
                    sheet,
                    config,
                    max_width,
                    zoom,
                    cache,
                    shaper,
                );
                let height = para.height;
                BlockLayout {
                    id: block.id,
                    version: block.version,
                    width: max_width,
                    height,
                    space_before_px,
                    space_after_px,
                    kind: BlockLayoutKind::Paragraph(para),
                }
            }
            block_kinds::HEADING => {
                let heading =
                    block
                        .kind
                        .heading_data()
                        .unwrap_or(crate::model::block::HeadingData {
                            level: 1,
                            collapsed: false,
                        });
                let para = layout_source_or_plain_paragraph(
                    block.id,
                    content,
                    &block.style,
                    sheet,
                    config,
                    max_width,
                    zoom,
                    cache,
                    shaper,
                );
                let height = para.height;
                let chrome_metrics = cache.chrome_metrics;
                let chevron_size = pt_to_px(chrome_metrics.heading_chevron_size_pt.max(4.0), zoom);
                let first_line_center = para
                    .lines
                    .first()
                    .map(|line| line.baseline_y - line.ascent * 0.38)
                    .unwrap_or(height * 0.5);
                let chevron_rect = Rect::new(
                    -chevron_size - pt_to_px(chrome_metrics.heading_chevron_gap_pt.max(0.0), zoom),
                    first_line_center - chevron_size * 0.5,
                    chevron_size,
                    chevron_size,
                );
                BlockLayout {
                    id: block.id,
                    version: block.version,
                    width: max_width,
                    height,
                    space_before_px,
                    space_after_px,
                    kind: BlockLayoutKind::Heading {
                        level: heading.level,
                        collapsed: heading.collapsed,
                        chevron_rect,
                        paragraph: para,
                    },
                }
            }
            block_kinds::LIST_ITEM => {
                let item =
                    block
                        .kind
                        .list_item_data()
                        .unwrap_or(crate::model::block::ListItemData {
                            list_id: crate::model::block::ListId(1),
                            kind: ListKind::Bullet,
                            indent_level: 0,
                            checked: None,
                        });
                let para = layout_source_or_plain_paragraph(
                    block.id,
                    content,
                    &block.style,
                    sheet,
                    config,
                    max_width,
                    zoom,
                    cache,
                    shaper,
                );
                let height = para.height;
                let marker = list_marker.map(str::to_string).unwrap_or_else(|| {
                    default_list_marker(item.kind, item.indent_level, 1, item.checked)
                });
                let chrome_metrics = cache.chrome_metrics;
                let indent_start = pt_to_px(block.style.indent_start_pt, zoom);
                let gutter_x = (indent_start
                    - pt_to_px(chrome_metrics.list_marker_gutter_pt.max(4.0), zoom))
                .max(0.0);
                let baseline_y = para
                    .lines
                    .first()
                    .map(|line| line.baseline_y)
                    .unwrap_or(pt_to_px(11.0, zoom));
                let checkbox_rect = item.checked.map(|_| {
                    let box_size = pt_to_px(chrome_metrics.checkbox_size_pt.max(6.0), zoom);
                    let center_y = para
                        .lines
                        .first()
                        .map(|line| line.baseline_y - line.ascent * 0.38)
                        .unwrap_or(baseline_y - box_size * 0.5);
                    Rect::new(gutter_x, center_y - box_size * 0.5, box_size, box_size)
                });
                BlockLayout {
                    id: block.id,
                    version: block.version,
                    width: max_width,
                    height,
                    space_before_px,
                    space_after_px,
                    kind: BlockLayoutKind::ListItem {
                        marker,
                        checked: item.checked,
                        marker_origin: Point::new(gutter_x, baseline_y),
                        checkbox_rect,
                        paragraph: para,
                    },
                }
            }
            block_kinds::CODE_BLOCK => {
                let language = block
                    .kind
                    .code_block_data()
                    .and_then(|code| code.language.clone());
                let chrome_metrics = cache.chrome_metrics;
                let pad_x = pt_to_px(chrome_metrics.code_padding_x_pt.max(0.0), zoom);
                let pad_y = pt_to_px(chrome_metrics.code_padding_y_pt.max(0.0), zoom);
                let header_h = pt_to_px(chrome_metrics.code_header_height_pt.max(0.0), zoom);
                let gutter = pt_to_px(chrome_metrics.code_line_number_gutter_pt.max(0.0), zoom)
                    .min((max_width - 2.0 * pad_x - 40.0).max(0.0));
                let inner_w = (max_width - 2.0 * pad_x - gutter).max(40.0);
                let para = layout_paragraph_for_block(
                    Some(block.id),
                    content,
                    &block.style,
                    sheet,
                    config,
                    inner_w,
                    zoom,
                    shaper,
                );
                let total_h = header_h + para.height + 2.0 * pad_y;
                let button_w = pt_to_px(chrome_metrics.code_copy_button_width_pt.max(12.0), zoom);
                let button_h = pt_to_px(chrome_metrics.code_copy_button_height_pt.max(10.0), zoom);
                let header_inset = pt_to_px(8.0, zoom);
                let button_gap = pt_to_px(4.0, zoom);
                let button_y = (header_h - button_h).clamp(0.0, header_inset);
                let delete_x = (max_width - button_w - header_inset).max(button_gap);
                let delete_button_rect = Rect::new(delete_x, button_y, button_w, button_h);
                let copy_x = (delete_x - button_w - button_gap).max(0.0);
                let copy_button_rect = Rect::new(copy_x, button_y, button_w, button_h);
                let language_left = header_inset;
                let label_chars = language
                    .as_deref()
                    .map_or(10usize, |name| name.chars().count().max(1));
                let desired_language_w =
                    pt_to_px((label_chars as f32 * 5.6 + 14.0).clamp(32.0, 120.0), zoom);
                let max_language_w =
                    (copy_button_rect.x - language_left - pt_to_px(6.0, zoom)).max(0.0);
                let language_rect = Rect::new(
                    language_left,
                    copy_button_rect.y,
                    desired_language_w.min(max_language_w),
                    copy_button_rect
                        .height
                        .min((header_h - copy_button_rect.y).max(0.0)),
                );
                let mut line_numbers = Vec::new();
                if gutter > 0.0 {
                    let mut line_number = 1;
                    let mut previous = 0;
                    for (index, line) in para.lines.iter().enumerate() {
                        let start = line.doc_range.start;
                        let breaks = content
                            .text
                            .as_bytes()
                            .get(previous..start)
                            .unwrap_or_default()
                            .iter()
                            .filter(|&&byte| byte == b'\n')
                            .count();
                        line_number += breaks;
                        if index == 0 || breaks > 0 {
                            line_numbers.push((index, line_number));
                        }
                        previous = start;
                    }
                }
                BlockLayout {
                    id: block.id,
                    version: block.version,
                    width: max_width,
                    height: total_h,
                    space_before_px,
                    space_after_px,
                    kind: BlockLayoutKind::CodeBlock {
                        language,
                        frame_rect: Rect::new(0.0, 0.0, max_width, total_h),
                        copy_button_rect,
                        delete_button_rect,
                        language_rect,
                        line_number_gutter_px: gutter,
                        line_numbers,
                        content_origin: Point::new(pad_x + gutter, header_h + pad_y),
                        paragraph: para,
                    },
                }
            }
            _ => {
                let raw_chrome =
                    shaper.measure_custom_chrome(BlockShapeKind::Text, kind, data, max_width, zoom);
                let chrome = if is_valid_custom_insets(raw_chrome) {
                    raw_chrome
                } else {
                    Insets::xy(pt_to_px(12.0, zoom), pt_to_px(8.0, zoom))
                };
                let inner_w = (max_width - chrome.horizontal()).max(40.0);
                let para = layout_paragraph_for_block(
                    Some(block.id),
                    content,
                    &block.style,
                    sheet,
                    config,
                    inner_w,
                    zoom,
                    shaper,
                );
                let total_h = (chrome.top + para.height + chrome.bottom).max(1.0);
                BlockLayout {
                    id: block.id,
                    version: block.version,
                    width: max_width,
                    height: total_h,
                    space_before_px,
                    space_after_px,
                    kind: BlockLayoutKind::CustomText {
                        kind: kind.clone(),
                        data: data.clone(),
                        bounds: Rect::new(0.0, 0.0, max_width, total_h),
                        chrome,
                        content_origin: Point::new(chrome.left, chrome.top),
                        paragraph: para,
                    },
                }
            }
        },
        BlockKind::Container {
            kind,
            data,
            children,
            editable_slots,
        } => {
            if kind.as_ref() == block_kinds::BLOCKQUOTE {
                let chrome_metrics = cache.chrome_metrics;
                let indent_px = pt_to_px(
                    block
                        .style
                        .indent_start_pt
                        .max(chrome_metrics.blockquote_min_indent_pt.max(4.0)),
                    zoom,
                );
                let child_max_w = (max_width - indent_px).max(40.0);
                let mut placed = Vec::with_capacity(children.len());
                let mut y = 0.0f32;
                let mut prev_after = 0.0f32;

                for (i, child) in children.iter().enumerate() {
                    let child_layout =
                        cache.get_or_layout(child, None, sheet, config, child_max_w, zoom, shaper);
                    if i > 0 {
                        y += prev_after.max(child_layout.space_before_px);
                    }
                    let ch = child_layout.height;
                    prev_after = child_layout.space_after_px;
                    placed.push(PlacedChildBlock {
                        x: indent_px,
                        y,
                        layout: child_layout,
                    });
                    y += ch;
                }
                let total_h = y.max(pt_to_px(16.0, zoom));
                let bar_w =
                    pt_to_px(chrome_metrics.blockquote_rail_width_pt.max(1.0), zoom).max(1.0);
                BlockLayout {
                    id: block.id,
                    version: block.version,
                    width: max_width,
                    height: total_h,
                    space_before_px,
                    space_after_px,
                    kind: BlockLayoutKind::Blockquote {
                        bar_rect: Rect::new(0.0, 0.0, bar_w, total_h),
                        children: placed,
                    },
                }
            } else if kind.as_ref() == crate::model::anchors::FOOTNOTE_BODY_KIND {
                let typed = data.as_typed::<crate::model::anchors::FootnoteBodyData>();
                let cached_meta = cache.footnote_body_meta.get(&block.id);
                let label = typed
                    .as_ref()
                    .filter(|meta| !meta.label.is_empty())
                    .map(|meta| SharedStr::from(meta.label.as_str()))
                    .or_else(|| cached_meta.map(|(label, _)| label.clone()))
                    .unwrap_or_default();
                let show_divider = typed
                    .as_ref()
                    .map(|meta| meta.show_divider)
                    .or_else(|| cached_meta.map(|(_, show)| *show))
                    .unwrap_or(false);
                let top_pad = if show_divider {
                    pt_to_px(10.0, zoom)
                } else {
                    0.0
                };
                let divider_y = pt_to_px(2.0, zoom);
                let gutter_px = pt_to_px(22.0, zoom);
                let child_max_w = (max_width - gutter_px).max(40.0);
                let mut footnote_config = config.clone();
                footnote_config.default_style.font_size_pt =
                    (footnote_config.default_style.font_size_pt * 0.88).max(8.5);
                footnote_config.default_style.color = crate::model::style::RgbaColor::MUTED;
                let mut footnote_sheet = sheet.clone();
                if let Some(normal) = footnote_sheet
                    .styles
                    .get_mut(&crate::model::style::StyleId::NORMAL)
                {
                    if let Some(size) = normal.text.font_size_pt {
                        normal.text.font_size_pt = Some((size * 0.88).max(8.5));
                    }
                    normal
                        .text
                        .color
                        .get_or_insert(crate::model::style::RgbaColor::MUTED);
                }
                let mut placed = Vec::with_capacity(children.len());
                let (mut y, mut prev_after) = (top_pad, 0.0f32);
                for (i, child) in children.iter().enumerate() {
                    let child_layout = cache.get_or_layout(
                        child,
                        None,
                        &footnote_sheet,
                        &footnote_config,
                        child_max_w,
                        zoom,
                        shaper,
                    );
                    if i > 0 {
                        y += prev_after.max(child_layout.space_before_px);
                    }
                    let ch = child_layout.height;
                    prev_after = child_layout.space_after_px;
                    placed.push(PlacedChildBlock {
                        x: gutter_px,
                        y,
                        layout: child_layout,
                    });
                    y += ch;
                }
                let total_h = y.max(top_pad + pt_to_px(14.0, zoom));
                let space_before_px = pt_to_px(if show_divider { 12.0 } else { 2.0 }, zoom);
                BlockLayout {
                    id: block.id,
                    version: block.version,
                    width: max_width,
                    height: total_h,
                    space_before_px,
                    space_after_px: pt_to_px(3.0, zoom),
                    kind: BlockLayoutKind::FootnoteBody {
                        label,
                        show_divider,
                        divider_y,
                        children: placed,
                    },
                }
            } else {
                let raw_chrome = shaper.measure_custom_chrome(
                    BlockShapeKind::Container,
                    kind,
                    data,
                    max_width,
                    zoom,
                );
                let chrome = if is_valid_custom_insets(raw_chrome) {
                    raw_chrome
                } else {
                    Insets::xy(pt_to_px(12.0, zoom), pt_to_px(8.0, zoom))
                };
                let child_max_w = (max_width - chrome.horizontal()).max(40.0);
                let gap = pt_to_px(12.0, zoom);
                let column_width = editable_slots
                    .as_ref()
                    .filter(|slots| {
                        children.len() > 1 && slots.layout() == EditableSlotLayout::SideBySide
                    })
                    .map(|_| (child_max_w + gap) / children.len() as f32 - gap)
                    .filter(|&width| width >= pt_to_px(96.0, zoom));
                let side_by_side = column_width.is_some();
                let child_width = column_width.unwrap_or(child_max_w);
                let mut placed = Vec::with_capacity(children.len());
                let mut y = chrome.top;
                let mut row_height = 0.0f32;
                let mut prev_after = 0.0f32;

                for (i, child) in children.iter().enumerate() {
                    let child_layout =
                        cache.get_or_layout(child, None, sheet, config, child_width, zoom, shaper);
                    if !side_by_side && i > 0 {
                        y += prev_after.max(child_layout.space_before_px);
                    }
                    let ch = child_layout.height;
                    prev_after = child_layout.space_after_px;
                    let x = if side_by_side {
                        chrome.left + i as f32 * (child_width + gap)
                    } else {
                        chrome.left
                    };
                    placed.push(PlacedChildBlock {
                        x,
                        y,
                        layout: child_layout,
                    });
                    if side_by_side {
                        row_height = row_height.max(ch);
                    } else {
                        y += ch;
                    }
                }
                let min_h = chrome.vertical() + pt_to_px(16.0, zoom);
                let total_h = (y + row_height + chrome.bottom).max(min_h);
                BlockLayout {
                    id: block.id,
                    version: block.version,
                    width: max_width,
                    height: total_h,
                    space_before_px,
                    space_after_px,
                    kind: BlockLayoutKind::CustomContainer {
                        kind: kind.clone(),
                        data: data.clone(),
                        bounds: Rect::new(0.0, 0.0, max_width, total_h),
                        chrome,
                        children: placed,
                        side_by_side,
                    },
                }
            }
        }
        BlockKind::Grid { kind, data, table } => {
            let chrome_metrics = cache.chrome_metrics;
            let table_space_before_px = space_before_px.max(pt_to_px(
                chrome_metrics.table_space_before_pt.max(0.0),
                zoom,
            ));
            let table_space_after_px =
                space_after_px.max(pt_to_px(chrome_metrics.table_space_after_pt.max(0.0), zoom));
            if kind.as_ref() == block_kinds::TABLE {
                let t_layout = layout_table(table, sheet, config, max_width, zoom, cache, shaper);
                let total_h = t_layout.total_height;
                let total_w = t_layout.total_width;
                BlockLayout {
                    id: block.id,
                    version: block.version,
                    width: total_w,
                    height: total_h,
                    space_before_px: table_space_before_px,
                    space_after_px: table_space_after_px,
                    kind: BlockLayoutKind::Table(t_layout),
                }
            } else {
                let raw_chrome =
                    shaper.measure_custom_chrome(BlockShapeKind::Grid, kind, data, max_width, zoom);
                let chrome = if is_valid_custom_insets(raw_chrome) {
                    raw_chrome
                } else {
                    Insets::xy(pt_to_px(12.0, zoom), pt_to_px(8.0, zoom))
                };
                let inner_w = (max_width - chrome.horizontal()).max(40.0);
                let t_layout = layout_table(table, sheet, config, inner_w, zoom, cache, shaper);
                let total_w = (t_layout.total_width + chrome.horizontal()).max(max_width);
                let total_h = (chrome.top + t_layout.total_height + chrome.bottom).max(1.0);
                BlockLayout {
                    id: block.id,
                    version: block.version,
                    width: total_w,
                    height: total_h,
                    space_before_px: table_space_before_px,
                    space_after_px: table_space_after_px,
                    kind: BlockLayoutKind::CustomGrid {
                        kind: kind.clone(),
                        data: data.clone(),
                        bounds: Rect::new(0.0, 0.0, total_w, total_h),
                        chrome,
                        content_origin: Point::new(chrome.left, chrome.top),
                        table: t_layout,
                    },
                }
            }
        }
        BlockKind::Leaf { kind, data } => {
            if kind.as_ref() == block_kinds::HORIZONTAL_RULE {
                let h = pt_to_px(
                    cache.chrome_metrics.horizontal_rule_height_pt.max(2.0),
                    zoom,
                );
                BlockLayout {
                    id: block.id,
                    version: block.version,
                    width: max_width,
                    height: h,
                    space_before_px,
                    space_after_px,
                    kind: BlockLayoutKind::HorizontalRule { rule_y: h * 0.5 },
                }
            } else {
                let raw_measured =
                    shaper.measure_custom_block(block.id, kind, data, max_width, zoom);
                let measured = if is_valid_custom_size(raw_measured) {
                    raw_measured
                } else {
                    crate::layout::geometry::Size::new(max_width.max(1.0), pt_to_px(44.0, zoom))
                };
                let width = measured.width.clamp(1.0, max_width.max(1.0));
                let height = measured.height.max(1.0);
                BlockLayout {
                    id: block.id,
                    version: block.version,
                    width,
                    height,
                    space_before_px,
                    space_after_px,
                    kind: BlockLayoutKind::CustomLeaf {
                        kind: kind.clone(),
                        data: data.clone(),
                        bounds: Rect::new(0.0, 0.0, width, height),
                    },
                }
            }
        }
    }
}
