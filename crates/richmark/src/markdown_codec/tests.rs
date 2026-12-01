use crate::markdown_codec::{MarkdownFenceCodec, MarkdownSourcePresentation};
use gpui_rich::model::block::{BlockId, BlockKind, BlockNode, block_kinds};
use gpui_rich::model::command::RichCommand;
use gpui_rich::model::extensions::equation::{
    EquationBlockData, EquationBlockSpec, InlineEquationSpec,
};
use gpui_rich::model::extensions::mermaid::{MermaidData, MermaidSpec};
use gpui_rich::model::inline::{InlineContent, InlineObject};
use gpui_rich::model::source::{
    SourceBlockInteraction, SourceBlockMapping, SourceBuffer, SourcePresentation,
};
use gpui_rich::model::style::{BlockStyle, TextAlign};
use std::sync::Arc;

#[test]
fn markdown_source_restores_structural_and_inline_components() {
    let raw = "Text $a\r\n+b$ and ![photo](photo.png)\r\n\r\n\
                   - [ ] task\r\n> quote\r\n\r\n---\r\n\r\n\
                   $$ x^2 $$\r\n\r\n$$\r\ny^2\r\n$$\r\n\r\n\
                   | $x+y$ |\r\n| --- |\r\n| body |\r\n";
    let mut source = SourceBuffer::new(raw.into());
    let mut presentation = MarkdownSourcePresentation::default().with_paragraph_mode(true);
    let projected = presentation.project_rich(&source, None);
    let [paragraph, checklist, quote, divider, single, multi, table] = projected.blocks.as_slice()
    else {
        panic!("expected each Markdown component to project");
    };
    let inline = paragraph.block.kind().inline_content().unwrap();
    assert_eq!(
        inline.objects[0]
            .object
            .read_data::<InlineEquationSpec>()
            .unwrap()
            .source,
        "a +b"
    );
    assert!(matches!(&inline.objects[1].object, InlineObject::Image { alt, .. } if alt == "photo"));
    let SourceBlockMapping::Text(map) = &paragraph.mapping else {
        panic!("expected mapped paragraph");
    };
    let start = inline.objects[0].byte_offset;
    let end = start + gpui_rich::model::inline::OBJECT_REPLACEMENT_CHAR.len_utf8();
    assert_eq!(
        &raw[map.source_offset(start).unwrap()..map.source_offset(end).unwrap()],
        "$a\r\n+b$"
    );
    assert_eq!(
        checklist.block.kind().inline_content().unwrap().text,
        "task"
    );
    assert_eq!(
        checklist.block.kind().list_item_data().unwrap().checked,
        Some(false)
    );
    assert_eq!(quote.block.kind().semantic_kind(), block_kinds::BLOCKQUOTE);
    assert_eq!(
        divider.block.kind().semantic_kind(),
        block_kinds::HORIZONTAL_RULE
    );
    let SourceBlockMapping::Table { cells, .. } = &table.mapping else {
        panic!("expected mapped table");
    };
    assert_eq!(cells[0][0].substitutions[0].new, 0..3);
    assert_eq!(
        single
            .block
            .read_data::<EquationBlockSpec>()
            .unwrap()
            .source,
        "x^2"
    );
    assert_eq!(
        multi.block.read_data::<EquationBlockSpec>().unwrap().source,
        "y^2"
    );

    let check_line = source.lines()[checklist.lines.start].start;
    let mut edits = presentation
        .plan_edit(
            &source,
            check_line..check_line,
            &RichCommand::ToggleChecklistItem(BlockId(0)),
        )
        .unwrap();
    for equation in [single, multi] {
        let mut updated = equation.block.clone();
        *updated.kind_mut() = BlockKind::leaf::<EquationBlockSpec>(EquationBlockData::new("z"));
        edits.extend(
            presentation
                .serialize_block(&source, equation.lines.clone(), &updated)
                .unwrap(),
        );
    }
    let applied = source.apply(0, edits).unwrap().unwrap();
    assert_eq!(
        source.text(),
        raw.replace("[ ]", "[x]")
            .replace(" x^2 ", "z")
            .replace("y^2", "z")
    );
    source.apply(1, applied.inverse).unwrap();
    assert_eq!(source.text(), raw);
}

