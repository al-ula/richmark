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

#[test]
fn inline_box_hit_test_propagates_link_target() {
    use crate::model::inline::{ImageAssetId, InlineObject, InlineVAlign};
    use crate::model::style::{DocumentLayoutConfig, InlineStyle};

    let sheet = StyleSheet::default();
    let style = BlockStyle::default();
    let mut content = InlineContent::empty();
    content.push_object(
        InlineObject::Image {
            asset_id: ImageAssetId::new("logo.png").expect("asset id"),
            alt: "Logo".to_owned(),
            width_pt: 80.0,
            height_pt: 40.0,
            valign: InlineVAlign::Baseline,
        },
        InlineStyle::default().with_link("https://example.com"),
    );

    let layout = layout_paragraph(
        &content,
        &style,
        &sheet,
        &DocumentLayoutConfig::default(),
        400.0,
        1.0,
        &mut MockShaper,
    );
    let line = &layout.lines[0];
    let hit = layout.hit_test(Point::new(10.0, line.rect.center().y));
    assert!(hit.inline_object.is_some());
    assert_eq!(
        hit.link.as_ref().map(|target| target.href.as_str()),
        Some("https://example.com")
    );
}

#[test]
fn hidden_source_ranges_remap_link_decorations_to_full_visible_span() {
    use crate::model::style::{DocumentLayoutConfig, InlineStyle};

    let sheet = StyleSheet::default();
    let style = BlockStyle::default();
    let mut content = InlineContent::empty();
    content.push_text("[", InlineStyle::default());
    content.push_text(
        "wikipedia",
        InlineStyle::default().with_link("https://wikipedia.com"),
    );
    content.push_text("](https://wikipedia.com)", InlineStyle::default());

    let hidden = vec![0..1, 10..content.text.len()];
    let layout = layout_source_paragraph(
        BlockId(1),
        &content,
        &hidden,
        &style,
        &sheet,
        &DocumentLayoutConfig::default(),
        400.0,
        1.0,
        &mut MockShaper,
    );
    let line = &layout.lines[0];
    let text = match &line.fragments[0] {
        LineFragment::Text(text) => text,
        _ => panic!("expected text fragment"),
    };
    assert_eq!(text.decorations.len(), 1);
    assert_eq!(text.decorations[0].doc_range, 1..10);
    assert_eq!(text.local_x_for_byte(1), 0.0);
    assert_eq!(text.local_x_for_byte(10), text.width);

    // Hit-testing both the first and last visible characters resolves the link.
    let first_hit = layout.hit_test(Point::new(1.0, line.rect.center().y));
    let last_hit = layout.hit_test(Point::new(text.width - 1.0, line.rect.center().y));
    assert_eq!(
        first_hit.link.as_ref().map(|target| target.href.as_str()),
        Some("https://wikipedia.com")
    );
    assert_eq!(
        last_hit.link.as_ref().map(|target| target.href.as_str()),
        Some("https://wikipedia.com")
    );
}
