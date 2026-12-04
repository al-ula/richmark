use super::super::blocks::{
    parse_source_heading, quote_prefix, strip_fence_body_indent, strip_up_to_three_spaces,
};
use super::super::inline::project_source_inline;
use super::super::links::{
    MarkdownLinkContext, is_definition_line, parse_footnote_definition,
    parse_link_reference_definition,
};
use super::super::{MarkdownCodecConfig, MarkdownSourcePresentation};
use super::edits::{
    build_markdown_table_row, is_code_fence_close, is_horizontal_rule, looks_like_table_row,
    parse_code_fence_open, parse_list_item_line, parse_table_separator, split_table_row,
};
use super::tables::source_table_alignments;
use gpui_rich::model::block::{
    BlockId, BlockKind, BlockNode, ColumnSpec, Document, ListId, TableBlock, TableBorderStyle,
};
use gpui_rich::model::extensions::equation::{EquationBlockData, EquationBlockSpec};
use gpui_rich::model::extensions::mermaid::{MermaidData, MermaidSpec};
use gpui_rich::model::inline::InlineContent;
use gpui_rich::model::source::{
    SourceBlockInteraction, SourceBlockMapping, SourceBlockPresentation, SourceBuffer,
    SourceChange, SourceTextMap,
};
use gpui_rich::model::style::{BlockStyle, StyleId};
use std::ops::Range;

pub(in crate::markdown::codec) fn project_source_quote(
    source: &SourceBuffer,
    lines: &[&str],
    start: usize,
    presentation: &MarkdownSourcePresentation,
    links: &MarkdownLinkContext,
) -> Option<SourceBlockPresentation> {
    let mut quoted = Vec::new();
    for &text in &lines[start..] {
        let prefix = quote_prefix(text);
        if prefix.is_empty() {
            break;
        }
        quoted.push((
            prefix.bytes().filter(|&byte| byte == b'>').count(),
            &text[prefix.len()..],
        ));
    }
    if quoted.is_empty() {
        return None;
    }
    let mut maps = Vec::new();
    let block = build_source_quote(source, &quoted, start, 1, presentation, links, &mut maps);
    Some(SourceBlockPresentation {
        lines: start..start + quoted.len(),
        block,
        interaction: SourceBlockInteraction::Interactive,
        mapping: SourceBlockMapping::TextLeaves(maps),
    })
}

fn build_source_quote(
    source: &SourceBuffer,
    quoted: &[(usize, &str)],
    start: usize,
    depth: usize,
    presentation: &MarkdownSourcePresentation,
    links: &MarkdownLinkContext,
    maps: &mut Vec<SourceTextMap>,
) -> BlockNode {
    let mut children = Vec::new();
    let mut index = 0;
    while let Some(&(level, body)) = quoted.get(index) {
        let mut end = index + 1;
        if level > depth {
            while quoted.get(end).is_some_and(|&(level, _)| level > depth) {
                end += 1;
            }
            children.push(build_source_quote(
                source,
                &quoted[index..end],
                start + index,
                depth + 1,
                presentation,
                links,
                maps,
            ));
        } else if let Some((heading_level, heading_body)) = parse_source_heading(body) {
            let line_range = source.lines()[start + index].clone();
            let line_text = &source.text()[line_range.clone()];
            let body_start = if heading_body.is_empty() {
                line_text.len()
            } else {
                heading_body.as_ptr() as usize - line_text.as_ptr() as usize
            };
            let body_end = body_start + heading_body.len();
            let mut map = SourceTextMap {
                source: line_range,
                substitutions: Vec::new(),
                hidden: Vec::new(),
            };
            let content = project_source_inline(
                line_text,
                body_start..body_end,
                presentation.config,
                links,
                &mut map,
            );
            maps.push(map);
            children.push(BlockNode::new(
                BlockId(0),
                BlockKind::heading(heading_level, false, content),
                BlockStyle::named(StyleId::heading(heading_level)),
            ));
        } else if let Some(item) = parse_list_item_line(body) {
            let (content, map) = build_source_paragraph(
                source,
                start + index..start + index + 1,
                |_| item.body,
                presentation,
                links,
            );
            maps.push(map);
            children.push(BlockNode::new(
                BlockId(0),
                BlockKind::list_item(
                    ListId(depth as u64 + 1),
                    item.kind,
                    item.indent_level,
                    item.checked,
                    content,
                ),
                BlockStyle::default()
                    .with_indent(24.0 * (f32::from(item.indent_level) + 1.0), 0.0)
                    .with_spacing(None, Some(4.0)),
            ));
        } else {
            if presentation.paragraph_mode && !body.trim().is_empty() {
                while quoted.get(end).is_some_and(|&(level, body)| {
                    level == depth
                        && !body.trim().is_empty()
                        && parse_source_heading(body).is_none()
                        && parse_list_item_line(body).is_none()
                }) {
                    end += 1;
                }
            }
            let (content, map) = build_source_paragraph(
                source,
                start + index..start + end,
                |line| quoted[line - start].1,
                presentation,
                links,
            );
            maps.push(map);
            children.push(BlockNode::new(
                BlockId(0),
                BlockKind::paragraph(content),
                BlockStyle::default(),
            ));
        }
        index = end;
    }
    BlockNode::new(
        BlockId(0),
        BlockKind::blockquote(children),
        BlockStyle::default()
            .with_indent(16.0, 0.0)
            .with_spacing(Some(6.0), Some(10.0)),
    )
}

