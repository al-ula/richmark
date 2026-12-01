use crate::table_size_picker::{
    TableSizePickerConfig, TableSizePickerState, TableSizeSpec, parse_table_dimensions,
};

#[test]
fn state_clamps_dimensions_within_configured_bounds() {
    let config = TableSizePickerConfig::new()
        .with_grid_size(4, 5)
        .with_max_size(6, 7);
    let mut state = TableSizePickerState::with_selection(config, TableSizeSpec::new(0, 99, true));

    assert_eq!(state.selection(), TableSizeSpec::new(1, 7, true));

    assert!(!state.adjust_rows(-1));
    assert_eq!(state.selection().rows, 1);

    assert!(state.adjust_rows(10));
    assert_eq!(state.selection().rows, 6);

    assert!(!state.adjust_columns(1));
    assert_eq!(state.selection().columns, 7);

    assert!(state.adjust_columns(-3));
    assert_eq!(state.selection().columns, 4);

    state.toggle_header();
    assert!(!state.selection().with_header);
}

#[test]
fn parse_table_dimensions_accepts_shorthand_and_rejects_invalid_input() {
    assert_eq!(parse_table_dimensions("4x5"), Some((4, 5)));
    assert_eq!(parse_table_dimensions("3×6"), Some((3, 6)));
    assert_eq!(parse_table_dimensions("table4x5"), Some((4, 5)));
    assert_eq!(parse_table_dimensions("table-2x8"), Some((2, 8)));
    assert_eq!(parse_table_dimensions("grid:3*4"), Some((3, 4)));

    assert_eq!(parse_table_dimensions("table"), None);
    assert_eq!(parse_table_dimensions("0x4"), None);
    assert_eq!(parse_table_dimensions("4x0"), None);
    assert_eq!(parse_table_dimensions("4x"), None);
    assert_eq!(parse_table_dimensions("x5"), None);
    assert_eq!(parse_table_dimensions("4x5x6"), None);
}
