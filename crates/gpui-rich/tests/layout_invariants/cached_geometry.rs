use super::*;

#[test]
fn cached_selection_rects_match_visible_selection_for_text_and_tables() {
    let mut doc = Document::new();
    let p1 = doc.add_paragraph(
        InlineContent::plain("First paragraph"),
        BlockStyle::default(),
    );
    let p2 = doc.add_paragraph(
        InlineContent::plain("Second paragraph"),
        BlockStyle::default(),
    );

    let table_id = doc.alloc_block_id();
    let cell_a = doc.alloc_block_id();
    let cell_b = doc.alloc_block_id();
    let cell_c = doc.alloc_block_id();
    let cell_d = doc.alloc_block_id();
    let p_a = doc.alloc_block_id();
    let p_b = doc.alloc_block_id();
    let p_c = doc.alloc_block_id();
    let p_d = doc.alloc_block_id();
    doc.push_block(BlockNode::new(
        table_id,
        BlockKind::table(TableBlock {
            columns: vec![ColumnSpec::Ratio(1.0), ColumnSpec::Ratio(1.0)],
            column_kinds: Default::default(),
            rows: vec![
                TableRow {
                    is_header: true,
                    cells: vec![
                        TableCell::simple(
                            cell_a,
                            vec![BlockNode::new(
                                p_a,
                                BlockKind::paragraph(InlineContent::plain("A")),
                                BlockStyle::default(),
                            )],
                        ),
                        TableCell::simple(
                            cell_b,
                            vec![BlockNode::new(
                                p_b,
                                BlockKind::paragraph(InlineContent::plain("B")),
                                BlockStyle::default(),
                            )],
                        ),
                    ],
                },
                TableRow {
                    is_header: false,
                    cells: vec![
                        TableCell::simple(
                            cell_c,
                            vec![BlockNode::new(
                                p_c,
                                BlockKind::paragraph(InlineContent::plain("C")),
                                BlockStyle::default(),
                            )],
                        ),
                        TableCell::simple(
                            cell_d,
                            vec![BlockNode::new(
                                p_d,
                                BlockKind::paragraph(InlineContent::plain("D")),
                                BlockStyle::default(),
                            )],
                        ),
                    ],
                },
            ],
            border_style: TableBorderStyle::default(),
        }),
        BlockStyle::default(),
    ));

    let mut flow = FlowLayout::default();
    let mut shaper = MockShaper;
    let visible = flow.layout_visible_blocks(&doc, 0.0, 640.0, 600.0, 200.0, 1.0, &mut shaper);

    let text_selection = DocumentSelection::Text {
        anchor: doc.doc_pos_for_block(p1, 2).unwrap(),
        focus: doc.doc_pos_for_block(p2, 6).unwrap(),
        affinity: Affinity::Downstream,
        goal_x: None,
        stored_marks: None,
    };
    let visible_text_rects = flow.selection_rects_for_visible(&text_selection, &visible);
    let cached_text_rects = flow.cached_selection_rects(&text_selection, &doc, 640.0, 1.0);
    assert!(!cached_text_rects.is_empty());
    assert_eq!(cached_text_rects, visible_text_rects);

    let table_selection = DocumentSelection::TableCells {
        table_id,
        anchor_cell: (0, 0),
        focus_cell: (1, 0),
    };
    let visible_table_rects = flow.selection_rects_for_visible(&table_selection, &visible);
    let cached_table_rects = flow.cached_selection_rects(&table_selection, &doc, 640.0, 1.0);
    assert_eq!(cached_table_rects.len(), 2);
    assert_eq!(cached_table_rects, visible_table_rects);
}

