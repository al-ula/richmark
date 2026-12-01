use gpui_rich::model::{
    block::ListKind,
    command::{MarkKind, RichCommand},
    extensions::{
        equation::{InsertEquationBlock, InsertInlineEquation},
        mermaid::{InsertFlowchartDiagram, InsertMermaidDiagram},
    },
    source::{SourceBuffer, SourceEdit},
};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ParsedListKind {
    Bullet,
    Checklist,
    Ordered,
}

#[derive(Clone, Copy, Debug)]
struct ParsedListMarker {
    kind: ParsedListKind,
    indent_bytes: usize,
    marker_end: usize,
}

fn leading_spaces_up_to_three(line: &str) -> usize {
    line.bytes()
        .take(3)
        .take_while(|&byte| byte == b' ')
        .count()
}

fn parse_fence_opener(line: &str) -> Option<(u8, usize)> {
    let indent = leading_spaces_up_to_three(line);
    let rest = line.get(indent..)?;
    let fence_char = *rest.as_bytes().first()?;
    if !matches!(fence_char, b'`' | b'~') {
        return None;
    }
    let fence_len = rest.bytes().take_while(|&byte| byte == fence_char).count();
    if fence_len < 3 {
        return None;
    }
    let info = rest.get(fence_len..)?;
    if fence_char == b'`' && info.contains('`') {
        return None;
    }
    Some((fence_char, fence_len))
}

fn is_fence_closer(line: &str, fence_char: u8, min_len: usize) -> bool {
    let indent = leading_spaces_up_to_three(line);
    let Some(rest) = line.get(indent..) else {
        return false;
    };
    let fence_len = rest.bytes().take_while(|&byte| byte == fence_char).count();
    if fence_len < min_len {
        return false;
    }
    rest.get(fence_len..)
        .is_some_and(|trailing| trailing.bytes().all(|byte| matches!(byte, b' ' | b'\t')))
}

