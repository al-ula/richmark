use crate::markdown::codec::{MarkdownFenceCodec, MarkdownSourcePresentation};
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

#[test]
fn markdown_codec_supports_inline_reference_autolink_image_and_footnote_links() {
    use super::{MarkdownCodec, MarkdownFormat};
    use gpui_rich::model::anchors::footnote_reference_id;
    use gpui_rich::model::codec::{DocumentCodec, EncodedDocument};
    use gpui_rich::model::inline::InlineObject;
    use gpui_rich::model::style::LinkTarget;

    let markdown = "\
[Docs](https://example.com/docs \"API Docs\") \
[Wiki](https://en.wikipedia.org/wiki/Rust_(programming_language)) \
[Spaced](<https://example.com/my file.pdf>) \
[Unsafe](javascript:alert(1)) \
[Full][Ref Link] \
[Collapsed][] \
[Shortcut] \
<https://angle.example> \
<hello@example.com> \
https://bare.example/a_(b). \
www.bare.example! \
user@example.com, \
<a href=\"https://raw.example\">raw</a> \
[![Logo](logo.png)](https://home.example) \
![Banner][img-ref] \
Text[^note] and[^2].

[ref  link]: https://ref.example \"Ref Title\"
[collapsed]: https://collapsed.example
[shortcut]: https://shortcut.example
[img-ref]: banner.png
[^note]: Named footnote with [Full][ref link].
[^2]: Second footnote.
";

    let encoded = EncodedDocument::<MarkdownFormat>::from_raw(markdown);
    let doc = MarkdownCodec.decode(&encoded).expect("decode markdown");

    // Only the content paragraph plus two footnote body blocks should exist (link ref defs omitted).
    assert_eq!(doc.blocks().len(), 3);
    assert_eq!(doc.anchors().footnotes().count(), 2);

    let paragraph = doc.blocks()[0]
        .kind()
        .inline_content()
        .expect("paragraph content");

    let links: Vec<(&str, &LinkTarget)> = paragraph
        .spans
        .iter()
        .filter_map(|span| {
            let link = span.style.link.as_ref()?;
            let text = paragraph.text.get(span.range.clone())?;
            Some((text, link))
        })
        .collect();

    assert!(links.iter().any(|(text, target)| {
        *text == "Docs"
            && target.href == "https://example.com/docs"
            && target.title.as_deref() == Some("API Docs")
    }));
    assert!(links.iter().any(|(text, target)| {
        *text == "Wiki"
            && target.href == "https://en.wikipedia.org/wiki/Rust_(programming_language)"
    }));
    assert!(links.iter().any(|(text, target)| {
        *text == "Spaced" && target.href == "https://example.com/my file.pdf"
    }));
    assert!(
        !links
            .iter()
            .any(|(_, target)| target.href.contains("javascript:"))
    );
    assert!(links.iter().any(|(text, target)| {
        *text == "Full"
            && target.href == "https://ref.example"
            && target.title.as_deref() == Some("Ref Title")
    }));
    assert!(links.iter().any(|(text, target)| {
        *text == "Collapsed" && target.href == "https://collapsed.example"
    }));
    assert!(links.iter().any(|(text, target)| {
        *text == "Shortcut" && target.href == "https://shortcut.example"
    }));
    assert!(links.iter().any(|(text, target)| {
        *text == "https://angle.example" && target.href == "https://angle.example"
    }));
    assert!(links.iter().any(|(text, target)| {
        *text == "hello@example.com" && target.href == "mailto:hello@example.com"
    }));
    assert!(links.iter().any(|(text, target)| {
        *text == "https://bare.example/a_(b)" && target.href == "https://bare.example/a_(b)"
    }));
    assert!(links.iter().any(|(text, target)| {
        *text == "www.bare.example" && target.href == "http://www.bare.example"
    }));
    assert!(links.iter().any(|(text, target)| {
        *text == "user@example.com" && target.href == "mailto:user@example.com"
    }));
    // Raw HTML <a> is excluded.
    assert!(
        !links
            .iter()
            .any(|(_, target)| target.href == "https://raw.example")
    );

    // Linked image carries Image object AND LinkTarget on its span.
    let linked_image_entry = paragraph
        .objects
        .iter()
        .find(|entry| matches!(&entry.object, InlineObject::Image { alt, .. } if alt == "Logo"))
        .expect("linked image object");
    let linked_image_span = paragraph
        .spans
        .iter()
        .find(|span| span.range.contains(&linked_image_entry.byte_offset))
        .expect("linked image span");
    assert_eq!(
        linked_image_span
            .style
            .link
            .as_ref()
            .map(|t| t.href.as_str()),
        Some("https://home.example")
    );

    // Reference image resolves to banner.png.
    assert!(paragraph.objects.iter().any(|entry| {
        matches!(&entry.object, InlineObject::Image { asset_id, alt, .. } if alt == "Banner" && asset_id.as_str() == "banner.png")
    }));

    // Named and numeric footnotes resolve to durable AnchorIds.
    let footnote_ids: Vec<_> = paragraph
        .objects
        .iter()
        .filter_map(|entry| footnote_reference_id(&entry.object))
        .collect();
    assert_eq!(footnote_ids.len(), 2);

    // Round-trip encode preserves titles, linked images, and footnote definitions.
    let re_encoded = MarkdownCodec.encode(&doc).expect("encode markdown");
    let out = re_encoded.as_str();
    assert!(out.contains("[Docs](https://example.com/docs \"API Docs\")"));
    assert!(out.contains("[![Logo](logo.png)](https://home.example)"));
    assert!(out.contains("[^1]"));
    assert!(out.contains("[^2]"));
    assert!(out.contains("[^1]: Named footnote with [Full](https://ref.example \"Ref Title\")."));
    assert!(out.contains("[^2]: Second footnote."));
}

