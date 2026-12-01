use super::*;

#[test]
fn source_preserving_transactions_round_trip_exact_bytes() {
    let original = "\u{feff}# T  \r\nname = \"é\"\nlast\rno final newline";
    let mut source = SourceBuffer::new(original.into());
    assert_eq!(source.text().as_bytes(), original.as_bytes());
    assert_eq!(source.line_break_at(0), "\r\n");
    assert_eq!(source.line_break_at(1), "\n");
    assert_eq!(source.line_break_at(2), "\r");
    let title = original.find('T').unwrap();
    let value = original.find('é').unwrap();
    let edit = source
        .apply(
            0,
            vec![
                SourceEdit {
                    range: value..value + 'é'.len_utf8(),
                    text: "next".into(),
                },
                SourceEdit {
                    range: title - 1..title,
                    text: String::new(),
                },
            ],
        )
        .unwrap()
        .unwrap();
    assert_eq!(
        source.text(),
        "\u{feff}#T  \r\nname = \"next\"\nlast\rno final newline"
    );
    assert_eq!(
        edit.changes.map_offset(value, SourceBias::Before),
        Some(value - 1)
    );
    assert_eq!(
        edit.changes.map_offset(value, SourceBias::After),
        Some(value + 3)
    );
    assert_eq!(edit.changes.map_offset(value + 1, SourceBias::After), None);
    assert!(matches!(
        source.apply(0, Vec::new()),
        Err(SourceEditError::StaleRevision { .. })
    ));
    source.apply(1, edit.inverse).unwrap().unwrap();
    assert_eq!(source.text().as_bytes(), original.as_bytes());
    assert!(matches!(
        source.apply(
            2,
            vec![SourceEdit {
                range: value + 1..value + 2,
                text: "x".into()
            }]
        ),
        Err(SourceEditError::InvalidRange(_))
    ));
    assert_eq!(source.text().as_bytes(), original.as_bytes());
}
