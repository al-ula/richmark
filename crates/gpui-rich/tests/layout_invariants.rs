use gpui_rich::layout::block::*;
use gpui_rich::layout::flow::*;
use gpui_rich::layout::geometry::*;
use gpui_rich::layout::line::*;
use gpui_rich::layout::shaper::*;
use gpui_rich::model::block::*;
use gpui_rich::model::clipboard::*;
use gpui_rich::model::inline::*;
use gpui_rich::model::payload::*;
use gpui_rich::model::selection::*;
use gpui_rich::model::style::*;
use gpui_rich::model::transaction::*;

#[test]
fn mixed_font_sizes_and_superscript_share_baseline() {
    let mut shaper = MockShaper;
    let sheet = StyleSheet::default();
    let config = DocumentLayoutConfig::default();

    let mut content = InlineContent::empty();
    content.push_text("E = mc", InlineStyle::default().with_font_size(12.0));
    content.push_text(
        "2",
        InlineStyle::default()
            .with_font_size(12.0)
            .with_baseline_shift(BaselineShift::Superscript),
    );
    content.push_text(" HUGE", InlineStyle::default().with_font_size(28.0));

    let layout = layout_paragraph(
        &content,
        &BlockStyle::default(),
        &sheet,
        &config,
        600.0,
        1.0,
        &mut shaper,
    );

    assert_eq!(layout.lines.len(), 1);
    let line = &layout.lines[0];
    assert_eq!(line.fragments.len(), 3);

    // The 28pt segment should drive line_ascent above the 12pt segment's ascent.
    let normal_ascent = pt_to_px(12.0, 1.0) * 0.8;
    let huge_ascent = pt_to_px(28.0, 1.0) * 0.8;
    assert!(line.ascent >= huge_ascent - 0.01);
    assert!(line.ascent > normal_ascent * 2.0);

    // Caret height inside the huge run should be taller than inside the 12pt run.
    let small_caret = layout.caret_rect(1, Affinity::Downstream);
    let huge_caret = layout.caret_rect(content.len() - 1, Affinity::Downstream);
    assert!(huge_caret.height > small_caret.height * 2.0);
}

#[test]
fn wrapping_justification_and_hit_test_roundtrip() {
    let mut shaper = MockShaper;
    let sheet = StyleSheet::default();
    let config = DocumentLayoutConfig::default();

    let content = InlineContent::plain(
        "The quick brown fox jumps over the lazy dog and keeps running across multiple wrapped visual lines.",
    );
    let style = BlockStyle::default().with_align(TextAlign::Justify);

    let layout = layout_paragraph(&content, &style, &sheet, &config, 220.0, 1.0, &mut shaper);
    assert!(layout.lines.len() >= 3);
    assert!(layout.lines[0].soft_wrapped);
    assert!(!layout.lines.last().unwrap().soft_wrapped);

    // Justified first line should expand nearly to the full 220px available width.
    let first_line = &layout.lines[0];
    let last_frag = first_line.fragments.last().unwrap();
    assert!(last_frag.x() + last_frag.width() >= 210.0);

    // Round-trip caret -> hit_test across interior character boundaries.
    for offset in [0, 4, 10, first_line.doc_range.end - 1, content.len()] {
        let rect = layout.caret_rect(offset, Affinity::Downstream);
        let hit = layout.hit_test(Point::new(rect.x, rect.center().y));
        assert_eq!(hit.offset, offset);
    }

    // Upstream vs Downstream affinity at soft-wrap boundary resolves to distinct lines.
    let boundary = first_line.doc_range.end;
    let up_line = layout.line_index_for_pos(boundary, Affinity::Upstream);
    let down_line = layout.line_index_for_pos(boundary, Affinity::Downstream);
    assert_eq!(up_line, 0);
    assert_eq!(down_line, 1);
}

