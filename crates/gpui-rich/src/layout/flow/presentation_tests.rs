use super::*;
use crate::layout::shaper::MockShaper;
use crate::model::inline::InlineContent;
use crate::model::style::{BlockStyle, InlineStyle, LineHeight, NamedStyle, StyleId};

#[test]
fn view_style_override_changes_layout_without_mutating_document_stylesheet() {
    let mut document = Document::new();
    let heading_id = document.alloc_block_id();
    document.blocks.push(BlockNode::new(
        heading_id,
        BlockKind::heading(1, false, InlineContent::plain("Heading")),
        BlockStyle::named(StyleId::HEADING_1),
    ));
    let original_stylesheet = document.stylesheet.clone();

    let mut flow = FlowLayout::default();
    let mut shaper = MockShaper;
    let baseline =
        flow.layout_visible_blocks(&document, 0.0, 600.0, 400.0, 100.0, 1.0, &mut shaper);
    let baseline_height = baseline[0].layout.height;
    let baseline_after = baseline[0].layout.space_after_px;

    let overlay = StyleSheet::empty().with_style(NamedStyle {
        id: StyleId::HEADING_1,
        name: "Large Heading 1".into(),
        text: InlineStyle::default().with_font_size(36.0),
        space_before_pt: 24.0,
        space_after_pt: 20.0,
        line_height: LineHeight::Multiplier(1.3),
    });
    assert!(flow.set_style_override(Some(overlay)));

    let overridden =
        flow.layout_visible_blocks(&document, 0.0, 600.0, 400.0, 100.0, 1.0, &mut shaper);
    assert!(overridden[0].layout.height > baseline_height);
    assert!(overridden[0].layout.space_after_px > baseline_after);
    assert_eq!(document.stylesheet, original_stylesheet);
}

#[test]
fn chrome_metrics_update_block_geometry_and_invalidate_layout_cache() {
    let mut document = Document::new();
    let code_id = document.alloc_block_id();
    document.blocks.push(BlockNode::new(
        code_id,
        BlockKind::code_block(Some("rust".into()), InlineContent::plain("fn main() {}")),
        BlockStyle::named(StyleId::CODE_BLOCK),
    ));
    let quote_para_id = document.alloc_block_id();
    let quote_id = document.alloc_block_id();
    document.blocks.push(BlockNode::new(
        quote_id,
        BlockKind::blockquote(vec![BlockNode::new(
            quote_para_id,
            BlockKind::paragraph(InlineContent::plain("Quoted text")),
            BlockStyle::default(),
        )]),
        BlockStyle::default(),
    ));

    let mut flow = FlowLayout::default();
    let mut shaper = MockShaper;
    let baseline =
        flow.layout_visible_blocks(&document, 0.0, 600.0, 400.0, 100.0, 1.0, &mut shaper);
    let baseline_code_height = baseline[0].layout.height;
    let baseline_bar_width = match &baseline[1].layout.kind {
        BlockLayoutKind::Blockquote { bar_rect, .. } => bar_rect.width,
        other => panic!("expected blockquote layout, got {other:?}"),
    };

    let metrics = BlockChromeMetrics {
        code_header_height_pt: 34.0,
        code_padding_y_pt: 18.0,
        blockquote_rail_width_pt: 6.0,
        ..BlockChromeMetrics::default()
    };
    assert!(flow.set_chrome_metrics(metrics));

    let updated = flow.layout_visible_blocks(&document, 0.0, 600.0, 400.0, 100.0, 1.0, &mut shaper);
    assert!(updated[0].layout.height > baseline_code_height);
    let updated_bar_width = match &updated[1].layout.kind {
        BlockLayoutKind::Blockquote { bar_rect, .. } => bar_rect.width,
        other => panic!("expected blockquote layout, got {other:?}"),
    };
    assert!(updated_bar_width > baseline_bar_width);
}
