use super::*;

#[test]
fn explicit_css_font_weight_overrides_semantic_tag_defaults() {
    let fragment = ClipboardFragment::from_html(
        "<p><b style=\"font-weight:normal\">regular</b> <span style=\"font-weight:400\">plain</span> <span style=\"font-weight:700\">bold</span></p>",
    );
    let ClipboardBlock::Paragraph { content, .. } = &fragment.blocks[0] else {
        panic!("expected paragraph");
    };
    assert_eq!(content.style_at(0).weight, Some(FontWeight(400)));
    assert_eq!(content.style_at(8).weight, Some(FontWeight(400)));
    assert_eq!(content.style_at(15).weight, Some(FontWeight(700)));
}
#[test]
fn html_paragraph_boundaries_and_inline_edges_are_distinct() {
    let inline = ClipboardFragment::from_html("<span>selected</span>");
    assert!(inline.is_open_inline());
    assert_eq!(inline.to_html(), "selected");

    let paragraph = ClipboardFragment::from_html("<p>selected</p>");
    assert!(!paragraph.is_open_inline());
}

#[test]
fn table_copy_uses_visual_occupancy_beside_rowspans() {
    let mut document = Document::new();
    let table_id = document.alloc_block_id();
    let mut make_cell = |text: &str, rowspan: u16| {
        let cell_id = document.alloc_block_id();
        let paragraph_id = document.alloc_block_id();
        let mut cell = TableCell::simple(
            cell_id,
            vec![BlockNode::new(
                paragraph_id,
                BlockKind::paragraph(InlineContent::plain(text)),
                BlockStyle::default(),
            )],
        );
        cell.rowspan = rowspan;
        cell
    };
    let table = TableBlock {
        columns: vec![ColumnSpec::Auto; 2],
        rows: vec![
            TableRow {
                is_header: false,
                cells: vec![make_cell("A", 2), make_cell("B", 1)],
            },
            TableRow {
                is_header: false,
                cells: vec![make_cell("C", 1)],
            },
        ],
        column_kinds: Default::default(),
        border_style: TableBorderStyle::default(),
    };
    drop(make_cell);
    document.push_block(BlockNode::new(
        table_id,
        BlockKind::table(table),
        BlockStyle::default(),
    ));
    let fragment = document
        .extract_selection_fragment(&DocumentSelection::TableCells {
            table_id,
            anchor_cell: (0, 1),
            focus_cell: (1, 1),
        })
        .unwrap();
    let ClipboardBlock::Table(table) = &fragment.blocks[0] else {
        panic!("expected table");
    };
    assert_eq!(table.rows.len(), 2);
    assert_eq!(
        block_to_plain_text(
            &table.rows[0].cells[0].blocks[0],
            &DefaultClipboardFormatter
        ),
        "B"
    );
    assert_eq!(
        block_to_plain_text(
            &table.rows[1].cells[0].blocks[0],
            &DefaultClipboardFormatter
        ),
        "C"
    );
    let expanded = document
        .extract_selection_fragment(&DocumentSelection::TableCells {
            table_id,
            anchor_cell: (1, 0),
            focus_cell: (1, 0),
        })
        .unwrap();
    let ClipboardBlock::Table(expanded_table) = &expanded.blocks[0] else {
        panic!("expected expanded table");
    };
    assert_eq!(expanded_table.rows[0].cells[0].rowspan, 2);
}
#[test]
fn selection_extraction_preserves_structural_nodes_and_atomic_blocks() {
    let mut document = Document::new();
    let before_id = document.add_paragraph(InlineContent::plain("before"), BlockStyle::default());
    let container_id = document.alloc_block_id();
    let first_child_id = document.alloc_block_id();
    let second_child_id = document.alloc_block_id();
    document.push_block(BlockNode::new(
        container_id,
        BlockKind::blockquote(vec![
            BlockNode::new(
                first_child_id,
                BlockKind::paragraph(InlineContent::plain("inside one")),
                BlockStyle::default(),
            ),
            BlockNode::new(
                second_child_id,
                BlockKind::paragraph(InlineContent::plain("inside two")),
                BlockStyle::default(),
            ),
        ]),
        BlockStyle::default(),
    ));
    document.add_horizontal_rule();
    let table_id = document.alloc_block_id();
    let cell_id = document.alloc_block_id();
    let cell_paragraph_id = document.alloc_block_id();
    let table = TableBlock {
        columns: vec![ColumnSpec::Auto],
        rows: vec![TableRow {
            is_header: false,
            cells: vec![TableCell::simple(
                cell_id,
                vec![BlockNode::new(
                    cell_paragraph_id,
                    BlockKind::paragraph(InlineContent::plain("table cell")),
                    BlockStyle::default(),
                )],
            )],
        }],
        column_kinds: Default::default(),
        border_style: TableBorderStyle::default(),
    };
    document.push_block(BlockNode::new(
        table_id,
        BlockKind::table(table),
        BlockStyle::default(),
    ));
    let after_id = document.add_paragraph(InlineContent::plain("after"), BlockStyle::default());
    let selection = DocumentSelection::Text {
        anchor: document.doc_pos_for_block(before_id, 0).unwrap(),
        focus: document.doc_pos_for_block(after_id, 5).unwrap(),
        affinity: crate::model::selection::Affinity::Downstream,
        goal_x: None,
        stored_marks: None,
    };
    let fragment = document.extract_selection_fragment(&selection).unwrap();
    assert!(matches!(fragment.blocks[1], ClipboardBlock::Blockquote(_)));
    assert!(matches!(fragment.blocks[2], ClipboardBlock::HorizontalRule));
    assert!(matches!(fragment.blocks[3], ClipboardBlock::Table(_)));
    assert_eq!(
        fragment.to_plain_text(),
        "before\ninside one\ninside two\n---\ntable cell\nafter"
    );
}
#[test]
fn selection_ending_at_next_block_start_keeps_the_boundary_closed() {
    let mut document = Document::new();
    let first_id = document.add_paragraph(InlineContent::plain("first"), BlockStyle::default());
    let second_id = document.add_paragraph(InlineContent::plain("second"), BlockStyle::default());
    let selection = DocumentSelection::Text {
        anchor: document.doc_pos_for_block(first_id, 0).unwrap(),
        focus: document.doc_pos_for_block(second_id, 0).unwrap(),
        affinity: crate::model::selection::Affinity::Downstream,
        goal_x: None,
        stored_marks: None,
    };
    let fragment = document.extract_selection_fragment(&selection).unwrap();
    assert!(!fragment.end_open);
    assert!(!fragment.is_open_inline());
}
#[test]
fn selection_inside_both_paragraph_edges_is_open() {
    let mut document = Document::new();
    let first_id =
        document.add_paragraph(InlineContent::plain("first text"), BlockStyle::default());
    let second_id =
        document.add_paragraph(InlineContent::plain("second text"), BlockStyle::default());
    let selection = DocumentSelection::Text {
        anchor: document.doc_pos_for_block(first_id, 2).unwrap(),
        focus: document.doc_pos_for_block(second_id, 4).unwrap(),
        affinity: crate::model::selection::Affinity::Downstream,
        goal_x: None,
        stored_marks: None,
    };
    let fragment = document.extract_selection_fragment(&selection).unwrap();
    assert!(fragment.start_open);
    assert!(fragment.end_open);
    assert!(!fragment.is_open_inline());
}
#[test]
fn partial_container_copy_keeps_tree_and_trims_text_edges() {
    let mut document = Document::new();
    let first_id = document.alloc_block_id();
    let second_id = document.alloc_block_id();
    let container_id = document.alloc_block_id();
    document.push_block(BlockNode::new(
        container_id,
        BlockKind::blockquote(vec![
            BlockNode::new(
                first_id,
                BlockKind::paragraph(InlineContent::plain("first")),
                BlockStyle::default(),
            ),
            BlockNode::new(
                second_id,
                BlockKind::paragraph(InlineContent::plain("second")),
                BlockStyle::default(),
            ),
        ]),
        BlockStyle::default(),
    ));
    let selection = DocumentSelection::Text {
        anchor: document.doc_pos_for_block(first_id, 2).unwrap(),
        focus: document.doc_pos_for_block(second_id, 3).unwrap(),
        affinity: crate::model::selection::Affinity::Downstream,
        goal_x: None,
        stored_marks: None,
    };
    let fragment = document.extract_selection_fragment(&selection).unwrap();
    let ClipboardBlock::Blockquote(children) = &fragment.blocks[0] else {
        panic!("expected a trimmed blockquote");
    };
    assert_eq!(
        block_to_plain_text(&children[0], &DefaultClipboardFormatter),
        "rst"
    );
    assert_eq!(
        block_to_plain_text(&children[1], &DefaultClipboardFormatter),
        "sec"
    );
}
