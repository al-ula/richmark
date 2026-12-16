use gpui_rich::model::anchors::*;
use gpui_rich::model::block::*;
use gpui_rich::model::clipboard::*;
use gpui_rich::model::codec::*;
use gpui_rich::model::command::*;
use gpui_rich::model::components::*;
use gpui_rich::model::decoration::*;
use gpui_rich::model::edit::*;
use gpui_rich::model::inline::*;
use gpui_rich::model::navigation::*;
use gpui_rich::model::payload::*;
use gpui_rich::model::selection::*;
use gpui_rich::model::style::*;
use gpui_rich::model::sync::*;
use gpui_rich::model::transaction::*;

#[test]
fn inline_utf8_utf16_and_object_sentinels() {
    let mut content = InlineContent::empty();
    content.push_text("Hi ", InlineStyle::default());
    content.push_object(
        InlineObject::SmartChip {
            kind: ChipKind::Person,
            label: "@Alex".into(),
            accent: None,
        },
        InlineStyle::default(),
    );
    content.push_text(" 🚀!", InlineStyle::bold());

    assert!(!content.is_ascii);
    // "Hi " (3) + U+FFFC (1) + " " (1) + rocket (2 UTF-16 units) + "!" (1) = 8
    assert_eq!(content.utf16_len, 8);
    assert!(content.object_at(3).is_some());

    let rocket_byte = content.text.find('🚀').unwrap();
    let rocket_u16 = content.utf8_to_utf16(rocket_byte);
    assert_eq!(rocket_u16, 5);
    assert_eq!(content.utf16_to_utf8(rocket_u16), rocket_byte);
    assert_eq!(content.utf16_to_utf8(rocket_u16 + 2), content.len() - 1);
}

#[test]
fn transaction_undo_redo_roundtrip() {
    let mut doc = Document::new();
    let mut inline = InlineContent::plain("Hello world");
    inline.push_object(
        InlineObject::FootnoteRef { index: 1 },
        InlineStyle::default(),
    );
    let p_id = doc.add_paragraph(inline, BlockStyle::default());
    let original = doc.clone();

    let mut history = History::default();

    let applied1 = doc.apply(Transaction::new(vec![
        Step::ApplyInlineStyle {
            block_id: p_id,
            range: 0..5,
            style: InlineStyle::bold(),
        },
        Step::InsertText {
            block_id: p_id,
            offset: 5,
            text: " GPUI".into(),
            style: Some(InlineStyle::italic()),
        },
    ]));
    history.push_inverse(applied1.inverse);

    let applied2 = doc.apply(Transaction::new(vec![Step::DeleteRange {
        block_id: p_id,
        range: 6..11,
    }]));
    history.push_inverse(applied2.inverse);

    let text = &doc
        .find_block(p_id)
        .unwrap()
        .kind()
        .inline_content()
        .unwrap()
        .text;
    assert!(text.starts_with("Hello world"));

    // Undo both transactions and verify full round-trip equality (excluding block version counter).
    history.undo(&mut doc).unwrap();
    history.undo(&mut doc).unwrap();

    let orig_inline = original
        .find_block(p_id)
        .unwrap()
        .kind()
        .inline_content()
        .unwrap();
    let cur_inline = doc
        .find_block(p_id)
        .unwrap()
        .kind()
        .inline_content()
        .unwrap();
    assert_eq!(orig_inline, cur_inline);

    // Redo restores the edits cleanly.
    history.redo(&mut doc).unwrap();
    history.redo(&mut doc).unwrap();
    let cur_spans = &doc
        .find_block(p_id)
        .unwrap()
        .kind()
        .inline_content()
        .unwrap()
        .spans;
    assert_eq!(cur_spans[0].range, 0..5);
    assert_eq!(cur_spans[0].style.weight, Some(FontWeight::BOLD));
}

#[test]
fn document_json_serialization_roundtrip() {
    let mut doc = Document::new();
    doc.add_heading(1, InlineContent::plain("Architecture"));
    doc.add_paragraph(
        InlineContent::plain("Non-paginated flow."),
        BlockStyle::default(),
    );

    let json = doc.to_json_pretty().unwrap();
    let parsed = Document::from_json(&json).unwrap();
    assert_eq!(doc, parsed);
    assert!(parsed.blocks()[0].kind().data().is_typed());
}