#[test]
fn fenwick_height_index_collapsible_headings_and_scroll_anchor() {
    let mut doc = Document::new();
    let h1 = doc.add_heading(1, InlineContent::plain("Section One"));
    let p1 = doc.add_paragraph(
        InlineContent::plain("First body paragraph with enough text to wrap onto multiple lines inside a narrow column."),
        BlockStyle::default(),
    );
    let p2 = doc.add_paragraph(
        InlineContent::plain("Second paragraph."),
        BlockStyle::default(),
    );
    let h2 = doc.add_heading(1, InlineContent::plain("Section Two"));
    let p3 = doc.add_paragraph(
        InlineContent::plain("Third paragraph below."),
        BlockStyle::default(),
    );

    let mut flow = FlowLayout::<MockBackend>::default();
    let mut shaper = MockShaper;
    flow.sync_document(&doc, 400.0, 1.0);

    let visible_before =
        flow.layout_visible_blocks(&doc, 0.0, 400.0, 600.0, 50.0, 1.0, &mut shaper);
    assert_eq!(visible_before.len(), 5);
    let h2_y_before = flow.block_y_by_id(h2).unwrap();
    let p3_y_before = flow.block_y_by_id(p3).unwrap();
    assert!(p3_y_before > h2_y_before);

    // Collapse Section One: p1 and p2 hide, h2 shifts up while keeping h2 anchored if scrolled there.
    let scroll_at_h2 = h2_y_before;
    let anchor = flow.capture_anchor(scroll_at_h2).unwrap();
    assert_eq!(anchor.block_id, h2);

    flow.set_heading_collapsed_override(h1, true);
    flow.sync_document(&doc, 400.0, 1.0);
    assert!(!flow.is_visible(doc.top_level_index(p1).unwrap()));
    assert!(!flow.is_visible(doc.top_level_index(p2).unwrap()));
    assert!(flow.is_visible(doc.top_level_index(h2).unwrap()));
    let mut second_view = FlowLayout::<MockBackend>::default();
    second_view.sync_document(&doc, 400.0, 1.0);
    assert!(second_view.is_visible(doc.top_level_index(p1).unwrap()));
    assert!(!second_view.heading_collapsed(doc.find_block(h1).unwrap()));

    let h2_y_after = flow.block_y_by_id(h2).unwrap();
    assert!(h2_y_after < h2_y_before);

    let restored = flow.restore_anchor(anchor, 40.0);
    let expected = h2_y_after.min((flow.total_height() - 40.0).max(0.0));
    assert!((restored - expected).abs() < 0.5);
}

#[test]
fn recursive_table_layout_and_colspan() {
    let mut doc = Document::new();
    let t_id = doc.alloc_block_id();
    let c1 = doc.alloc_block_id();
    let c2 = doc.alloc_block_id();
    let p1 = doc.alloc_block_id();
    let p2 = doc.alloc_block_id();

    let table = TableBlock {
        columns: vec![ColumnSpec::Ratio(1.0), ColumnSpec::Ratio(2.0)],
        rows: vec![TableRow {
            is_header: true,
            cells: vec![
                TableCell::simple(
                    c1,
                    vec![BlockNode::new(
                        p1,
                        BlockKind::paragraph(InlineContent::plain("Metric")),
                        BlockStyle::default(),
                    )],
                ),
                TableCell::simple(
                    c2,
                    vec![BlockNode::new(
                        p2,
                        BlockKind::paragraph(InlineContent::plain(
                            "Description spanning a wider column with wrapping text.",
                        )),
                        BlockStyle::default(),
                    )],
                ),
            ],
        }],
        column_kinds: Default::default(),
        border_style: TableBorderStyle::default(),
    };

    doc.push_block(
        BlockNode::new(t_id, BlockKind::table(table), BlockStyle::default())
            .with_width_mode(BlockWidth::Wide),
    );

    let mut cache = LayoutCache::<MockBackend>::default();
    let mut shaper = MockShaper;
    let layout = cache.get_or_layout(
        &doc.blocks()[0],
        None,
        &doc.stylesheet,
        &doc.config,
        600.0,
        1.0,
        &mut shaper,
    );

    match &layout.kind {
        BlockLayoutKind::Table(tl) => {
            assert_eq!(tl.cells.len(), 2);
            assert!((tl.column_widths[0] - 200.0).abs() < 1.0);
            assert!((tl.column_widths[1] - 400.0).abs() < 1.0);
            assert!(tl.total_height > 20.0);
        }
        _ => panic!("expected table layout"),
    }
}

#[test]
fn vertical_navigation_preserves_goal_x_across_short_middle_block() {
    let mut doc = Document::new();
    let first_id = doc.add_paragraph(
        InlineContent::plain("First paragraph with plenty of horizontal text"),
        BlockStyle::default(),
    );
    let middle_id = doc.add_paragraph(InlineContent::plain("Hi"), BlockStyle::default());
    let third_id = doc.add_paragraph(
        InlineContent::plain("Third paragraph with plenty of horizontal text"),
        BlockStyle::default(),
    );

    let mut flow = FlowLayout::<MockBackend>::default();
    let mut shaper = MockShaper;
    flow.layout_visible_blocks(&doc, 0.0, 900.0, 600.0, 200.0, 1.0, &mut shaper);

    let start_pos = doc.doc_pos_for_block(first_id, 20).unwrap();
    let (mid_pos, mid_aff, goal_x) = flow
        .cached_vertical_move(&start_pos, Affinity::Downstream, None, 1, &doc, 900.0, 1.0)
        .unwrap();
    assert_eq!(mid_pos.leaf_block_id(), Some(middle_id));
    assert_eq!(mid_pos.offset, 2);

    // Moving down again using the preserved goal_x restores column alignment in the third block.
    let (third_pos, _, third_goal_x) = flow
        .cached_vertical_move(&mid_pos, mid_aff, Some(goal_x), 1, &doc, 900.0, 1.0)
        .unwrap();
    assert_eq!(third_pos.leaf_block_id(), Some(third_id));
    assert!((third_goal_x - goal_x).abs() < 0.01);
    assert!(third_pos.offset >= 15);

    let range_bounds = flow
        .range_bounds_in_block(first_id, 0..5, &doc, 900.0, 1.0, &mut shaper)
        .unwrap();
    assert!(range_bounds.width > 0.0);
    assert!(range_bounds.height > 0.0);
}

