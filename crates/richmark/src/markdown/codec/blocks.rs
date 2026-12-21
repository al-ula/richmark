mod leaf;

use self::leaf::{
    is_list_continuation_line, parse_indented_code_block, parse_setext_underline,
    project_source_definition_lines, project_source_indented_code, project_source_list_item,
    project_source_setext_heading, project_source_special_block,
};
pub(super) use self::leaf::{
    project_source_atx_heading, strip_fence_body_indent, strip_up_to_three_spaces,
};
use super::inline::{SourceMarkdownInline, parse_markdown_inline_into, project_source_inline};
use super::links::{
    FootnoteTarget, MarkdownLinkContext, collect_document_definitions, collect_source_link_context,
    is_definition_line, parse_footnote_definition, parse_link_reference_definition,
};
use super::source::edits::{
    is_horizontal_rule, parse_atx_heading, parse_code_fence_open, parse_list_item_line,
    parse_markdown_inline,
};
use super::source::paragraphs::{
    is_source_paragraph_line, parse_markdown_fence, parse_markdown_table,
    parse_source_markdown_fence, project_source_paragraph, project_source_quote,
    source_paragraph_break,
};
use super::source::tables::parse_source_markdown_table;
use super::{MarkdownCodecConfig, MarkdownSourcePresentation};
use crate::frontmatter::{FrontmatterData, FrontmatterSpec, detect_frontmatter_in_lines};
use gpui_rich::model::anchors::footnote_body_kind;
use gpui_rich::model::block::{BlockId, BlockKind, BlockNode, Document, ListId, ListKind};
use gpui_rich::model::extensions::equation::{EquationBlockData, EquationBlockSpec};
use gpui_rich::model::inline::InlineContent;
use gpui_rich::model::payload::CustomPayload;
use gpui_rich::model::source::{
    SourceBlockInteraction, SourceBlockMapping, SourceBlockPresentation, SourceBuffer,
    SourceInlinePresentation, SourceLinePresentation, SourceRichPresentation, SourceTextMap,
};
use gpui_rich::model::style::{BlockStyle, InlineStyle, StyleId};

// ============================================================================
// Markdown Decoding (GFM)
// ============================================================================

pub(super) fn parse_markdown_blocks(
    lines: &[&str],
    config: MarkdownCodecConfig,
    document: &mut Document,
) -> (Vec<BlockNode>, Vec<(BlockId, u32)>) {
    let (references, footnote_defs) = collect_document_definitions(lines, config);
    let mut links = MarkdownLinkContext {
        references,
        footnotes: std::collections::HashMap::with_capacity(footnote_defs.len()),
    };
    let mut footnote_entries = Vec::with_capacity(footnote_defs.len());
    for def in footnote_defs {
        let body_block_id = document.alloc_block_id();
        let anchor_id = document.anchors_mut().add_footnote_block(body_block_id);
        links
            .footnotes
            .insert(def.normalized_label, FootnoteTarget::Anchor(anchor_id));
        footnote_entries.push((body_block_id, def.body_lines));
    }

    let mut ordered_restarts = Vec::new();
    let mut blocks = Vec::new();
    let content_start = if config.frontmatter
        && let Some(frontmatter) = detect_frontmatter_in_lines(lines)
    {
        let body = lines
            .get(1..frontmatter.end_line.saturating_sub(1))
            .map(|slice| slice.join("\n"))
            .unwrap_or_default();
        let id = document.alloc_block_id();
        blocks.push(BlockNode::new(
            id,
            BlockKind::leaf::<FrontmatterSpec>(FrontmatterData::new(frontmatter.format, body)),
            BlockStyle::default().with_spacing(Some(0.0), Some(12.0)),
        ));
        frontmatter.end_line
    } else {
        0
    };
    blocks.extend(parse_markdown_blocks_with_links(
        lines.get(content_start..).unwrap_or(&[]),
        config,
        &links,
        document,
        &mut ordered_restarts,
    ));
    for (body_block_id, body_lines) in footnote_entries {
        let line_refs: Vec<&str> = body_lines.iter().map(String::as_str).collect();
        let mut children = parse_markdown_blocks_with_links(
            &line_refs,
            config,
            &links,
            document,
            &mut ordered_restarts,
        );
        if children.is_empty() {
            let child_id = document.alloc_block_id();
            children.push(BlockNode::new(
                child_id,
                BlockKind::paragraph(InlineContent::empty()),
                BlockStyle::default(),
            ));
        }
        blocks.push(BlockNode::new(
            body_block_id,
            footnote_body_kind(children),
            BlockStyle::default(),
        ));
    }
    (blocks, ordered_restarts)
}

