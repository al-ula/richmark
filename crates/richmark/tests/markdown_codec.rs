use gpui_rich::model::block::*;
use gpui_rich::model::codec::*;
use gpui_rich::model::extensions::equation::*;
use gpui_rich::model::extensions::mermaid::*;
use gpui_rich::model::inline::*;
use gpui_rich::model::style::*;
use richmark::markdown::codec::*;

#[test]
fn document_codec_markdown_and_html_roundtrip() {
    let mut registry = CodecRegistry::with_builtin_codecs();
    registry.register(MarkdownCodec).unwrap();
    assert!(registry.get_by_extension(&FileExtension::new("md")).is_ok());
    assert!(registry.get_by_mime(&MimeType::new("text/html")).is_ok());

    let source_md = "\
# Phase 3 Spec

Hello **bold**, *italic*, `code`, and [docs](https://gpui.rs).

- [x] Checklist done
- [ ] Checklist open

> Quoted insight

```rust
fn main() {}
```

| Metric | Value |
| --- | ---: |
| FPS | 120 |

---";
    let markdown_id = FormatId::new("markdown");
    let html_id = FormatId::new("html");
    let decoded = registry.decode_as(&markdown_id, source_md).unwrap();
    assert_eq!(decoded.blocks().len(), 8);
    assert_eq!(
        decoded.blocks()[0].kind().heading_data().map(|h| h.level),
        Some(1)
    );
    assert!(matches!(
        decoded.blocks()[2].kind().list_item_data(),
        Some(ListItemData {
            kind: ListKind::Checklist,
            checked: Some(true),
            ..
        })
    ));
    assert!(decoded.blocks()[4].kind().is_blockquote());
    assert_eq!(
        decoded.blocks()[5]
            .kind()
            .code_block_data()
            .and_then(|code| code.language.clone())
            .as_deref(),
        Some("rust")
    );
    assert!(decoded.blocks()[6].kind().is_builtin_table());
    assert!(decoded.blocks()[7].kind().is_horizontal_rule());

    let reencoded_md = registry.encode_as(&markdown_id, &decoded).unwrap();
    let reparsed_md = registry.decode_as(&markdown_id, &reencoded_md).unwrap();
    assert_eq!(reparsed_md.blocks().len(), decoded.blocks().len());

    let html = registry.encode_as(&html_id, &decoded).unwrap();
    let reparsed_html = registry.decode_as(&html_id, &html).unwrap();
    assert_eq!(reparsed_html.blocks().len(), decoded.blocks().len());
}

#[test]
fn image_sources_round_trip_and_missing_sources_do_not_create_images() {
    let mut registry = CodecRegistry::with_builtin_codecs();
    registry.register(MarkdownCodec).unwrap();
    let markdown = FormatId::new("markdown");
    let html = FormatId::new("html");
    let linked = "../assets/hero.png";
    let bundled = "DATA:image/gif;BASE64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";
    let source = format!("![Host]({linked}) ![Bundle]({bundled}) ![No source]()");
    let document = registry.decode_as(&markdown, &source).unwrap();

    let assert_image_sources = |document: &Document| {
        let inline = document.blocks()[0].kind().inline_content().unwrap();
        let sources: Vec<_> = inline
            .objects
            .iter()
            .map(|entry| match &entry.object {
                InlineObject::Image { asset_id, .. } => asset_id.source(),
                other => panic!("expected image, got {other:?}"),
            })
            .collect();
        assert_eq!(
            sources,
            [
                ImageAssetSource::Linked(linked),
                ImageAssetSource::Bundled(bundled),
            ]
        );
    };
    assert_image_sources(&document);
    for format in [&markdown, &html] {
        let encoded = registry.encode_as(format, &document).unwrap();
        assert_image_sources(&registry.decode_as(format, &encoded).unwrap());
    }
    let encoded_html = registry.encode_as(&html, &document).unwrap();
    assert!(encoded_html.contains(&format!("<img src=\"{bundled}\"")));
    let json = document.to_json_pretty().unwrap();
    assert_image_sources(&Document::from_json(&json).unwrap());
    assert!(Document::from_json(&json.replace(linked, " ")).is_err());

    let without_source = registry
        .decode_as(&html, "<p><img src=\" \" alt=\"No source\"></p>")
        .unwrap();
    let inline = without_source.blocks()[0].kind().inline_content().unwrap();
    assert_eq!(inline.text, "No source");
    assert!(inline.objects.is_empty());
}

#[test]
fn markdown_codec_roundtrips_equations_and_preserves_currency() {
    let markdown = "Euler's identity $e^{i\\pi} + 1 = 0$ costs $5 and $10.\n\n$$\n\\int_0^1 x^2\\,dx = \\frac{1}{3}\n$$\n\n```math\n\\sum_{k=1}^n k\n```";
    let decoded = MarkdownCodec
        .decode(&EncodedDocument::<MarkdownFormat>::from_raw(markdown))
        .expect("decode markdown with math");
    assert_eq!(decoded.blocks().len(), 3);

    let first_inline = decoded.blocks()[0]
        .kind()
        .inline_content()
        .expect("paragraph");
    assert_eq!(first_inline.objects.len(), 1);
    let inline_data = first_inline.objects[0]
        .object
        .read_data::<InlineEquationSpec>()
        .expect("inline equation");
    assert_eq!(inline_data.source, r"e^{i\pi} + 1 = 0");
    assert!(first_inline.text.contains("costs $5 and $10."));

    let display_data = decoded.blocks()[1]
        .kind()
        .read_data::<EquationBlockSpec>()
        .expect("display equation block");
    assert_eq!(display_data.source, r"\int_0^1 x^2\,dx = \frac{1}{3}");

    let fenced_math = decoded.blocks()[2]
        .kind()
        .read_data::<EquationBlockSpec>()
        .expect("fenced math block");
    assert_eq!(fenced_math.source, r"\sum_{k=1}^n k");

    let encoded = MarkdownCodec.encode(&decoded).expect("encode markdown");
    let redecoded = MarkdownCodec.decode(&encoded).expect("redecode markdown");
    assert_eq!(redecoded.blocks().len(), 3);
    assert_eq!(
        redecoded.blocks()[1]
            .kind()
            .read_data::<EquationBlockSpec>()
            .expect("roundtripped display block")
            .source,
        r"\int_0^1 x^2\,dx = \frac{1}{3}"
    );
    assert_eq!(
        redecoded.blocks()[0]
            .kind()
            .inline_content()
            .expect("roundtripped para")
            .objects[0]
            .object
            .read_data::<InlineEquationSpec>()
            .expect("roundtripped inline equation")
            .source,
        r"e^{i\pi} + 1 = 0"
    );

    // Opting out keeps `$...$` and `$$` as plain text / code blocks.
    let disabled = MarkdownCodec::with_config(MarkdownCodecConfig {
        mermaid_fences: true,
        math_expressions: false,
        ..MarkdownCodecConfig::default()
    });
    let plain = disabled
        .decode(&EncodedDocument::<MarkdownFormat>::from_raw(
            "Inline $x^2$ stays text.",
        ))
        .expect("decode without math");
    assert!(
        plain.blocks()[0]
            .kind()
            .inline_content()
            .unwrap()
            .objects
            .is_empty()
    );

    let mut constructed = Document::new();
    let mut inline = InlineContent::empty();
    inline.push_object(
        InlineObject::custom::<InlineEquationSpec>(InlineEquationData::new("a^2 + b^2 = c^2")),
        InlineStyle::default(),
    );
    constructed.add_paragraph(inline, BlockStyle::default());
    constructed.add_leaf_block::<EquationBlockSpec>(EquationBlockData::new("x = y"));
    let exported = MarkdownCodec.encode(&constructed).expect("encode");
    assert!(exported.as_str().contains("$a^2 + b^2 = c^2$"));
    assert!(exported.as_str().contains("$$\nx = y\n$$"));
}

#[test]
fn mermaid_spec_markdown_roundtrip_and_svg_dimensions() {
    let markdown = "# Architecture\n\n```mermaid\nflowchart LR\n    A[Start] --> B[End]\n```\n\n```rust\nfn main() {}\n```";
    let decoded = MarkdownCodec.decode_raw(markdown).expect("decode markdown");
    assert_eq!(decoded.blocks().len(), 3);
    let mermaid = decoded.blocks()[1]
        .kind()
        .read_data::<MermaidSpec>()
        .expect("fenced mermaid block must decode into MermaidSpec");
    assert_eq!(mermaid.source, "flowchart LR\n    A[Start] --> B[End]");
    assert!(decoded.blocks()[2].kind().code_block_data().is_some());

    let encoded = MarkdownCodec.encode(&decoded).expect("encode markdown");
    assert!(
        encoded
            .as_str()
            .contains("```mermaid\nflowchart LR\n    A[Start] --> B[End]\n```")
    );
    let roundtripped = MarkdownCodec.decode(&encoded).expect("re-decode markdown");
    assert_eq!(
        roundtripped.blocks()[1]
            .kind()
            .read_data::<MermaidSpec>()
            .expect("roundtripped MermaidSpec")
            .source,
        "flowchart LR\n    A[Start] --> B[End]"
    );

    // Opt-out config keeps fenced mermaid blocks as plain CodeBlock nodes.
    let plain_codec = MarkdownCodec::with_config(MarkdownCodecConfig {
        mermaid_fences: false,
        ..MarkdownCodecConfig::default()
    });
    let plain_doc = plain_codec
        .decode_raw(markdown)
        .expect("decode markdown without mermaid fences");
    assert_eq!(
        plain_doc.blocks()[1]
            .kind()
            .code_block_data()
            .and_then(|code| code.language.clone())
            .as_deref(),
        Some("mermaid")
    );

    // JSON round-trip preserves MermaidSpec payload including optional metadata.
    let mut doc = Document::new();
    doc.add_leaf_block::<MermaidSpec>(
        MermaidData::new("sequenceDiagram\nA->>B: Ping")
            .with_caption("Ping flow")
            .with_max_height_pt(320.0),
    );
    let json = JsonCodec.encode(&doc).expect("encode json");
    let json_doc = JsonCodec.decode(&json).expect("decode json");
    let restored = json_doc.blocks()[0]
        .kind()
        .read_data::<MermaidSpec>()
        .expect("restored MermaidSpec");
    assert_eq!(restored.caption.as_deref(), Some("Ping flow"));
    assert_eq!(restored.max_height_pt, Some(320.0));

    // SVG dimension parsing prefers viewBox over percentage width and falls back to px/pt sizes.
    assert_eq!(
        parse_svg_intrinsic_size(r#"<svg width="100%" viewBox="0 0 320.5 180.25"></svg>"#),
        Some((320.5, 180.25))
    );
    assert_eq!(
        parse_svg_intrinsic_size(r#"<svg width="240px" height="120pt"></svg>"#),
        Some((240.0, 160.0))
    );
    assert_eq!(
        parse_svg_intrinsic_size(r#"<svg width="100%"></svg>"#),
        None
    );

    {
        let backend = BuiltInMermaidBackend::new();
        let flowchart_source = "flowchart LR\nA[Input] -->|send| B[Output]";
        let light = backend
            .render_svg(flowchart_source, &MermaidThemePalette::light())
            .expect("compile light flowchart");
        assert!(light.svg.contains("<svg"));
        assert!(light.intrinsic_width > 0.0 && light.intrinsic_height > 0.0);

        let (flow_vb, flow_labels) =
            extract_svg_labels(&light.svg, light.intrinsic_width, light.intrinsic_height);
        assert!(flow_vb.width > 0.0 && flow_vb.height > 0.0);
        for expected in ["Input", "send", "Output"] {
            let label = flow_labels
                .iter()
                .find(|candidate| candidate.text == expected)
                .unwrap_or_else(|| {
                    panic!(
                        "expected extracted SVG label '{expected}', got: {:?}",
                        flow_labels
                            .iter()
                            .map(|item| item.text.as_str())
                            .collect::<Vec<_>>()
                    )
                });
            assert!(label.width > 0.0 && label.height > 0.0);
            assert!(
                find_editable_mermaid_label(flowchart_source, &label.text, label.occurrence)
                    .is_some(),
                "SVG label '{expected}' must map to an editable source span"
            );
        }

        let seq_source = "sequenceDiagram\nparticipant A as Alice\nAlice->>Bob: Hello";
        let dark = backend
            .render_svg(seq_source, &MermaidThemePalette::dark())
            .expect("compile dark sequence diagram");
        assert!(dark.svg.contains("<svg"));
        assert!(dark.intrinsic_width > 0.0 && dark.intrinsic_height > 0.0);
        let (_, seq_labels) =
            extract_svg_labels(&dark.svg, dark.intrinsic_width, dark.intrinsic_height);
        assert!(
            seq_labels.iter().any(|label| label.text == "Hello"),
            "sequence diagram message label must be extracted: {:?}",
            seq_labels
                .iter()
                .map(|item| item.text.as_str())
                .collect::<Vec<_>>()
        );

        assert!(
            backend
                .render_svg("   ", &MermaidThemePalette::light())
                .is_err(),
            "empty source must fail cleanly"
        );

        // Source label rewriting handles bracketed nodes, quoting, duplicates, bare IDs, and sequence messages.
        assert_eq!(
            replace_mermaid_label(flowchart_source, "Input", 0, "Source [1]").as_deref(),
            Some("flowchart LR\nA[\"Source [1]\"] -->|send| B[Output]")
        );
        assert_eq!(
            replace_mermaid_label(flowchart_source, "send", 0, "dispatch").as_deref(),
            Some("flowchart LR\nA[Input] -->|dispatch| B[Output]")
        );
        assert_eq!(
            replace_mermaid_label("flowchart LR\nA[OK] --> B[OK]", "OK", 1, "Done").as_deref(),
            Some("flowchart LR\nA[OK] --> B[Done]")
        );
        assert_eq!(
            replace_mermaid_label("flowchart LR\nA --> B", "A", 0, "Start").as_deref(),
            Some("flowchart LR\nA[Start] --> B")
        );
        assert_eq!(
            replace_mermaid_label(seq_source, "Hello", 0, "Ping").as_deref(),
            Some("sequenceDiagram\nparticipant A as Alice\nAlice->>Bob: Ping")
        );
        assert_eq!(
            replace_mermaid_label(seq_source, "Alice", 0, "Client").as_deref(),
            Some("sequenceDiagram\nparticipant A as Client\nAlice->>Bob: Hello")
        );
    }
}

#[test]
fn markdown_codec_reports_payload_serialization_failure() {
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
    assert!(matches!(
        MarkdownCodec.encode(&failing_doc),
        Err(CodecError::Serialize { .. })
    ));
}

#[test]
fn commonmark_and_gfm_inline_compliance() {
    let markdown = "\
foo_bar_baz _italic_ **bold** ~one~ ~~two~~ ~~~three~~~ `` `tick` `` \\*lit\\* \\a &amp; &#65; &#x1F600; \
https://example.com/a&amp; mailto:dev@example.com [ref][nextline]\n\n\
[nextline]:\n  https://next.example/a&amp;b \"A &amp; B\"\n";
    let encoded = EncodedDocument::<MarkdownFormat>::from_raw(markdown);
    let doc = MarkdownCodec.decode(&encoded).expect("decode inline");
    let inline = doc.blocks()[0].kind().inline_content().expect("paragraph");

    assert!(inline.text.contains("foo_bar_baz"));
    assert!(inline.text.contains("~~~three~~~"));
    assert!(inline.text.contains("*lit*"));
    assert!(inline.text.contains("\\a"));
    assert!(inline.text.contains("& A 😀"));

    assert!(
        !inline
            .spans
            .iter()
            .any(|s| s.style.italic == Some(true) && inline.text[s.range.clone()].contains("bar"))
    );
    assert!(
        inline
            .spans
            .iter()
            .any(|s| s.style.italic == Some(true) && &inline.text[s.range.clone()] == "italic")
    );
    assert!(inline.spans.iter().any(|s| {
        s.style.weight == Some(FontWeight::BOLD) && &inline.text[s.range.clone()] == "bold"
    }));
    assert!(
        inline
            .spans
            .iter()
            .any(|s| s.style.strikethrough == Some(true) && &inline.text[s.range.clone()] == "one")
    );
    assert!(
        inline
            .spans
            .iter()
            .any(|s| s.style.strikethrough == Some(true) && &inline.text[s.range.clone()] == "two")
    );
    assert!(
        inline
            .spans
            .iter()
            .any(|s| s.style.inline_code == Some(true) && &inline.text[s.range.clone()] == "`tick`")
    );
    assert!(inline.spans.iter().any(|s| {
        s.style
            .link
            .as_ref()
            .is_some_and(|l| l.href == "https://example.com/a")
    }));
    assert!(inline.spans.iter().any(|s| {
        s.style
            .link
            .as_ref()
            .is_some_and(|l| l.href == "mailto:dev@example.com")
    }));
    assert!(inline.spans.iter().any(|s| {
        s.style.link.as_ref().is_some_and(|l| {
            l.href == "https://next.example/a&b" && l.title.as_deref() == Some("A & B")
        })
    }));

    let re_encoded = MarkdownCodec.encode(&doc).expect("encode inline");
    assert!(re_encoded.as_str().contains("`` `tick` ``"));
}

#[test]
fn wikilink_codec_source_projection_and_edit_roundtrip() {
    use gpui_rich::model::command::RichCommand;
    use gpui_rich::model::inline::{ImageAssetId, InlineObject};
    use gpui_rich::model::source::{SourceBuffer, SourcePresentation};
    use gpui_rich::model::style::LinkTarget;
    use richmark::markdown::codec::{
        MarkdownSourcePresentation, encode_wikilink_href, encode_wikilink_image_asset_id,
    };

    let markdown = "See [[chapters/intro]], [[chapters/intro#Setup|Start Here]], [[#Local]], `[[code]]`, \\[[esc]], ![[other-note]], ![[img.png]], and ![[assets/arch.svg|Flow|480]].";
    let encoded = EncodedDocument::<MarkdownFormat>::from_raw(markdown);
    let doc = MarkdownCodec.decode(&encoded).expect("decode wikilinks");
    let inline = doc.blocks()[0].kind().inline_content().expect("paragraph");

    let links: Vec<(&str, &str)> = inline
        .spans
        .iter()
        .filter_map(|span| {
            let link = span.style.link.as_ref()?;
            Some((&inline.text[span.range.clone()], link.href.as_str()))
        })
        .collect();
    assert_eq!(
        links,
        vec![
            ("chapters/intro", "wikilink:chapters/intro"),
            ("Start Here", "wikilink:chapters/intro#Setup"),
            ("#Local", "wikilink:#Local"),
        ]
    );
    assert!(inline.text.contains("[[code]]"));
    assert!(inline.text.contains("[[esc]]"));
    assert!(inline.text.contains("![[other-note]]"));

    let images: Vec<(&str, &str, f32, f32)> = inline
        .objects
        .iter()
        .filter_map(|entry| match &entry.object {
            InlineObject::Image {
                asset_id,
                alt,
                width_pt,
                height_pt,
                ..
            } => Some((asset_id.as_str(), alt.as_str(), *width_pt, *height_pt)),
            _ => None,
        })
        .collect();
    assert_eq!(
        images,
        vec![
            ("wikilink-image:img.png", "", 0.0, 0.0),
            ("wikilink-image:assets/arch.svg", "Flow", 360.0, 0.0),
        ]
    );

    let re_encoded = MarkdownCodec.encode(&doc).expect("encode wikilinks");
    assert!(re_encoded.as_str().contains("[[chapters/intro]]"));
    assert!(
        re_encoded
            .as_str()
            .contains("[[chapters/intro#Setup|Start Here]]")
    );
    assert!(re_encoded.as_str().contains("[[#Local]]"));
    assert!(re_encoded.as_str().contains("![[img.png]]"));
    assert!(
        re_encoded
            .as_str()
            .contains("![[assets/arch.svg|Flow|480]]")
    );

    // Updating a wikilink image in source mode preserves `![[...]]` syntax and dimensions.
    let img_source = SourceBuffer::new("Diagram ![[assets/arch.svg|480]] here.".to_owned());
    let img_start = img_source.text().find("![[").expect("img start");
    let img_end = img_start + "![[assets/arch.svg|480]]".len();
    let img_edit = MarkdownSourcePresentation::default()
        .with_paragraph_mode(true)
        .plan_edit(
            &img_source,
            img_start..img_end,
            &RichCommand::UpdateInlineImage {
                block_id: gpui_rich::model::block::BlockId(0),
                object_id: gpui_rich::model::inline::InlineObjectId(0),
                asset_id: ImageAssetId::new(&encode_wikilink_image_asset_id("assets/v2.svg"))
                    .expect("asset id"),
                alt: "Updated".to_owned(),
            },
        )
        .expect("plan wikilink image edit");
    assert_eq!(img_edit.len(), 1);
    assert_eq!(img_edit[0].text, "![[assets/v2.svg|Updated|480]]");

    // Source projection hides `[[` / `[[target|` and `]]` while preserving exact source offsets.
    let mut presentation = MarkdownSourcePresentation::default().with_paragraph_mode(true);
    let source = SourceBuffer::new("Read [[chapters/intro|Guide]] now.".to_owned());
    let projected = presentation.project_rich(&source, None);
    let line = &projected.lines[0];
    let inline_presentation = &projected.inline_styles[0];
    let text = source.text();
    assert!(inline_presentation.spans.iter().any(|span| {
        &text[span.range.clone()] == "Guide"
            && span.style.link.as_ref().map(|link| link.href.as_str())
                == Some("wikilink:chapters/intro")
    }));
    let hidden_slices: Vec<&str> = line
        .hidden
        .iter()
        .map(|range| &text[range.clone()])
        .collect();
    assert_eq!(hidden_slices, vec!["[[chapters/intro|", "]]"]);

    // Editing and unlinking a wikilink via `UpdateLinkRange` rewrites `[[...]]` cleanly.
    let start = source.text().find("Guide").expect("Guide offset");
    let end = start + "Guide".len();
    let edit_plan = presentation
        .plan_edit(
            &source,
            start..end,
            &RichCommand::UpdateLinkRange {
                block_id: gpui_rich::model::block::BlockId(0),
                range: start..end,
                text: Some("Overview".to_owned()),
                target: Some(LinkTarget {
                    href: encode_wikilink_href("chapters/overview"),
                    title: None,
                }),
            },
        )
        .expect("plan wikilink edit");
    assert_eq!(edit_plan.len(), 1);
    assert_eq!(edit_plan[0].text, "[[chapters/overview|Overview]]");

    let unlink_plan = presentation
        .plan_edit(
            &source,
            start..end,
            &RichCommand::UpdateLinkRange {
                block_id: gpui_rich::model::block::BlockId(0),
                range: start..end,
                text: None,
                target: None,
            },
        )
        .expect("plan wikilink unlink");
    assert_eq!(unlink_plan.len(), 1);
    assert_eq!(unlink_plan[0].text, "Guide");

    // Opting out leaves `[[...]]` as plain text.
    let disabled = MarkdownCodec::with_config(MarkdownCodecConfig {
        wikilinks: false,
        ..MarkdownCodecConfig::default()
    });
    let plain = disabled
        .decode(&EncodedDocument::<MarkdownFormat>::from_raw(
            "Keep [[plain]] literal.",
        ))
        .expect("decode without wikilinks");
    let plain_inline = plain.blocks()[0].kind().inline_content().expect("inline");
    assert!(
        plain_inline
            .spans
            .iter()
            .all(|span| span.style.link.is_none())
    );
    assert!(plain_inline.text.contains("[[plain]]"));
}

#[test]
fn incremental_projection_matches_full_projection_across_edits() {
    use gpui_rich::model::source::{SourceBuffer, SourceEdit, SourcePresentation};
    let initial = "# Overview\n\nFirst paragraph with **bold** text\nand a continuation line.\n\nSecond paragraph with [a link][ref].\n\n[ref]: https://example.com\n";
    let mut source = SourceBuffer::new(initial.to_owned());
    let mut incremental = MarkdownSourcePresentation::default().with_paragraph_mode(true);
    let _ = incremental.project_rich(&source, None);

    let edits = [
        // Single-character insertion inside heading.
        ("Overview", "Overview!"),
        // Single-character edit inside first paragraph (continuation block).
        ("continuation", "continuation-line"),
        // Edit inside second paragraph referencing link definition.
        ("Second paragraph", "Updated paragraph"),
    ];

    for (needle, replacement) in edits {
        let start = source.text().find(needle).expect("needle present");
        let end = start + needle.len();
        let rev = source.revision();
        source
            .apply(
                rev,
                vec![SourceEdit {
                    range: start..end,
                    text: replacement.to_owned(),
                }],
            )
            .expect("apply source edit");

        let inc_projection = incremental.project_rich(&source, None);
        let mut fresh = MarkdownSourcePresentation::default().with_paragraph_mode(true);
        let full_projection = fresh.project_rich(&source, None);

        assert_eq!(inc_projection.lines, full_projection.lines);
        assert_eq!(inc_projection.inline_styles, full_projection.inline_styles);
        assert_eq!(inc_projection.blocks.len(), full_projection.blocks.len());
        for (inc_block, full_block) in inc_projection
            .blocks
            .iter()
            .zip(full_projection.blocks.iter())
        {
            assert_eq!(inc_block.lines, full_block.lines);
            assert_eq!(inc_block.mapping, full_block.mapping);
            assert_eq!(inc_block.block.kind(), full_block.block.kind());
            assert_eq!(inc_block.block.style(), full_block.block.style());
        }
    }
}

#[test]
fn pathological_unmatched_delimiters_stay_linear() {
    use gpui_rich::model::source::{SourceBuffer, SourcePresentation};
    let cases = [
        "*a ".repeat(1_000),
        "` ".repeat(1_000),
        "a_".repeat(2_000),
        "$x ".repeat(1_000),
        "[unclosed ".repeat(1_000),
        "<unclosed ".repeat(1_000),
    ];

    let start = std::time::Instant::now();
    for markdown in cases {
        let encoded = EncodedDocument::<MarkdownFormat>::from_raw(markdown.clone());
        let decoded = MarkdownCodec.decode(&encoded).expect("decode pathological");
        assert!(!decoded.blocks().is_empty());

        let mut presentation = MarkdownSourcePresentation::default().with_paragraph_mode(true);
        let source = SourceBuffer::new(markdown);
        let projected = presentation.project_rich(&source, None);
        assert!(projected.blocks.is_empty());
    }
    assert!(
        start.elapsed() < std::time::Duration::from_secs(2),
        "pathological inline parsing regressed into super-linear time: {:?}",
        start.elapsed()
    );
}
