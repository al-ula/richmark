use super::*;

#[test]
fn editable_slots_preserve_children_on_edit_undo_and_copy() {
    let (mut document, card, left, right, _) = editable_slots_document();
    let caret = document.doc_pos_for_block(left, 2).unwrap();
    let undo_line_break = document
        .build_split_block_transaction(&caret, None)
        .map(|tx| document.apply(tx).inverse)
        .unwrap();
    let text = |document: &Document, id| {
        document
            .find_block(id)
            .unwrap()
            .kind()
            .inline_content()
            .unwrap()
            .text
            .clone()
    };
    assert_eq!(text(&document, left), "Al\npha");
    let end = document.doc_pos_for_block(right, 2).unwrap();
    let (steps, _) = document.delete_selection_steps(&caret, &end).unwrap();
    let undo_delete = document.apply(Transaction::new(steps)).inverse;
    assert_eq!(text(&document, left), "Al");
    assert_eq!(text(&document, right), "ta");
    document.apply(undo_delete);
    document.apply(undo_line_break);
    assert_eq!(text(&document, left), "Alpha");
    assert_eq!(text(&document, right), "Beta");

    let before = document.clone();
    document.apply(Transaction::new(vec![
        Step::DeleteRange {
            block_id: left,
            range: 0..2,
        },
        Step::RemoveBlockIn {
            target: ContainerTarget::Container(card),
            index: 1,
        },
    ]));
    assert_eq!(document, before);

    let mut destination = Document::new();
    let copied = ClipboardFragment::from_document(&document)
        .to_versioned_json()
        .unwrap();
    let fragment = ClipboardFragment::from_versioned_json(&copied).unwrap();
    let blocks = fragment.to_block_nodes(&mut destination);
    let copied_title = blocks[0].kind().editable_slot("title").unwrap();
    let copied_body = blocks[0].kind().editable_slot("body").unwrap();
    assert_eq!(copied_title.kind().inline_content().unwrap().text, "Alpha");
    assert_eq!(copied_body.kind().inline_content().unwrap().text, "Beta");
    assert_eq!(
        blocks[0].kind().editable_slots().unwrap().layout(),
        EditableSlotLayout::SideBySide
    );
}

