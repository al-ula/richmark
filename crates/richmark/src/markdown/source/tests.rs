use super::formatting::plan_pipe_table;
use crate::markdown::source::MarkdownSourcePresentation;
use gpui_rich::model::{
    command::{MarkKind, RichCommand},
    decoration::DecorationWriter,
    selection::Affinity,
    source::{SourceBuffer, SourcePresentation},
};
use std::{cell::Cell, rc::Rc};

#[test]
fn pipe_table_shortcut_builds_two_body_rows() {
    let mut presentation = MarkdownSourcePresentation::default();
    for (trigger, expected) in [
        ("||", "|   |\r\n| --- |\r\n|   |\r\n|   |"),
        (
            "||||",
            "|   |   |   |\r\n| --- | --- | --- |\r\n|   |   |   |\r\n|   |   |   |",
        ),
    ] {
        let mut source = SourceBuffer::new(format!("Intro\r\n\r\n{trigger}"));
        let end = source.text().len();
        let edits = presentation
            .plan_edit(&source, end..end, &RichCommand::SplitBlock)
            .unwrap();
        source.apply(source.revision(), edits).unwrap();
        assert_eq!(source.text(), format!("Intro\r\n\r\n{expected}"));
        let projected = presentation.project_rich(&source, None);
        let table = projected
            .blocks
            .last()
            .unwrap()
            .block
            .kind()
            .table_block()
            .unwrap();
        assert_eq!(table.columns.len(), trigger.len() - 1);
        assert_eq!(table.rows.len(), 3);
        assert!(table.rows[0].is_header);
        assert!(table.rows[1..].iter().all(|row| !row.is_header));
    }
    let source = SourceBuffer::new("|".into());
    assert!(plan_pipe_table(&source, &(1..1)).is_none());
}

#[test]
fn hard_break_markers_follow_projected_offsets_without_changing_text() {
    use gpui_rich::model::{decoration::OverlayDecorationKind, source::SourceBlockMapping};

    let raw = "An equation $x^2$  \r\nthen a backslash\\\r\nsoft\r\ncontinuation\r\n\r\nnext";
    let source = SourceBuffer::new(raw.into());
    let visible = Rc::new(Cell::new(false));
    for soft_breaks in [false, true] {
        let mut presentation = MarkdownSourcePresentation::default()
            .with_visible_soft_breaks(soft_breaks)
            .with_hard_break_markers(Rc::clone(&visible));
        let projection = presentation.project_rich(&source, None);
        let paragraph = &projection.blocks[0];
        let SourceBlockMapping::Text(mapping) = &paragraph.mapping else {
            panic!("expected a projected paragraph");
        };
        let collect = || {
            let mut writer = DecorationWriter::new(&paragraph.block);
            presentation.decorate_text(&source, mapping, &paragraph.block, &mut writer);
            writer.finish()
        };
        visible.set(false);
        assert!(collect().overlays.is_empty());
        visible.set(true);
        let decorations = collect();
        let text = &paragraph.block.kind().inline_content().unwrap().text;
        let first = "An equation \u{fffc}".len();
        let second = first + "\nthen a backslash".len();
        assert_eq!(decorations.overlays.len(), 2);
        for (marker, offset) in decorations.overlays.iter().zip([first, second]) {
            assert_eq!(&text[offset..offset + 1], "\n");
            assert_eq!(marker.offset().get(), offset);
            assert_eq!(marker.affinity(), Affinity::Upstream);
            assert!(matches!(
                marker.kind(),
                OverlayDecorationKind::GhostText { text, .. } if text.trim() == "↩"
            ));
        }
        assert!(!text.contains('↩'));
        assert_eq!(source.text(), raw);
    }
}

#[test]
fn projects_multiline_paragraphs_and_fenced_code_without_mutating_source() {
    let raw = "# Title\r\n\r\n**bold\r\ntext**\r\n\r\n```rust\r\nlet x = 1;\r\n```\r\n";
    let buffer = SourceBuffer::new(raw.to_owned());
    for (visible, expected) in [(false, "bold text"), (true, "bold\ntext")] {
        let projected = MarkdownSourcePresentation::default()
            .with_visible_soft_breaks(visible)
            .project_rich(&buffer, None);
        assert!(projected.blocks.iter().any(|block| {
            block.lines == (2..4)
                && block.block.kind().inline_content().is_some_and(|content| {
                    content.spans.iter().any(|span| {
                        span.style.weight == Some(gpui_rich::model::style::FontWeight::BOLD)
                            && content.text.get(span.range.clone()) == Some(expected)
                    })
                })
        }));
        assert!(projected.blocks.iter().any(|block| {
            block.lines == (5..8)
                && matches!(
                    block.mapping,
                    gpui_rich::model::source::SourceBlockMapping::CodeBlock { .. }
                )
        }));
    }
    assert_eq!(buffer.text().as_bytes(), raw.as_bytes());
}