#[test]
fn document_block_index_stays_consistent_across_edits_undo_and_json() {
    let mut doc = Document::new();
    let heading_id = doc.add_heading(1, InlineContent::plain("Title"));
    let quote_para_id = doc.alloc_block_id();
    let quote_id = doc.add_blockquote(vec![BlockNode::new(
        quote_para_id,
        BlockKind::paragraph(InlineContent::plain("Quoted")),
        BlockStyle::default(),
    )]);
    let cell_para_id = doc.alloc_block_id();
    let cell_id = doc.alloc_block_id();
    let table_block_id = doc.alloc_block_id();
    let table_id = doc.push_block(BlockNode::new(
        table_block_id,
        BlockKind::table(TableBlock {
            columns: vec![ColumnSpec::Auto],
            column_kinds: Default::default(),
            rows: vec![TableRow {
                is_header: false,
                cells: vec![TableCell::simple(
                    cell_id,
                    vec![BlockNode::new(
                        cell_para_id,
                        BlockKind::paragraph(InlineContent::plain("Cell")),
                        BlockStyle::default(),
                    )],
                )],
            }],
            border_style: TableBorderStyle::default(),
        }),
        BlockStyle::default(),
    ));

    // Populate the lazy BlockIndex before mutating.
    assert_eq!(doc.top_level_index(heading_id), Some(0));
    assert_eq!(doc.top_level_index(quote_id), Some(1));
    assert_eq!(doc.top_level_index(table_id), Some(2));
    assert!(doc.find_block(quote_para_id).is_some());
    assert!(doc.find_block(cell_para_id).is_some());

    let mut history = History::default();
    let inserted_id = doc.alloc_block_id();
    let applied = doc.apply(Transaction::new(vec![
        Step::InsertBlock {
            index: 1,
            block: BlockNode::new(
                inserted_id,
                BlockKind::paragraph(InlineContent::plain("Inserted")),
                BlockStyle::default(),
            ),
        },
        Step::InsertText {
            block_id: cell_para_id,
            offset: 4,
            text: "!".into(),
            style: None,
        },
    ]));
    history.push_inverse(applied.inverse);

    assert_eq!(doc.top_level_index(inserted_id), Some(1));
    assert_eq!(doc.top_level_index(quote_id), Some(2));
    assert_eq!(doc.top_level_index(table_id), Some(3));
    assert_eq!(
        doc.find_block(cell_para_id)
            .and_then(|b| b.kind().inline_content())
            .map(|c| c.text.as_str()),
        Some("Cell!")
    );

    history.undo(&mut doc).unwrap();
    assert!(doc.find_block(inserted_id).is_none());
    assert_eq!(doc.top_level_index(quote_id), Some(1));
    assert_eq!(doc.top_level_index(table_id), Some(2));

    let json = doc.to_json_pretty().unwrap();
    let reparsed = Document::from_json(&json).unwrap();
    assert!(reparsed.find_block(quote_para_id).is_some());
    assert!(reparsed.find_block(cell_para_id).is_some());
    assert_eq!(reparsed.top_level_index(table_id), Some(2));
}