pub(in crate::markdown::codec) fn is_source_paragraph_line(
    text: &str,
    config: MarkdownCodecConfig,
) -> bool {
    !text.starts_with('\t')
        && !text.starts_with("    ")
        && is_source_paragraph_continuation(text, config)
}

pub(in crate::markdown::codec) fn is_source_paragraph_continuation(
    text: &str,
    config: MarkdownCodecConfig,
) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty()
        && parse_source_heading(text).is_none()
        && parse_code_fence_open(trimmed).is_none()
        && !is_horizontal_rule(trimmed)
        && !trimmed.starts_with('|')
        && !trimmed.starts_with('>')
        && !trimmed.starts_with("<!--")
        && !trimmed.bytes().all(|byte| matches!(byte, b'=' | b'-'))
        && !(config.math_expressions && trimmed.starts_with("$$"))
        && parse_list_item_line(text).is_none()
        && !is_definition_line(text)
}

pub(in crate::markdown::codec) fn source_paragraph_break(text: &str) -> (usize, char) {
    if text.ends_with("  ") {
        (text.trim_end_matches([' ', '\t']).len(), '\n')
    } else if !text
        .bytes()
        .rev()
        .take_while(|&byte| byte == b'\\')
        .count()
        .is_multiple_of(2)
    {
        (text.len() - 1, '\n')
    } else {
        (text.trim_end_matches([' ', '\t']).len(), ' ')
    }
}

pub(in crate::markdown::codec) fn project_source_paragraph(
    source: &SourceBuffer,
    lines: &[&str],
    start: usize,
    presentation: &MarkdownSourcePresentation,
    links: &MarkdownLinkContext,
) -> Option<SourceBlockPresentation> {
    let config = presentation.config;
    let mut end = start + 1;
    while let Some(&next) = lines.get(end) {
        if next.is_empty()
            && end + 1 == lines.len()
            && source_paragraph_break(lines[end - 1]).1 == '\n'
        {
            // Keep a caret stop after a trailing hard break without consuming a separator.
            end += 1;
            break;
        }
        if !is_source_paragraph_continuation(next, config)
            || parse_link_reference_definition(&lines[end..]).is_some()
            || parse_footnote_definition(&lines[end..]).is_some()
            || source_table_alignments(
                next,
                lines.get(end + 1).copied(),
                lines.get(end + 2).copied(),
            )
            .is_some()
        {
            break;
        }
        end += 1;
    }
    if end == start + 1 {
        return None;
    }

    let (content, mapping) =
        build_source_paragraph(source, start..end, |line| lines[line], presentation, links);
    Some(SourceBlockPresentation {
        lines: start..end,
        block: BlockNode::new(
            BlockId(0),
            BlockKind::paragraph(content),
            BlockStyle::default(),
        ),
        interaction: SourceBlockInteraction::Interactive,
        mapping: SourceBlockMapping::Text(mapping),
    })
}