#[test]
fn renders_flowchart_fences_and_preserves_their_source_when_edited()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::flowchart::FlowchartBackend;
    use gpui_rich::model::extensions::mermaid::{
        BuiltInMermaidBackend, FlowchartSpec, MermaidBackend, MermaidData, MermaidSpec,
        MermaidThemePalette,
    };

    let chart = "start=>start: Start\r\n\
            guess=>inputoutput: Guess a \"number\"\r\nbetween 1-100\r\n\
            check=>condition: Correct?\r\n\
            end=>end: Finish\r\n\r\n\
            start->guess->check\r\ncheck(yes@correct, right)->end\r\ncheck(no)->guess";
    let raw = format!("Intro\r\n\r\n~~~Flowchart\r\n{chart}\r\n~~~");
    let mut buffer = SourceBuffer::new(raw);
    let mut presentation = MarkdownSourcePresentation::default();
    let projected = presentation.project_rich(&buffer, None);
    let preview = projected
        .blocks
        .first()
        .ok_or("Expected a diagram preview")?;
    let diagram = preview.block.read_data::<FlowchartSpec>()?;
    assert!(preview.block.read_data::<MermaidSpec>().is_err());
    assert_eq!(diagram.source, chart.replace("\r\n", "\n"));
    let palette = MermaidThemePalette::light();
    let svg = FlowchartBackend.render_svg(&diagram.source, &palette)?;
    for label in ["between 1-100", "Correct?", "correct", "Finish"] {
        assert!(svg.svg.contains(label), "Missing label: {label}");
    }
    let mermaid = "flowchart TD\n    A[Native Mermaid] --> B[Done]";
    assert!(FlowchartBackend.render_svg(mermaid, &palette).is_err());
    let mermaid_backend = BuiltInMermaidBackend::new();
    assert!(
        mermaid_backend
            .render_svg(&diagram.source, &palette)
            .is_err()
    );
    let ordinary = mermaid_backend.render_svg(mermaid, &palette)?;
    assert!(ordinary.svg.contains("Native Mermaid"));

    // An incomplete edit must keep the card mounted and preserve the original fence.
    let mut replacement = preview.block.clone();
    *replacement.kind_mut() =
        gpui_rich::model::block::BlockKind::leaf::<FlowchartSpec>(MermaidData::new(""));
    let edits = presentation
        .serialize_block(&buffer, preview.lines.clone(), &replacement)
        .ok_or("Expected Flowchart.js source edit")?;
    buffer.apply(buffer.revision(), edits)?;
    assert_eq!(buffer.text(), "Intro\r\n\r\n~~~Flowchart\r\n~~~");
    let updated = presentation.project_rich(&buffer, None);
    let card = updated
        .blocks
        .first()
        .ok_or("Expected edited diagram card")?;
    assert!(card.block.read_data::<FlowchartSpec>()?.source.is_empty());
    Ok(())
}