#[test]
fn document_layout_and_heading_defaults_are_reversible_metadata() {
    let mut doc = Document::new();
    let heading_id = doc.add_heading(1, InlineContent::plain("Section"));
    let original_config = doc.config.clone();
    let mut updated_config = original_config.clone();
    updated_config.set_active_margins_pt(Edges::all(18.0));

    let applied = doc.apply(Transaction::new(vec![Step::SetDocumentLayout(Box::new(
        updated_config.clone(),
    ))]));
    assert!(applied.change_set.layout_changed);
    assert!(applied.change_set.document_changed());
    assert!(!applied.change_set.structure_changed);
    assert_eq!(doc.config, updated_config);
    let saved = Document::from_json(&doc.to_json_pretty().unwrap()).unwrap();
    assert_eq!(saved.config, updated_config);
    let undo = doc.apply(applied.inverse);
    assert_eq!(doc.config, original_config);

    let applied = doc.apply(Transaction::new(vec![Step::SetHeadingCollapseDefault {
        block_id: heading_id,
        collapsed: true,
    }]));
    assert!(applied.change_set.document_changed());
    assert!(!applied.change_set.structure_changed);
    assert!(
        doc.find_block(heading_id)
            .unwrap()
            .kind()
            .heading_data()
            .unwrap()
            .collapsed
    );
    doc.apply(applied.inverse);
    assert!(
        !doc.find_block(heading_id)
            .unwrap()
            .kind()
            .heading_data()
            .unwrap()
            .collapsed
    );
    assert!(undo.change_set.document_changed());
}
#[test]
fn interaction_policy_gates_user_commands_while_allowing_programmatic() {
    let heading_id = BlockId(1);
    let insert = RichCommand::InsertText("hello".into());
    let select_all = RichCommand::SelectAll;
    let open_link = RichCommand::OpenLink("doc://spec".into());
    let toggle_heading = RichCommand::ToggleHeadingCollapsed(heading_id);

    let viewer = InteractionPolicy::viewer();
    assert!(!viewer.should_show_caret());
    assert_eq!(
        viewer.check_command(&insert, CommandSource::User),
        Some(CommandOutcome::RejectedReadOnly)
    );
    assert_eq!(viewer.check_command(&select_all, CommandSource::User), None);
    assert_eq!(viewer.check_command(&open_link, CommandSource::User), None);
    assert_eq!(
        viewer.check_command(&toggle_heading, CommandSource::User),
        None
    );

    let preview = InteractionPolicy::static_preview();
    assert_eq!(
        preview.check_command(&insert, CommandSource::User),
        Some(CommandOutcome::RejectedReadOnly)
    );
    assert_eq!(
        preview.check_command(&select_all, CommandSource::User),
        Some(CommandOutcome::RejectedByPolicy)
    );
    assert_eq!(
        preview.check_command(&open_link, CommandSource::User),
        Some(CommandOutcome::RejectedByPolicy)
    );
    assert_eq!(
        preview.check_command(&toggle_heading, CommandSource::User),
        Some(CommandOutcome::RejectedByPolicy)
    );
    assert_eq!(
        preview.check_command(&RichCommand::ClearSelection, CommandSource::User),
        None
    );

    // Programmatic commands bypass user interaction policy gates.
    for command in [&insert, &select_all, &open_link, &toggle_heading] {
        assert_eq!(
            preview.check_command(command, CommandSource::Programmatic),
            None
        );
    }

    let editable = InteractionPolicy::editable();
    assert!(editable.should_show_caret());
    assert_eq!(editable.check_command(&insert, CommandSource::User), None);
}

#[test]
fn interaction_policy_masks_children_without_overwriting_siblings_or_child_choices() {
    let mut policy = InteractionPolicy::editable();
    policy.editing.formatting.rich_styles = false;
    policy.editing.tables.column_resize = false;
    policy.reading.links = false;

    let bold = RichCommand::ToggleMark(MarkKind::Bold);
    let underline = RichCommand::ToggleMark(MarkKind::Underline);
    let resize_columns = RichCommand::SetTableColumns {
        table_id: BlockId(1),
        columns: vec![ColumnSpec::Auto],
    };
    let add_row = RichCommand::InsertTableRow { after: true };
    let copy_code = RichCommand::CopyCodeBlock(BlockId(2));
    let open_link = RichCommand::OpenLink("doc://spec".into());
    let insert = RichCommand::InsertText("hello".into());
    let rejected = Some(CommandOutcome::RejectedByPolicy);

    policy.editing.formatting.enabled = false;
    policy.editing.tables.enabled = false;
    policy.reading.enabled = false;
    for command in [&bold, &add_row, &copy_code] {
        assert_eq!(policy.check_command(command, CommandSource::User), rejected);
        assert_eq!(
            policy.check_command(command, CommandSource::Programmatic),
            None
        );
    }
    assert_eq!(policy.check_command(&insert, CommandSource::User), None);

    policy.editing.formatting.enabled = true;
    policy.editing.tables.enabled = true;
    policy.reading.enabled = true;
    for command in [&bold, &add_row, &copy_code] {
        assert_eq!(policy.check_command(command, CommandSource::User), None);
    }
    for command in [&underline, &resize_columns, &open_link] {
        assert_eq!(policy.check_command(command, CommandSource::User), rejected);
    }

    policy.editing.enabled = false;
    assert_eq!(
        policy.check_command(&bold, CommandSource::User),
        Some(CommandOutcome::RejectedReadOnly)
    );
    assert_eq!(policy.check_command(&copy_code, CommandSource::User), None);
}

