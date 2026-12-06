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
        align: None,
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

#[test]
fn paged_layout_splits_paragraphs_at_line_boundaries_across_page_gaps() {
    use crate::model::style::{Edges, HorizontalLayout, PageSpec};

    let mut document = Document::new();
    let spec = PageSpec {
        width_pt: 320.0,
        height_pt: 200.0,
        margins_pt: Edges::all(24.0),
        page_gap_pt: 20.0,
        desk_margin_pt: 16.0,
    };
    document.config.horizontal_layout = HorizontalLayout::Paged(spec);

    let para_id = document.alloc_block_id();
    let long_text = "word ".repeat(140);
    document.blocks.push(BlockNode::new(
        para_id,
        BlockKind::paragraph(InlineContent::plain(long_text)),
        BlockStyle::default(),
    ));

    let mut flow = FlowLayout::default();
    let mut shaper = MockShaper;
    let visible = flow.layout_visible_blocks(&document, 0.0, 800.0, 900.0, 100.0, 1.0, &mut shaper);
    assert_eq!(visible.len(), 1);

    let horizontal = resolve_horizontal_metrics(800.0, &document.config, 1.0);
    let paged = horizontal.paged_sheet.expect("paged sheet geometry");
    let content_height = paged.content_height();
    let page_stride = paged.page_stride();

    let paragraph = visible[0].layout.paragraph().expect("paragraph layout");
    assert!(paragraph.lines.len() >= 8);
    assert!(
        paragraph
            .lines
            .iter()
            .any(|line| line.rect.y < content_height),
        "expected lines on page 0"
    );
    assert!(
        paragraph
            .lines
            .iter()
            .any(|line| line.rect.y >= page_stride - 0.5),
        "expected lines pushed onto page 1"
    );
    for line in &paragraph.lines {
        let page = (line.rect.y / page_stride).floor();
        let pos_in_page = line.rect.y - page * page_stride;
        assert!(
            pos_in_page + line.rect.height <= content_height + 1.0,
            "line should not bleed into page gap: pos_in_page={pos_in_page}, h={}, content_height={content_height}",
            line.rect.height
        );
    }
    assert!(paged.page_count_for_height(flow.total_height()) >= 2);
}

#[test]
fn stylesheet_overlay_alignment_applies_without_overriding_explicit_block_alignment() {
    use crate::model::style::TextAlign;

    let mut document = Document::new();
    let inherited_id = document.alloc_block_id();
    document.blocks.push(BlockNode::new(
        inherited_id,
        BlockKind::paragraph(InlineContent::plain("Short")),
        BlockStyle::default(),
    ));
    let explicit_id = document.alloc_block_id();
    document.blocks.push(BlockNode::new(
        explicit_id,
        BlockKind::paragraph(InlineContent::plain("Short")),
        BlockStyle::default().with_align(TextAlign::Left),
    ));

    let mut flow = FlowLayout::default();
    let overlay = StyleSheet::empty().with_style(NamedStyle {
        id: StyleId::NORMAL,
        name: "Normal".into(),
        text: InlineStyle::default().with_font_size(11.0),
        space_before_pt: 0.0,
        space_after_pt: 8.0,
        line_height: LineHeight::Multiplier(1.38),
        align: Some(TextAlign::Right),
    });
    flow.set_style_override(Some(overlay));

    let mut shaper = MockShaper;
    let visible = flow.layout_visible_blocks(&document, 0.0, 600.0, 400.0, 100.0, 1.0, &mut shaper);
    let inherited_x = visible[0].layout.paragraph().expect("p0").lines[0].fragments[0].x();
    let explicit_x = visible[1].layout.paragraph().expect("p1").lines[0].fragments[0].x();
    assert!(
        inherited_x > 100.0,
        "expected inherited paragraph to be right-aligned"
    );
    assert!(
        explicit_x < 1.0,
        "expected explicit left-aligned paragraph to remain left-aligned"
    );
}
