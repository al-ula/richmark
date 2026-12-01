use super::*;

#[test]
fn crdt_sync_bridge_converges_out_of_order_edits() {
    let mut base = Document::new();
    let p1 = base.add_paragraph(InlineContent::plain("Shared"), BlockStyle::default());

    let mut doc_a = base.clone();
    let mut doc_b = base;
    let mut bridge_a = CrdtSyncBridge::new(ReplicaId(1), &doc_a);
    let mut bridge_b = CrdtSyncBridge::new(ReplicaId(2), &doc_b);

    // Replica A edits p1 and appends block 100.
    let new_a = BlockNode::new(
        BlockId(100),
        BlockKind::paragraph(InlineContent::plain("From A")),
        BlockStyle::default(),
    );
    let applied_a = doc_a.apply(Transaction::new(vec![
        Step::InsertText {
            block_id: p1,
            offset: 6,
            text: " A".into(),
            style: None,
        },
        Step::InsertBlock {
            index: 1,
            block: new_a,
        },
    ]));
    bridge_a.after_transaction(&applied_a.change_set, &doc_a, None);
    let deltas_from_a = bridge_a.drain_outbox();

    // Replica B concurrently edits p1 and appends block 200.
    let new_b = BlockNode::new(
        BlockId(200),
        BlockKind::paragraph(InlineContent::plain("From B")),
        BlockStyle::default(),
    );
    let applied_b = doc_b.apply(Transaction::new(vec![
        Step::InsertText {
            block_id: p1,
            offset: 6,
            text: " B".into(),
            style: None,
        },
        Step::InsertBlock {
            index: 1,
            block: new_b,
        },
    ]));
    bridge_b.after_transaction(&applied_b.change_set, &doc_b, None);
    let deltas_from_b = bridge_b.drain_outbox();

    // Exchange deltas in opposite orders; both replicas must converge identically.
    for delta in &deltas_from_b {
        let serialized = delta.to_json().unwrap();
        let parsed = SyncDelta::from_json(&serialized).unwrap();
        if let Some(tx) = bridge_a.apply_remote_delta(&parsed, &doc_a) {
            bridge_a.set_applying_remote(true);
            let applied = doc_a.apply(tx);
            bridge_a.after_transaction(&applied.change_set, &doc_a, None);
            bridge_a.set_applying_remote(false);
        }
    }
    for delta in &deltas_from_a {
        if let Some(tx) = bridge_b.apply_remote_delta(delta, &doc_b) {
            bridge_b.set_applying_remote(true);
            let applied = doc_b.apply(tx);
            bridge_b.after_transaction(&applied.change_set, &doc_b, None);
            bridge_b.set_applying_remote(false);
        }
    }

    // Neither replica re-broadcasts remote changes (echo suppression).
    assert!(bridge_a.drain_outbox().is_empty());
    assert!(bridge_b.drain_outbox().is_empty());

    let texts_a: Vec<&str> = doc_a
        .blocks()
        .iter()
        .filter_map(|block| block.kind().inline_content().map(|c| c.text.as_str()))
        .collect();
    let texts_b: Vec<&str> = doc_b
        .blocks()
        .iter()
        .filter_map(|block| block.kind().inline_content().map(|c| c.text.as_str()))
        .collect();
    assert_eq!(texts_a, texts_b);
    assert_eq!(texts_a.len(), 3);
}

#[test]
fn custom_payload_typed_raw_roundtrip_and_custom_container_editing() {
    #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    struct CalloutMeta {
        title: String,
        tone: String,
    }
    struct CalloutSpec;
    impl BlockSpec for CalloutSpec {
        const KIND: &'static str = "callout";
        type Shape = block_shape::Container;
        type Data = CalloutMeta;
    }

    let meta = CalloutMeta {
        title: "Note".into(),
        tone: "info".into(),
    };
    let mut doc = Document::new();
    let child_id = doc.alloc_block_id();
    let child = BlockNode::new(
        child_id,
        BlockKind::paragraph(InlineContent::plain("First Second")),
        BlockStyle::default(),
    );
    let container_id = doc.add_container_block::<CalloutSpec>(meta.clone(), vec![child]);
    assert_eq!(
        doc.find_block(container_id)
            .unwrap()
            .kind()
            .data()
            .downcast_ref::<CalloutMeta>(),
        Some(&meta)
    );

    // JSON round-trip turns Typed payload into Raw while preserving Document equality and lazy decoding.
    let json = doc.to_json_pretty().unwrap();
    let parsed = Document::from_json(&json).unwrap();
    assert_eq!(doc, parsed);
    let raw_payload = parsed.find_block(container_id).unwrap().kind().data();
    assert!(!raw_payload.is_typed());
    assert_eq!(
        parsed
            .find_block(container_id)
            .unwrap()
            .read_data::<CalloutSpec>()
            .unwrap()
            .as_ref(),
        &meta
    );

    // Splitting a paragraph inside a custom Container updates container children and bumps ancestor version.
    let before_version = doc.find_block(container_id).unwrap().version();
    let split_pos = doc.doc_pos_for_block(child_id, 6).unwrap();
    let split_tx = doc.build_split_block_transaction(&split_pos, None).unwrap();
    let applied = doc.apply(split_tx);
    assert!(doc.find_block(container_id).unwrap().version() > before_version);
    assert!(applied.change_set.dirty_blocks.contains(&container_id));
    let children = doc
        .container_blocks(ContainerTarget::Container(container_id))
        .unwrap();
    assert_eq!(children.len(), 2);
    assert_eq!(children[0].kind().inline_content().unwrap().text, "First ");
    assert_eq!(children[1].kind().inline_content().unwrap().text, "Second");
}

