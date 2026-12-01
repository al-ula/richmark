use super::*;

pub(super) fn layout_table<S: TextShaper>(
    table: &TableBlock,
    sheet: &StyleSheet,
    config: &DocumentLayoutConfig,
    max_width: f32,
    zoom: f32,
    cache: &mut LayoutCache<S::Backend>,
    shaper: &mut S,
) -> TableLayout<S::Backend> {
    let (col_count, placements, _) = table.resolve_grid();

    let column_widths = resolve_column_widths(&table.columns, col_count, max_width, zoom);
    let total_width: f32 = column_widths.iter().sum();

    let mut col_x = Vec::with_capacity(col_count + 1);
    let mut acc_x = 0.0f32;
    for &w in &column_widths {
        col_x.push(acc_x);
        acc_x += w;
    }
    col_x.push(acc_x);

    let row_count = table.rows.len();
    let mut row_heights =
        vec![pt_to_px(cache.chrome_metrics.table_min_row_height_pt.max(8.0), zoom); row_count];

    struct MeasuredCell<B: GlyphBackend> {
        cell_id: BlockId,
        row: usize,
        col: usize,
        cell_index: usize,
        colspan: u16,
        rowspan: u16,
        is_header: bool,
        x: f32,
        width: f32,
        content_height: f32,
        pad_top: f32,
        pad_bottom: f32,
        pad_left: f32,
        valign: CellVAlign,
        background: Option<RgbaColor>,
        children: Vec<PlacedChildBlock<B>>,
    }

    let mut placements = placements.into_iter().peekable();
    let mut measured = Vec::with_capacity(placements.len());

    for (r_idx, row) in table.rows.iter().enumerate() {
        while let Some(placement) = placements.next_if(|placement| placement.row_index == r_idx) {
            let cell_index = placement.cell_index;
            let cell = &row.cells[cell_index];
            let c_cursor = placement.visual_col;
            let colspan = placement.colspan;
            let rowspan = placement.rowspan;

            let cell_x = col_x[c_cursor];
            let cell_w = col_x[c_cursor + colspan] - cell_x;
            let pad_l = pt_to_px(cell.padding_pt.left, zoom);
            let pad_r = pt_to_px(cell.padding_pt.right, zoom);
            let pad_t = pt_to_px(cell.padding_pt.top, zoom);
            let pad_b = pt_to_px(cell.padding_pt.bottom, zoom);
            let inner_w = (cell_w - pad_l - pad_r).max(20.0);

            let mut children = Vec::with_capacity(cell.blocks.len());
            let mut cy = 0.0f32;
            let mut prev_after = 0.0f32;
            for (bi, child) in cell.blocks.iter().enumerate() {
                let layout = cache.get_or_layout(child, None, sheet, config, inner_w, zoom, shaper);
                if bi > 0 {
                    cy += prev_after.max(layout.space_before_px);
                }
                let h = layout.height;
                prev_after = layout.space_after_px;
                children.push(PlacedChildBlock {
                    x: 0.0,
                    y: cy,
                    layout,
                });
                cy += h;
            }

            let min_cell_h = cy + pad_t + pad_b;
            if rowspan == 1 {
                row_heights[r_idx] = row_heights[r_idx].max(min_cell_h);
            }

            measured.push(MeasuredCell {
                cell_id: cell.id,
                row: r_idx,
                col: c_cursor,
                cell_index,
                colspan: colspan as u16,
                rowspan: rowspan as u16,
                is_header: row.is_header,
                x: cell_x,
                width: cell_w,
                content_height: cy,
                pad_top: pad_t,
                pad_bottom: pad_b,
                pad_left: pad_l,
                valign: cell.valign,
                background: cell.background,
                children,
            });
        }
    }

    // Distribute surplus height from rowspan > 1 cells across their spanned rows.
    for mc in &measured {
        if mc.rowspan > 1 {
            let span_end = (mc.row + mc.rowspan as usize).min(row_count);
            let cur_sum: f32 = row_heights[mc.row..span_end].iter().sum();
            let needed = mc.content_height + mc.pad_top + mc.pad_bottom;
            if needed > cur_sum {
                let extra = (needed - cur_sum) / ((span_end - mc.row) as f32);
                for h in &mut row_heights[mc.row..span_end] {
                    *h += extra;
                }
            }
        }
    }

    let mut row_y = Vec::with_capacity(row_count + 1);
    let mut acc_y = 0.0f32;
    for &h in &row_heights {
        row_y.push(acc_y);
        acc_y += h;
    }
    row_y.push(acc_y);

    let cells = measured
        .into_iter()
        .map(|mut mc| {
            let y = row_y[mc.row];
            let h = row_y[mc.row + mc.rowspan as usize] - y;
            let inner_avail = (h - mc.pad_top - mc.pad_bottom).max(0.0);
            let valign_offset = match mc.valign {
                CellVAlign::Top => 0.0,
                CellVAlign::Middle => ((inner_avail - mc.content_height) * 0.5).max(0.0),
                CellVAlign::Bottom => (inner_avail - mc.content_height).max(0.0),
            };
            for ch in &mut mc.children {
                ch.x += mc.pad_left;
                ch.y += mc.pad_top + valign_offset;
            }
            TableCellLayout {
                cell_id: mc.cell_id,
                row: mc.row,
                col: mc.col,
                cell_index: mc.cell_index,
                colspan: mc.colspan,
                rowspan: mc.rowspan,
                is_header: mc.is_header,
                rect: Rect::new(mc.x, y, mc.width, h),
                background: mc.background,
                children: mc.children,
            }
        })
        .collect();

    TableLayout {
        total_width,
        total_height: acc_y,
        border_style: table.border_style,
        column_widths,
        row_heights,
        cells,
    }
}

