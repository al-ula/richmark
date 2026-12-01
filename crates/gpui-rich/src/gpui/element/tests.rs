use super::*;
use crate::layout::block::PlacedChildBlock;

#[test]
fn table_paint_retains_intersecting_rowspans_and_overflow_in_cell_order() {
    let cell = |id, row, rowspan, height, children| TableCellLayout {
        cell_id: BlockId(id),
        row,
        col: 0,
        cell_index: 0,
        colspan: 1,
        rowspan,
        is_header: false,
        rect: Rect::new(0.0, row as f32 * 40.0, 40.0, height),
        background: None,
        children,
    };
    let overflow = Arc::new(BlockLayout {
        id: BlockId(9),
        version: 0,
        width: 40.0,
        height: 12.0,
        space_before_px: 0.0,
        space_after_px: 0.0,
        kind: BlockLayoutKind::HorizontalRule { rule_y: 6.0 },
    });
    let layout = Arc::new(BlockLayout {
        id: BlockId(1),
        version: 0,
        width: 40.0,
        height: 480.0,
        space_before_px: 0.0,
        space_after_px: 0.0,
        kind: BlockLayoutKind::Table(TableLayout {
            total_width: 40.0,
            total_height: 480.0,
            border_style: Default::default(),
            column_widths: vec![40.0],
            row_heights: vec![40.0; 12],
            cells: vec![
                cell(2, 0, 4, 160.0, vec![]),
                cell(3, 0, 1, 40.0, vec![]),
                cell(4, 1, 1, 40.0, vec![]),
                cell(5, 2, 1, 40.0, vec![]),
                cell(6, 3, 1, 40.0, vec![]),
                cell(
                    7,
                    11,
                    1,
                    40.0,
                    vec![PlacedChildBlock {
                        x: 0.0,
                        y: -355.0,
                        layout: overflow,
                    }],
                ),
            ],
        }),
    });
    let table = layout.table_layout().unwrap();
    let index = TablePaintIndex::new(&layout, table);
    let mut visible = Vec::new();
    index.collect(1, 85.0, 100.0, &mut visible);
    assert_eq!(visible, [0, 3, 5]);
}