#[test]
fn source_projection_resolves_reference_links_autolinks_and_footnotes() {
    let source = SourceBuffer::new(
        "See [Guide][docs], <https://example.com>, www.example.org, and note[^alpha].\n\n\
         [docs]: https://docs.example \"Guide\"\n\
         [^alpha]: Alpha note\n"
            .to_owned(),
    );
    let mut presentation = MarkdownSourcePresentation::default().with_paragraph_mode(true);
    let projected = presentation.project_rich(&source, None);

    let first_block = projected
        .blocks
        .first()
        .expect("projected paragraph with footnote object");
    let inline = first_block
        .block
        .kind()
        .inline_content()
        .expect("inline content");
    assert!(inline.spans.iter().any(|span| {
        span.style.link.as_ref().is_some_and(|t| {
            t.href == "https://docs.example" && t.title.as_deref() == Some("Guide")
        })
    }));
    assert!(inline.spans.iter().any(|span| {
        span.style
            .link
            .as_ref()
            .is_some_and(|t| t.href == "https://example.com")
    }));
    assert!(inline.spans.iter().any(|span| {
        span.style
            .link
            .as_ref()
            .is_some_and(|t| t.href == "http://www.example.org")
    }));
    assert!(inline.objects.iter().any(|entry| {
        matches!(
            entry.object,
            gpui_rich::model::inline::InlineObject::FootnoteRef { index: 1 }
        )
    }));
    // Definition lines are not merged into the paragraph block.
    assert_eq!(first_block.lines, 0..1);
}

