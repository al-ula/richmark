use super::*;
use crate::document_tab::{compute_document_stats, extract_outline_headings};
use crate::markdown::codec::{
    MarkdownCodec, MarkdownSourcePresentation, scan_wikilinks_in_markdown,
};
use gpui_rich::model::block::{BlockId, BlockKind, BlockNode};
use gpui_rich::model::codec::{DocumentCodec as _, EncodedDocument};
use gpui_rich::model::source::{SourceBuffer, SourcePresentation as _};
use gpui_rich::model::style::BlockStyle;

#[test]
fn detects_yaml_and_toml_and_guards_against_horizontal_rules() {
    let yaml = "---\ntitle: Notes\ndraft: false\n---\n\n# Heading\n";
    let span = detect_frontmatter_in_str(yaml).expect("yaml frontmatter");
    assert_eq!(span.format, FrontmatterFormat::Yaml);
    assert_eq!(span.line_count, 4);
    assert_eq!(&yaml[span.byte_end..], "\n# Heading\n");

    let yaml_dots = "---\ntitle: Notes\n...\nBody";
    let dots_span = detect_frontmatter_in_str(yaml_dots).expect("yaml ... terminator");
    assert_eq!(dots_span.format, FrontmatterFormat::Yaml);
    assert_eq!(&yaml_dots[dots_span.byte_end..], "Body");

    let toml = "+++\ntitle = \"Notes\"\n+++\nBody";
    let toml_span = detect_frontmatter_in_str(toml).expect("toml frontmatter");
    assert_eq!(toml_span.format, FrontmatterFormat::Toml);
    assert_eq!(&toml[toml_span.byte_end..], "Body");

    let empty = "---\n---\nBody";
    assert!(detect_frontmatter_in_str(empty).is_some());

    let unclosed = "---\ntitle: Notes\n# Heading";
    assert!(detect_frontmatter_in_str(unclosed).is_none());

    let leading_hr = "---\n\n# Heading\n\nJust prose.\n\n---\n";
    assert!(detect_frontmatter_in_str(leading_hr).is_none());

    let with_bom = "\u{FEFF}---\ntitle: BOM\n---\nText";
    let bom_span = detect_frontmatter_in_str(with_bom).expect("bom yaml frontmatter");
    assert_eq!(&with_bom[bom_span.byte_end..], "Text");
}

#[test]
fn parses_typed_yaml_and_toml_and_reports_errors() {
    let yaml_entries = parse_frontmatter_body(
        FrontmatterFormat::Yaml,
        "title: Spec\ndate: 2026-12-21\ndraft: false\npriority: 2\ntags: [rust, gpui]\nauthor:\n  name: Ada",
    )
    .expect("valid yaml");
    assert_eq!(count_frontmatter_fields(&yaml_entries), 6);
    assert_eq!(yaml_entries[0].key, "title");
    assert_eq!(
        yaml_entries[0].value,
        FrontmatterValue::String("Spec".to_owned())
    );
    assert_eq!(
        yaml_entries[1].value,
        FrontmatterValue::Date("2026-12-21".to_owned())
    );
    assert_eq!(yaml_entries[2].value, FrontmatterValue::Bool(false));
    assert_eq!(
        yaml_entries[3].value,
        FrontmatterValue::Number("2".to_owned())
    );
    assert_eq!(
        yaml_entries[4].value,
        FrontmatterValue::Array(vec![
            FrontmatterValue::String("rust".to_owned()),
            FrontmatterValue::String("gpui".to_owned()),
        ])
    );

    let toml_entries = parse_frontmatter_body(
        FrontmatterFormat::Toml,
        "title = \"Spec\"\ndraft = true\ntags = [\"a\", \"b\"]\n[author]\nname = \"Ada\"",
    )
    .expect("valid toml");
    assert_eq!(count_frontmatter_fields(&toml_entries), 4);
    assert_eq!(toml_entries[0].key, "title");
    assert_eq!(toml_entries[1].value, FrontmatterValue::Bool(true));

    let yaml_err = parse_frontmatter_body(FrontmatterFormat::Yaml, "tags: [rust, gpui\n")
        .expect_err("invalid yaml");
    assert!(yaml_err.line.is_some());

    let toml_err = parse_frontmatter_body(FrontmatterFormat::Toml, "title = \"unterminated\n")
        .expect_err("invalid toml");
    assert_eq!(toml_err.line, Some(1));
}