#[test]
fn live_markdown_table_requires_separator_and_body_row() {
    let mut presentation = MarkdownSourcePresentation::default().with_paragraph_mode(true);
    for (text, expected) in [
        ("| A | B |", false),
        ("| A | B |\r\n| --- | --- |", false),
        ("| A | B |\r\n| --- | --- |\r\n", false),
        ("| A | B |\r\n| --- |\r\n| x | y |", false),
        ("| A | B |\r\n| --- | --- |\r\n|", false),
        ("| A | B |\r\n| --- | --- |\r\n| x | y", false),
        ("| A | B |\r\n| --- | --- |\r\n| x |", false),
        ("| A | B |\r\n| --- | --- |\r\n| x | y |", true),
        ("| A | B |\r\n| --- | --- |\r\n|   |   |", true),
        ("|||||\r\n| --- | --- | --- |\r\n||||", false),
        ("| | | |\r\n| --- | --- | --- |\r\n| | | |", true),
        ("| A | B |\r\n| :--- | ---: |\r\n| x \\| y | z |", true),
        ("Intro\r\nA | B\r\n--- | ---\r\nx | y", true),
    ] {
        let source = SourceBuffer::new(text.into());
        let projection = presentation.project_rich(&source, None);
        assert_eq!(
            projection
                .blocks
                .iter()
                .any(|block| matches!(block.mapping, SourceBlockMapping::Table { .. })),
            expected,
            "{text:?}"
        );
    }
}

#[test]
fn markdown_source_projects_interactive_blocks_and_extension_codecs() {
    let text = "```rust\r\nlet a = 1;\r\n```\r\n\r\n\
            | Format | Preview |\r\n| --- | --- |\r\n| Markdown | **Rich** |\r\n\r\n\
            ```mermaid\r\nflowchart LR\r\nA --> B\r\n```\r\n\r\n\
            ```callout\r\nhello widget\r\n```";
    let mut source = SourceBuffer::new(text.into());
    let mut presentation =
        MarkdownSourcePresentation::default().with_fence_codec(MarkdownFenceCodec {
            language: "callout".into(),
            interaction: SourceBlockInteraction::Interactive,
            parse: Arc::new(|block_id, body| {
                Some(BlockNode::new(
                    block_id,
                    BlockKind::paragraph(InlineContent::plain(body)),
                    BlockStyle::default(),
                ))
            }),
            serialize: Arc::new(|block| {
                block
                    .kind()
                    .inline_content()
                    .map(|content| content.text.clone())
            }),
        });

    let projected = presentation.project_rich(&source, None);
    assert_eq!(projected.blocks.len(), 4);
    assert!(
        projected
            .blocks
            .iter()
            .all(|block| block.interaction == SourceBlockInteraction::Interactive)
    );

    // Verify table cell byte mapping and inline ghost tags inside cells.
    let table = &projected.blocks[1];
    let SourceBlockMapping::Table { cells, .. } = &table.mapping else {
        panic!("expected table mapping");
    };
    assert_eq!(&source.text()[cells[0][0].source.clone()], "Format");
    assert_eq!(&source.text()[cells[1][1].source.clone()], "**Rich**");
    assert_eq!(cells[1][1].hidden, vec![0..2, 6..8]);

    // Verify table structural edit via plan_edit preserves CRLF and untouched cells.
    let cell_offset = cells[1][1].source.start;
    let edits = presentation
        .plan_edit(
            &source,
            cell_offset..cell_offset,
            &RichCommand::SetTextAlign(TextAlign::Right),
        )
        .expect("align column");
    source.apply(0, edits).unwrap().unwrap();
    assert!(source.text().contains("| --- | ---: |\r\n"));

    // Verify Mermaid serialize_block preserves CRLF and fences.
    let projected = presentation.project_rich(&source, None);
    let mermaid = &projected.blocks[2];
    let updated_mermaid = BlockNode::new(
        BlockId(0),
        BlockKind::leaf::<MermaidSpec>(MermaidData::new("graph TD\nX --> Y")),
        BlockStyle::default(),
    );
    let edits = presentation
        .serialize_block(&source, mermaid.lines.clone(), &updated_mermaid)
        .expect("serialize mermaid");
    source.apply(1, edits).unwrap().unwrap();
    assert!(
        source
            .text()
            .contains("```mermaid\r\ngraph TD\r\nX --> Y\r\n```\r\n")
    );

    // Verify custom extension fence codec round-trips via serialize_block.
    let projected = presentation.project_rich(&source, None);
    let custom = &projected.blocks[3];
    let updated_custom = BlockNode::new(
        BlockId(0),
        BlockKind::paragraph(InlineContent::plain("updated widget")),
        BlockStyle::default(),
    );
    let edits = presentation
        .serialize_block(&source, custom.lines.clone(), &updated_custom)
        .expect("serialize custom fence");
    source.apply(2, edits).unwrap().unwrap();
    assert!(
        source
            .text()
            .ends_with("```callout\r\nupdated widget\r\n```")
    );

    // Verify interaction mode is configurable per block category.
    let collapsed = MarkdownSourcePresentation::default()
        .with_table_interaction(SourceBlockInteraction::CollapseOnFocus);
    assert_eq!(
        collapsed.table_interaction,
        SourceBlockInteraction::CollapseOnFocus
    );
}
