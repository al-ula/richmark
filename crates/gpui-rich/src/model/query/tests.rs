use super::*;
use crate::model::anchors::{
    AnchorPosition, BoundaryAffinity, footnote_body_kind, footnote_reference,
};
use crate::model::block::{TableBlock, TableBorderStyle, TableCell, TableRow};
use crate::model::codec::HtmlCodec;
use crate::model::inline::InlineContent;
use crate::model::selection::Affinity;
use crate::model::style::{BlockStyle, FontWeight, InlineStyle};
use std::collections::BTreeMap;

#[test]
fn formatting_and_selection_queries_reflect_collapsed_and_mixed_ranges() {
    let mut document = Document::new();
    let bold_style = InlineStyle {
        weight: Some(FontWeight::BOLD),
        ..Default::default()
    };
    let italic_style = InlineStyle {
        italic: Some(true),
        ..Default::default()
    };
    let mut content = InlineContent::empty();
    content.push_text("Hello", bold_style.clone());
    content.push_text(" world", italic_style);
    let paragraph_id = document.add_paragraph(content, BlockStyle::default());

    let start = document.doc_pos_for_block(paragraph_id, 0).unwrap();
    let end = document.doc_pos_for_block(paragraph_id, 11).unwrap();
    let range_selection = DocumentSelection::Text {
        anchor: start.clone(),
        focus: end,
        affinity: Affinity::Downstream,
        goal_x: None,
        stored_marks: None,
    };

    let formatting = document.query(Some(&range_selection), FormattingState);
    assert_eq!(formatting.bold, Some(SelectionValue::Mixed));
    assert_eq!(formatting.italic, Some(SelectionValue::Mixed));
    assert!(!formatting.is_mark_active(MarkKind::Bold));
    assert_eq!(
        document.query(Some(&range_selection), SelectedPlainText),
        Some("Hello world".to_owned())
    );

    let caret_selection = DocumentSelection::Text {
        anchor: start.clone(),
        focus: start,
        affinity: Affinity::Downstream,
        goal_x: None,
        stored_marks: Some(bold_style),
    };
    let caret_formatting = document.query(Some(&caret_selection), FormattingState);
    assert_eq!(caret_formatting.bold, Some(SelectionValue::Uniform(true)));
    assert!(caret_formatting.is_mark_active(MarkKind::Bold));

    let selection_snapshot = document.query(Some(&caret_selection), SelectionState);
    assert_eq!(selection_snapshot.kind, SelectionKind::Caret);
    assert_eq!(selection_snapshot.active_block_id, Some(paragraph_id));
    assert_eq!(selection_snapshot.table_context, None);
}

#[test]
fn outline_stats_anchors_search_and_export_queries_work_headlessly() {
    let mut document = Document::new();
    let h1_id = document.alloc_block_id();
    document.blocks.push(BlockNode::new(
        h1_id,
        BlockKind::heading(1, true, InlineContent::plain("Intro")),
        BlockStyle::default(),
    ));
    let h2_id = document.add_heading(2, InlineContent::plain("Details"));
    let para_id = document.add_paragraph(InlineContent::plain("Alpha beta"), BlockStyle::default());

    let cell_id = document.alloc_block_id();
    let cell_block_id = document.alloc_block_id();
    let table = TableBlock {
        columns: Vec::new(),
        column_kinds: BTreeMap::new(),
        rows: vec![TableRow {
            is_header: false,
            cells: vec![TableCell::simple(
                cell_id,
                vec![BlockNode::new(
                    cell_block_id,
                    BlockKind::paragraph(InlineContent::plain("Cell")),
                    BlockStyle::default(),
                )],
            )],
        }],
        border_style: TableBorderStyle::default(),
    };
    let table_id = document.alloc_block_id();
    document.blocks.push(BlockNode::new(
        table_id,
        BlockKind::table(table),
        BlockStyle::default(),
    ));

    let body_id = document.alloc_block_id();
    let body_para_id = document.alloc_block_id();
    let note_id = document.anchors.add_footnote_block(body_id);
    document.blocks.push(BlockNode::new(
        body_id,
        footnote_body_kind(vec![BlockNode::new(
            body_para_id,
            BlockKind::paragraph(InlineContent::plain("Note body")),
            BlockStyle::default(),
        )]),
        BlockStyle::default(),
    ));
    if let Some(paragraph) = document.find_block_mut(para_id)
        && let Some(inline) = paragraph.kind.inline_content_mut()
    {
        inline.push_object(footnote_reference(note_id), InlineStyle::default());
    }
    document.anchors.add_bookmark(
        "start",
        AnchorPosition {
            block_id: para_id,
            offset: 0,
        },
        BoundaryAffinity::Before,
    );

    let outline = document.query(None, DocumentOutline);
    assert_eq!(outline.len(), 2);
    assert_eq!(outline[0].block_id, h1_id);
    assert!(outline[0].collapsed);
    assert!(outline[0].visible);
    assert_eq!(outline[1].block_id, h2_id);
    assert!(!outline[1].visible);

    let stats = document.query(None, DocumentStats);
    assert_eq!(stats.heading_count, 2);
    assert_eq!(stats.table_count, 1);
    assert_eq!(stats.word_count, 7);

    let anchors = document.query(None, DocumentAnchors);
    assert_eq!(anchors.bookmarks.len(), 1);
    assert_eq!(anchors.bookmarks[0].name, "start");
    assert_eq!(anchors.footnotes.len(), 1);
    assert_eq!(anchors.footnotes[0].id, note_id);
    assert_eq!(anchors.footnotes[0].number, 1);
    assert_eq!(anchors.footnotes[0].body_block_id, body_id);

    let matches = document.query(
        None,
        FindMatches::new("alpha").with_options(SearchOptions {
            visible_only: false,
            ..SearchOptions::default()
        }),
    );
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].block_id, para_id);

    let exported = document
        .query(None, ExportDocument(&HtmlCodec::default()))
        .expect("HTML export");
    assert!(exported.as_str().contains("<h1>Intro</h1>"));

    let table_selection = DocumentSelection::TableCells {
        table_id,
        anchor_cell: (0, 0),
        focus_cell: (0, 0),
    };
    let selection_state = document.query(Some(&table_selection), SelectionState);
    assert_eq!(selection_state.kind, SelectionKind::TableCells);
    assert_eq!(
        selection_state
            .table_context
            .map(|context| context.table_id),
        Some(table_id)
    );
}
