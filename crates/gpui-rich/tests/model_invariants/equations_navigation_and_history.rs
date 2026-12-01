use super::*;

#[cfg(feature = "equation")]
#[test]
fn builtin_ratex_backend_renders_resvg_safe_svg_and_metrics() {
    use gpui_rich::model::extensions::equation::{
        BuiltInEquationBackend, EquationBackend, EquationRenderOptions,
    };

    let backend = BuiltInEquationBackend::new();
    let inline = backend
        .render_svg(
            r"\frac{a}{b + c_i}",
            &EquationRenderOptions::inline(12.0, RgbaColor::rgb(0x1f, 0x23, 0x28)),
        )
        .expect("inline equation renders");
    assert!(inline.svg.contains("<svg"));
    assert!(inline.svg.contains("<path"));
    assert!(!inline.svg.contains("<text"));
    assert!(!inline.svg.contains("rgba("));
    assert!(inline.width_pt > 1.0);
    assert!(inline.height_pt > inline.depth_pt);
    assert!(inline.depth_pt > 0.5);

    let display = backend
        .render_svg(
            r"\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}",
            &EquationRenderOptions::display(14.0, RgbaColor::rgb(0xe6, 0xed, 0xf3)),
        )
        .expect("display equation renders");
    assert!(display.svg.contains("<path"));
    assert!(display.width_pt > inline.width_pt);
    assert!(display.height_pt > inline.height_pt);

    let syntax_err = backend
        .render_svg(
            r"\frac{1}{",
            &EquationRenderOptions::inline(12.0, RgbaColor::BLACK),
        )
        .expect_err("malformed latex must fail");
    assert!(syntax_err.offset.is_some());

    assert!(
        backend
            .render_svg(
                "   ",
                &EquationRenderOptions::display(12.0, RgbaColor::BLACK)
            )
            .is_err()
    );
}

#[test]
fn paragraph_navigation_targets_only_paragraph_blocks() {
    let mut document = Document::new();
    let heading_1 = document.add_heading(1, InlineContent::plain("Title"));
    let para_1 = document.add_paragraph(InlineContent::plain("First"), BlockStyle::default());
    let list_id = document.alloc_list_id();
    let list_item = document.add_list_item(
        list_id,
        ListKind::Bullet,
        0,
        None,
        InlineContent::plain("Bullet"),
    );
    let code_block =
        document.add_code_block(Some("rust".into()), InlineContent::plain("fn main() {}"));
    let para_2 = document.add_paragraph(InlineContent::plain("Second"), BlockStyle::default());
    let folded_heading = document.add_heading(2, InlineContent::plain("Folded"));
    let _hidden_para =
        document.add_paragraph(InlineContent::plain("Hidden"), BlockStyle::default());
    let para_3 = document.add_heading(1, InlineContent::plain("Next Section"));
    let para_4 = document.add_paragraph(InlineContent::plain("Last"), BlockStyle::default());
    document.toggle_heading_collapsed(folded_heading);

    // Starting from None resolves the first/last visible paragraph strictly.
    assert_eq!(
        navigate_target(&document, &NavigationTarget::NextParagraph, None)
            .and_then(|pos| pos.leaf_block_id()),
        Some(para_1)
    );
    assert_eq!(
        navigate_target(&document, &NavigationTarget::PreviousParagraph, None)
            .and_then(|pos| pos.leaf_block_id()),
        Some(para_4)
    );

    // Stepping forward from heading, para_1, list_item, code_block, and para_2 skips non-paragraphs and folded paragraphs.
    let from_heading = document.doc_pos_for_block(heading_1, 0).unwrap();
    assert_eq!(
        navigate_target(
            &document,
            &NavigationTarget::NextParagraph,
            Some(&from_heading)
        )
        .and_then(|pos| pos.leaf_block_id()),
        Some(para_1)
    );
    let from_para_1 = document.doc_pos_for_block(para_1, 0).unwrap();
    assert_eq!(
        navigate_target(
            &document,
            &NavigationTarget::NextParagraph,
            Some(&from_para_1)
        )
        .and_then(|pos| pos.leaf_block_id()),
        Some(para_2)
    );
    let from_list = document.doc_pos_for_block(list_item, 0).unwrap();
    assert_eq!(
        navigate_target(
            &document,
            &NavigationTarget::PreviousParagraph,
            Some(&from_list)
        )
        .and_then(|pos| pos.leaf_block_id()),
        Some(para_1)
    );
    let from_code = document.doc_pos_for_block(code_block, 0).unwrap();
    assert_eq!(
        navigate_target(
            &document,
            &NavigationTarget::NextParagraph,
            Some(&from_code)
        )
        .and_then(|pos| pos.leaf_block_id()),
        Some(para_2)
    );
    let from_para_2 = document.doc_pos_for_block(para_2, 0).unwrap();
    assert_eq!(
        navigate_target(
            &document,
            &NavigationTarget::NextParagraph,
            Some(&from_para_2)
        )
        .and_then(|pos| pos.leaf_block_id()),
        Some(para_4)
    );
    let from_section = document.doc_pos_for_block(para_3, 0).unwrap();
    assert_eq!(
        navigate_target(
            &document,
            &NavigationTarget::PreviousParagraph,
            Some(&from_section)
        )
        .and_then(|pos| pos.leaf_block_id()),
        Some(para_2)
    );
    let from_para_4 = document.doc_pos_for_block(para_4, 0).unwrap();
    assert_eq!(
        navigate_target(
            &document,
            &NavigationTarget::NextParagraph,
            Some(&from_para_4)
        ),
        None
    );
}