#[test]
fn invalid_custom_metrics_fall_back_and_large_table_culls_offscreen_leaves() {
    struct BadMetricShaper;
    impl TextShaper for BadMetricShaper {
        type Backend = MockBackend;
        fn shape_segment(
            &mut self,
            text: &str,
            font_size_px: f32,
            runs: &[ShaperRunSpec],
        ) -> ShapedSegment<Self::Backend> {
            MockShaper.shape_segment(text, font_size_px, runs)
        }
        fn measure_inline_object(&mut self, _obj: &InlineObject, _zoom: f32) -> InlineBoxMetrics {
            InlineBoxMetrics::new(f32::NAN, -10.0, InlineVAlign::Middle)
        }
        fn measure_custom_block(
            &mut self,
            _block_id: BlockId,
            _kind: &str,
            _data: &CustomPayload,
            _max_width: f32,
            _zoom: f32,
        ) -> Size {
            Size::new(f32::INFINITY, -5.0)
        }
        fn measure_custom_chrome(
            &mut self,
            _shape: BlockShapeKind,
            _kind: &str,
            _data: &CustomPayload,
            _max_width: f32,
            _zoom: f32,
        ) -> Insets {
            Insets::new(f32::NAN, -1.0, f32::INFINITY, 4.0)
        }
    }

    struct BadLeafSpec;
    impl BlockSpec for BadLeafSpec {
        const KIND: &'static str = "bad_leaf";
        type Shape = block_shape::Leaf;
        type Data = ();
    }
    struct BadInlineSpec;
    impl InlineSpec for BadInlineSpec {
        const KIND: &'static str = "bad_inline";
        type Data = ();
    }

    let mut doc = Document::new();
    let mut inline = InlineContent::empty();
    inline.push_object(
        InlineObject::custom::<BadInlineSpec>(()),
        InlineStyle::default(),
    );
    doc.add_paragraph(inline, BlockStyle::default());
    let leaf_id = doc.add_leaf_block::<BadLeafSpec>(());

    let mut flow = FlowLayout::<MockBackend>::default();
    let mut bad_shaper = BadMetricShaper;
    let visible = flow.layout_visible_blocks(&doc, 0.0, 500.0, 500.0, 50.0, 1.0, &mut bad_shaper);
    assert!(visible[0].layout.height.is_finite() && visible[0].layout.height > 0.0);
    let leaf = visible.iter().find(|entry| entry.id == leaf_id).unwrap();
    assert!(leaf.layout.width.is_finite() && leaf.layout.width > 0.0);
    assert!(leaf.layout.height.is_finite() && leaf.layout.height > 0.0);

    // Large table culling: only rows intersecting viewport + overscan are returned.
    let mut table_doc = Document::new();
    let table_id = table_doc.alloc_block_id();
    let mut rows = Vec::new();
    for row_index in 0..80 {
        let cell_id = table_doc.alloc_block_id();
        let para_id = table_doc.alloc_block_id();
        rows.push(TableRow {
            is_header: row_index == 0,
            cells: vec![TableCell::simple(
                cell_id,
                vec![BlockNode::new(
                    para_id,
                    BlockKind::paragraph(InlineContent::plain(format!("Row {row_index}"))),
                    BlockStyle::default(),
                )],
            )],
        });
    }
    table_doc.push_block(BlockNode::new(
        table_id,
        BlockKind::table(TableBlock {
            columns: vec![ColumnSpec::Auto],
            column_kinds: Default::default(),
            rows,
            border_style: TableBorderStyle::default(),
        }),
        BlockStyle::default(),
    ));

    let mut table_flow = FlowLayout::<MockBackend>::default();
    let mut mock_shaper = MockShaper;
    let table_visible = table_flow.layout_visible_blocks(
        &table_doc,
        0.0,
        600.0,
        200.0,
        40.0,
        1.0,
        &mut mock_shaper,
    );
    let culled = collect_visible_leaf_paragraphs_in_y_range(&table_visible, -40.0, 240.0);
    assert!(!culled.is_empty());
    assert!(culled.len() < 20);
}

#[test]
fn asymmetric_document_margins_control_paper_and_fill_geometry() {
    let mut document = Document::new();
    document.add_paragraph(
        InlineContent::plain("Margin invariant verification paragraph."),
        BlockStyle::default(),
    );

    let asymmetric = Edges::new(48.0, 96.0, 60.0, 36.0);
    document.config.horizontal_layout =
        HorizontalLayout::Paper(PaperSpec::LETTER.with_margins(asymmetric));

    let mut flow = FlowLayout::<MockBackend>::default();
    let mut shaper = MockShaper;
    let visible_paper =
        flow.layout_visible_blocks(&document, 0.0, 1200.0, 800.0, 100.0, 1.0, &mut shaper);
    let paper_metrics = resolve_horizontal_metrics(1200.0, &document.config, 1.0);
    let sheet = paper_metrics.paper_sheet.expect("paper sheet present");
    let expected_left = pt_to_px(36.0, 1.0);
    let expected_right = pt_to_px(96.0, 1.0);
    let expected_top = pt_to_px(48.0, 1.0);
    let expected_bottom = pt_to_px(60.0, 1.0);

    assert!((paper_metrics.column_x - (sheet.x + expected_left)).abs() < 0.1);
    assert!(
        (paper_metrics.column_width - (sheet.width - expected_left - expected_right)).abs() < 0.1
    );
    assert!((flow.block_y(0) - (sheet.top_y + expected_top)).abs() < 0.1);
    let content_height = visible_paper[0].layout.height;
    let expected_total_paper =
        sheet.top_y + expected_top + content_height + expected_bottom + sheet.desk_margin;
    assert!((flow.total_height() - expected_total_paper).abs() < 0.5);

    document.config.horizontal_layout = HorizontalLayout::Fill;
    document.config.set_active_margins_pt(asymmetric);
    let visible_fill =
        flow.layout_visible_blocks(&document, 0.0, 1000.0, 800.0, 100.0, 1.0, &mut shaper);
    let fill_metrics = resolve_horizontal_metrics(1000.0, &document.config, 1.0);
    assert!(fill_metrics.paper_sheet.is_none());
    assert!((fill_metrics.column_x - expected_left).abs() < 0.1);
    assert!((fill_metrics.column_width - (1000.0 - expected_left - expected_right)).abs() < 0.1);
    assert!((flow.block_y(0) - expected_top).abs() < 0.1);
    let expected_total_fill = expected_top + visible_fill[0].layout.height + expected_bottom;
    assert!((flow.total_height() - expected_total_fill).abs() < 0.5);
}

