use super::*;

#[test]
fn table_grid_properties_duplication_targeting_and_selection_invariants() {
    use std::collections::HashSet;

    let mut document = Document::new();
    let outside_para =
        document.add_paragraph(InlineContent::plain("Outside"), BlockStyle::default());
    let table_blocks = ClipboardFragment::from_html(
        "<table><tr><td>A1</td><td>B1</td></tr><tr><td>A2</td><td>B2</td></tr></table>",
    )
    .to_block_nodes(&mut document);
    let table_id = table_blocks[0].id();
    document.extend_blocks(table_blocks);

    let outside_selection = DocumentSelection::caret(
        document.doc_pos_for_block(outside_para, 3).unwrap(),
        Affinity::Downstream,
    );

    // Explicit targeting works even while selection is outside the table, without moving selection.
    let toggle_header = document
        .build_grid_transaction(
            &GridCommand::ToggleHeaderRow {
                target: TableTarget::row(table_id, 0),
            },
            Some(&outside_selection),
        )
        .unwrap();
    assert_eq!(
        toggle_header.selection_after,
        Some(outside_selection.clone())
    );
    let applied_header = document.apply(toggle_header);
    assert!(
        document
            .find_block(table_id)
            .unwrap()
            .kind()
            .table_block()
            .unwrap()
            .rows[0]
            .is_header
    );

    let tint = Some(RgbaColor::rgb(0xee, 0xf2, 0xff));
    let set_bg = document
        .build_grid_transaction(
            &GridCommand::SetCellBackground {
                target: TableTarget::column(table_id, 1),
                background: tint,
            },
            None,
        )
        .unwrap();
    let applied_bg = document.apply(set_bg);
    let set_valign = document
        .build_grid_transaction(
            &GridCommand::SetCellVAlign {
                target: TableTarget::cell(table_id, 1, 0),
                valign: CellVAlign::Bottom,
            },
            None,
        )
        .unwrap();
    let applied_valign = document.apply(set_valign);

    // Set column kind on column 0 and duplicate column 0 and row 1.
    let set_kind = document
        .build_grid_transaction(
            &GridCommand::SetColumnKind {
                table_id: Some(table_id),
                column: 0,
                kind: Some(PlaceholderKind::Date),
            },
            None,
        )
        .unwrap();
    document.apply(set_kind);

    let dup_col = document
        .build_grid_transaction(
            &GridCommand::DuplicateColumns {
                target: TableTarget::column(table_id, 0),
            },
            None,
        )
        .unwrap();
    let applied_dup_col = document.apply(dup_col);
    {
        let table = document
            .find_block(table_id)
            .unwrap()
            .kind()
            .table_block()
            .unwrap();
        assert_eq!(table.grid_col_count(), 3);
        assert_eq!(table.column_kinds.get(&0), Some(&PlaceholderKind::Date));
        assert_eq!(table.column_kinds.get(&1), Some(&PlaceholderKind::Date));
        assert_eq!(table.rows[0].cells[2].background, tint);
        assert_eq!(table.rows[1].cells[0].valign, CellVAlign::Bottom);
        assert_eq!(table.rows[1].cells[1].valign, CellVAlign::Bottom);
    }

    let dup_row = document
        .build_grid_transaction(
            &GridCommand::DuplicateRows {
                target: TableTarget::row(table_id, 1),
            },
            None,
        )
        .unwrap();
    let applied_dup_row = document.apply(dup_row);

    // Every cell and inner block in the duplicated table must have a globally unique BlockId.
    {
        let table = document
            .find_block(table_id)
            .unwrap()
            .kind()
            .table_block()
            .unwrap();
        assert_eq!(table.rows.len(), 3);
        let mut seen_ids = HashSet::new();
        for row in &table.rows {
            for cell in &row.cells {
                assert!(seen_ids.insert(cell.id), "duplicate TableCell BlockId");
                for block in &cell.blocks {
                    assert!(seen_ids.insert(block.id()), "duplicate cell inner BlockId");
                }
            }
        }
    }

    // Row and column range selection into DocumentSelection::TableCells is non-mutating.
    let select_rows = GridCommand::SelectRows {
        table_id: Some(table_id),
        start: 1,
        end: 3,
    };
    let select_cols = GridCommand::SelectColumns {
        table_id: Some(table_id),
        start: 0,
        end: 2,
    };
    assert!(!select_rows.is_document_mutation());
    assert!(!select_cols.is_document_mutation());
    assert_eq!(
        document.build_grid_selection(&select_rows, None),
        Some(DocumentSelection::TableCells {
            table_id,
            anchor_cell: (1, 0),
            focus_cell: (2, 2),
        })
    );
    assert_eq!(
        document.build_grid_selection(&select_cols, None),
        Some(DocumentSelection::TableCells {
            table_id,
            anchor_cell: (0, 0),
            focus_cell: (2, 1),
        })
    );

    // Policy gates: SelectRows and ActivateSmartChip are allowed in viewer, rejected in static_preview.
    let viewer = InteractionPolicy::viewer();
    let preview = InteractionPolicy::static_preview();
    let select_rows_cmd = RichCommand::Grid(select_rows);
    let chip_cmd = RichCommand::ActivateSmartChip {
        block_id: outside_para,
        object_id: InlineObjectId(1),
    };
    assert!(!chip_cmd.is_document_mutation());
    assert_eq!(
        viewer.check_command(&select_rows_cmd, CommandSource::User),
        None
    );
    assert_eq!(
        preview.check_command(&select_rows_cmd, CommandSource::User),
        Some(CommandOutcome::RejectedByPolicy)
    );
    assert_eq!(viewer.check_command(&chip_cmd, CommandSource::User), None);
    assert_eq!(
        preview.check_command(&chip_cmd, CommandSource::User),
        Some(CommandOutcome::RejectedByPolicy)
    );

    // Undo restores all mutations cleanly.
    document.apply(applied_dup_row.inverse);
    document.apply(applied_dup_col.inverse);
    document.apply(applied_valign.inverse);
    document.apply(applied_bg.inverse);
    document.apply(applied_header.inverse);
    let table = document
        .find_block(table_id)
        .unwrap()
        .kind()
        .table_block()
        .unwrap();
    assert_eq!((table.rows.len(), table.grid_col_count()), (2, 2));
    assert!(!table.rows[0].is_header);
    assert_eq!(table.rows[0].cells[1].background, None);
    assert_eq!(table.rows[1].cells[0].valign, CellVAlign::Top);
}
