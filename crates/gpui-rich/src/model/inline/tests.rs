use super::*;

#[test]
fn copied_objects_get_fresh_ids_and_restore_can_preserve_identity() {
    struct TestInlineSpec;
    impl InlineSpec for TestInlineSpec {
        const KIND: &'static str = "test";
        type Data = ();
    }

    let mut source = InlineContent::empty();
    let source_id = source.push_object(
        InlineObject::custom::<TestInlineSpec>(()),
        InlineStyle::default(),
    );
    let copied = source.slice(0..source.len());

    let mut destination = InlineContent::empty();
    let existing_id = destination.push_object(
        InlineObject::custom::<TestInlineSpec>(()),
        InlineStyle::default(),
    );
    destination.insert_content(destination.len(), &copied);
    let copied_id = destination.objects[1].id;
    assert_ne!(copied_id, existing_id);
    assert_eq!(
        destination.object_by_id(existing_id).unwrap().byte_offset,
        0
    );
    assert_eq!(destination.object_by_id(copied_id).unwrap().byte_offset, 3);

    let mut restored = InlineContent::empty();
    restored.insert_content_preserving_object_ids(0, &copied);
    assert_eq!(restored.objects[0].id, source_id);
}

#[test]
fn link_range_at_merges_contiguous_styled_runs_and_disambiguates_boundaries() {
    let first = LinkTarget {
        href: "https://example.com/first".to_string(),
        title: Some("First Link".to_string()),
    };
    let second = LinkTarget {
        href: "https://example.com/second".to_string(),
        title: None,
    };

    let mut content = InlineContent::empty();
    content.push_text("See ", InlineStyle::default());
    content.push_text(
        "hello ",
        InlineStyle {
            link: Some(first.clone()),
            ..Default::default()
        },
    );
    content.push_text(
        "world",
        InlineStyle {
            weight: Some(crate::model::style::FontWeight::BOLD),
            link: Some(first.clone()),
            ..Default::default()
        },
    );
    content.push_text(
        "next",
        InlineStyle {
            link: Some(second.clone()),
            ..Default::default()
        },
    );

    assert_eq!(content.link_range_at(0, None), None);
    assert_eq!(content.link_range_at(5, None), Some((4..15, &first)));
    assert_eq!(
        content.link_range_at(15, Some("https://example.com/first")),
        Some((4..15, &first))
    );
    assert_eq!(
        content.link_range_at(15, Some("https://example.com/second")),
        Some((15..19, &second))
    );
}