pub(in crate::markdown::codec) fn build_source_paragraph<'a>(
    source: &SourceBuffer,
    lines: Range<usize>,
    body: impl Fn(usize) -> &'a str,
    presentation: &MarkdownSourcePresentation,
    links: &MarkdownLinkContext,
) -> (InlineContent, SourceTextMap) {
    let start = lines.start;
    let end = lines.end;
    let source_range = source.lines()[start].start..source.lines()[end - 1].end;
    let mut projected = String::with_capacity(source_range.len());
    let mut substitutions = Vec::with_capacity(end - start - 1);
    let mut copied_from = source.lines()[start].end - body(start).len();
    if copied_from != source_range.start {
        substitutions.push(SourceChange {
            old: source_range.start..copied_from,
            new: 0..0,
        });
    }
    for line in start..end - 1 {
        let text = body(line);
        let (trimmed_len, separator) = source_paragraph_break(text);
        let break_start = source.lines()[line].end - text.len() + trimmed_len;
        let continuation = body(line + 1);
        let indent = continuation.len() - continuation.trim_start_matches([' ', '\t']).len();
        let break_end = source.lines()[line + 1].end - continuation.len() + indent;
        projected.push_str(&source.text()[copied_from..break_start]);
        let insert_at = projected.len();
        projected.push(if presentation.show_soft_breaks {
            '\n'
        } else {
            separator
        });
        substitutions.push(SourceChange {
            old: break_start..break_end,
            new: insert_at..projected.len(),
        });
        copied_from = break_end;
    }
    projected.push_str(&source.text()[copied_from..source_range.end]);

    let mut mapping = SourceTextMap {
        source: source_range,
        substitutions,
        hidden: Vec::new(),
    };
    let content = project_source_inline(
        &projected,
        0..projected.len(),
        presentation.config,
        links,
        &mut mapping,
    );
    (content, mapping)
}

pub(in crate::markdown::codec) fn code_fence_language_range(
    line_text: &str,
    line_start: usize,
    fence_len: usize,
) -> Range<usize> {
    let leading_ws = line_text.len() - line_text.trim_start().len();
    let after_fence = leading_ws + fence_len;
    let rest = line_text.get(after_fence..).unwrap_or("");
    let ws_before_lang = rest.len() - rest.trim_start().len();
    let lang_start_local = after_fence + ws_before_lang;
    let lang_rest = line_text.get(lang_start_local..).unwrap_or("");
    let lang_len = lang_rest.split_whitespace().next().map_or(0, str::len);
    if lang_len == 0 {
        let insertion = line_start + after_fence;
        insertion..insertion
    } else {
        let start = line_start + lang_start_local;
        start..start + lang_len
    }
}

pub(in crate::markdown::codec) fn parse_markdown_fence(
    lines: &[&str],
    config: MarkdownCodecConfig,
    document: &mut Document,
) -> Option<(BlockNode, usize)> {
    let (stripped_open, indent_spaces) = strip_up_to_three_spaces(lines.first()?)?;
    let (fence_char, fence_len, language) = parse_code_fence_open(stripped_open)?;
    let body = &lines[1..];
    let close = body.iter().position(|line| {
        strip_up_to_three_spaces(line)
            .is_some_and(|(rest, _)| is_code_fence_close(rest.trim_end(), fence_char, fence_len))
    });
    let text = body[..close.unwrap_or(body.len())]
        .iter()
        .map(|line| strip_fence_body_indent(line, indent_spaces))
        .collect::<Vec<_>>()
        .join("\n");
    let (kind, style) = match language.as_deref() {
        Some(language) if config.mermaid_fences && language.eq_ignore_ascii_case("mermaid") => (
            BlockKind::leaf::<MermaidSpec>(MermaidData::new(text)),
            BlockStyle::default().with_spacing(Some(6.0), Some(10.0)),
        ),
        Some(language) if config.math_expressions && language.eq_ignore_ascii_case("math") => (
            BlockKind::leaf::<EquationBlockSpec>(EquationBlockData::new(text)),
            BlockStyle::default().with_spacing(Some(8.0), Some(10.0)),
        ),
        _ => (
            BlockKind::code_block(language, InlineContent::plain(text)),
            BlockStyle::named(StyleId::CODE_BLOCK),
        ),
    };
    Some((
        BlockNode::new(document.alloc_block_id(), kind, style),
        close.map_or(lines.len(), |end| end + 2),
    ))
}