#[test]
fn custom_block_and_inline_object_measure_via_shaper() {
    struct BadgeSpec;
    impl InlineSpec for BadgeSpec {
        const KIND: &'static str = "badge";
        type Data = String;
    }

    struct CalloutLeafSpec;
    impl BlockSpec for CalloutLeafSpec {
        const KIND: &'static str = "callout_leaf";
        type Shape = block_shape::Leaf;
        type Data = String;
    }
    struct CalloutSpec;
    impl BlockSpec for CalloutSpec {
        const KIND: &'static str = "callout";
        type Shape = block_shape::Container;
        type Data = String;
    }

    struct CustomMetricShaper;

    impl TextShaper for CustomMetricShaper {
        type Backend = MockBackend;

        fn shape_segment(
            &mut self,
            text: &str,
            font_size_px: f32,
            runs: &[ShaperRunSpec],
        ) -> ShapedSegment<Self::Backend> {
            MockShaper.shape_segment(text, font_size_px, runs)
        }

        fn measure_inline_object(&mut self, object: &InlineObject, zoom: f32) -> InlineBoxMetrics {
            if object.read_data::<BadgeSpec>().is_ok() {
                return InlineBoxMetrics::new(64.0 * zoom, 20.0 * zoom, InlineVAlign::Middle);
            }
            MockShaper.measure_inline_object(object, zoom)
        }

        fn measure_custom_block(
            &mut self,
            _block_id: BlockId,
            kind: &str,
            _data: &CustomPayload,
            max_width: f32,
            zoom: f32,
        ) -> Size {
            if kind == CalloutLeafSpec::KIND {
                Size::new(max_width, 84.0 * zoom)
            } else {
                Size::new(max_width, 40.0 * zoom)
            }
        }

        fn measure_custom_chrome(
            &mut self,
            shape: BlockShapeKind,
            kind: &str,
            _data: &CustomPayload,
            _max_width: f32,
            zoom: f32,
        ) -> Insets {
            if shape == BlockShapeKind::Container && kind == CalloutSpec::KIND {
                Insets::new(28.0 * zoom, 12.0 * zoom, 10.0 * zoom, 16.0 * zoom)
            } else {
                Insets::xy(12.0 * zoom, 8.0 * zoom)
            }
        }
    }

    let mut document = Document::new();
    let mut inline = InlineContent::empty();
    inline.push_text("Before ", InlineStyle::default());
    inline.push_object(
        InlineObject::custom::<BadgeSpec>("PRO".into()),
        InlineStyle::default(),
    );
    document.add_paragraph(inline, BlockStyle::default());
    let leaf_id = document.add_leaf_block::<CalloutLeafSpec>("Note".into());
    let child_id = document.alloc_block_id();
    let container_id = document.add_container_block::<CalloutSpec>(
        "Editable Callout".into(),
        vec![BlockNode::new(
            child_id,
            BlockKind::paragraph(InlineContent::plain("Inside container")),
            BlockStyle::default(),
        )],
    );

    let mut flow = FlowLayout::<MockBackend>::default();
    let mut shaper = CustomMetricShaper;
    let visible = flow.layout_visible_blocks(&document, 0.0, 600.0, 600.0, 100.0, 1.0, &mut shaper);
    assert_eq!(visible.len(), 3);

    let leaf = visible.iter().find(|entry| entry.id == leaf_id).unwrap();
    assert!((leaf.layout.height - 84.0).abs() < 0.01);
    assert!(matches!(
        &leaf.layout.kind,
        BlockLayoutKind::CustomLeaf { kind, .. } if kind.as_ref() == "callout_leaf"
    ));

    let container = visible
        .iter()
        .find(|entry| entry.id == container_id)
        .unwrap();
    assert!(matches!(
        &container.layout.kind,
        BlockLayoutKind::CustomContainer { kind, children, chrome, .. }
            if kind.as_ref() == "callout" && children.len() == 1 && (chrome.top - 28.0).abs() < 0.01
    ));
    let hit_pt = Point::new(container.x + 24.0, container.y + 34.0);
    let hit = flow
        .hit_test_canvas(hit_pt, &document, 600.0, 1.0, &mut shaper)
        .expect("expected hit inside custom container child");
    assert_eq!(hit.pos.leaf_block_id(), Some(child_id));
    assert_eq!(hit.pos.top_level_block_id(), Some(container_id));
}

