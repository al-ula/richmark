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