#[test]
fn paper_min_height_modes_and_symmetric_desk_spacing() {
    let mut document = Document::new();
    document.add_paragraph(
        InlineContent::plain("Short document."),
        BlockStyle::default(),
    );
    let mut flow = FlowLayout::<MockBackend>::default();
    let mut shaper = MockShaper;
    let viewport_width = 1200.0;
    let viewport_height = 800.0;

    // Default `PaperMinHeight::Viewport` insets both top and bottom by `desk_margin`.
    document.config.horizontal_layout = HorizontalLayout::Paper(PaperSpec::LETTER);
    flow.layout_visible_blocks(
        &document,
        0.0,
        viewport_width,
        viewport_height,
        100.0,
        1.0,
        &mut shaper,
    );
    let sheet = resolve_horizontal_metrics(viewport_width, &document.config, 1.0)
        .paper_sheet
        .expect("paper sheet present");
    let resolved_viewport = sheet.resolve_height(flow.total_height(), viewport_height);
    assert!((resolved_viewport - (viewport_height - 2.0 * sheet.desk_margin)).abs() < 0.1);
    assert!(resolved_viewport < viewport_height);
    // Tiny viewports clamp cleanly without negative height.
    assert!(sheet.resolve_height(flow.total_height(), 1.0) >= 0.0);

    // `PaperMinHeight::Content` shrink-wraps to content + page margins.
    document.config.horizontal_layout =
        HorizontalLayout::Paper(PaperSpec::LETTER.with_min_height(PaperMinHeight::Content));
    flow.layout_visible_blocks(
        &document,
        0.0,
        viewport_width,
        viewport_height,
        100.0,
        1.0,
        &mut shaper,
    );
    let content_sheet = resolve_horizontal_metrics(viewport_width, &document.config, 1.0)
        .paper_sheet
        .expect("paper sheet present");
    let resolved_content = content_sheet.resolve_height(flow.total_height(), viewport_height);
    let expected_content = flow.total_height() - content_sheet.top_y - content_sheet.desk_margin;
    assert!((resolved_content - expected_content).abs() < 0.1);
    assert!(resolved_content < resolved_viewport);

    // `PaperMinHeight::FixedPt` enforces a fixed minimum sheet height and updates `total_height`.
    let fixed_pt = 900.0;
    document.config.horizontal_layout = HorizontalLayout::Paper(
        PaperSpec::LETTER
            .with_desk_margin(36.0)
            .with_min_height(PaperMinHeight::FixedPt(fixed_pt)),
    );
    flow.layout_visible_blocks(
        &document,
        0.0,
        viewport_width,
        viewport_height,
        100.0,
        1.0,
        &mut shaper,
    );
    let fixed_sheet = resolve_horizontal_metrics(viewport_width, &document.config, 1.0)
        .paper_sheet
        .expect("paper sheet present");
    let expected_fixed_px = pt_to_px(fixed_pt, 1.0);
    let expected_desk_px = pt_to_px(36.0, 1.0);
    assert!((fixed_sheet.desk_margin - expected_desk_px).abs() < 0.1);
    assert!((flow.total_height() - (expected_fixed_px + 2.0 * expected_desk_px)).abs() < 0.1);
    assert!(
        (fixed_sheet.resolve_height(flow.total_height(), viewport_height) - expected_fixed_px)
            .abs()
            < 0.1
    );
}

