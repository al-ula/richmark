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

#[test]
fn incremental_line_index_matches_full_scan_across_edits() {
    let mut source = SourceBuffer::new("first\r\nsecond\nthird\rfourth".into());
    let assert_matches_fresh = |buf: &SourceBuffer| {
        let fresh = SourceBuffer::new(buf.text().to_owned());
        assert_eq!(buf.lines(), fresh.lines());
        for line_index in 0..fresh.lines().len() {
            assert_eq!(
                buf.line_break_at(line_index),
                fresh.line_break_at(line_index)
            );
        }
        for offset in 0..=buf.text().len() {
            if buf.text().is_char_boundary(offset) {
                assert_eq!(buf.line_position(offset), fresh.line_position(offset));
            }
        }
    };

    // Single-line edit without newlines.
    let rev = source.revision();
    source
        .apply(
            rev,
            vec![SourceEdit {
                range: 0..5,
                text: "FIRST-EDITED".into(),
            }],
        )
        .unwrap();
    assert_matches_fresh(&source);

    // Split a CRLF by inserting text between `\r` and `\n`.
    let crlf_pos = source.text().find("\r\n").unwrap();
    let rev = source.revision();
    source
        .apply(
            rev,
            vec![SourceEdit {
                range: crlf_pos + 1..crlf_pos + 1,
                text: "mid".into(),
            }],
        )
        .unwrap();
    assert_matches_fresh(&source);

    // Re-join a `\r` and `\n` by deleting `"mid"`.
    let mid_pos = source.text().find("mid").unwrap();
    let rev = source.revision();
    source
        .apply(
            rev,
            vec![SourceEdit {
                range: mid_pos..mid_pos + 3,
                text: String::new(),
            }],
        )
        .unwrap();
    assert_matches_fresh(&source);

    // Multi-line insertion and deletion across mixed line endings.
    let rev = source.revision();
    source
        .apply(
            rev,
            vec![SourceEdit {
                range: 2..source.text().len() - 3,
                text: "a\nb\r\nc\rd".into(),
            }],
        )
        .unwrap();
    assert_matches_fresh(&source);
}
