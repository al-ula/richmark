use super::super::inline::project_source_inline;
use super::super::links::MarkdownLinkContext;
use super::super::{MarkdownCodecConfig, MarkdownSourcePresentation};
use super::edits::{
    is_code_fence_close, looks_like_table_row, parse_atx_heading, parse_code_fence_open,
    parse_table_separator,
};
use super::paragraphs::{
    code_fence_language_range, is_source_paragraph_continuation, is_source_paragraph_line,
    source_paragraph_break, split_table_row_ranges,
};
use crate::frontmatter::FrontmatterSpec;
use gpui_rich::model::block::{
    BlockKind, BlockNode, ColumnSpec, Document, TableBlock, TableBorderStyle, TableCell, TableRow,
};
use gpui_rich::model::extensions::equation::EquationBlockSpec;
use gpui_rich::model::extensions::mermaid::MermaidSpec;
use gpui_rich::model::inline::InlineContent;
use gpui_rich::model::source::{
    SourceBlockMapping, SourceBlockPresentation, SourceBuffer, SourceChange, SourceEdit,
    SourceTextMap,
};
use gpui_rich::model::style::{BlockStyle, TextAlign};
use std::ops::Range;

fn match_html_br_tag(input: &str) -> Option<usize> {
    let bytes = input.as_bytes();
    if bytes.len() < 4
        || bytes[0] != b'<'
        || !bytes[1].eq_ignore_ascii_case(&b'b')
        || !bytes[2].eq_ignore_ascii_case(&b'r')
    {
        return None;
    }
    let mut index = 3;
    while bytes
        .get(index)
        .is_some_and(|byte| matches!(byte, b' ' | b'\t'))
    {
        index += 1;
    }
    if bytes.get(index) == Some(&b'/') {
        index += 1;
    }
    (bytes.get(index) == Some(&b'>')).then_some(index + 1)
}

fn project_source_table_cell(
    cell_text: &str,
    range: Range<usize>,
    config: MarkdownCodecConfig,
    links: &MarkdownLinkContext,
) -> (InlineContent, SourceTextMap) {
    let mut projected = String::with_capacity(cell_text.len());
    let mut substitutions = Vec::new();
    let mut cursor = 0;
    let mut copied_from = 0;
    let mut in_code = false;
    while let Some(rest) = cell_text.get(cursor..).filter(|rest| !rest.is_empty()) {
        if rest.starts_with("\\|") {
            projected.push_str(&cell_text[copied_from..cursor]);
            let insert_at = projected.len();
            projected.push('|');
            substitutions.push(SourceChange {
                old: range.start + cursor..range.start + cursor + 2,
                new: insert_at..projected.len(),
            });
            cursor += 2;
            copied_from = cursor;
        } else if !in_code && let Some(br_len) = match_html_br_tag(rest) {
            projected.push_str(&cell_text[copied_from..cursor]);
            let insert_at = projected.len();
            projected.push('\n');
            substitutions.push(SourceChange {
                old: range.start + cursor..range.start + cursor + br_len,
                new: insert_at..projected.len(),
            });
            cursor += br_len;
            copied_from = cursor;
        } else {
            if rest.starts_with('`') {
                in_code = !in_code;
            }
            let Some(character) = rest.chars().next() else {
                break;
            };
            cursor += character.len_utf8();
        }
    }
    projected.push_str(&cell_text[copied_from..]);
    let mut mapping = SourceTextMap {
        source: range,
        substitutions,
        hidden: Vec::new(),
    };
    let content =
        project_source_inline(&projected, 0..projected.len(), config, links, &mut mapping);
    (content, mapping)
}

#[allow(clippy::too_many_arguments)]
fn build_source_table_row(
    source: &SourceBuffer,
    line_index: usize,
    alignments: &[TextAlign],
    col_count: usize,
    is_header: bool,
    config: MarkdownCodecConfig,
    links: &MarkdownLinkContext,
    document: &mut Document,
) -> (TableRow, Vec<SourceTextMap>) {
    let line_range = source.lines().get(line_index).cloned().unwrap_or(0..0);
    let line_text = source.text().get(line_range.clone()).unwrap_or("");
    let raw_ranges = split_table_row_ranges(line_text, line_range.start);
    let fallback_offset = raw_ranges.last().map_or(line_range.end, |range| range.end);
    let mut cells = Vec::with_capacity(col_count);
    let mut cell_maps = Vec::with_capacity(col_count);
    for col in 0..col_count {
        let range = raw_ranges
            .get(col)
            .cloned()
            .unwrap_or(fallback_offset..fallback_offset);
        let cell_text = source.text().get(range.clone()).unwrap_or("");
        let (content, mapping) = project_source_table_cell(cell_text, range, config, links);
        let align = alignments.get(col).copied().unwrap_or(TextAlign::Left);
        let cell_id = document.alloc_block_id();
        let para_id = document.alloc_block_id();
        cells.push(TableCell::simple(
            cell_id,
            vec![BlockNode::new(
                para_id,
                BlockKind::paragraph(content),
                BlockStyle::default().with_align(align),
            )],
        ));
        cell_maps.push(mapping);
    }
    (TableRow { is_header, cells }, cell_maps)
}