pub(in crate::markdown::codec) fn parse_markdown_table(
    lines: &[&str],
    config: MarkdownCodecConfig,
    links: &MarkdownLinkContext,
    document: &mut Document,
) -> Option<(BlockNode, usize)> {
    let header = lines.first()?.trim();
    if !looks_like_table_row(header) {
        return None;
    }
    let alignments = parse_table_separator(lines.get(1)?.trim())?;
    let header_cells = split_table_row(header);
    if header_cells.len() != alignments.len() {
        return None;
    }
    let col_count = alignments.len().max(1);
    let mut rows = vec![build_markdown_table_row(
        &header_cells,
        &alignments,
        col_count,
        true,
        config,
        links,
        document,
    )];
    for row in lines[2..]
        .iter()
        .map(|line| line.trim())
        .take_while(|line| looks_like_table_row(line))
    {
        rows.push(build_markdown_table_row(
            &split_table_row(row),
            &alignments,
            col_count,
            false,
            config,
            links,
            document,
        ));
    }
    let len = rows.len() + 1;
    let block = BlockNode::new(
        document.alloc_block_id(),
        BlockKind::table(TableBlock {
            columns: vec![ColumnSpec::Auto; col_count],
            rows,
            column_kinds: Default::default(),
            border_style: TableBorderStyle::default(),
        }),
        BlockStyle::default(),
    );
    Some((block, len))
}

