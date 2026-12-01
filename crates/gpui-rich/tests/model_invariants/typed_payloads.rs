use super::*;

#[test]
fn nested_payload_edits_preserve_identity_update_ancestors_reject_stale_and_undo() {
    #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    struct CardData {
        title: String,
    }
    struct CardSpec;
    impl BlockSpec for CardSpec {
        const KIND: &'static str = "card";
        type Shape = block_shape::Container;
        type Data = CardData;
    }
    struct OtherLeafSpec;
    impl BlockSpec for OtherLeafSpec {
        const KIND: &'static str = "other";
        type Shape = block_shape::Leaf;
        type Data = CardData;
    }

    #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    struct StatusData {
        label: String,
    }
    struct StatusSpec;
    impl InlineSpec for StatusSpec {
        const KIND: &'static str = "status";
        type Data = StatusData;
    }
    struct OtherInlineSpec;
    impl InlineSpec for OtherInlineSpec {
        const KIND: &'static str = "other_inline";
        type Data = StatusData;
    }

    let mut doc = Document::new();
    let mut leaf_inline = InlineContent::plain("Status: ");
    let badge_id = leaf_inline.push_object(
        InlineObject::custom::<StatusSpec>(StatusData {
            label: "Draft".into(),
        }),
        InlineStyle::default(),
    );
    let child_id = doc.alloc_block_id();
    let child = BlockNode::new(
        child_id,
        BlockKind::paragraph(leaf_inline),
        BlockStyle::default(),
    );
    let inner_card_id = doc.alloc_block_id();
    let inner_card = BlockNode::new(
        inner_card_id,
        BlockKind::container::<CardSpec>(
            CardData {
                title: "Inner v1".into(),
            },
            vec![child],
        ),
        BlockStyle::default(),
    );
    let outer_quote_id = doc.add_blockquote(vec![inner_card]);

    let outer_v0 = doc.find_block(outer_quote_id).unwrap().version();
    let inner_v0 = doc.find_block(inner_card_id).unwrap().version();
    let mut history = History::default();

    // Payload-only block edit preserves children and block ID, bumps ancestors, is non-structural.
    let applied = doc.apply(Transaction::new(vec![Step::update_block_data::<CardSpec>(
        inner_card_id,
        CardData {
            title: "Inner v2".into(),
        },
    )]));
    history.push_inverse(applied.inverse);
    assert!(!applied.change_set.structure_changed);
    assert!(applied.change_set.dirty_blocks.contains(&inner_card_id));
    assert!(applied.change_set.dirty_blocks.contains(&outer_quote_id));
    assert!(doc.find_block(inner_card_id).unwrap().version() > inner_v0);
    assert!(doc.find_block(outer_quote_id).unwrap().version() > outer_v0);
    assert_eq!(
        doc.find_block(inner_card_id)
            .unwrap()
            .kind()
            .children()
            .unwrap()[0]
            .id(),
        child_id
    );
    assert_eq!(
        doc.find_block(inner_card_id)
            .unwrap()
            .read_data::<CardSpec>()
            .unwrap()
            .title,
        "Inner v2"
    );

    // Stale wrong-kind block update is rejected without dirtying or changing data.
    let stale_block = doc.apply(Transaction::new(vec![Step::update_block_data::<
        OtherLeafSpec,
    >(
        inner_card_id,
        CardData {
            title: "Corrupted".into(),
        },
    )]));
    assert!(stale_block.change_set.dirty_blocks.is_empty());
    assert_eq!(
        doc.find_block(inner_card_id)
            .unwrap()
            .read_data::<CardSpec>()
            .unwrap()
            .title,
        "Inner v2"
    );

    // Checked inline payload update preserves object ID and bumps ancestors.
    let inline_edit = doc.apply(Transaction::new(vec![
        Step::update_inline_data::<StatusSpec>(
            child_id,
            badge_id,
            StatusData {
                label: "Done".into(),
            },
        ),
    ]));
    history.push_inverse(inline_edit.inverse);
    assert!(!inline_edit.change_set.structure_changed);
    assert!(inline_edit.change_set.dirty_blocks.contains(&child_id));
    assert!(inline_edit.change_set.dirty_blocks.contains(&inner_card_id));
    assert!(
        inline_edit
            .change_set
            .dirty_blocks
            .contains(&outer_quote_id)
    );

    // Stale wrong-kind inline update does not overwrite the badge.
    let stale_inline = doc.apply(Transaction::new(vec![Step::update_inline_data::<
        OtherInlineSpec,
    >(
        child_id,
        badge_id,
        StatusData {
            label: "Wrong".into(),
        },
    )]));
    assert!(stale_inline.change_set.dirty_blocks.is_empty());
    assert_eq!(
        doc.find_block(child_id)
            .unwrap()
            .kind()
            .inline_content()
            .unwrap()
            .object_by_id(badge_id)
            .unwrap()
            .object
            .read_data::<StatusSpec>()
            .unwrap()
            .label,
        "Done"
    );

    // Undo restores both inline and nested block payloads cleanly.
    history.undo(&mut doc).unwrap();
    history.undo(&mut doc).unwrap();
    assert_eq!(
        doc.find_block(inner_card_id)
            .unwrap()
            .read_data::<CardSpec>()
            .unwrap()
            .title,
        "Inner v1"
    );
    assert_eq!(
        doc.find_block(child_id)
            .unwrap()
            .kind()
            .inline_content()
            .unwrap()
            .object_by_id(badge_id)
            .unwrap()
            .object
            .read_data::<StatusSpec>()
            .unwrap()
            .label,
        "Draft"
    );
}

