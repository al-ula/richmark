use super::inline::{SourceMarkdownInline, parse_markdown_inline_into, project_source_inline};
use super::links::{
    FootnoteTarget, MarkdownLinkContext, collect_document_definitions, collect_source_link_context,
    is_definition_line, parse_footnote_definition, parse_link_reference_definition,
};
use super::source_edits::{
    is_horizontal_rule, parse_atx_heading, parse_code_fence_open, parse_list_item_line,
    parse_markdown_inline,
};
use super::source_paragraphs::{
    is_source_paragraph_line, parse_markdown_fence, parse_markdown_table,
    parse_source_markdown_fence, project_source_paragraph, project_source_quote,
};
use super::source_tables::parse_source_markdown_table;
use super::{MarkdownCodecConfig, MarkdownSourcePresentation};
use gpui_rich::model::anchors::footnote_body_kind;
use gpui_rich::model::block::{BlockId, BlockKind, BlockNode, Document, ListId, ListKind};
use gpui_rich::model::extensions::equation::{EquationBlockData, EquationBlockSpec};
use gpui_rich::model::inline::InlineContent;
use gpui_rich::model::payload::CustomPayload;
use gpui_rich::model::source::{
    SourceBlockInteraction, SourceBlockMapping, SourceBlockPresentation, SourceBuffer,
    SourceChange, SourceInlinePresentation, SourceLinePresentation, SourceRichPresentation,
    SourceTextMap,
};
use gpui_rich::model::style::{BlockStyle, InlineStyle, StyleId};

// ============================================================================
// Markdown Decoding (GFM)
// ============================================================================