#[test]
fn plans_heading_list_mark_and_table_edits_preserving_crlf() -> Result<(), String> {
    let mut buffer = SourceBuffer::new("Hello world\r\nSecond line".to_owned());
    let mut presentation = MarkdownSourcePresentation::default();

    let heading_edits = presentation
        .plan_edit(&buffer, 0..0, &RichCommand::SetHeading(Some(2)))
        .ok_or_else(|| "expected heading edits".to_owned())?;
    let applied = buffer
        .apply(buffer.revision(), heading_edits)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "expected heading change".to_owned())?;
    assert_eq!(buffer.text(), "## Hello world\r\nSecond line");

    buffer
        .apply(buffer.revision(), applied.inverse)
        .map_err(|error| error.to_string())?;
    assert_eq!(buffer.text(), "Hello world\r\nSecond line");

    let bold_edits = presentation
        .plan_edit(&buffer, 0..5, &RichCommand::ToggleMark(MarkKind::Bold))
        .ok_or_else(|| "expected bold edits".to_owned())?;
    buffer
        .apply(buffer.revision(), bold_edits)
        .map_err(|error| error.to_string())?;
    assert_eq!(buffer.text(), "**Hello** world\r\nSecond line");

    let unbold_edits = presentation
        .plan_edit(&buffer, 2..7, &RichCommand::ToggleMark(MarkKind::Bold))
        .ok_or_else(|| "expected unbold edits".to_owned())?;
    buffer
        .apply(buffer.revision(), unbold_edits)
        .map_err(|error| error.to_string())?;
    assert_eq!(buffer.text(), "Hello world\r\nSecond line");

    let table_offset = buffer.text().len();
    let table_edits = presentation
        .plan_edit(
            &buffer,
            table_offset..table_offset,
            &RichCommand::InsertTable {
                rows: 2,
                columns: 2,
                with_header: true,
            },
        )
        .ok_or_else(|| "expected table edits".to_owned())?;
    buffer
        .apply(buffer.revision(), table_edits)
        .map_err(|error| error.to_string())?;
    assert_eq!(
        buffer.text(),
        "Hello world\r\nSecond line\r\n|   |   |\r\n| --- | --- |\r\n|   |   |"
    );

    Ok(())
}

#[test]
fn soft_break_policy_and_separator_hiding_between_paragraphs() {
    let mut hidden_soft = MarkdownSourcePresentation::default().with_visible_soft_breaks(false);
    let plain = SourceBuffer::new("First\n\nSecond".into());
    assert_eq!(
        hidden_soft.plan_edit(&plain, 5..5, &RichCommand::InsertSoftBreak),
        Some(Vec::new())
    );

    let hard = SourceBuffer::new("First  \n\nSecond".into());
    let hard_edits = hidden_soft
        .plan_edit(&hard, 7..7, &RichCommand::InsertSoftBreak)
        .expect("hard break inserts newline");
    assert_eq!(hard_edits.len(), 1);
    assert_eq!(hard_edits[0].text, "\n");

    let mut visible_soft = MarkdownSourcePresentation::default().with_visible_soft_breaks(true);
    let mut buffer = SourceBuffer::new("First\n\nSecond".into());
    let soft_edits = visible_soft
        .plan_edit(&buffer, 5..5, &RichCommand::InsertSoftBreak)
        .expect("visible soft break inserts newline");
    buffer.apply(buffer.revision(), soft_edits).unwrap();
    assert_eq!(buffer.text(), "First\n\n\nSecond");
    let projected = visible_soft.project_rich(&buffer, None);
    // Only the separator line before "Second" (line 2) is hidden; line 1 stays visible.
    assert_eq!(projected.hidden_lines, vec![2..3]);

    // Typing on the second of three blank lines turns the first into a hidden separator.
    let typed = SourceBuffer::new("First\n\nMiddle\n\nSecond".into());
    let projected = visible_soft.project_rich(&typed, None);
    assert_eq!(projected.hidden_lines, vec![1..2, 3..4]);
}

#[test]
fn link_reference_definitions_are_protected_hidden_while_footnotes_stay_visible() {
    use gpui_rich::model::anchors::{FOOTNOTE_BODY_KIND, FootnoteBodyData};
    use gpui_rich::model::block::BlockKind;

    let mut presentation = MarkdownSourcePresentation::default();
    let buffer = SourceBuffer::new(
        "See [docs][d] and note[^1].\n\n[d]: https://example.com\n  \"Docs\"\n[^1]: Footnote *body*."
            .into(),
    );
    let projected = presentation.project_rich(&buffer, None);
    assert_eq!(projected.hidden_lines, vec![1..2]);
    assert_eq!(projected.protected_hidden_lines, vec![2..4]);
    let footnote_block = projected
        .blocks
        .iter()
        .find(|entry| entry.lines == (4..5))
        .expect("footnote definition projected as FOOTNOTE_BODY_KIND");
    let BlockKind::Container { kind, data, .. } = footnote_block.block.kind() else {
        panic!("expected footnote body container");
    };
    assert_eq!(kind.as_ref(), FOOTNOTE_BODY_KIND);
    let meta = data
        .as_typed::<FootnoteBodyData>()
        .expect("footnote metadata");
    assert_eq!(meta.label, "1.");
    assert!(meta.show_divider);
}
