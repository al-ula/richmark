use super::*;

#[test]
fn mark_toggling_and_rich_html_clipboard_roundtrip() {
    #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    struct BadgeData {
        text: String,
    }
    struct BadgeSpec;
    impl InlineSpec for BadgeSpec {
        const KIND: &'static str = "badge";
        type Data = BadgeData;
    }

    #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    struct CalloutLeafData {
        tone: String,
    }
    struct CalloutLeafSpec;
    impl BlockSpec for CalloutLeafSpec {
        const KIND: &'static str = "callout";
        type Shape = block_shape::Leaf;
        type Data = CalloutLeafData;
    }

    #[derive(Debug)]
    struct InsertCalloutCommand;
    impl ExtensionCommand for InsertCalloutCommand {
        const ID: &'static str = "app.insert_callout";
        type Effect = Edit;
    }

    #[derive(Debug)]
    struct InspectCalloutCommand;
    impl ExtensionCommand for InspectCalloutCommand {
        const ID: &'static str = "app.inspect_callout";
        type Effect = ReadOnly;
    }

    let mut document = Document::new();
    let heading_id = document.add_heading(2, InlineContent::plain("Overview"));
    let mut body = InlineContent::empty();
    body.push_text("Hello ", InlineStyle::default());
    body.push_text(
        "bold",
        InlineStyle::bold().with_underline(UnderlineKind::Solid),
    );
    body.push_text(" ", InlineStyle::default());
    body.push_text("link", InlineStyle::default().with_link("https://gpui.rs"));
    body.push_object(
        InlineObject::custom::<BadgeSpec>(BadgeData { text: "v2".into() }),
        InlineStyle::default(),
    );
    let paragraph_id =
        document.add_paragraph(body, BlockStyle::default().with_align(TextAlign::Center));
    let custom_block_id = document.add_leaf_block::<CalloutLeafSpec>(CalloutLeafData {
        tone: "info".into(),
    });

    // Verify clearing underline via mapped_spans_in_range + RestoreSpans is reversible.
    let base_style = document.config.default_style.clone();
    let updated_spans = document
        .find_block(paragraph_id)
        .unwrap()
        .kind()
        .inline_content()
        .unwrap()
        .mapped_spans_in_range(6..10, |style| {
            style.set_mark(MarkKind::Underline, false, &base_style);
        });
    let applied = document.apply(Transaction::new(vec![Step::RestoreSpans {
        block_id: paragraph_id,
        spans: updated_spans,
    }]));
    assert!(
        !document
            .find_block(paragraph_id)
            .unwrap()
            .kind()
            .inline_content()
            .unwrap()
            .style_at(7)
            .is_mark_active(MarkKind::Underline, &base_style)
    );
    document.apply(applied.inverse);
    assert!(
        document
            .find_block(paragraph_id)
            .unwrap()
            .kind()
            .inline_content()
            .unwrap()
            .style_at(7)
            .is_mark_active(MarkKind::Underline, &base_style)
    );

    // Extract cross-block rich selection and round-trip through normalized HTML.
    let start = document.doc_pos_for_block(heading_id, 0).unwrap();
    let end_len = document
        .find_block(paragraph_id)
        .unwrap()
        .kind()
        .inline_content()
        .unwrap()
        .len();
    let end = document.doc_pos_for_block(paragraph_id, end_len).unwrap();
    let selection = DocumentSelection::Text {
        anchor: start,
        focus: end,
        affinity: Affinity::Downstream,
        goal_x: None,
        stored_marks: None,
    };
    let fragment = document.extract_selection_fragment(&selection).unwrap();
    let html = fragment.to_html();
    let reparsed = ClipboardFragment::from_html(&html);
    assert_eq!(reparsed.blocks.len(), 2);
    assert!(matches!(
        reparsed.blocks[0],
        ClipboardBlock::Heading { level: 2, .. }
    ));
    if let ClipboardBlock::Paragraph { content, align } = &reparsed.blocks[1] {
        assert_eq!(*align, TextAlign::Center);
        assert!(
            content
                .style_at(7)
                .is_mark_active(MarkKind::Bold, &base_style)
        );
        assert!(
            content
                .style_at(7)
                .is_mark_active(MarkKind::Underline, &base_style)
        );
        assert_eq!(
            content.style_at(12).link.as_ref().map(|l| l.href.as_str()),
            Some("https://gpui.rs")
        );
        assert_eq!(
            content
                .objects
                .first()
                .unwrap()
                .object
                .read_data::<BadgeSpec>()
                .unwrap()
                .text,
            "v2"
        );
    } else {
        panic!("expected paragraph block after HTML roundtrip");
    }

    // Verify unsafe script tags and javascript: links are stripped during HTML normalization.
    let hostile = ClipboardFragment::from_html(
        "<p>Safe<script>alert(1)</script><a href=\"javascript:evil()\">click</a></p>",
    );
    assert_eq!(hostile.to_plain_text(), "Safeclick");
    if let ClipboardBlock::Paragraph { content, .. } = &hostile.blocks[0] {
        assert!(content.style_at(5).link.is_none());
    } else {
        panic!("expected sanitized paragraph");
    }

    // Verify custom block serialization and typed extension command policy gating.
    assert!(document.find_block(custom_block_id).is_some());
    let json = document.to_json_pretty().unwrap();
    let parsed = Document::from_json(&json).unwrap();
    assert_eq!(document, parsed);

    let mutating_custom = RichCommand::extension(InsertCalloutCommand);
    let readonly_custom = RichCommand::extension(InspectCalloutCommand);
    assert_eq!(mutating_custom.command_id(), "app.insert_callout");
    let viewer = InteractionPolicy::viewer();
    assert_eq!(
        viewer.check_command(&mutating_custom, CommandSource::User),
        Some(CommandOutcome::RejectedReadOnly)
    );
    assert_eq!(
        viewer.check_command(&readonly_custom, CommandSource::User),
        None
    );
}