#[test]
fn bidi_run_splitting_visual_reordering_and_rtl_hit_test_roundtrip() {
    let mut shaper = MockShaper;
    let sheet = StyleSheet::default();
    let config = DocumentLayoutConfig::default();

    // Mixed LTR + RTL sentence in an LTR paragraph: "Hello שלום world"
    let mixed = InlineContent::plain("Hello שלום world");
    let mixed_layout = layout_paragraph(
        &mixed,
        &BlockStyle::default(),
        &sheet,
        &config,
        600.0,
        1.0,
        &mut shaper,
    );
    assert_eq!(mixed_layout.lines.len(), 1);
    let line = &mixed_layout.lines[0];
    assert!(!line.base_direction_rtl);
    assert!(line.fragments.len() >= 3);

    // Verify the Hebrew run has an odd BiDi level and descends visually in x.
    let rtl_frag = line
        .fragments
        .iter()
        .find_map(|frag| match frag {
            LineFragment::Text(t) if t.is_rtl() => Some(t),
            _ => None,
        })
        .expect("expected RTL fragment");
    let rtl_start_x = rtl_frag.local_x_for_byte(rtl_frag.doc_range.start);
    let rtl_end_x = rtl_frag.local_x_for_byte(rtl_frag.doc_range.end);
    assert!(rtl_start_x > rtl_end_x);

    // Caret -> hit_test round-trip inside the RTL run.
    let hebrew_mid = rtl_frag.doc_range.start + "ש".len();
    let caret = mixed_layout.caret_rect(hebrew_mid, Affinity::Downstream);
    let hit = mixed_layout.hit_test(Point::new(caret.x, caret.center().y));
    assert_eq!(hit.offset, hebrew_mid);

    // Selection spanning from "lo " into the middle of "שלום" produces disjoint visual rects
    // because RTL advances right-to-left while LTR advances left-to-right.
    let sel_rects = mixed_layout.selection_rects(3..hebrew_mid, false);
    assert_eq!(sel_rects.len(), 2);

    // RTL-base paragraph ("שלום Hello") reorders visual fragments so "Hello" sits on the left
    // and "שלום" sits on the right, right-aligned by default.
    let rtl_para = InlineContent::plain("שלום Hello");
    let rtl_layout = layout_paragraph(
        &rtl_para,
        &BlockStyle::default(),
        &sheet,
        &config,
        600.0,
        1.0,
        &mut shaper,
    );
    let rtl_line = &rtl_layout.lines[0];
    assert!(rtl_line.base_direction_rtl);
    let first_visual = rtl_line.fragments.first().unwrap();
    let last_visual = rtl_line.fragments.last().unwrap();
    assert!(first_visual.doc_range().start > last_visual.doc_range().start);
    assert!(last_visual.x() + last_visual.width() >= 595.0);
}