#[test]
fn commonmark_blocks_lists_setext_indented_code_and_tables() {
    use super::{MarkdownCodec, MarkdownFormat};
    use gpui_rich::model::block::ListKind;
    use gpui_rich::model::codec::{DocumentCodec, EncodedDocument};

    let markdown = "\
Main Title
===

Sub Title
---

    indented_code()
    second_line()

  ```rust
  let x = 1;
  ```

Line one\\
Line two

5. fifth item
   continued line
6. [x] ordered task

- dash item
* star item

| A | B |
| --- | --- |
| 1 | 2 | extra |
| only_one |
";
    let encoded = EncodedDocument::<MarkdownFormat>::from_raw(markdown);
    let doc = MarkdownCodec.decode(&encoded).expect("decode blocks");

    assert_eq!(
        doc.blocks()[0].kind().heading_data().map(|h| h.level),
        Some(1)
    );
    assert_eq!(
        doc.blocks()[1].kind().heading_data().map(|h| h.level),
        Some(2)
    );
    assert_eq!(
        doc.blocks()[2]
            .kind()
            .inline_content()
            .map(|c| c.text.as_str()),
        Some("indented_code()\nsecond_line()")
    );
    assert_eq!(
        doc.blocks()[3]
            .kind()
            .inline_content()
            .map(|c| c.text.as_str()),
        Some("let x = 1;")
    );
    assert_eq!(
        doc.blocks()[4]
            .kind()
            .inline_content()
            .map(|c| c.text.as_str()),
        Some("Line one\nLine two")
    );
    assert_eq!(
        doc.blocks()[5]
            .kind()
            .inline_content()
            .map(|c| c.text.as_str()),
        Some("fifth item continued line")
    );
    assert_eq!(
        doc.blocks()[6]
            .kind()
            .list_item_data()
            .map(|i| (i.kind, i.checked)),
        Some((ListKind::Checklist, Some(true)))
    );
    // Different bullet markers (- vs *) produce distinct ListIds.
    let dash_list = doc.blocks()[7].kind().list_item_data().unwrap().list_id;
    let star_list = doc.blocks()[8].kind().list_item_data().unwrap().list_id;
    assert_ne!(dash_list, star_list);

    // Table pads short row and truncates extra cell.
    let table = doc.blocks()[9].kind().table_block().expect("table");
    assert_eq!(table.columns.len(), 2);
    assert_eq!(table.rows.len(), 3);
    assert_eq!(table.rows[1].cells.len(), 2);
    assert_eq!(table.rows[2].cells.len(), 2);

    // Ordered list start number 5 round-trips in encode.
    let re_encoded = MarkdownCodec.encode(&doc).expect("encode blocks");
    assert!(re_encoded.as_str().contains("5. fifth item continued line"));

    // Live source projection handles Setext, indented code, entity substitution, and blockquote children.
    let live_src = "\
Title
===

    code_line()

> # Quoted Heading
> - quoted item
>plain

A &amp; B

[^multi]: First paragraph.

    Second indented paragraph inside footnote.

[docs]: https://docs.rs
    \"Rust Crate Documentation\"
[next-line-ref]:
  https://example.com/next-line \"Next Line &amp; Entities\"
";
    let source = SourceBuffer::new(live_src.into());
    let mut presentation = MarkdownSourcePresentation::default().with_paragraph_mode(true);
    let projected = presentation.project_rich(&source, None);
    assert!(
        projected
            .blocks
            .iter()
            .any(|b| b.block.kind().heading_data().map(|h| h.level) == Some(1))
    );
    // Only the real indented code block should project as CodeBlock (not footnote/link ref continuations).
    assert_eq!(
        projected
            .blocks
            .iter()
            .filter(|b| matches!(b.mapping, SourceBlockMapping::CodeBlock { .. }))
            .count(),
        1
    );
    assert!(projected.blocks.iter().any(|b| {
        b.block.kind().is_blockquote() && b.block.kind().children().is_some_and(|c| c.len() == 3)
    }));
    assert!(projected.blocks.iter().any(|b| {
        b.block
            .kind()
            .inline_content()
            .is_some_and(|c| c.text == "A & B")
    }));
    // Multi-line [next-line-ref] must not be folded into a paragraph block or self-linked.
    assert!(!projected.blocks.iter().any(|b| {
        b.block
            .kind()
            .inline_content()
            .is_some_and(|c| c.text.contains("next-line-ref"))
    }));
}