#[test]
fn font_family_html_roundtrip_and_named_style_update_undo() {
    let mut document = Document::new();
    let heading_id = document.add_heading(1, InlineContent::plain("Styled Heading"));
    let mut body = InlineContent::empty();
    body.push_text(
        "Serif quote",
        InlineStyle::default()
            .with_font_family("Georgia")
            .with_font_size(14.0)
            .with_italic(true),
    );
    let para_id = document.add_paragraph(body, BlockStyle::default());

    // Verify CSS font-family survives HTML clipboard round-trip.
    let start = document.doc_pos_for_block(para_id, 0).unwrap();
    let end = document.doc_pos_for_block(para_id, 11).unwrap();
    let selection = DocumentSelection::Text {
        anchor: start,
        focus: end,
        affinity: Affinity::Downstream,
        goal_x: None,
        stored_marks: None,
    };
    let html = document
        .extract_selection_fragment(&selection)
        .unwrap()
        .to_html();
    assert!(html.contains("font-family:'Georgia'"));
    let reparsed = ClipboardFragment::from_html(&html);
    if let ClipboardBlock::Paragraph { content, .. } = &reparsed.blocks[0] {
        assert_eq!(content.style_at(0).font_family.as_deref(), Some("Georgia"));
        assert_eq!(content.style_at(0).font_size_pt, Some(14.0));
    } else {
        panic!("expected paragraph block");
    }

    // Verify UpdateNamedStyle bumps dependent block versions and reverses cleanly on Undo.
    let initial_version = document.find_block(heading_id).unwrap().version();
    let mut updated_heading = document.stylesheet.get(StyleId::HEADING_1).unwrap().clone();
    updated_heading.text.font_family = Some(std::sync::Arc::from("serif"));
    updated_heading.text.font_size_pt = Some(24.0);

    let mut history = History::default();
    let applied = document.apply(Transaction::new(vec![Step::UpdateNamedStyle {
        style_id: StyleId::HEADING_1,
        style: Some(updated_heading),
    }]));
    history.push_inverse(applied.inverse);

    assert!(applied.change_set.dirty_blocks.contains(&heading_id));
    assert!(document.find_block(heading_id).unwrap().version() > initial_version);
    assert_eq!(
        document
            .stylesheet
            .get(StyleId::HEADING_1)
            .unwrap()
            .text
            .font_family
            .as_deref(),
        Some("serif")
    );

    history.undo(&mut document).unwrap();
    assert_eq!(
        document
            .stylesheet
            .get(StyleId::HEADING_1)
            .unwrap()
            .text
            .font_family,
        None
    );
    assert_eq!(
        document
            .stylesheet
            .get(StyleId::HEADING_1)
            .unwrap()
            .text
            .font_size_pt,
        Some(20.0)
    );
}