#[test]
fn flow_invalidate_block_remeasures_custom_leaf_without_version_bump() {
    use gpui_rich::model::extensions::mermaid::{MermaidData, MermaidSpec};
    use std::cell::Cell;

    struct StatefulLeafShaper<'a> {
        height: &'a Cell<f32>,
        target: BlockId,
    }

    impl TextShaper for StatefulLeafShaper<'_> {
        type Backend = MockBackend;

        fn shape_segment(
            &mut self,
            text: &str,
            font_size_px: f32,
            runs: &[ShaperRunSpec],
        ) -> ShapedSegment<Self::Backend> {
            MockShaper.shape_segment(text, font_size_px, runs)
        }

        fn measure_inline_object(&mut self, obj: &InlineObject, zoom: f32) -> InlineBoxMetrics {
            MockShaper.measure_inline_object(obj, zoom)
        }

        fn measure_custom_block(
            &mut self,
            block_id: BlockId,
            _kind: &str,
            _data: &CustomPayload,
            max_width: f32,
            _zoom: f32,
        ) -> Size {
            if block_id == self.target {
                Size::new(max_width, self.height.get())
            } else {
                Size::new(max_width, 40.0)
            }
        }
    }

    let mut doc = Document::new();
    let diagram_id = doc.add_leaf_block::<MermaidSpec>(MermaidData::new("flowchart LR\nA-->B"));
    let trailing_id = doc.add_paragraph(InlineContent::plain("After"), BlockStyle::default());
    let initial_version = doc.blocks()[0].version();

    let dynamic_height = Cell::new(120.0f32);
    let mut flow = FlowLayout::<MockBackend>::default();
    let mut shaper = StatefulLeafShaper {
        height: &dynamic_height,
        target: diagram_id,
    };

    let first = flow.layout_visible_blocks(&doc, 0.0, 600.0, 600.0, 100.0, 1.0, &mut shaper);
    let first_trailing_y = first
        .iter()
        .find(|entry| entry.id == trailing_id)
        .unwrap()
        .y;
    assert!((first[0].layout.height - 120.0).abs() < 0.01);

    // Non-mutating invalidation updates measured height and downstream y offsets without bumping version.
    dynamic_height.set(280.0);
    flow.invalidate_block(&doc, diagram_id);
    let second = flow.layout_visible_blocks(&doc, 0.0, 600.0, 600.0, 100.0, 1.0, &mut shaper);
    let second_trailing_y = second
        .iter()
        .find(|entry| entry.id == trailing_id)
        .unwrap()
        .y;
    assert_eq!(doc.blocks()[0].version(), initial_version);
    assert!((second[0].layout.height - 280.0).abs() < 0.01);
    assert!((second_trailing_y - first_trailing_y - 160.0).abs() < 0.5);
}

#[test]
fn inline_box_baseline_depth_aligns_below_baseline_and_expands_descent() {
    use gpui_rich::model::extensions::equation::{InlineEquationData, InlineEquationSpec};

    struct EquationMetricShaper;

    impl TextShaper for EquationMetricShaper {
        type Backend = MockBackend;

        fn shape_segment(
            &mut self,
            text: &str,
            font_size_px: f32,
            runs: &[ShaperRunSpec],
        ) -> ShapedSegment<Self::Backend> {
            MockShaper.shape_segment(text, font_size_px, runs)
        }

        fn measure_inline_object(&mut self, obj: &InlineObject, zoom: f32) -> InlineBoxMetrics {
            if obj.read_data::<InlineEquationSpec>().is_ok() {
                return InlineBoxMetrics::baseline_with_depth(40.0 * zoom, 22.0 * zoom, 8.0 * zoom);
            }
            MockShaper.measure_inline_object(obj, zoom)
        }
    }

    let mut content = InlineContent::empty();
    content.push_text("Value ", InlineStyle::default());
    content.push_object(
        InlineObject::custom::<InlineEquationSpec>(InlineEquationData::new(r"\frac{a}{b}")),
        InlineStyle::default(),
    );
    content.push_text(" end", InlineStyle::default());

    let sheet = StyleSheet::default();
    let config = DocumentLayoutConfig::default();
    let mut shaper = EquationMetricShaper;
    let paragraph = layout_paragraph(
        &content,
        &BlockStyle::default(),
        &sheet,
        &config,
        400.0,
        1.0,
        &mut shaper,
    );
    assert_eq!(paragraph.lines.len(), 1);
    let line = &paragraph.lines[0];
    let eq_box = line
        .fragments
        .iter()
        .find_map(|fragment| match fragment {
            LineFragment::InlineBox(inline_box) => Some(inline_box),
            _ => None,
        })
        .expect("inline equation box fragment");

    let rect = line.inline_box_rect(eq_box);
    assert!((line.ascent - 14.0).abs() < 0.5, "ascent={}", line.ascent);
    assert!((line.descent - 8.0).abs() < 0.5, "descent={}", line.descent);
    assert!(
        (rect.bottom() - (line.baseline_y + 8.0)).abs() < 0.01,
        "rect bottom {} should sit depth=8px below baseline {}",
        rect.bottom(),
        line.baseline_y
    );
}