fn parse_atx_heading(line: &str) -> Option<(u8, Range<usize>, Option<Range<usize>>)> {
    let indent = leading_spaces_up_to_three(line);
    let rest = line.get(indent..)?;
    let hashes = rest.bytes().take_while(|&byte| byte == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let after_hashes = rest.get(hashes..)?;
    let whitespace_len = after_hashes
        .bytes()
        .take_while(|&byte| matches!(byte, b' ' | b'\t'))
        .count();
    if whitespace_len == 0 {
        return None;
    }
    let prefix_end = indent + hashes + whitespace_len;
    let level = hashes as u8;

    let trimmed_end = line.trim_end_matches([' ', '\t']).len();
    let trimmed = line.get(..trimmed_end)?;
    let trailing_hashes = trimmed
        .bytes()
        .rev()
        .take_while(|&byte| byte == b'#')
        .count();
    let closing_range = if trailing_hashes > 0 {
        let hashes_start = trimmed_end.saturating_sub(trailing_hashes);
        if hashes_start > prefix_end {
            let before_hashes = line.get(prefix_end..hashes_start)?;
            let separator_len = before_hashes
                .bytes()
                .rev()
                .take_while(|&byte| matches!(byte, b' ' | b'\t'))
                .count();
            if separator_len > 0 {
                Some((hashes_start - separator_len)..line.len())
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    Some((level, 0..prefix_end, closing_range))
}

fn parse_blockquote_prefix(line: &str) -> Option<(usize, usize)> {
    let mut cursor = 0;
    let mut depth = 0;
    while let Some(rest) = line.get(cursor..) {
        let spaces = leading_spaces_up_to_three(rest);
        let Some(after_spaces) = rest.get(spaces..) else {
            break;
        };
        if !after_spaces.starts_with('>') {
            break;
        }
        cursor += spaces + 1;
        depth += 1;
        if let Some(after_marker) = line.get(cursor..)
            && matches!(after_marker.as_bytes().first(), Some(b' ' | b'\t'))
        {
            cursor += 1;
        }
    }
    (depth > 0).then_some((depth, cursor))
}

fn parse_list_marker(line: &str) -> Option<ParsedListMarker> {
    let indent_bytes = line
        .bytes()
        .take_while(|&byte| matches!(byte, b' ' | b'\t'))
        .count();

    let rest = line.get(indent_bytes..)?;
    if let Some(&first) = rest.as_bytes().first()
        && matches!(first, b'-' | b'*' | b'+')
        && matches!(rest.as_bytes().get(1), Some(b' ' | b'\t'))
    {
        let after_bullet = rest.get(2..)?;
        if matches!(
            after_bullet.as_bytes().get(..4),
            Some([b'[', b' ' | b'x' | b'X', b']', b' ' | b'\t'])
        ) {
            return Some(ParsedListMarker {
                kind: ParsedListKind::Checklist,
                indent_bytes,
                marker_end: indent_bytes + 6,
            });
        }
        return Some(ParsedListMarker {
            kind: ParsedListKind::Bullet,
            indent_bytes,
            marker_end: indent_bytes + 2,
        });
    }

    let digit_count = rest
        .bytes()
        .take(9)
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if digit_count > 0
        && matches!(rest.as_bytes().get(digit_count), Some(b'.' | b')'))
        && matches!(rest.as_bytes().get(digit_count + 1), Some(b' ' | b'\t'))
    {
        return Some(ParsedListMarker {
            kind: ParsedListKind::Ordered,
            indent_bytes,
            marker_end: indent_bytes + digit_count + 2,
        });
    }

    None
}

fn selected_line_span(source: &SourceBuffer, selection: &Range<usize>) -> Option<(usize, usize)> {
    let (start_line, _) = source.line_position(selection.start)?;
    let (mut end_line, end_local) = source.line_position(selection.end)?;
    if !selection.is_empty() && end_local == 0 && end_line > start_line {
        end_line -= 1;
    }
    Some((start_line, end_line))
}

pub(super) fn plan_set_heading(
    source: &SourceBuffer,
    selection: Range<usize>,
    level: Option<u8>,
) -> Option<Vec<SourceEdit>> {
    let (start_line, end_line) = selected_line_span(source, &selection)?;
    let replacement =
        level.map(|raw_level| format!("{} ", "#".repeat(raw_level.clamp(1, 6) as usize)));
    let mut edits = Vec::new();

    for line_index in start_line..=end_line {
        let line_range = source.lines().get(line_index)?;
        let line_text = source.text().get(line_range.clone())?;
        let existing_prefix_end =
            parse_atx_heading(line_text).map_or(0, |(_, prefix, _)| prefix.end);
        let next_text = replacement.as_deref().unwrap_or("");
        edits.push(SourceEdit {
            range: line_range.start..(line_range.start + existing_prefix_end),
            text: next_text.to_owned(),
        });
    }

    Some(edits)
}

fn target_parsed_list_kind(kind: ListKind) -> ParsedListKind {
    match kind {
        ListKind::Bullet => ParsedListKind::Bullet,
        ListKind::Checklist => ParsedListKind::Checklist,
        ListKind::Ordered(_) => ParsedListKind::Ordered,
    }
}

pub(super) fn plan_toggle_list(
    source: &SourceBuffer,
    selection: Range<usize>,
    kind: ListKind,
) -> Option<Vec<SourceEdit>> {
    let (start_line, end_line) = selected_line_span(source, &selection)?;
    let target_kind = target_parsed_list_kind(kind);

    let mut all_matching = true;
    for line_index in start_line..=end_line {
        let line_range = source.lines().get(line_index)?;
        let line_text = source.text().get(line_range.clone())?;
        if parse_list_marker(line_text).is_none_or(|marker| marker.kind != target_kind) {
            all_matching = false;
            break;
        }
    }

    let mut edits = Vec::new();
    for (offset, line_index) in (start_line..=end_line).enumerate() {
        let line_range = source.lines().get(line_index)?;
        let line_text = source.text().get(line_range.clone())?;
        let existing = parse_list_marker(line_text);

        if all_matching {
            if let Some(marker) = existing {
                edits.push(SourceEdit {
                    range: (line_range.start + marker.indent_bytes)
                        ..(line_range.start + marker.marker_end),
                    text: String::new(),
                });
            }
        } else {
            let marker_text = match kind {
                ListKind::Bullet => "- ".to_owned(),
                ListKind::Checklist => "- [ ] ".to_owned(),
                ListKind::Ordered(_) => format!("{}. ", offset + 1),
            };
            let (replace_start, replace_end) = match existing {
                Some(marker) => (
                    line_range.start + marker.indent_bytes,
                    line_range.start + marker.marker_end,
                ),
                None => (line_range.start, line_range.start),
            };
            edits.push(SourceEdit {
                range: replace_start..replace_end,
                text: marker_text,
            });
        }
    }

    Some(edits)
}

pub(super) fn plan_toggle_blockquote(
    source: &SourceBuffer,
    selection: Range<usize>,
) -> Option<Vec<SourceEdit>> {
    let (start_line, end_line) = selected_line_span(source, &selection)?;

    let mut all_quoted = true;
    for line_index in start_line..=end_line {
        let line_range = source.lines().get(line_index)?;
        let line_text = source.text().get(line_range.clone())?;
        if parse_blockquote_prefix(line_text).is_none() {
            all_quoted = false;
            break;
        }
    }

    let mut edits = Vec::new();
    for line_index in start_line..=end_line {
        let line_range = source.lines().get(line_index)?;
        let line_text = source.text().get(line_range.clone())?;
        if all_quoted {
            let spaces = leading_spaces_up_to_three(line_text);
            let marker_start = spaces;
            let mut marker_end = spaces + 1;
            if line_text
                .get(marker_end..)
                .is_some_and(|rest| matches!(rest.as_bytes().first(), Some(b' ' | b'\t')))
            {
                marker_end += 1;
            }
            edits.push(SourceEdit {
                range: (line_range.start + marker_start)..(line_range.start + marker_end),
                text: String::new(),
            });
        } else {
            edits.push(SourceEdit {
                range: line_range.start..line_range.start,
                text: "> ".to_owned(),
            });
        }
    }

    Some(edits)
}

pub(super) fn plan_toggle_code_block(
    source: &SourceBuffer,
    selection: Range<usize>,
) -> Option<Vec<SourceEdit>> {
    let (start_line, end_line) = selected_line_span(source, &selection)?;
    let lines = source.lines();
    let start_range = lines.get(start_line)?;
    let end_range = lines.get(end_line)?;

    if let Some(previous_index) = start_line.checked_sub(1)
        && let Some(previous_range) = lines.get(previous_index)
        && let Some(next_range) = lines.get(end_line + 1)
        && let Some(previous_text) = source.text().get(previous_range.clone())
        && let Some(next_text) = source.text().get(next_range.clone())
        && let Some((fence_char, fence_len)) = parse_fence_opener(previous_text)
        && is_fence_closer(next_text, fence_char, fence_len)
    {
        return Some(vec![
            SourceEdit {
                range: previous_range.start..start_range.start,
                text: String::new(),
            },
            SourceEdit {
                range: end_range.end..next_range.end,
                text: String::new(),
            },
        ]);
    }

    let line_break = source.line_break_at(start_line);
    Some(vec![
        SourceEdit {
            range: start_range.start..start_range.start,
            text: format!("```{line_break}"),
        },
        SourceEdit {
            range: end_range.end..end_range.end,
            text: format!("{line_break}```"),
        },
    ])
}

pub(super) fn plan_insert_horizontal_rule(
    source: &SourceBuffer,
    selection: Range<usize>,
) -> Option<Vec<SourceEdit>> {
    let (line_index, local_offset) = source.line_position(selection.start)?;
    let line_break = source.line_break_at(line_index);
    let prefix = if local_offset == 0 { "" } else { line_break };
    Some(vec![SourceEdit {
        range: selection,
        text: format!("{prefix}---{line_break}"),
    }])
}

fn build_markdown_table(
    rows: usize,
    columns: usize,
    with_header: bool,
    line_break: &str,
) -> String {
    let column_count = columns.max(1);
    let body_row_count = rows.saturating_sub(usize::from(with_header)).max(1);

    let empty_row = |column_total: usize| {
        let mut row = String::with_capacity(column_total * 4 + 1);
        row.push('|');
        for _ in 0..column_total {
            row.push_str("   |");
        }
        row
    };
    let separator_row = |column_total: usize| {
        let mut row = String::with_capacity(column_total * 6 + 1);
        row.push('|');
        for _ in 0..column_total {
            row.push_str(" --- |");
        }
        row
    };

    let mut output = String::new();
    output.push_str(&empty_row(column_count));
    output.push_str(line_break);
    output.push_str(&separator_row(column_count));
    for _ in 0..body_row_count {
        output.push_str(line_break);
        output.push_str(&empty_row(column_count));
    }
    output
}

pub(super) fn plan_pipe_table(
    source: &SourceBuffer,
    selection: &Range<usize>,
) -> Option<Vec<SourceEdit>> {
    let (line_index, _) = source.line_position(selection.start)?;
    let line = source.lines().get(line_index)?;
    if !selection.is_empty() || selection.start != line.end {
        return None;
    }
    let pipes = source.text().get(line.clone())?;
    if pipes.len() < 2 || !pipes.bytes().all(|byte| byte == b'|') {
        return None;
    }
    Some(vec![SourceEdit {
        range: line.clone(),
        text: build_markdown_table(3, pipes.len() - 1, true, source.line_break_at(line_index)),
    }])
}

pub(super) fn plan_insert_table(
    source: &SourceBuffer,
    selection: Range<usize>,
    rows: usize,
    columns: usize,
    with_header: bool,
) -> Option<Vec<SourceEdit>> {
    let (line_index, local_offset) = source.line_position(selection.start)?;
    let line_break = source.line_break_at(line_index);
    let prefix = if local_offset == 0 { "" } else { line_break };
    let (end_line, _) = source.line_position(selection.end)?;
    let suffix = if selection.end < source.lines().get(end_line)?.end {
        line_break
    } else {
        ""
    };
    let table = build_markdown_table(rows, columns, with_header, line_break);
    Some(vec![SourceEdit {
        range: selection,
        text: format!("{prefix}{table}{suffix}"),
    }])
}

fn mark_delimiter(mark: MarkKind) -> Option<&'static str> {
    match mark {
        MarkKind::Bold => Some("**"),
        MarkKind::Italic => Some("*"),
        MarkKind::Strikethrough => Some("~~"),
        MarkKind::InlineCode => Some("`"),
        _ => None,
    }
}

pub(super) fn plan_toggle_mark(
    source: &SourceBuffer,
    selection: Range<usize>,
    mark: MarkKind,
) -> Option<Vec<SourceEdit>> {
    let delimiter = mark_delimiter(mark)?;
    let text = source.text();
    let before = text.get(..selection.start)?;
    let selected = text.get(selection.clone())?;
    let after = text.get(selection.end..)?;

    if before.ends_with(delimiter) && after.starts_with(delimiter) {
        return Some(vec![
            SourceEdit {
                range: (selection.start - delimiter.len())..selection.start,
                text: String::new(),
            },
            SourceEdit {
                range: selection.end..(selection.end + delimiter.len()),
                text: String::new(),
            },
        ]);
    }

    if selected.len() >= delimiter.len() * 2
        && selected.starts_with(delimiter)
        && selected.ends_with(delimiter)
    {
        return Some(vec![
            SourceEdit {
                range: selection.start..(selection.start + delimiter.len()),
                text: String::new(),
            },
            SourceEdit {
                range: (selection.end - delimiter.len())..selection.end,
                text: String::new(),
            },
        ]);
    }

    if selection.is_empty() {
        return Some(vec![SourceEdit {
            range: selection,
            text: format!("{delimiter}{delimiter}"),
        }]);
    }

    Some(vec![
        SourceEdit {
            range: selection.start..selection.start,
            text: delimiter.to_owned(),
        },
        SourceEdit {
            range: selection.end..selection.end,
            text: delimiter.to_owned(),
        },
    ])
}

pub(super) fn plan_outdent(
    source: &SourceBuffer,
    selection: Range<usize>,
) -> Option<Vec<SourceEdit>> {
    let (start_line, end_line) = selected_line_span(source, &selection)?;
    let mut edits = Vec::new();
    for line_index in start_line..=end_line {
        let line_range = source.lines().get(line_index)?;
        let line_text = source.text().get(line_range.clone())?;
        let remove_len = if line_text.starts_with('\t') {
            1
        } else {
            line_text
                .bytes()
                .take(2)
                .take_while(|&byte| byte == b' ')
                .count()
        };
        if remove_len > 0 {
            edits.push(SourceEdit {
                range: line_range.start..(line_range.start + remove_len),
                text: String::new(),
            });
        }
    }
    Some(edits)
}

fn normalize_newlines(text: &str, line_break: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', line_break)
}

pub(super) fn plan_extension_edit(
    source: &SourceBuffer,
    selection: Range<usize>,
    command: &RichCommand,
) -> Option<Vec<SourceEdit>> {
    if let Some(inline_equation) = command.extension_args::<InsertInlineEquation>() {
        return Some(vec![SourceEdit {
            range: selection,
            text: format!("${}$", inline_equation.source),
        }]);
    }

    let (fence, body) = if let Some(equation) = command.extension_args::<InsertEquationBlock>() {
        ("```math", equation.source.as_str())
    } else if let Some(diagram) = command.extension_args::<InsertMermaidDiagram>() {
        ("```mermaid", diagram.source.as_str())
    } else {
        let diagram = command.extension_args::<InsertFlowchartDiagram>()?;
        ("```flowchart", diagram.source.as_str())
    };
    let (line_index, local_offset) = source.line_position(selection.start)?;
    let line_break = source.line_break_at(line_index);
    let prefix = if local_offset == 0 { "" } else { line_break };
    let body = normalize_newlines(body, line_break);
    Some(vec![SourceEdit {
        range: selection,
        text: format!("{prefix}{fence}{line_break}{body}{line_break}```{line_break}"),
    }])
}