fn resolve_column_widths(
    specs: &[ColumnSpec],
    col_count: usize,
    max_width: f32,
    zoom: f32,
) -> Vec<f32> {
    let mut widths = vec![0.0f32; col_count];
    let mut fixed_sum = 0.0f32;
    let mut ratio_sum = 0.0f32;
    let mut auto_count = 0usize;

    for (index, width) in widths.iter_mut().enumerate() {
        match specs.get(index).copied().unwrap_or(ColumnSpec::Auto) {
            ColumnSpec::FixedPt(pt) => {
                let px = pt_to_px(pt, zoom).max(32.0);
                *width = px;
                fixed_sum += px;
            }
            ColumnSpec::Ratio(ratio) => {
                ratio_sum += ratio.max(0.05);
            }
            ColumnSpec::Auto => {
                auto_count += 1;
            }
        }
    }

    let remaining = (max_width - fixed_sum).max(col_count as f32 * 40.0);
    let total_weight = ratio_sum + auto_count as f32;
    for (index, width) in widths.iter_mut().enumerate() {
        match specs.get(index).copied().unwrap_or(ColumnSpec::Auto) {
            ColumnSpec::FixedPt(_) => {}
            ColumnSpec::Ratio(ratio) => {
                *width = (remaining * (ratio.max(0.05) / total_weight.max(0.01))).max(32.0);
            }
            ColumnSpec::Auto => {
                *width = (remaining * (1.0 / total_weight.max(0.01))).max(32.0);
            }
        }
    }
    widths
}

/// Formats the default gutter marker string for a list item given its kind, indent level,
/// 1-based ordinal, and optional checklist state.
pub fn default_list_marker(
    kind: ListKind,
    indent_level: u8,
    ordinal: usize,
    checked: Option<bool>,
) -> String {
    match kind {
        ListKind::Bullet => match indent_level % 3 {
            0 => "•".into(),
            1 => "◦".into(),
            _ => "▪".into(),
        },
        ListKind::Checklist => {
            if checked.unwrap_or(false) {
                "☑".into()
            } else {
                "☐".into()
            }
        }
        ListKind::Ordered(style) => match style {
            NumberStyle::Decimal => format!("{ordinal}."),
            NumberStyle::LowerAlpha => {
                let idx = (ordinal.saturating_sub(1)) % 26;
                format!("{}.", (b'a' + idx as u8) as char)
            }
            NumberStyle::LowerRoman => format!("{}.", to_lower_roman(ordinal)),
        },
    }
}

fn to_lower_roman(mut n: usize) -> String {
    if n == 0 {
        return "0".into();
    }
    let table = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut out = String::new();
    for &(val, sym) in &table {
        while n >= val {
            out.push_str(sym);
            n -= val;
        }
    }
    out
}