fn source_table_columns(row: &str) -> Option<usize> {
    let row = row.trim();
    let leading = row.starts_with('|');
    let mut pipes = 0;
    let mut trailing = false;
    let mut escaped = false;
    for (index, byte) in row.bytes().enumerate() {
        if escaped {
            escaped = false;
        } else if byte == b'\\' {
            escaped = true;
        } else if byte == b'|' {
            pipes += 1;
            trailing = index + 1 == row.len();
        }
    }
    if pipes == 0 || (leading && (pipes < 2 || !trailing)) {
        return None;
    }
    Some(pipes + 1 - usize::from(leading) - usize::from(trailing))
}

pub(in crate::markdown::codec) fn source_table_alignments(
    header: &str,
    separator: Option<&str>,
    first_body_row: Option<&str>,
) -> Option<Vec<TextAlign>> {
    let columns = source_table_columns(header)?;
    if source_table_columns(first_body_row?)? != columns {
        return None;
    }
    let alignments = parse_table_separator(separator?.trim())?;
    (alignments.len() == columns).then_some(alignments)
}

pub(in crate::markdown::codec) fn repair_pasted_markdown_table(text: &str) -> Option<String> {
    if !text.contains('|') || !text.contains(['\n', '\r']) {
        return None;
    }
    let source = SourceBuffer::new(text.to_owned());
    let lines = source.lines();
    let has_text = |line: &Range<usize>| !text[line.clone()].trim().is_empty();
    let start = lines.iter().position(has_text)?;
    let end = lines.iter().rposition(has_text)? + 1;
    let table = lines.get(start..end)?;
    let [header, separator, _, ..] = table else {
        return None;
    };
    let alignments = parse_table_separator(text[separator.clone()].trim())?;
    if !looks_like_table_row(&text[header.clone()])
        || !table[2..]
            .iter()
            .all(|line| looks_like_table_row(&text[line.clone()]))
    {
        return None;
    }
    let cells: Vec<_> = table
        .iter()
        .map(|line| split_table_row_ranges(&text[line.clone()], line.start))
        .collect();
    let columns = cells.iter().map(Vec::len).max()?.max(alignments.len());

    let mut repaired = None;
    let mut copied = 0;
    for (index, (line, cells)) in table.iter().zip(cells).enumerate() {
        let valid = if index == 1 {
            alignments.len() == columns
        } else {
            source_table_columns(&text[line.clone()]) == Some(columns)
        };
        if valid {
            continue;
        }
        let output = repaired.get_or_insert_with(|| String::with_capacity(text.len()));
        output.push_str(&text[copied..line.start]);
        output.push('|');
        for column in 0..columns {
            let cell = cells
                .get(column)
                .map_or(if index == 1 { "---" } else { "" }, |range| {
                    &text[range.clone()]
                });
            output.push(' ');
            output.push_str(cell);
            output.push_str(" |");
        }
        copied = line.end;
    }
    let mut repaired = repaired?;
    repaired.push_str(&text[copied..]);
    Some(repaired)
}