#[test]
fn interactive_checklist_code_copy_and_table_divider_hit_tests() {
    let mut doc = Document::new();
    let task_id = doc.add_list_item(
        ListId(1),
        ListKind::Checklist,
        0,
        Some(false),
        InlineContent::plain("Check item"),
    );
    let code_id = doc.add_code_block(
        Some("rust".into()),
        InlineContent::plain(format!("{}\nsecond", "word ".repeat(120))),
    );
    let table_id = doc.alloc_block_id();
    let c1 = doc.alloc_block_id();
    let c2 = doc.alloc_block_id();
    let p1 = doc.alloc_block_id();
    let p2 = doc.alloc_block_id();
    doc.push_block(BlockNode::new(
        table_id,
        BlockKind::table(TableBlock {
            columns: vec![ColumnSpec::Ratio(1.0), ColumnSpec::Ratio(1.0)],
            rows: vec![TableRow {
                is_header: false,
                cells: vec![
                    TableCell::simple(
                        c1,
                        vec![BlockNode::new(
                            p1,
                            BlockKind::paragraph(InlineContent::plain("A")),
                            BlockStyle::default(),
                        )],
                    ),
                    TableCell::simple(
                        c2,
                        vec![BlockNode::new(
                            p2,
                            BlockKind::paragraph(InlineContent::plain("B")),
                            BlockStyle::default(),
                        )],
                    ),
                ],
            }],
            column_kinds: Default::default(),
            border_style: TableBorderStyle::default(),
        }),
        BlockStyle::default(),
    ));

    let mut flow = FlowLayout::<MockBackend>::default();
    let mut metrics = BlockChromeMetrics::default();
    metrics.code_line_number_gutter_pt = 28.0;
    flow.set_chrome_metrics(metrics);
    let mut shaper = MockShaper;
    let visible = flow.layout_visible_blocks(&doc, 0.0, 900.0, 800.0, 100.0, 1.0, &mut shaper);

    // Checklist hit test.
    let task_vis = visible.iter().find(|v| v.id == task_id).unwrap();
    let BlockLayoutKind::ListItem {
        checkbox_rect: Some(cb),
        ..
    } = &task_vis.layout.kind
    else {
        panic!("expected checklist rect");
    };
    let cb_center = cb.translate(task_vis.x, task_vis.y).center();
    let cb_hit = flow
        .hit_test_canvas(cb_center, &doc, 900.0, 1.0, &mut shaper)
        .unwrap();
    assert_eq!(cb_hit.toggled_checklist, Some(task_id));

    // Code block copy and delete button hit tests.
    let code_vis = visible.iter().find(|v| v.id == code_id).unwrap();
    let BlockLayoutKind::CodeBlock {
        copy_button_rect,
        delete_button_rect,
        language_rect,
        line_numbers,
        ..
    } = &code_vis.layout.kind
    else {
        panic!("expected code block");
    };
    assert!(matches!(line_numbers.as_slice(), [(0, 1), (row, 2)] if *row > 1));
    let copy_center = copy_button_rect.translate(code_vis.x, code_vis.y).center();
    let copy_hit = flow
        .hit_test_canvas(copy_center, &doc, 900.0, 1.0, &mut shaper)
        .unwrap();
    assert_eq!(copy_hit.code_block_copy, Some(code_id));
    assert_eq!(copy_hit.code_block_delete, None);
    let delete_center = delete_button_rect
        .translate(code_vis.x, code_vis.y)
        .center();
    let delete_hit = flow
        .hit_test_canvas(delete_center, &doc, 900.0, 1.0, &mut shaper)
        .unwrap();
    assert_eq!(delete_hit.code_block_delete, Some(code_id));
    assert_eq!(delete_hit.code_block_copy, None);
    let language_center = language_rect.translate(code_vis.x, code_vis.y).center();
    let language_hit = flow
        .hit_test_canvas(language_center, &doc, 900.0, 1.0, &mut shaper)
        .unwrap();
    assert_eq!(language_hit.code_block_language, Some(code_id));
    assert_eq!(language_hit.code_block_copy, None);
    assert_eq!(
        flow.code_block_language_rect_in_visible(code_id, &visible),
        Some(language_rect.translate(code_vis.x, code_vis.y))
    );

    // Table column divider and column hover strip hit tests.
    let table_vis = visible.iter().find(|v| v.id == table_id).unwrap();
    let code_bottom = code_vis.y + code_vis.layout.height;
    assert!(
        table_vis.y - code_bottom + 0.01
            >= gpui_rich::layout::geometry::pt_to_px(metrics.table_space_before_pt, 1.0),
        "expected table top spacing above table"
    );
    let BlockLayoutKind::Table(table_layout) = &table_vis.layout.kind else {
        panic!("expected table layout");
    };
    let divider_pt = Point::new(
        table_vis.x + table_layout.column_widths[0],
        table_vis.y + table_layout.total_height * 0.5,
    );
    let divider = flow
        .hit_test_table_column_border(divider_pt, &doc, 900.0, 1.0, 5.0)
        .expect("expected column divider hit");
    assert_eq!(divider.table_id, table_id);
    assert_eq!(divider.column_index, 0);

    // Hovering inside the preceding block must never trigger the table column toolbar.
    let above_block_pt = Point::new(table_vis.x + 12.0, code_bottom - 2.0);
    assert_eq!(
        flow.hit_test_table_column_top(above_block_pt, &doc, 900.0, 1.0, 80.0),
        None
    );
    // Hovering directly above column 0 inside the table spacing triggers column 0.
    let col_strip_pt = Point::new(table_vis.x + 12.0, table_vis.y - 6.0);
    let col_hit = flow
        .hit_test_table_column_top(col_strip_pt, &doc, 900.0, 1.0, 24.0)
        .expect("expected table column top hover hit");
    assert_eq!(col_hit.table_id, table_id);
    assert_eq!(col_hit.col, 0);
}