#[test]
fn history_savepoint_tracks_clean_and_dirty_across_undo_redo_coalescing_and_branching() {
    use std::time::Duration;

    let mut document = Document::new();
    let block_id = document.add_paragraph(InlineContent::empty(), BlockStyle::default());
    let mut history = History::default().with_coalesce_window(Duration::from_millis(500));
    let initial = history.savepoint();
    assert!(history.is_at_savepoint(initial));
    assert!(!history.is_dirty_since(initial));

    let t0 = HistoryInstant::now();
    let apply_insert = |doc: &mut Document, offset: usize, text: &str| {
        doc.apply(Transaction::new(vec![Step::InsertText {
            block_id,
            offset,
            text: text.to_owned(),
            style: None,
        }]))
    };

    // Typing burst: save mid-burst with immutable savepoint(), then coalesce another char.
    let first = apply_insert(&mut document, 0, "a");
    history.push_inverse_grouped_at(first.inverse, HistoryMergeGroup::Typing { block_id }, t0);
    let mid_burst = history.savepoint();
    assert!(history.is_at_savepoint(mid_burst));
    assert!(history.is_dirty_since(initial));

    let second = apply_insert(&mut document, 1, "b");
    history.push_inverse_grouped_at(
        second.inverse,
        HistoryMergeGroup::Typing { block_id },
        t0 + Duration::from_millis(100),
    );
    assert_eq!(history.undo_len(), 1);
    assert!(history.is_dirty_since(mid_burst));

    // Undoing the coalesced burst returns to initial (not mid_burst).
    history.undo(&mut document).unwrap();
    assert!(history.is_at_savepoint(initial));
    assert!(history.is_dirty_since(mid_burst));

    // Redoing restores the coalesced state ("ab"), then mark_saved breaks coalescing.
    history.redo(&mut document).unwrap();
    let saved_ab = history.mark_saved();
    assert!(history.is_at_savepoint(saved_ab));

    let third = apply_insert(&mut document, 2, "c");
    history.push_inverse_grouped_at(
        third.inverse,
        HistoryMergeGroup::Typing { block_id },
        t0 + Duration::from_millis(150),
    );
    assert_eq!(history.undo_len(), 2);
    assert!(history.is_dirty_since(saved_ab));
    let saved_abc = history.savepoint();

    // Undo back to saved_ab is clean, then branching off invalidates saved_abc permanently.
    history.undo(&mut document).unwrap();
    assert!(history.is_at_savepoint(saved_ab));
    let branch = apply_insert(&mut document, 2, "x");
    history.push_inverse(branch.inverse);
    assert!(history.is_dirty_since(saved_ab));
    assert!(history.is_dirty_since(saved_abc));

    // Merging the top two undo entries keeps current state clean against its savepoint.
    let before_merge = history.savepoint();
    assert!(history.merge_last_two_into_atomic());
    assert!(history.is_at_savepoint(before_merge));
    history.undo(&mut document).unwrap();
    assert!(history.is_at_savepoint(initial));
    assert!(history.is_dirty_since(saved_ab));

    // A fresh History instance never matches savepoints from another History.
    let other_history = History::default();
    assert!(other_history.is_dirty_since(initial));
}
