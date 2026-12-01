use super::suggestions::match_emoji_entry;
use super::*;
use crate::gpui::completion::{PrefixBoundary, match_prefix_trigger};

#[test]
fn colon_trigger_matches_emojiname_and_ignores_prose_colons() {
    assert!(
        match_prefix_trigger(
            "Note: see below",
            5,
            ":",
            PrefixBoundary::LineStartOrWhitespace,
            false
        )
        .is_none()
    );
    assert!(
        match_prefix_trigger(
            "Meeting at 12:30",
            16,
            ":",
            PrefixBoundary::LineStartOrWhitespace,
            false
        )
        .is_none()
    );
    let hit = match_prefix_trigger(
        "Ship it :roc",
        12,
        ":",
        PrefixBoundary::LineStartOrWhitespace,
        false,
    );
    assert!(hit.is_some());
    if let Some(detected) = hit {
        assert_eq!(detected.trigger_start, 8);
        assert_eq!(detected.query_start, 9);
        assert_eq!(detected.caret_offset, 12);
    }
}

#[test]
fn default_catalog_covers_full_unicode_emoji_dataset() {
    let catalog = default_emoji_catalog();
    assert!(catalog.len() > 1500);

    let thumbs = catalog.iter().find(|entry| {
        entry.shortcode.as_ref() == "+1"
            || entry
                .aliases
                .iter()
                .any(|alias| alias.as_ref() == "thumbsup")
    });
    assert!(thumbs.is_some_and(|entry| match_emoji_entry("thumbsup", entry, 0).is_some()));

    let rocket = catalog
        .iter()
        .find(|entry| entry.shortcode.as_ref() == "rocket");
    let base = rocket.and_then(|entry| match_emoji_entry("roc", entry, 0).map(|(s, _)| s));
    let boosted = rocket.and_then(|entry| match_emoji_entry("roc", entry, 20).map(|(s, _)| s));
    assert!(base.is_some());
    assert!(boosted > base);
}

#[test]
fn emoji_picker_grid_navigation_scrolls_and_wraps() {
    let mut picker = EmojiPickerState::default();
    picker.move_grid(PICKER_COLUMNS as isize, 64);
    assert_eq!(picker.selected_index, PICKER_COLUMNS);
    assert_eq!(picker.scroll_row, 0);

    picker.move_grid((PICKER_COLUMNS * 5) as isize, 64);
    assert_eq!(picker.selected_index, PICKER_COLUMNS * 6);
    assert_eq!(picker.scroll_row, 2);

    picker.reset();
    picker.move_grid(-1, 64);
    assert_eq!(picker.selected_index, 63);
}
