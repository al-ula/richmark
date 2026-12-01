use super::*;

#[test]
fn subdividing_cell_keeps_neighbors_and_restores_grid_on_undo() {
    let mut document = Document::new();
    document.blocks = ClipboardFragment::from_html("<table><tr><td>A</td><td>B</td></tr></table>")
        .to_block_nodes(&mut document);
    let id = document.blocks[0].id;
    let table = document.blocks[0].kind.table_block().unwrap();
    let right_id = table.rows[0].cells[1].id;
    let selection = DocumentSelection::TableCells {
        table_id: id,
        anchor_cell: (0, 0),
        focus_cell: (0, 0),
    };
    let transaction = document
        .build_grid_transaction(
            &GridCommand::Subdivide {
                target: TableTarget::Selection,
                rows: 2,
                columns: 2,
            },
            Some(&selection),
        )
        .unwrap();
    let applied = document.apply(transaction);
    let table = document.blocks[0].kind.table_block().unwrap();
    assert_eq!(
        table
            .resolve_grid()
            .2
            .iter()
            .map(Vec::len)
            .collect::<Vec<_>>(),
        [3, 3]
    );
    assert_eq!(
        (table.rows[0].cells[2].id, table.rows[0].cells[2].rowspan),
        (right_id, 2)
    );
    document.apply(applied.inverse);
    let table = document.blocks[0].kind.table_block().unwrap();
    assert_eq!((table.rows.len(), table.rows[0].cells[1].id), (1, right_id));
}