#[test]
fn custom_node_json_fidelity_error_classification_and_fallible_serialization() {
    #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    struct CalloutData {
        title: String,
    }
    struct CalloutSpec;
    impl BlockSpec for CalloutSpec {
        const KIND: &'static str = "callout";
        type Shape = block_shape::Container;
        type Data = CalloutData;
    }
    struct CalloutLeafSpec;
    impl BlockSpec for CalloutLeafSpec {
        const KIND: &'static str = "callout";
        type Shape = block_shape::Leaf;
        type Data = CalloutData;
    }

    // Unknown custom kind + unknown JSON fields + image ID string round-trip faithfully.
    let mut original = Document::new();
    let mut inline = InlineContent::empty();
    inline.push_object(
        InlineObject::Image {
            asset_id: ImageAssetId::new("asset://hero/1").unwrap(),
            alt: "Hero".into(),
            width_pt: 80.0,
            height_pt: 40.0,
            valign: InlineVAlign::Baseline,
        },
        InlineStyle::default(),
    );
    original.add_paragraph(inline, BlockStyle::default());
    let unknown_id = original.alloc_block_id();
    original.push_block(BlockNode::new(
        unknown_id,
        BlockKind::Leaf {
            kind: std::sync::Arc::from("vendor.unknown_widget"),
            data: CustomPayload::from_json(serde_json::json!({ "extra": [1, 2, 3] })),
        },
        BlockStyle::default(),
    ));
    let json = original.to_json_pretty().unwrap();
    assert!(json.contains("\"asset_id\": \"asset://hero/1\""));
    let reparsed = Document::from_json(&json).unwrap();
    assert_eq!(reparsed, original);
    assert_eq!(
        reparsed
            .find_block(unknown_id)
            .unwrap()
            .kind()
            .data()
            .to_json()
            .unwrap(),
        serde_json::json!({ "extra": [1, 2, 3] })
    );

    // Distinguish wrong kind, wrong shape, and malformed payload on checked reads.
    let corrupt_callout = BlockNode::new(
        BlockId(99),
        BlockKind::Container {
            kind: std::sync::Arc::from("callout"),
            data: CustomPayload::from_json(serde_json::json!({ "title": 123 })),
            children: Vec::new(),
            editable_slots: None,
        },
        BlockStyle::default(),
    );
    assert!(matches!(
        corrupt_callout.read_data::<CalloutSpec>(),
        Err(NodeDataError::InvalidData {
            kind: "callout",
            ..
        })
    ));
    assert!(matches!(
        corrupt_callout.read_data::<CalloutLeafSpec>(),
        Err(NodeDataError::ShapeMismatch {
            kind: "callout",
            expected: BlockShapeKind::Leaf,
            actual: BlockShapeKind::Container,
        })
    ));
    assert!(matches!(
        reparsed
            .find_block(unknown_id)
            .unwrap()
            .read_data::<CalloutSpec>(),
        Err(NodeDataError::KindMismatch {
            expected: "callout",
            ..
        })
    ));

    // Typed payload serialization failure propagates an error instead of writing null.
    #[derive(Clone, Debug, PartialEq)]
    struct FailingPayload;
    impl serde::Serialize for FailingPayload {
        fn serialize<S: serde::Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("cannot serialize"))
        }
    }
    impl<'de> serde::Deserialize<'de> for FailingPayload {
        fn deserialize<D: serde::Deserializer<'de>>(_deserializer: D) -> Result<Self, D::Error> {
            Ok(Self)
        }
    }
    struct FailingSpec;
    impl BlockSpec for FailingSpec {
        const KIND: &'static str = "failing";
        type Shape = block_shape::Leaf;
        type Data = FailingPayload;
    }
    let mut failing_doc = Document::new();
    failing_doc.add_leaf_block::<FailingSpec>(FailingPayload);
    assert!(failing_doc.to_json_pretty().is_err());
    assert!(matches!(
        JsonCodec.encode(&failing_doc),
        Err(CodecError::Serialize { .. })
    ));
}