fn parse_markdown_blocks_with_links(
    lines: &[&str],
    config: MarkdownCodecConfig,
    links: &MarkdownLinkContext,
    document: &mut Document,
    ordered_restarts: &mut Vec<(BlockId, u32)>,
) -> Vec<BlockNode> {
    let mut blocks = Vec::new();
    let mut index = 0usize;
    let mut active_list_id: Option<(u8, ListId)> = None;

    while index < lines.len() {
        let line = lines[index];
        let trimmed = line.trim();

        if trimmed.is_empty() {
            active_list_id = None;
            index += 1;
            continue;
        }

        // Link reference definitions and footnote definitions are resolved during pre-pass.
        if let Some((_, _, consumed)) = parse_link_reference_definition(&lines[index..]) {
            active_list_id = None;
            index += consumed;
            continue;
        }
        if let Some((_, _, consumed)) = parse_footnote_definition(&lines[index..]) {
            active_list_id = None;
            index += consumed;
            continue;
        }

        // Custom block HTML comment round-trip.
        if let Some(rest) = trimmed.strip_prefix("<!-- gpui-rich:")
            && let Some(inner) = rest.strip_suffix("-->")
        {
            active_list_id = None;
            let inner_trimmed = inner.trim();
            let (kind, payload_str) = match inner_trimmed.split_once(' ') {
                Some((k, p)) => (k.trim(), p.trim()),
                None => (inner_trimmed, "null"),
            };
            let data = CustomPayload::from_json(
                serde_json::from_str(payload_str).unwrap_or(serde_json::Value::Null),
            );
            let id = document.alloc_block_id();
            blocks.push(BlockNode::new(
                id,
                BlockKind::Leaf {
                    kind: kind.into(),
                    data,
                },
                BlockStyle::default().with_spacing(Some(6.0), Some(8.0)),
            ));
            index += 1;
            continue;
        }

        // Display math block (`$$ ... $$`).
        if config.math_expressions && trimmed.starts_with("$$") {
            active_list_id = None;
            let after_open = trimmed.get(2..).unwrap_or("");
            if let Some(single_line_inner) = after_open.strip_suffix("$$")
                && !single_line_inner.trim().is_empty()
            {
                let id = document.alloc_block_id();
                blocks.push(BlockNode::new(
                    id,
                    BlockKind::leaf::<EquationBlockSpec>(EquationBlockData::new(
                        single_line_inner.trim(),
                    )),
                    BlockStyle::default().with_spacing(Some(8.0), Some(10.0)),
                ));
                index += 1;
                continue;
            }
            if after_open.trim().is_empty() {
                index += 1;
                let mut math_lines = Vec::new();
                while index < lines.len() {
                    if lines[index].trim() == "$$" {
                        index += 1;
                        break;
                    }
                    math_lines.push(lines[index]);
                    index += 1;
                }
                let id = document.alloc_block_id();
                blocks.push(BlockNode::new(
                    id,
                    BlockKind::leaf::<EquationBlockSpec>(EquationBlockData::new(
                        math_lines.join("\n"),
                    )),
                    BlockStyle::default().with_spacing(Some(8.0), Some(10.0)),
                ));
                continue;
            }
        }

        // Fenced code blocks (``` or ~~~).
        if let Some((block, end)) = parse_markdown_fence(&lines[index..], config, document) {
            active_list_id = None;
            blocks.push(block);
            index += end;
            continue;
        }

        // Indented code block (4 spaces or tab, outside an active list).
        if active_list_id.is_none()
            && let Some((block, consumed)) = parse_indented_code_block(&lines[index..], document)
        {
            blocks.push(block);
            index += consumed;
            continue;
        }

        // Horizontal rule (`---`, `***`, `___`, 0–3 leading spaces).
        if strip_up_to_three_spaces(line)
            .is_some_and(|(rest, _)| is_horizontal_rule(rest.trim_end()))
        {
            active_list_id = None;
            let id = document.alloc_block_id();
            blocks.push(BlockNode::new(
                id,
                BlockKind::horizontal_rule(),
                BlockStyle::default().with_spacing(Some(10.0), Some(10.0)),
            ));
            index += 1;
            continue;
        }

        // ATX Heading (`#` .. `######`, 0–3 leading spaces).
        if let Some((level, text)) =
            strip_up_to_three_spaces(line).and_then(|(rest, _)| parse_atx_heading(rest.trim_end()))
        {
            active_list_id = None;
            let id = document.alloc_block_id();
            let content = parse_markdown_inline(text, config, links);
            blocks.push(BlockNode::new(
                id,
                BlockKind::heading(level, false, content),
                BlockStyle::named(StyleId::heading(level)),
            ));
            index += 1;
            continue;
        }

        // Blockquote (`> ...`).
        if trimmed.starts_with('>') {
            active_list_id = None;
            let mut quote_lines = Vec::new();
            while index < lines.len() {
                let candidate = lines[index].trim_start();
                if let Some(after_gt) = candidate.strip_prefix('>') {
                    quote_lines.push(after_gt.strip_prefix(' ').unwrap_or(after_gt));
                    index += 1;
                } else {
                    break;
                }
            }
            let mut children = parse_markdown_blocks_with_links(
                &quote_lines,
                config,
                links,
                document,
                ordered_restarts,
            );
            if children.is_empty() {
                let child_id = document.alloc_block_id();
                children.push(BlockNode::new(
                    child_id,
                    BlockKind::paragraph(InlineContent::empty()),
                    BlockStyle::default(),
                ));
            }
            let id = document.alloc_block_id();
            blocks.push(BlockNode::new(
                id,
                BlockKind::blockquote(children),
                BlockStyle::default()
                    .with_indent(16.0, 0.0)
                    .with_spacing(Some(6.0), Some(10.0)),
            ));
            continue;
        }

        // GFM Table: header line + alignment separator line.
        if let Some((block, end)) = parse_markdown_table(&lines[index..], config, links, document) {
            active_list_id = None;
            blocks.push(block);
            index += end;
            continue;
        }

        // List items (bullet, checklist, ordered) with indented continuation lines.
        if let Some(item) = parse_list_item_line(line) {
            let (list_id, is_new_list) = match active_list_id {
                Some((prev_marker, id)) if prev_marker == item.marker_char => (id, false),
                _ => {
                    let allocated = document.alloc_list_id();
                    let next_id = ListId(allocated.0.max(blocks.len() as u64 + 1));
                    active_list_id = Some((item.marker_char, next_id));
                    (next_id, true)
                }
            };
            let id = document.alloc_block_id();
            if is_new_list
                && matches!(item.kind, ListKind::Ordered(_))
                && let Some(start) = item.start
                && start != 1
            {
                ordered_restarts.push((id, start.max(1)));
            }
            let mut item_lines = vec![item.body];
            index += 1;
            while index < lines.len() && is_list_continuation_line(lines[index], config) {
                item_lines.push(lines[index].trim_start_matches([' ', '\t']));
                index += 1;
            }
            let mut joined_body = String::new();
            for (line_idx, item_line) in item_lines.iter().enumerate() {
                if line_idx + 1 < item_lines.len() {
                    let (end_len, break_char) = source_paragraph_break(item_line);
                    joined_body.push_str(item_line.get(..end_len).unwrap_or(item_line));
                    joined_body.push(break_char);
                } else {
                    joined_body.push_str(item_line.trim_end());
                }
            }
            let indent_pt = 24.0 * (f32::from(item.indent_level) + 1.0);
            let mut style = BlockStyle::default().with_indent(indent_pt, 0.0);
            style.space_after_pt = Some(4.0);
            blocks.push(BlockNode::new(
                id,
                BlockKind::list_item(
                    list_id,
                    item.kind,
                    item.indent_level,
                    item.checked,
                    parse_markdown_inline(&joined_body, config, links),
                ),
                style,
            ));
            continue;
        }

        // Paragraph (or Setext heading if followed by `===` / `---` underline).
        active_list_id = None;
        let mut paragraph_lines = Vec::new();
        let mut setext_level = None;
        while index < lines.len() {
            let current = lines[index];
            let current_trimmed = current.trim();
            if current_trimmed.is_empty() {
                break;
            }
            if !paragraph_lines.is_empty() {
                if let Some(level) = parse_setext_underline(current) {
                    setext_level = Some(level);
                    index += 1;
                    break;
                }
                if (config.math_expressions && current_trimmed.starts_with("$$"))
                    || strip_up_to_three_spaces(current).is_some_and(|(rest, _)| {
                        let r = rest.trim_end();
                        parse_code_fence_open(r).is_some()
                            || is_horizontal_rule(r)
                            || parse_atx_heading(r).is_some()
                    })
                    || current_trimmed.starts_with('>')
                    || parse_list_item_line(current).is_some()
                    || is_definition_line(current)
                {
                    break;
                }
            }
            paragraph_lines.push(current);
            index += 1;
        }

        let mut joined = String::new();
        for (line_idx, para_line) in paragraph_lines.iter().enumerate() {
            let trimmed_start = if line_idx > 0 {
                para_line.trim_start_matches([' ', '\t'])
            } else {
                para_line
            };
            if line_idx + 1 < paragraph_lines.len() {
                let (end_len, break_char) = source_paragraph_break(trimmed_start);
                joined.push_str(trimmed_start.get(..end_len).unwrap_or(trimmed_start));
                joined.push(break_char);
            } else {
                joined.push_str(trimmed_start.trim_end());
            }
        }
        let id = document.alloc_block_id();
        let content = parse_markdown_inline(&joined, config, links);
        if let Some(level) = setext_level {
            blocks.push(BlockNode::new(
                id,
                BlockKind::heading(level, false, content),
                BlockStyle::named(StyleId::heading(level)),
            ));
        } else {
            blocks.push(BlockNode::new(
                id,
                BlockKind::paragraph(content),
                BlockStyle::default(),
            ));
        }
    }

    blocks
}