#[test]
fn versioned_clipboard_preserves_custom_grid_open_edges_and_rejects_malformed() {
    #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    struct SheetMeta {
        sheet_name: String,
    }
    struct SheetGridSpec;
    impl BlockSpec for SheetGridSpec {
        const KIND: &'static str = "acme.sheet";
        type Shape = block_shape::Grid;
        type Data = SheetMeta;
    }

    let mut doc = Document::new();
    let before_id = doc.add_paragraph(InlineContent::plain("alpha beta"), BlockStyle::default());
    let cell_id = doc.alloc_block_id();
    let cell_para_id = doc.alloc_block_id();
    let table = TableBlock {
        columns: vec![ColumnSpec::Auto],
        column_kinds: Default::default(),
        rows: vec![TableRow {
            is_header: false,
            cells: vec![TableCell::simple(
                cell_id,
                vec![BlockNode::new(
                    cell_para_id,
                    BlockKind::paragraph(InlineContent::plain("42")),
                    BlockStyle::default(),
                )],
            )],
        }],
        border_style: TableBorderStyle::default(),
    };
    doc.add_grid_block::<SheetGridSpec>(
        SheetMeta {
            sheet_name: "Q4".into(),
        },
        table,
    );
    let after_id = doc.add_paragraph(InlineContent::plain("gamma delta"), BlockStyle::default());

    let selection = DocumentSelection::Text {
        anchor: doc.doc_pos_for_block(before_id, 6).unwrap(),
        focus: doc.doc_pos_for_block(after_id, 5).unwrap(),
        affinity: Affinity::Downstream,
        goal_x: None,
        stored_marks: None,
    };
    let fragment = doc.extract_selection_fragment(&selection).unwrap();
    assert!(fragment.start_open);
    assert!(fragment.end_open);
    assert!(matches!(
        &fragment.blocks[1],
        ClipboardBlock::CustomGrid { kind, .. } if kind.as_ref() == "acme.sheet"
    ));

    let encoded = fragment.to_versioned_json().unwrap();
    let decoded = ClipboardFragment::from_versioned_json(&encoded).unwrap();
    assert_eq!(decoded, fragment);

    // Destination materialization allocates fresh IDs and preserves custom grid data.
    let mut destination = Document::new();
    let nodes = decoded.to_block_nodes(&mut destination);
    assert_eq!(
        nodes[1].read_data::<SheetGridSpec>().unwrap().sheet_name,
        "Q4"
    );

    // Unsupported version and broken UTF-8 span boundaries are rejected.
    let bad_version = encoded.replace("\"version\":1", "\"version\":99");
    assert!(matches!(
        ClipboardFragment::from_versioned_json(&bad_version),
        Err(ClipboardFragmentError::UnsupportedVersion {
            found: 99,
            expected: 1
        })
    ));
    let valid_unicode = ClipboardFragment::from_blocks(vec![ClipboardBlock::Paragraph {
        content: InlineContent::plain("é"),
        align: TextAlign::Left,
    }])
    .to_versioned_json()
    .unwrap();
    let bad_utf8 = valid_unicode.replace("\"end\":2", "\"end\":1");
    assert!(matches!(
        ClipboardFragment::from_versioned_json(&bad_utf8),
        Err(ClipboardFragmentError::Malformed(_))
    ));
}