pub(in crate::markdown::codec) fn parse_source_markdown_fence(
    source: &SourceBuffer,
    all_lines: &[&str],
    line_index: usize,
    presentation: &MarkdownSourcePresentation,
    document: &mut Document,
) -> Option<SourceBlockPresentation> {
    let config = presentation.config;
    let lines = all_lines.get(line_index..)?;
    let opening_line = *lines.first()?;
    let (stripped_open, indent_spaces) = strip_up_to_three_spaces(opening_line)?;
    let (fence_char, fence_len, language) = parse_code_fence_open(stripped_open)?;
    let body = lines.get(1..).unwrap_or(&[]);
    let close = body.iter().position(|line| {
        strip_up_to_three_spaces(line)
            .is_some_and(|(rest, _)| is_code_fence_close(rest.trim_end(), fence_char, fence_len))
    });
    let body_line_count = close.unwrap_or(body.len());
    let len = close.map_or(lines.len(), |end| end + 2);
    let text = body
        .get(..body_line_count)
        .unwrap_or(&[])
        .iter()
        .map(|line| strip_fence_body_indent(line, indent_spaces))
        .collect::<Vec<_>>()
        .join("\n");

    if let Some(language_name) = language.as_deref() {
        for codec in &presentation.custom_fences {
            if codec.language.eq_ignore_ascii_case(language_name)
                && let Some(block) = (codec.parse)(document.alloc_block_id(), &text)
            {
                return Some(SourceBlockPresentation {
                    lines: line_index..line_index + len,
                    block,
                    interaction: codec.interaction,
                    mapping: SourceBlockMapping::Opaque,
                });
            }
        }
    }

    match language.as_deref() {
        Some(language_name)
            if config.mermaid_fences && language_name.eq_ignore_ascii_case("mermaid") =>
        {
            let block = BlockNode::new(
                document.alloc_block_id(),
                BlockKind::leaf::<MermaidSpec>(MermaidData::new(text)),
                BlockStyle::default().with_spacing(Some(6.0), Some(10.0)),
            );
            Some(SourceBlockPresentation {
                lines: line_index..line_index + len,
                block,
                interaction: presentation.fence_interaction,
                mapping: SourceBlockMapping::Opaque,
            })
        }
        Some(language_name)
            if config.math_expressions && language_name.eq_ignore_ascii_case("math") =>
        {
            let block = BlockNode::new(
                document.alloc_block_id(),
                BlockKind::leaf::<EquationBlockSpec>(EquationBlockData::new(text)),
                BlockStyle::default().with_spacing(Some(8.0), Some(10.0)),
            );
            Some(SourceBlockPresentation {
                lines: line_index..line_index + len,
                block,
                interaction: presentation.fence_interaction,
                mapping: SourceBlockMapping::Opaque,
            })
        }
        _ => {
            let open_range = source.lines().get(line_index)?;
            let language_range =
                code_fence_language_range(opening_line, open_range.start, fence_len);
            let body_lines = source
                .lines()
                .get(line_index + 1..line_index + 1 + body_line_count)
                .unwrap_or(&[])
                .iter()
                .map(|range| {
                    let line_text = source.text().get(range.clone()).unwrap_or("");
                    let stripped = strip_fence_body_indent(line_text, indent_spaces);
                    let prefix = line_text.len() - stripped.len();
                    range.start + prefix..range.end
                })
                .collect();
            let closing_line = close.map(|end| line_index + 1 + end);
            let block = BlockNode::new(
                document.alloc_block_id(),
                BlockKind::code_block(language, InlineContent::plain(text)),
                BlockStyle::named(StyleId::CODE_BLOCK),
            );
            Some(SourceBlockPresentation {
                lines: line_index..line_index + len,
                block,
                interaction: presentation.code_block_interaction,
                mapping: SourceBlockMapping::CodeBlock {
                    language: language_range,
                    body_lines,
                    closing_line,
                },
            })
        }
    }
}

pub(in crate::markdown::codec) fn split_table_row_ranges(
    line: &str,
    line_start: usize,
) -> Vec<Range<usize>> {
    let trim_start = line.len() - line.trim_start().len();
    let trim_end = line.trim_end().len();
    if trim_start >= trim_end {
        return Vec::new();
    }
    let trimmed = &line[trim_start..trim_end];
    let inner_start_rel = if trimmed.starts_with('|') { 1 } else { 0 };
    let inner_end_rel = if trimmed.len() > inner_start_rel && trimmed.ends_with('|') {
        let mut backslashes = 0usize;
        for byte in trimmed[..trimmed.len() - 1].bytes().rev() {
            if byte == b'\\' {
                backslashes += 1;
            } else {
                break;
            }
        }
        if backslashes.is_multiple_of(2) {
            trimmed.len() - 1
        } else {
            trimmed.len()
        }
    } else {
        trimmed.len()
    };
    let inner = &trimmed[inner_start_rel..inner_end_rel];
    let base = line_start + trim_start + inner_start_rel;
    let mut ranges = Vec::new();
    let mut seg_start = 0usize;
    let mut escaped = false;
    let push_cell_range = |ranges: &mut Vec<Range<usize>>, start: usize, end: usize| {
        let segment = &inner[start..end];
        let mut cell_start = start;
        let mut cell_end = end;
        if segment.starts_with(' ') && cell_start < cell_end {
            cell_start += 1;
        }
        if inner[cell_start..cell_end].ends_with(' ') && cell_start < cell_end {
            cell_end -= 1;
        }
        ranges.push(base + cell_start..base + cell_end);
    };
    for (byte_offset, ch) in inner.char_indices() {
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '|' {
            push_cell_range(&mut ranges, seg_start, byte_offset);
            seg_start = byte_offset + 1;
        }
    }
    push_cell_range(&mut ranges, seg_start, inner.len());
    ranges
}
