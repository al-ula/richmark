use super::*;
use crate::layout::shaper::{MockBackend, MockShaper};
use crate::model::block::{ColumnSpec, TableBlock, TableBorderStyle, TableCell, TableRow};
use crate::model::inline::InlineContent;
use crate::model::style::BlockStyle;
use crate::model::transaction::{Step, Transaction};

#[test]
fn text_edit_in_table_keeps_the_downstream_anchor_through_reflow() {
    let mut doc = Document::new();
    doc.config.horizontal_layout = HorizontalLayout::Fill;
    let table_id = doc.alloc_block_id();
    let cell_id = doc.alloc_block_id();
    let text_id = doc.alloc_block_id();
    let cell_text = BlockNode::new(
        text_id,
        BlockKind::paragraph(InlineContent::plain("Cell text")),
        BlockStyle::default(),
    );
    doc.push_block(BlockNode::new(
        table_id,
        BlockKind::table(TableBlock {
            columns: vec![ColumnSpec::Auto],
            column_kinds: Default::default(),
            rows: vec![TableRow {
                is_header: false,
                cells: vec![TableCell::simple(cell_id, vec![cell_text])],
            }],
            border_style: TableBorderStyle::default(),
        }),
        BlockStyle::default(),
    ));
    let downstream = doc.add_paragraph(InlineContent::plain("Anchor"), BlockStyle::default());
    doc.add_paragraph(
        InlineContent::plain("Trailing\nlines\nkeep the anchor scrollable"),
        BlockStyle::default(),
    );

    let mut flow = FlowLayout::<MockBackend>::default();
    let mut shaper = MockShaper;
    let viewport_width = 500.0;
    flow.layout_visible_blocks(&doc, 0.0, viewport_width, 500.0, 0.0, 1.0, &mut shaper);
    let original_y = flow.block_y_by_id(downstream).unwrap();
    let scroll_y = original_y + 2.0;
    let applied = doc.apply(Transaction::new(vec![Step::InsertText {
        block_id: text_id,
        offset: 0,
        text: "One\nTwo\nThree\n".into(),
        style: None,
    }]));
    assert!(flow.mark_text_edits(&doc, viewport_width, 1.0, &applied.change_set.dirty_blocks));
    let anchor = flow.capture_anchor(scroll_y).unwrap();
    assert_eq!(anchor.block_id, downstream);
    flow.layout_visible_blocks(
        &doc,
        scroll_y,
        viewport_width,
        24.0,
        300.0,
        1.0,
        &mut shaper,
    );
    let reflowed_y = flow.block_y_by_id(downstream).unwrap();
    assert!(reflowed_y > original_y);
    assert!((flow.restore_anchor(anchor, 24.0) - (reflowed_y + 2.0)).abs() < 0.001);
}
#[test]
fn cached_table_geometry_and_hit_test_include_nested_cell_blocks() {
    let mut doc = Document::new();
    doc.config.horizontal_layout = HorizontalLayout::Fill;
    let table_id = doc.alloc_block_id();
    let cell_id = doc.alloc_block_id();
    let text_id = doc.alloc_block_id();
    let text = BlockNode::new(
        text_id,
        BlockKind::paragraph(InlineContent::plain("Nested geometry")),
        BlockStyle::default(),
    );
    doc.push_block(BlockNode::new(
        table_id,
        BlockKind::table(TableBlock {
            columns: vec![ColumnSpec::Auto],
            column_kinds: Default::default(),
            rows: vec![TableRow {
                is_header: false,
                cells: vec![TableCell::simple(cell_id, vec![text])],
            }],
            border_style: TableBorderStyle::default(),
        }),
        BlockStyle::default(),
    ));

    let mut flow = FlowLayout::<MockBackend>::default();
    let mut shaper = MockShaper;
    let width = 420.0;
    let visible = flow.layout_visible_blocks(&doc, 0.0, width, 400.0, 0.0, 1.0, &mut shaper);
    let block_rect = flow.block_rect_in_visible(text_id, &visible).unwrap();
    assert!(block_rect.width > 0.0 && block_rect.height > 0.0);
    let (table, origin) = flow.table_rect_in_visible(table_id, &visible).unwrap();
    assert!(table.total_width > 0.0 && table.total_height > 0.0);
    assert!(origin.x <= block_rect.x && origin.y <= block_rect.y);

    let hit = flow
        .hit_test_cached_canvas(
            Point::new(
                block_rect.x + block_rect.width * 0.5,
                block_rect.y + block_rect.height * 0.5,
            ),
            &doc,
            width,
            1.0,
        )
        .unwrap();
    assert_eq!(
        hit.pos.as_ref().and_then(DocPos::leaf_block_id),
        Some(text_id)
    );
    assert!(matches!(
        hit.kind,
        HitTargetKind::TableCell { cell_id: hit_cell, .. } if hit_cell == cell_id
    ));
}

#[test]
fn text_range_rect_in_visible_tracks_nested_block_ranges() {
    let mut doc = Document::new();
    let block_id = doc.alloc_block_id();
    doc.push_block(BlockNode::new(
        block_id,
        BlockKind::paragraph(InlineContent::plain("Visit Rust docs")),
        BlockStyle::default(),
    ));

    let mut flow = FlowLayout::<MockBackend>::default();
    let mut shaper = MockShaper;
    let visible = flow.layout_visible_blocks(&doc, 0.0, 420.0, 400.0, 0.0, 1.0, &mut shaper);
    let block_rect = flow.block_rect_in_visible(block_id, &visible).unwrap();
    let link_rect = flow
        .text_range_rect_in_visible(block_id, 6..10, &visible)
        .unwrap();

    assert!(link_rect.width > 0.0 && link_rect.height > 0.0);
    assert!(link_rect.x > block_rect.x);
    assert!(link_rect.right() <= block_rect.right() + 0.5);
    assert!(link_rect.y >= block_rect.y && link_rect.bottom() <= block_rect.bottom() + 0.5);
}