pub(in crate::markdown::codec) fn parse_source_markdown_table(
    source: &SourceBuffer,
    all_lines: &[&str],
    line_index: usize,
    presentation: &MarkdownSourcePresentation,
    links: &MarkdownLinkContext,
    document: &mut Document,
) -> Option<SourceBlockPresentation> {
    let config = presentation.config;
    let lines = all_lines.get(line_index..)?;
    let alignments =
        source_table_alignments(lines.first()?, lines.get(1).copied(), lines.get(2).copied())?;
    let col_count = alignments.len();
    let mut rows = Vec::new();
    let mut row_lines = Vec::new();
    let mut cell_maps = Vec::new();

    let (header_row, header_map) = build_source_table_row(
        source,
        line_index,
        &alignments,
        col_count,
        true,
        config,
        links,
        document,
    );
    rows.push(header_row);
    row_lines.push(line_index);
    cell_maps.push(header_map);

    for (offset, _) in lines
        .iter()
        .skip(2)
        .take_while(|row| source_table_columns(row) == Some(col_count))
        .enumerate()
    {
        let abs_line = line_index + 2 + offset;
        let (body_row, body_map) = build_source_table_row(
            source,
            abs_line,
            &alignments,
            col_count,
            false,
            config,
            links,
            document,
        );
        rows.push(body_row);
        row_lines.push(abs_line);
        cell_maps.push(body_map);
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
    Some(SourceBlockPresentation {
        lines: line_index..line_index + len,
        block,
        interaction: presentation.table_interaction,
        mapping: SourceBlockMapping::Table {
            row_lines,
            cells: cell_maps,
        },
    })
}

fn replace_fence_body_edits(
    source: &SourceBuffer,
    lines: Range<usize>,
    new_body: &str,
) -> Option<Vec<SourceEdit>> {
    let open_range = source.lines().get(lines.start)?;
    let open_text = source.text().get(open_range.clone())?;
    let (fence_char, fence_len, _) = parse_code_fence_open(open_text.trim())?;
    let line_break = source.line_break_at(lines.start);
    let normalized = new_body.replace("\r\n", "\n").replace('\n', line_break);
    let has_closing = lines.end > lines.start + 1
        && source
            .lines()
            .get(lines.end - 1)
            .and_then(|range| source.text().get(range.clone()))
            .is_some_and(|line| is_code_fence_close(line.trim(), fence_char, fence_len));
    if has_closing {
        let close_line = lines.end - 1;
        let body_start = source.lines().get(lines.start + 1)?.start;
        let body_end = source.lines().get(close_line)?.start;
        let replacement = if normalized.is_empty() {
            String::new()
        } else {
            format!("{normalized}{line_break}")
        };
        Some(vec![SourceEdit {
            range: body_start..body_end,
            text: replacement,
        }])
    } else if lines.start + 1 < lines.end {
        let body_start = source.lines().get(lines.start + 1)?.start;
        let body_end = source.lines().get(lines.end - 1)?.end;
        Some(vec![SourceEdit {
            range: body_start..body_end,
            text: normalized,
        }])
    } else {
        let insertion = open_range.end;
        let replacement = if normalized.is_empty() {
            String::new()
        } else {
            format!("{line_break}{normalized}")
        };
        Some(vec![SourceEdit {
            range: insertion..insertion,
            text: replacement,
        }])
    }
}

pub(crate) fn serialize_markdown_source_block(
    source: &SourceBuffer,
    lines: Range<usize>,
    block: &BlockNode,
    presentation: &MarkdownSourcePresentation,
) -> Option<Vec<SourceEdit>> {
    if lines.is_empty() || lines.end > source.lines().len() {
        return None;
    }
    if let Ok(frontmatter) = block.read_data::<FrontmatterSpec>() {
        let close_line = lines.end.checked_sub(1)?;
        if close_line <= lines.start {
            return None;
        }
        let line_break = source.line_break_at(lines.start);
        let normalized = frontmatter
            .source
            .replace("\r\n", "\n")
            .replace('\n', line_break);
        let body_start = source.lines().get(lines.start + 1)?.start;
        let body_end = source.lines().get(close_line)?.start;
        let replacement = if normalized.is_empty() {
            String::new()
        } else {
            format!("{normalized}{line_break}")
        };
        return Some(vec![SourceEdit {
            range: body_start..body_end,
            text: replacement,
        }]);
    }
    for codec in &presentation.custom_fences {
        if let Some(body) = (codec.serialize)(block) {
            return replace_fence_body_edits(source, lines, &body);
        }
    }
    if let Ok(mermaid) = block.read_data::<MermaidSpec>() {
        return replace_fence_body_edits(source, lines, &mermaid.source);
    }
    if let Ok(equation) = block.read_data::<EquationBlockSpec>() {
        let opening = source
            .text()
            .get(source.lines().get(lines.start)?.clone())?;
        if opening.trim_start().starts_with("$$") {
            let mut range = source.lines()[lines.start].clone();
            let separator = source.line_break_at(lines.start);
            let body = equation
                .source
                .replace("\r\n", "\n")
                .replace('\n', separator);
            if lines.len() == 1 && !body.contains(separator) {
                let start = opening.find("$$")? + 2;
                let end = opening.rfind("$$")?;
                return Some(vec![SourceEdit {
                    range: range.start + start..range.start + end,
                    text: body,
                }]);
            }
            if lines.len() > 1 {
                range = source.lines()[lines.start + 1].start..source.lines()[lines.end - 1].start;
                return Some(vec![SourceEdit {
                    range,
                    text: if body.is_empty() {
                        body
                    } else {
                        format!("{body}{separator}")
                    },
                }]);
            }
            return Some(vec![SourceEdit {
                range,
                text: format!("$${separator}{body}{separator}$$"),
            }]);
        }
        return replace_fence_body_edits(source, lines, &equation.source);
    }
    if let Some(code_data) = block.kind().code_block_data()
        && let Some(content) = block.kind().inline_content()
    {
        let open_range = source.lines().get(lines.start)?;
        let open_text = source.text().get(open_range.clone())?;
        let (_, fence_len, _) = parse_code_fence_open(open_text.trim())?;
        let language_range = code_fence_language_range(open_text, open_range.start, fence_len);
        let mut edits = Vec::new();
        edits.push(SourceEdit {
            range: language_range,
            text: code_data.language.clone().unwrap_or_default(),
        });
        if let Some(body_edits) = replace_fence_body_edits(source, lines, &content.text) {
            edits.extend(body_edits);
        }
        return Some(edits);
    }
    None
}

pub(in crate::markdown::codec) fn find_markdown_table_containing(
    source: &SourceBuffer,
    target_line: usize,
) -> Option<(usize, usize, usize)> {
    let lines: Vec<&str> = source
        .lines()
        .iter()
        .map(|range| &source.text()[range.clone()])
        .collect();
    let mut line = 0;
    while let Some(&text) = lines.get(line) {
        let trimmed = text.trim();
        if let Some((fence_char, fence_len, _)) = parse_code_fence_open(trimmed) {
            let body = lines.get(line + 1..).unwrap_or(&[]);
            let close = body
                .iter()
                .position(|candidate| is_code_fence_close(candidate.trim(), fence_char, fence_len));
            line += close.map_or(lines.len() - line, |end| end + 2);
            continue;
        }
        if parse_atx_heading(trimmed).is_none()
            && !trimmed.starts_with('>')
            && let Some(alignments) = source_table_alignments(
                text,
                lines.get(line + 1).copied(),
                lines.get(line + 2).copied(),
            )
        {
            let col_count = alignments.len();
            let body_count = lines
                .get(line + 2..)
                .unwrap_or(&[])
                .iter()
                .take_while(|row| source_table_columns(row) == Some(col_count))
                .count();
            let end = line + 2 + body_count;
            if target_line >= line && target_line < end {
                return Some((line, end, col_count));
            }
            line = end;
            continue;
        }
        line += 1;
    }
    None
}

pub(in crate::markdown::codec) fn table_column_at_offset(
    source: &SourceBuffer,
    line_index: usize,
    offset: usize,
) -> usize {
    let Some(line_range) = source.lines().get(line_index) else {
        return 0;
    };
    let Some(line_text) = source.text().get(line_range.clone()) else {
        return 0;
    };
    let ranges = split_table_row_ranges(line_text, line_range.start);
    for (col, range) in ranges.iter().enumerate() {
        if offset <= range.end {
            return col;
        }
    }
    ranges.len().saturating_sub(1)
}

pub(in crate::markdown::codec) fn table_pipe_positions(
    line: &str,
    line_start: usize,
) -> Vec<usize> {
    let mut positions = Vec::new();
    let mut escaped = false;
    for (offset, ch) in line.char_indices() {
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '|' {
            positions.push(line_start + offset);
        }
    }
    positions
}

pub(in crate::markdown::codec) fn split_at_source_line_break(
    source: &SourceBuffer,
    line: usize,
    offset: usize,
    config: MarkdownCodecConfig,
    split_paragraph: bool,
) -> Option<SourceEdit> {
    let text = source.text();
    for next_line in [line, line + 1] {
        let Some(previous) = next_line
            .checked_sub(1)
            .and_then(|line| source.lines().get(line))
        else {
            continue;
        };
        let Some(next) = source.lines().get(next_line) else {
            continue;
        };
        let previous_text = text.get(previous.clone())?;
        let next_text = text.get(next.clone())?;
        let (end, kind) = source_paragraph_break(previous_text);
        let indent = next_text.len() - next_text.trim_start_matches([' ', '\t']).len();
        if !(previous.start + end..=next.start + indent).contains(&offset)
            || !is_source_paragraph_line(previous_text, config)
            || !is_source_paragraph_continuation(next_text, config)
            || source_table_alignments(
                next_text,
                source
                    .lines()
                    .get(next_line + 1)
                    .map(|range| &text[range.clone()]),
                source
                    .lines()
                    .get(next_line + 2)
                    .map(|range| &text[range.clone()]),
            )
            .is_some()
        {
            continue;
        }
        let separator = source.line_break_at(next_line - 1);
        if !split_paragraph {
            let start = previous.start + end;
            let range = start..offset.max(next.start);
            return Some(SourceEdit {
                text: text[range.clone()].to_owned(),
                range,
            });
        }
        let start = if kind == '\n' {
            previous.start + end
        } else {
            offset.min(previous.end)
        };
        let end = offset.max(next.start);
        return Some(SourceEdit {
            range: start..end,
            text: format!(
                "{}{separator}{separator}{}",
                if kind == '\n' {
                    ""
                } else {
                    &text[start..previous.end]
                },
                &text[next.start..end]
            ),
        });
    }
    None
}