#[test]
fn table_editing_merge_split_row_col_and_undo_roundtrip() {
    let mut doc = Document::new();
    let table_id = doc.alloc_block_id();
    let mut rows = Vec::new();
    for r in 0..2 {
        let mut cells = Vec::new();
        for c in 0..2 {
            let cid = doc.alloc_block_id();
            let pid = doc.alloc_block_id();
            cells.push(TableCell::simple(
                cid,
                vec![BlockNode::new(
                    pid,
                    BlockKind::paragraph(InlineContent::plain(format!("R{r}C{c}"))),
                    BlockStyle::default(),
                )],
            ));
        }
        rows.push(TableRow {
            is_header: r == 0,
            cells,
        });
    }
    doc.push_block(BlockNode::new(
        table_id,
        BlockKind::table(TableBlock {
            columns: vec![ColumnSpec::Auto; 2],
            rows,
            column_kinds: Default::default(),
            border_style: TableBorderStyle::default(),
        }),
        BlockStyle::default(),
    ));

    let mut history = History::default();

    // Merge top row cells (0,0)..(0,1).
    let merge_tx = doc
        .build_merge_table_cells_transaction(table_id, (0, 0), (0, 1), None)
        .unwrap();
    let applied = doc.apply(merge_tx);
    history.push_inverse(applied.inverse);
    let merged = doc
        .find_block(table_id)
        .unwrap()
        .kind()
        .table_block()
        .unwrap();
    assert_eq!(merged.rows[0].cells.len(), 1);
    assert_eq!(merged.rows[0].cells[0].colspan, 2);
    assert_eq!(merged.rows[0].cells[0].blocks.len(), 2);

    // Insert a column after visual col 0 (splits across the colspan=2 header cell!).
    let insert_col_tx = doc
        .build_insert_table_column_transaction(table_id, 0, true, None)
        .unwrap();
    let applied = doc.apply(insert_col_tx);
    history.push_inverse(applied.inverse);
    let after_col = doc
        .find_block(table_id)
        .unwrap()
        .kind()
        .table_block()
        .unwrap();
    assert_eq!(after_col.grid_col_count(), 3);
    assert_eq!(after_col.rows[0].cells[0].colspan, 3);
    assert_eq!(after_col.rows[1].cells.len(), 3);

    // Split the merged header cell back into 3 1x1 cells.
    let split_tx = doc
        .build_split_table_cell_transaction(table_id, 0, 0, None)
        .unwrap();
    let applied = doc.apply(split_tx);
    history.push_inverse(applied.inverse);
    let after_split = doc
        .find_block(table_id)
        .unwrap()
        .kind()
        .table_block()
        .unwrap();
    assert_eq!(after_split.rows[0].cells.len(), 3);
    assert_eq!(after_split.rows[0].cells[0].colspan, 1);

    // Insert row below and delete it.
    let insert_row_tx = doc
        .build_insert_table_row_transaction(table_id, 1, true, None)
        .unwrap();
    let applied = doc.apply(insert_row_tx);
    history.push_inverse(applied.inverse);
    let after_row = doc
        .find_block(table_id)
        .unwrap()
        .kind()
        .table_block()
        .unwrap();
    assert_eq!(after_row.rows.len(), 3);

    // Undo all 4 operations restores exact 2x2 table.
    for _ in 0..4 {
        history.undo(&mut doc).unwrap();
    }
    let restored = doc
        .find_block(table_id)
        .unwrap()
        .kind()
        .table_block()
        .unwrap();
    assert_eq!(restored.rows.len(), 2);
    assert_eq!(restored.rows[0].cells.len(), 2);
    assert_eq!(restored.rows[0].cells[0].colspan, 1);
}

#[test]
fn checklist_toggle_and_inline_image_resize_undo_roundtrip() {
    let mut doc = Document::new();
    let task_id = doc.add_list_item(
        ListId(1),
        ListKind::Checklist,
        0,
        Some(false),
        InlineContent::plain("Ship Phase 3"),
    );
    let mut para = InlineContent::empty();
    let img_id = para.push_object(
        InlineObject::Image {
            asset_id: ImageAssetId::new("hero.png").unwrap(),
            alt: "Hero".into(),
            width_pt: 200.0,
            height_pt: 120.0,
            valign: InlineVAlign::Baseline,
        },
        InlineStyle::default(),
    );
    let para_id = doc.add_paragraph(para, BlockStyle::default());

    let mut history = History::default();
    let toggle = doc.apply(Transaction::new(vec![Step::ToggleChecklist {
        block_id: task_id,
    }]));
    history.push_inverse(toggle.inverse);
    assert_eq!(
        doc.find_block(task_id)
            .unwrap()
            .kind()
            .list_item_data()
            .and_then(|item| item.checked),
        Some(true)
    );

    let resize = doc.apply(Transaction::new(vec![Step::UpdateInlineObject {
        block_id: para_id,
        object_id: img_id,
        object: InlineObject::Image {
            asset_id: ImageAssetId::new("hero.png").unwrap(),
            alt: "Hero".into(),
            width_pt: 320.0,
            height_pt: 192.0,
            valign: InlineVAlign::Baseline,
        },
    }]));
    history.push_inverse(resize.inverse);
    assert!(matches!(
        doc.find_block(para_id)
            .unwrap()
            .kind()
            .inline_content()
            .unwrap()
            .object_by_id(img_id)
            .unwrap()
            .object,
        InlineObject::Image {
            width_pt,
            height_pt,
            ..
        } if (width_pt - 320.0).abs() < 0.01 && (height_pt - 192.0).abs() < 0.01
    ));

    history.undo(&mut doc).unwrap();
    history.undo(&mut doc).unwrap();
    assert_eq!(
        doc.find_block(task_id)
            .unwrap()
            .kind()
            .list_item_data()
            .and_then(|item| item.checked),
        Some(false)
    );
    assert!(matches!(
        doc.find_block(para_id)
            .unwrap()
            .kind()
            .inline_content()
            .unwrap()
            .object_by_id(img_id)
            .unwrap()
            .object,
        InlineObject::Image { width_pt, .. } if (width_pt - 200.0).abs() < 0.01
    ));
}