pub(super) fn parse_markdown_blocks(
    lines: &[&str],
    config: MarkdownCodecConfig,
    document: &mut Document,
) -> Vec<BlockNode> {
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

    let mut blocks = parse_markdown_blocks_with_links(lines, config, &links, document);
    for (body_block_id, body_lines) in footnote_entries {
        let line_refs: Vec<&str> = body_lines.iter().map(String::as_str).collect();
        let mut children = parse_markdown_blocks_with_links(&line_refs, config, &links, document);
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
    blocks
}

fn parse_markdown_blocks_with_links(
    lines: &[&str],
    config: MarkdownCodecConfig,
    links: &MarkdownLinkContext,
    document: &mut Document,
) -> Vec<BlockNode> {
    let mut blocks = Vec::new();
    let mut index = 0usize;
    let mut active_list_id: Option<(bool, ListId)> = None;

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

        // Horizontal rule (`---`, `***`, `___`).
        if is_horizontal_rule(trimmed) {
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

        // ATX Heading (`#` .. `######`).
        if let Some((level, text)) = parse_atx_heading(trimmed) {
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
            let mut children =
                parse_markdown_blocks_with_links(&quote_lines, config, links, document);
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

        // List items (bullet, checklist, ordered).
        if let Some((kind, indent_level, checked, body)) = parse_list_item_line(line) {
            let is_ordered = matches!(kind, ListKind::Ordered(_));
            let list_id = match active_list_id {
                Some((prev_ordered, id)) if prev_ordered == is_ordered => id,
                _ => {
                    let allocated = document.alloc_list_id();
                    let next_id = ListId(allocated.0.max(blocks.len() as u64 + 1));
                    active_list_id = Some((is_ordered, next_id));
                    next_id
                }
            };
            let id = document.alloc_block_id();
            let indent_pt = 24.0 * (f32::from(indent_level) + 1.0);
            let mut style = BlockStyle::default().with_indent(indent_pt, 0.0);
            style.space_after_pt = Some(4.0);
            blocks.push(BlockNode::new(
                id,
                BlockKind::list_item(
                    list_id,
                    kind,
                    indent_level,
                    checked,
                    parse_markdown_inline(body, config, links),
                ),
                style,
            ));
            index += 1;
            continue;
        }

        // Paragraph: collect contiguous plain lines until blank line or block starter.
        active_list_id = None;
        let mut paragraph_lines = Vec::new();
        while index < lines.len() {
            let current = lines[index];
            let current_trimmed = current.trim();
            if current_trimmed.is_empty()
                || (!paragraph_lines.is_empty()
                    && ((config.math_expressions && current_trimmed.starts_with("$$"))
                        || parse_code_fence_open(current_trimmed).is_some()
                        || is_horizontal_rule(current_trimmed)
                        || parse_atx_heading(current_trimmed).is_some()
                        || current_trimmed.starts_with('>')
                        || parse_list_item_line(current).is_some()
                        || is_definition_line(current)))
            {
                break;
            }
            paragraph_lines.push(current);
            index += 1;
        }

        let mut joined = String::new();
        for (line_idx, para_line) in paragraph_lines.iter().enumerate() {
            if line_idx > 0 {
                if paragraph_lines[line_idx - 1].ends_with("  ") {
                    joined.push('\n');
                } else {
                    joined.push(' ');
                }
            }
            joined.push_str(para_line.trim_end());
        }
        let id = document.alloc_block_id();
        blocks.push(BlockNode::new(
            id,
            BlockKind::paragraph(parse_markdown_inline(&joined, config, links)),
            BlockStyle::default(),
        ));
    }

    blocks
}

pub(crate) fn project_markdown_source(
    source: &SourceBuffer,
    presentation: &MarkdownSourcePresentation,
) -> SourceRichPresentation {
    let config = presentation.config;
    let lines: Vec<_> = source
        .lines()
        .iter()
        .map(|range| &source.text()[range.clone()])
        .collect();
    let links = collect_source_link_context(&lines, config);
    let mut projection = SourceRichPresentation::default();
    let mut document = Document::new();
    let mut active_list: Option<(bool, ListId)> = None;
    let mut line = 0;
    while let Some(&text) = lines.get(line) {
        let trimmed = text.trim();
        let heading = parse_source_heading(text);
        if let Some((kind, indent, checked, body)) = parse_list_item_line(text)
            && !is_horizontal_rule(trimmed)
        {
            let ordered = matches!(kind, ListKind::Ordered(_));
            let list = match active_list {
                Some((previous_ordered, id)) if previous_ordered == ordered => id,
                _ => document.alloc_list_id(),
            };
            active_list = Some((ordered, list));
            let range = source.lines()[line].clone();
            let body_start = range.end - body.len();
            let mut mapping = SourceTextMap {
                substitutions: vec![SourceChange {
                    old: range.start..body_start,
                    new: 0..0,
                }],
                source: range,
                hidden: Vec::new(),
            };
            let content = project_source_inline(body, 0..body.len(), config, &links, &mut mapping);
            let style = BlockStyle::default()
                .with_indent(24.0 * (f32::from(indent) + 1.0), 0.0)
                .with_spacing(None, Some(4.0));
            projection.blocks.push(SourceBlockPresentation {
                lines: line..line + 1,
                block: BlockNode::new(
                    BlockId(0),
                    BlockKind::list_item(list, kind, indent, checked, content),
                    style,
                ),
                interaction: SourceBlockInteraction::Interactive,
                mapping: SourceBlockMapping::Text(mapping),
            });
            line += 1;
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
        let mut entry = SourceLinePresentation {
            line,
            ..Default::default()
        };
        let mut inline = SourceInlinePresentation {
            line,
            spans: Vec::new(),
        };
        let (body, start, end) = if let Some((level, body)) = heading {
            entry.style = BlockStyle::named(StyleId::heading(level));
            let start = if body.is_empty() {
                text.len()
            } else {
                body.as_ptr() as usize - text.as_ptr() as usize
            };
            let end = start + body.len();
            if start > 0 {
                entry.hidden.push(0..start);
            }
            (body, start, end)
        } else {
            (text, 0, text.len())
        };
        let inline_body = if !is_definition_line(text) {
            Some((body, start, false))
        } else {
            footnote_definition_body_offset(text).map(|offset| (&text[offset..], offset, true))
        };
        if let Some((inline_slice, inline_start, keep_prefix)) = inline_body {
            let mut styled = SourceMarkdownInline {
                hidden: &mut entry.hidden,
                spans: &mut inline.spans,
                has_objects: false,
            };
            parse_markdown_inline_into(
                inline_slice,
                inline_start,
                &InlineStyle::default(),
                config,
                &links,
                &mut styled,
            );
            if styled.has_objects && !keep_prefix {
                let mut mapping = SourceTextMap {
                    source: source.lines()[line].clone(),
                    substitutions: Vec::new(),
                    hidden: Vec::new(),
                };
                let content = project_source_inline(text, start..end, config, &links, &mut mapping);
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
        }
        if end < text.len() {
            entry.hidden.push(end..text.len());
        }
        if !entry.hidden.is_empty() || heading.is_some() {
            projection.lines.push(entry);
        }
        if !inline.spans.is_empty() {
            projection.inline_styles.push(inline);
        }
        line += 1;
    }
    projection
}

fn project_source_special_block(
    lines: &[&str],
    line: usize,
    presentation: &MarkdownSourcePresentation,
) -> Option<SourceBlockPresentation> {
    let trimmed = lines[line].trim();
    let (block, len, interaction) = if let Some(rest) = trimmed
        .strip_prefix("$$")
        .filter(|_| presentation.config.math_expressions)
    {
        let (body, len) = if rest.is_empty() {
            let close = lines[line + 1..]
                .iter()
                .position(|line| line.trim() == "$$")?
                + line
                + 1;
            (lines[line + 1..close].join("\n"), close - line + 1)
        } else {
            (rest.strip_suffix("$$")?.trim().to_owned(), 1)
        };
        (
            BlockNode::new(
                BlockId(0),
                BlockKind::leaf::<EquationBlockSpec>(EquationBlockData::new(body)),
                BlockStyle::default().with_spacing(Some(8.0), Some(10.0)),
            ),
            len,
            presentation.fence_interaction,
        )
    } else if is_horizontal_rule(trimmed) {
        (
            BlockNode::new(
                BlockId(0),
                BlockKind::horizontal_rule(),
                BlockStyle::default().with_spacing(Some(10.0), Some(10.0)),
            ),
            1,
            SourceBlockInteraction::CollapseOnFocus,
        )
    } else {
        return None;
    };
    Some(SourceBlockPresentation {
        lines: line..line + len,
        block,
        interaction,
        mapping: SourceBlockMapping::Opaque,
    })
}

pub(super) fn parse_source_heading(text: &str) -> Option<(u8, &str)> {
    let text = text.trim_start();
    let (level, body) = parse_atx_heading(text)?;
    text.as_bytes()
        .get(usize::from(level))
        .is_some_and(|byte| matches!(byte, b' ' | b'\t'))
        .then_some((level, body))
}

pub(super) fn quote_prefix(text: &str) -> &str {
    let mut body = text;
    while let Some(after) = body
        .trim_start_matches([' ', '\t'])
        .strip_prefix('>')
        .and_then(|after| after.strip_prefix([' ', '\t']))
    {
        body = after;
    }
    &text[..text.len() - body.len()]
}

fn footnote_definition_body_offset(line: &str) -> Option<usize> {
    parse_footnote_definition(&[line])?;
    let colon = line.find("]:")?;
    let after_colon = colon + 2;
    let rest = line.get(after_colon..)?;
    let skipped = if rest.starts_with(' ') {
        1
    } else {
        rest.bytes().take_while(|&byte| byte == b'\t').count()
    };
    Some(after_colon + skipped)
}