#[test]
fn extension_command_wire_rejection_checked_decorations_and_ambiguous_codecs() {
    // Built-in commands round-trip; extension commands reject serialization; legacy Custom rejects deserialization.
    let builtin = RichCommand::InsertText("hi".into());
    let builtin_json = serde_json::to_string(&builtin).unwrap();
    assert_eq!(
        serde_json::from_str::<RichCommand>(&builtin_json).unwrap(),
        builtin
    );

    #[derive(Debug)]
    struct LocalCmd(#[allow(dead_code)] u32);
    impl ExtensionCommand for LocalCmd {
        const ID: &'static str = "acme.local";
        type Effect = ReadOnly;
    }
    assert!(serde_json::to_string(&RichCommand::extension(LocalCmd(7))).is_err());
    let legacy_custom = r#"{"Custom":{"id":"acme.old","payload":null,"mutates_document":true}}"#;
    assert!(serde_json::from_str::<RichCommand>(legacy_custom).is_err());

    // DecorationWriter rejects invalid UTF-8 boundaries, reversed ranges, and out-of-bounds offsets.
    let block = BlockNode::new(
        BlockId(1),
        BlockKind::paragraph(InlineContent::plain("aé")),
        BlockStyle::default(),
    );
    let mut writer = DecorationWriter::new(&block);
    assert_eq!(
        writer.push_inline(
            BlockByteRange::new(BlockByteOffset(0), BlockByteOffset(2)),
            InlineDecorationStyle::new(),
        ),
        Err(DecorationError::InvalidUtf8Boundary { offset: 2 })
    );
    assert_eq!(
        writer.push_inline(
            BlockByteRange::new(BlockByteOffset(3), BlockByteOffset(1)),
            InlineDecorationStyle::new(),
        ),
        Err(DecorationError::InvalidOrder { start: 3, end: 1 })
    );
    assert_eq!(
        writer.push_ghost_text(BlockByteOffset(99), Affinity::Downstream, "x", None),
        Err(DecorationError::OutOfBounds { offset: 99, len: 3 })
    );
    writer.set_empty_placeholder("not for non-empty text");
    assert!(writer.finish().block.is_none());
    let empty = BlockNode::new(
        BlockId(2),
        BlockKind::paragraph(InlineContent::empty()),
        BlockStyle::default(),
    );
    let mut writer = DecorationWriter::new(&empty);
    writer.set_empty_placeholder("Write here");
    writer.set_block_outline(RgbaColor::LINK);
    let mut decorations = writer.finish();
    let mut writer = DecorationWriter::new(&empty);
    writer.set_block_highlight(RgbaColor::INLINE_CODE_BG);
    decorations.extend(writer.finish());
    let chrome = decorations.block.expect("empty block chrome");
    assert_eq!(chrome.empty_placeholder.as_deref(), Some("Write here"));
    assert_eq!(chrome.outline, Some(RgbaColor::LINK));
    assert_eq!(chrome.highlight, Some(RgbaColor::INLINE_CODE_BG));
    let mut writer = DecorationWriter::new(&block);
    writer
        .push_inline(
            BlockByteRange::new(BlockByteOffset(1), BlockByteOffset(3)),
            InlineDecorationStyle::new().with_priority(5),
        )
        .unwrap();
    let decorations = writer.finish();
    assert_eq!(decorations.inline.len(), 1);
    assert_eq!(decorations.inline[0].range(), 1..3);

    // CodecRegistry rejects duplicate IDs and reports ambiguous MIME/suffix lookups.
    struct AlternateHtmlFormat;
    struct AlternateHtmlCodec;
    impl DocumentCodec for AlternateHtmlCodec {
        type Format = AlternateHtmlFormat;
        fn format_id(&self) -> &str {
            "alternate-html"
        }
        fn mime_types(&self) -> &[&str] {
            &["text/html"]
        }
        fn file_extensions(&self) -> &[&str] {
            &["html"]
        }
        fn encode(&self, _doc: &Document) -> Result<EncodedDocument<Self::Format>, CodecError> {
            Ok(EncodedDocument::from_raw(""))
        }
        fn decode(&self, _input: &EncodedDocument<Self::Format>) -> Result<Document, CodecError> {
            Ok(Document::new())
        }
    }
    let mut registry = CodecRegistry::with_builtin_codecs();
    assert!(matches!(
        registry.register(HtmlCodec::default()),
        Err(CodecError::DuplicateFormatId { .. })
    ));
    registry.register(AlternateHtmlCodec).unwrap();
    assert!(matches!(
        registry.get_by_mime(&MimeType::new("text/html")),
        Err(CodecError::AmbiguousMimeType { candidates, .. }) if candidates.len() == 2
    ));
    assert!(matches!(
        registry.get_by_extension(&FileExtension::new(".html")),
        Err(CodecError::AmbiguousFileExtension { candidates, .. }) if candidates.len() == 2
    ));
}