fn editable_slots_document() -> (Document, BlockId, BlockId, BlockId, BlockId) {
    struct CardSpec;
    impl BlockSpec for CardSpec {
        const KIND: &'static str = "test.card";
        type Shape = block_shape::Container;
        type Data = String;
    }

    let mut document = Document::new();
    document.config.horizontal_layout = HorizontalLayout::Fill;
    let left = document.alloc_block_id();
    let right = document.alloc_block_id();
    let card = document.alloc_block_id();
    let slot = |id, text| {
        BlockNode::new(
            id,
            BlockKind::paragraph(InlineContent::plain(text)),
            BlockStyle::default(),
        )
    };
    let kind = BlockKind::slotted_container::<CardSpec>(
        "Card chrome".into(),
        EditableSlotLayout::SideBySide,
        vec![
            ("title".into(), slot(left, "Alpha")),
            ("body".into(), slot(right, "Beta")),
        ],
    )
    .unwrap();
    document.push_block(BlockNode::new(card, kind, BlockStyle::default()));
    let below = document.add_paragraph(InlineContent::plain("Below the card"), Default::default());
    (document, card, left, right, below)
}

#[test]
fn editable_slots_share_document_geometry_and_vertical_navigation() {
    let (document, _, left, right, below) = editable_slots_document();
    let mut flow = FlowLayout::<MockBackend>::default();
    let mut shaper = MockShaper;
    let wide = 640.0;
    let visible = flow.layout_visible_blocks(&document, 0.0, wide, wide, 0.0, 1.0, &mut shaper);
    let left_pos = document.doc_pos_for_block(left, 0).unwrap();
    let right_pos = document.doc_pos_for_block(right, 0).unwrap();
    let left_caret = flow
        .caret_rect_in_visible(&left_pos, Affinity::Downstream, &visible)
        .unwrap();
    let right_caret = flow
        .caret_rect_in_visible(&right_pos, Affinity::Downstream, &visible)
        .unwrap();
    assert_eq!(left_caret.y, right_caret.y);
    assert!(left_caret.right() < right_caret.x);
    for (caret, id) in [(left_caret, left), (right_caret, right)] {
        let hit = flow
            .hit_test_canvas(caret.center(), &document, wide, 1.0, &mut shaper)
            .unwrap();
        assert_eq!(hit.pos.leaf_block_id(), Some(id));
    }

    let selection = DocumentSelection::Text {
        anchor: left_pos.clone(),
        focus: document.doc_pos_for_block(right, 4).unwrap(),
        affinity: Affinity::Downstream,
        goal_x: None,
        stored_marks: None,
    };
    let selected = flow.selection_rects_for_visible(&selection, &visible);
    assert!(selected.iter().any(|rect| rect.x < right_caret.x));
    assert!(selected.iter().any(|rect| rect.x >= right_caret.x));

    let (outside, affinity, goal_x) = flow
        .cached_vertical_move(
            &right_pos,
            Affinity::Downstream,
            None,
            1,
            &document,
            wide,
            1.0,
        )
        .unwrap();
    assert_eq!(outside.leaf_block_id(), Some(below));
    let (back, _, _) = flow
        .cached_vertical_move(&outside, affinity, Some(goal_x), -1, &document, wide, 1.0)
        .unwrap();
    assert_eq!(back.leaf_block_id(), Some(right));

    let narrow = flow.layout_visible_blocks(&document, 0.0, 180.0, wide, 0.0, 1.0, &mut shaper);
    let left = flow
        .caret_rect_in_visible(&left_pos, Affinity::Downstream, &narrow)
        .unwrap();
    let right = flow
        .caret_rect_in_visible(&right_pos, Affinity::Downstream, &narrow)
        .unwrap();
    assert_eq!(left.x, right.x);
    assert!(left.y < right.y);
}

#[path = "layout_invariants/viewport_and_controls.rs"]
mod viewport_and_controls;

#[path = "layout_invariants/cached_geometry.rs"]
mod cached_geometry;
