use super::*;
use crate::layout::shaper::MockShaper;

#[test]
fn slicing_preserves_glyph_order_and_cluster_membership() {
    for (bytes, expected) in [
        ([0, 1, 1, 2, 3, 4], [1, 2, 3]),
        ([4, 3, 2, 1, 1, 0], [2, 3, 4]),
        ([3, 1, 4, 1, 0, 2], [1, 3, 5]),
    ] {
        let glyphs: Vec<_> = bytes
            .into_iter()
            .enumerate()
            .map(|(index, byte_index)| ShapedGlyph {
                glyph_id: index as u32,
                x: index as f32,
                y: 0.0,
                byte_index,
                is_emoji: false,
            })
            .collect();
        let glyph_orders = std::iter::once(GlyphOrder::of(&glyphs)).collect();
        let item = ShapedItem::<crate::layout::shaper::MockBackend>::Text {
            doc_range: 5..10,
            font_size_px: 12.0,
            baseline_shift_px: 0.0,
            bidi_level: 0,
            glyph_orders,
            decorations: Vec::new(),
            segment: ShapedSegment {
                font_size_px: 12.0,
                ascent: 9.0,
                descent: 3.0,
                width: 5.0,
                x_for_byte: (0..=5).map(|byte| (byte, byte as f32)).collect(),
                runs: vec![ShapedGlyphRun {
                    font: 0,
                    color: RgbaColor::BLACK,
                    glyphs,
                }],
            },
        };
        let fragments = slice_items_range(&[item], 6..8);
        let [LineFragment::Text(fragment)] = fragments.as_slice() else {
            panic!("expected one sliced text fragment");
        };
        let actual: Vec<_> = fragment.runs[0]
            .glyphs
            .iter()
            .map(|glyph| (glyph.glyph_id, glyph.byte_index))
            .collect();
        assert_eq!(
            actual,
            expected.map(|index| (index as u32, bytes[index] + 5))
        );
    }
}

#[test]
fn source_preserving_layout_keeps_collapsed_boundaries_and_glyph_offsets() {
    let content = InlineContent::plain("# key=\"é\"");
    let hidden = [0..2, 6..7, 9..10];
    let style = BlockStyle::default();
    let sheet = StyleSheet::default();
    let config = DocumentLayoutConfig::default();
    let layout = layout_source_paragraph(
        BlockId(1),
        &content,
        &hidden,
        &style,
        &sheet,
        &config,
        500.0,
        1.0,
        &mut MockShaper,
    );
    let caret = |offset| layout.caret_rect(offset, Affinity::Downstream);
    for range in hidden {
        assert_eq!(caret(range.start).x, caret(range.end).x);
        assert!(layout.selection_rects(range, false).is_empty());
    }
    let line = &layout.lines[0];
    assert_eq!(
        layout
            .hit_test(Point::new(caret(2).x, line.rect.center().y))
            .offset,
        2
    );
    assert_eq!(
        layout
            .hit_test(Point::new(caret(9).x + 4.0, line.rect.center().y))
            .offset,
        9
    );
    let bytes: Vec<_> = line
        .fragments
        .iter()
        .filter_map(|fragment| match fragment {
            LineFragment::Text(text) => Some(text),
            _ => None,
        })
        .flat_map(|text| &text.runs)
        .flat_map(|run| &run.glyphs)
        .map(|glyph| glyph.byte_index)
        .collect();
    assert_eq!(bytes, vec![2, 3, 4, 5, 7]);
}