#[test]
fn codec_and_source_projection_round_trip_and_hide_mode() {
    let markdown = "---\ntitle: Hello\n---\n\n# Heading";
    let decoded = MarkdownCodec
        .decode(&EncodedDocument::from_raw(markdown.to_owned()))
        .expect("decode markdown");
    let first_block = decoded.blocks().first().expect("frontmatter block");
    let data = first_block
        .read_data::<FrontmatterSpec>()
        .expect("frontmatter spec");
    assert_eq!(data.format, FrontmatterFormat::Yaml);
    assert_eq!(data.source, "title: Hello");

    let encoded = MarkdownCodec.encode(&decoded).expect("encode markdown");
    assert_eq!(encoded.as_str(), markdown);

    let mut buffer = SourceBuffer::new("+++\ntitle = \"Old\"\n+++\n\nBody".to_owned());
    let mut presentation = MarkdownSourcePresentation::default().with_paragraph_mode(true);
    let projected = presentation.project_rich(&buffer, None);
    let fm_block = projected.blocks.first().expect("projected frontmatter");
    assert_eq!(fm_block.lines, 0..3);
    assert_eq!(
        fm_block
            .block
            .read_data::<FrontmatterSpec>()
            .expect("toml frontmatter")
            .format,
        FrontmatterFormat::Toml
    );

    let updated = BlockNode::new(
        BlockId(0),
        BlockKind::leaf::<FrontmatterSpec>(FrontmatterData::new(
            FrontmatterFormat::Toml,
            "title = \"New\"\ndraft = true",
        )),
        BlockStyle::default(),
    );
    let edits = presentation
        .serialize_block(&buffer, 0..3, &updated)
        .expect("serialize frontmatter");
    let revision = buffer.revision();
    buffer.apply(revision, edits).expect("apply source edits");
    assert_eq!(
        buffer.text(),
        "+++\ntitle = \"New\"\ndraft = true\n+++\n\nBody"
    );

    let mut hidden_presentation = MarkdownSourcePresentation::default()
        .with_paragraph_mode(true)
        .with_hidden_frontmatter(true);
    let hidden = hidden_presentation.project_rich(&buffer, None);
    assert_eq!(hidden.protected_hidden_lines, vec![0..4]);
    assert!(
        hidden
            .blocks
            .iter()
            .all(|block| block.block.read_data::<FrontmatterSpec>().is_err())
    );
}

#[test]
fn excludes_frontmatter_from_stats_outline_and_wikilinks() {
    let source = "---\n# Not a heading\ntitle: Ignored\nrelated: \"[[HiddenLink]]\"\n---\n# Real Heading\nHello [[VisibleLink]] world";

    let headings = extract_outline_headings(source);
    assert_eq!(headings.len(), 1);
    assert_eq!(headings[0].text.as_ref(), "Real Heading");
    assert_eq!(
        &source[headings[0].line_offset..headings[0].line_offset + "# Real Heading".len()],
        "# Real Heading"
    );

    let links = scan_wikilinks_in_markdown(source);
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].target, "VisibleLink");
    assert_eq!(&source[links[0].full_range.clone()], "[[VisibleLink]]");

    let heading_offset = source.find("# Real Heading").expect("heading offset");
    let stats = compute_document_stats(source, heading_offset);
    assert_eq!(stats.line, 6);
    assert_eq!(stats.column, 1);
    assert_eq!(stats.words, 6);
    let body = strip_frontmatter_str(source);
    assert_eq!(stats.characters, body.chars().count());
}