#[test]
fn container_aware_split_merge_and_coalesced_history() {
    let mut doc = Document::new();
    let quote_child_id = doc.alloc_block_id();
    let quote_child = BlockNode::new(
        quote_child_id,
        BlockKind::paragraph(InlineContent::plain("Alpha Beta")),
        BlockStyle::default(),
    );
    let quote_id = doc.add_blockquote(vec![quote_child]);
    let initial_quote_version = doc.find_block(quote_id).unwrap().version();

    let mut history = History::default();
    let split_pos = doc.doc_pos_for_block(quote_child_id, 6).unwrap();
    let split_tx = doc
        .build_split_block_transaction(
            &split_pos,
            Some(DocumentSelection::caret(
                split_pos.clone(),
                Affinity::Downstream,
            )),
        )
        .unwrap();
    let applied_split = doc.apply(split_tx);
    history.push_inverse(applied_split.inverse);

    // Parent blockquote version must bump so LayoutCache invalidates container layout.
    assert!(doc.find_block(quote_id).unwrap().version() > initial_quote_version);
    assert!(applied_split.change_set.dirty_blocks.contains(&quote_id));

    let children = doc
        .container_blocks(ContainerTarget::Container(quote_id))
        .unwrap();
    assert_eq!(children.len(), 2);
    assert_eq!(children[0].kind().inline_content().unwrap().text, "Alpha ");
    assert_eq!(children[1].kind().inline_content().unwrap().text, "Beta");
    let second_child_id = children[1].id();

    // Merge second child back into first child inside the same blockquote.
    let merge_pos = doc.doc_pos_for_block(second_child_id, 0).unwrap();
    let merge_tx = doc
        .build_merge_with_previous_transaction(
            &merge_pos,
            Some(DocumentSelection::caret(
                merge_pos.clone(),
                Affinity::Downstream,
            )),
        )
        .unwrap();
    let applied_merge = doc.apply(merge_tx);
    history.push_inverse(applied_merge.inverse);
    assert_eq!(
        doc.container_blocks(ContainerTarget::Container(quote_id))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        doc.find_block(quote_child_id)
            .unwrap()
            .kind()
            .inline_content()
            .unwrap()
            .text,
        "Alpha Beta"
    );

    // Undo merge then undo split restores single original paragraph.
    history.undo(&mut doc).unwrap();
    assert_eq!(
        doc.container_blocks(ContainerTarget::Container(quote_id))
            .unwrap()
            .len(),
        2
    );
    history.undo(&mut doc).unwrap();
    assert_eq!(
        doc.container_blocks(ContainerTarget::Container(quote_id))
            .unwrap()
            .len(),
        1
    );

    // Verify typing coalescing within window groups sequential insertions into one undo entry.
    let base_time = std::time::Instant::now();
    let mut typing_history = History::default();
    for (index, character) in ['!', '?', '.'].into_iter().enumerate() {
        let offset = 10 + index;
        let before_pos = doc.doc_pos_for_block(quote_child_id, offset).unwrap();
        let after_pos = doc.doc_pos_for_block(quote_child_id, offset + 1).unwrap();
        let tx = Transaction::new(vec![Step::InsertText {
            block_id: quote_child_id,
            offset,
            text: character.to_string(),
            style: None,
        }])
        .with_selections(
            Some(DocumentSelection::caret(before_pos, Affinity::Downstream)),
            Some(DocumentSelection::caret(after_pos, Affinity::Downstream)),
        );
        let applied = doc.apply(tx);
        typing_history.push_inverse_grouped_at(
            applied.inverse,
            HistoryMergeGroup::Typing {
                block_id: quote_child_id,
            },
            base_time + std::time::Duration::from_millis((index as u64) * 80),
        );
    }
    assert_eq!(typing_history.undo_len(), 1);
    assert_eq!(
        doc.find_block(quote_child_id)
            .unwrap()
            .kind()
            .inline_content()
            .unwrap()
            .text,
        "Alpha Beta!?."
    );
    typing_history.undo(&mut doc).unwrap();
    assert_eq!(
        doc.find_block(quote_child_id)
            .unwrap()
            .kind()
            .inline_content()
            .unwrap()
            .text,
        "Alpha Beta"
    );
    typing_history.redo(&mut doc).unwrap();
    assert_eq!(
        doc.find_block(quote_child_id)
            .unwrap()
            .kind()
            .inline_content()
            .unwrap()
            .text,
        "Alpha Beta!?."
    );
}

#[path = "model_invariants/formatting_and_tables.rs"]
mod formatting_and_tables;

#[path = "model_invariants/codecs_and_extensions.rs"]
mod codecs_and_extensions;

#[path = "model_invariants/typed_payloads.rs"]
mod typed_payloads;

#[path = "model_invariants/structural_commands.rs"]
mod structural_commands;

#[path = "model_invariants/equations_navigation_and_history.rs"]
mod equations_navigation_and_history;

#[path = "model_invariants/table_grid.rs"]
mod table_grid;