pub(super) fn project_markdown_source_with_links(
    source: &SourceBuffer,
    presentation: &MarkdownSourcePresentation,
) -> (SourceRichPresentation, MarkdownLinkContext) {
    let config = presentation.config;
    let lines: Vec<_> = source
        .lines()
        .iter()
        .map(|range| &source.text()[range.clone()])
        .collect();
    let links = collect_source_link_context(&lines, config);
    let mut projection = SourceRichPresentation::default();
    let mut document = Document::new();
    let mut active_list: Option<(u8, ListId)> = None;
    let mut previous_was_footnote = false;
    let mut line = 0;
    if config.frontmatter
        && let Some(frontmatter) = detect_frontmatter_in_lines(&lines)
    {
        if presentation.hide_frontmatter {
            projection
                .protected_hidden_lines
                .push(0..frontmatter.end_line);
        } else {
            let body = lines
                .get(1..frontmatter.end_line.saturating_sub(1))
                .map(|slice| slice.join("\n"))
                .unwrap_or_default();
            let block = BlockNode::new(
                BlockId(0),
                BlockKind::leaf::<FrontmatterSpec>(FrontmatterData::new(frontmatter.format, body)),
                BlockStyle::default().with_spacing(Some(0.0), Some(12.0)),
            );
            projection.blocks.push(SourceBlockPresentation {
                lines: 0..frontmatter.end_line,
                block,
                interaction: SourceBlockInteraction::Interactive,
                mapping: SourceBlockMapping::Opaque,
            });
        }
        line = frontmatter.end_line;
    }
    while let Some(&text) = lines.get(line) {
        let trimmed = text.trim();
        if let Some((next_line, is_footnote)) = project_source_definition_lines(
            source,
            &lines,
            line,
            config,
            &links,
            previous_was_footnote,
            &mut projection,
        ) {
            active_list = None;
            if is_footnote {
                previous_was_footnote = true;
            }
            line = next_line;
            continue;
        }
        if !trimmed.is_empty() {
            previous_was_footnote = false;
        }
        if active_list.is_none()
            && let Some(indented_code) =
                project_source_indented_code(source, &lines, line, presentation, &mut document)
        {
            line = indented_code.lines.end;
            projection.blocks.push(indented_code);
            continue;
        }
        let heading = parse_source_heading(text);
        if let Some(item) = parse_list_item_line(text)
            && !strip_up_to_three_spaces(text)
                .is_some_and(|(rest, _)| is_horizontal_rule(rest.trim_end()))
        {
            let list = match active_list {
                Some((previous_marker, id)) if previous_marker == item.marker_char => id,
                _ => document.alloc_list_id(),
            };
            active_list = Some((item.marker_char, list));
            let block_presentation =
                project_source_list_item(source, &lines, line, item, list, presentation, &links);
            line = block_presentation.lines.end;
            projection.blocks.push(block_presentation);
            continue;
        }
        active_list = None;
        if let Some(block_presentation) =
            parse_source_markdown_fence(source, &lines, line, presentation, &mut document)
                .or_else(|| {
                    (heading.is_none() && !trimmed.starts_with('>'))
                        .then(|| {
                            parse_source_markdown_table(
                                source,
                                &lines,
                                line,
                                presentation,
                                &links,
                                &mut document,
                            )
                        })
                        .flatten()
                })
                .or_else(|| project_source_quote(source, &lines, line, presentation, &links))
                .or_else(|| {
                    project_source_setext_heading(source, &lines, line, presentation, &links)
                })
                .or_else(|| project_source_special_block(&lines, line, presentation))
        {
            let next_line = block_presentation.lines.end;
            projection.blocks.push(block_presentation);
            line = next_line;
            continue;
        }
        if presentation.paragraph_mode && line > 0 && trimmed.is_empty() {
            let start = line;
            while lines.get(line).is_some_and(|line| line.trim().is_empty()) {
                line += 1;
            }
            if line < lines.len() {
                // Hide only the separator blank line immediately before the next block.
                projection.hidden_lines.push(line - 1..line);
            } else {
                // Retain the final empty line at EOF as the caret stop for the new paragraph.
                let hidden_end = line - 1;
                if start < hidden_end {
                    projection.hidden_lines.push(start..hidden_end);
                }
            }
            continue;
        }
        if presentation.paragraph_mode
            && is_source_paragraph_line(text, config)
            && let Some(paragraph) =
                project_source_paragraph(source, &lines, line, presentation, &links)
        {
            line = paragraph.lines.end;
            projection.blocks.push(paragraph);
            continue;
        }
        if let Some((level, body)) = heading {
            projection.blocks.push(project_source_atx_heading(
                source, line, text, level, body, config, &links,
            ));
            line += 1;
            continue;
        }
        let mut entry = SourceLinePresentation {
            line,
            ..Default::default()
        };
        let mut inline = SourceInlinePresentation {
            line,
            spans: Vec::new(),
        };
        let mut styled = SourceMarkdownInline {
            hidden: &mut entry.hidden,
            spans: &mut inline.spans,
            has_objects: false,
        };
        parse_markdown_inline_into(
            text,
            0,
            &InlineStyle::default(),
            config,
            &links,
            &mut styled,
        );
        if styled.has_objects {
            let mut mapping = SourceTextMap {
                source: source.lines()[line].clone(),
                substitutions: Vec::new(),
                hidden: Vec::new(),
            };
            let content = project_source_inline(text, 0..text.len(), config, &links, &mut mapping);
            let kind = BlockKind::paragraph(content);
            projection.blocks.push(SourceBlockPresentation {
                lines: line..line + 1,
                block: BlockNode::new(BlockId(0), kind, entry.style),
                interaction: SourceBlockInteraction::Interactive,
                mapping: SourceBlockMapping::Text(mapping),
            });
            line += 1;
            continue;
        }
        if !entry.hidden.is_empty() {
            projection.lines.push(entry);
        }
        if !inline.spans.is_empty() {
            projection.inline_styles.push(inline);
        }
        line += 1;
    }
    (projection, links)
}

pub(super) fn parse_source_heading(text: &str) -> Option<(u8, &str)> {
    let (rest, _) = strip_up_to_three_spaces(text)?;
    let (level, body) = parse_atx_heading(rest.trim_end())?;
    rest.as_bytes()
        .get(usize::from(level))
        .is_some_and(|byte| matches!(byte, b' ' | b'\t'))
        .then_some((level, body))
}

pub(super) fn quote_prefix(text: &str) -> &str {
    let mut body = text;
    while let Some((rest, _)) = strip_up_to_three_spaces(body)
        && let Some(after_gt) = rest.strip_prefix('>')
    {
        body = after_gt
            .strip_prefix(' ')
            .or_else(|| after_gt.strip_prefix('\t'))
            .unwrap_or(after_gt);
    }
    &text[..text.len() - body.len()]
}
