//! Richmark's source-edit commands on top of gpui-rich's Markdown presentation.

use crate::flowchart::{fence_codec, is_flowchart_fence};
use gpui_rich::model::{
    block::{BlockNode, ListKind},
    command::{MarkKind, RichCommand},
    extensions::{
        equation::{InsertEquationBlock, InsertInlineEquation},
        mermaid::{InsertMermaidDiagram, MERMAID_KIND},
    },
    source::{
        MarkdownSourcePresentation as RichMarkdownPresentation, SourceBuffer, SourceChangeSet,
        SourceEdit, SourceLinePresentation, SourcePresentation, SourceRichPresentation,
    },
};
use std::ops::Range;

/// Uses gpui-rich's Markdown rendering and block editing while retaining Richmark's edit commands.
#[derive(Clone, Debug)]
pub struct MarkdownSourcePresentation {
    presentation: RichMarkdownPresentation,
}

impl Default for MarkdownSourcePresentation {
    fn default() -> Self {
        Self {
            presentation: RichMarkdownPresentation::default()
                .with_paragraph_mode(true)
                .with_fence_codec(fence_codec()),
        }
    }
}

impl MarkdownSourcePresentation {
    pub(crate) fn with_visible_soft_breaks(mut self, visible: bool) -> Self {
        self.presentation = self.presentation.with_visible_soft_breaks(visible);
        self
    }
}

impl SourcePresentation for MarkdownSourcePresentation {
    fn project(
        &mut self,
        source: &SourceBuffer,
        change: Option<&SourceChangeSet>,
    ) -> Vec<SourceLinePresentation> {
        self.presentation.project(source, change)
    }

    fn project_rich(
        &mut self,
        source: &SourceBuffer,
        change: Option<&SourceChangeSet>,
    ) -> SourceRichPresentation {
        self.presentation.project_rich(source, change)
    }

    fn serialize_block(
        &mut self,
        source: &SourceBuffer,
        lines: Range<usize>,
        block: &BlockNode,
    ) -> Option<Vec<SourceEdit>> {
        if block.kind().semantic_kind() == MERMAID_KIND
            && source
                .lines()
                .get(lines.start)
                .and_then(|opening| source.text().get(opening.clone()))
                .is_some_and(is_flowchart_fence)
        {
            return None;
        }
        self.presentation.serialize_block(source, lines, block)
    }

    fn plan_edit(
        &mut self,
        source: &SourceBuffer,
        selection: Range<usize>,
        command: &RichCommand,
    ) -> Option<Vec<SourceEdit>> {
        match command {
            RichCommand::SetHeading(level) => plan_set_heading(source, selection, *level),
            RichCommand::ToggleList(kind) => plan_toggle_list(source, selection, *kind),
            RichCommand::ToggleBlockquote => plan_toggle_blockquote(source, selection),
            RichCommand::ToggleCodeBlock => plan_toggle_code_block(source, selection),
            RichCommand::InsertHorizontalRule => plan_insert_horizontal_rule(source, selection),
            RichCommand::InsertTable {
                rows,
                columns,
                with_header,
            } => plan_insert_table(source, selection, *rows, *columns, *with_header),
            RichCommand::ToggleMark(mark) => plan_toggle_mark(source, selection, *mark),
            RichCommand::Outdent => plan_outdent(source, selection),
            _ => plan_extension_edit(source, selection.clone(), command)
                .or_else(|| self.presentation.plan_edit(source, selection, command)),
        }
    }
}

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

fn plan_set_heading(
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

fn plan_toggle_list(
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

fn plan_toggle_blockquote(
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

fn plan_toggle_code_block(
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

fn plan_insert_horizontal_rule(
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
    let body_row_count = if with_header {
        rows.saturating_sub(1)
    } else {
        rows.max(1)
    };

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

fn plan_insert_table(
    source: &SourceBuffer,
    selection: Range<usize>,
    rows: usize,
    columns: usize,
    with_header: bool,
) -> Option<Vec<SourceEdit>> {
    let (line_index, local_offset) = source.line_position(selection.start)?;
    let line_break = source.line_break_at(line_index);
    let prefix = if local_offset == 0 { "" } else { line_break };
    let table = build_markdown_table(rows, columns, with_header, line_break);
    Some(vec![SourceEdit {
        range: selection,
        text: format!("{prefix}{table}"),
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

fn plan_toggle_mark(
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

fn plan_outdent(source: &SourceBuffer, selection: Range<usize>) -> Option<Vec<SourceEdit>> {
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

fn plan_extension_edit(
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

    if let Some(equation_block) = command.extension_args::<InsertEquationBlock>() {
        let (line_index, local_offset) = source.line_position(selection.start)?;
        let line_break = source.line_break_at(line_index);
        let prefix = if local_offset == 0 { "" } else { line_break };
        let body = normalize_newlines(&equation_block.source, line_break);
        return Some(vec![SourceEdit {
            range: selection,
            text: format!("{prefix}$${line_break}{body}{line_break}$$"),
        }]);
    }

    if let Some(mermaid_diagram) = command.extension_args::<InsertMermaidDiagram>() {
        let (line_index, local_offset) = source.line_position(selection.start)?;
        let line_break = source.line_break_at(line_index);
        let prefix = if local_offset == 0 { "" } else { line_break };
        let body = normalize_newlines(&mermaid_diagram.source, line_break);
        return Some(vec![SourceEdit {
            range: selection,
            text: format!("{prefix}```mermaid{line_break}{body}{line_break}```"),
        }]);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn renders_flowchart_fences_without_serializing_mermaid_back_to_source()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::flowchart::FlowchartMermaidBackend;
        use gpui_rich::model::extensions::mermaid::{
            MermaidBackend, MermaidData, MermaidSpec, MermaidThemePalette,
        };

        let chart = "start=>start: Start\r\n\
            guess=>inputoutput: Guess a \"number\"\r\nbetween 1-100\r\n\
            check=>condition: Correct?\r\n\
            end=>end: Finish\r\n\r\n\
            start->guess->check\r\ncheck(yes@correct, right)->end\r\ncheck(no)->guess";
        let raw = format!("Intro\r\n\r\n~~~Flowchart\r\n{chart}\r\n~~~");
        let buffer = SourceBuffer::new(raw.clone());
        let mut presentation = MarkdownSourcePresentation::default();
        let projected = presentation.project_rich(&buffer, None);
        let preview = projected
            .blocks
            .first()
            .ok_or("Expected a diagram preview")?;
        let diagram = preview.block.read_data::<MermaidSpec>()?;
        assert_eq!(diagram.source, chart.replace("\r\n", "\n"));
        let palette = MermaidThemePalette::light();
        let svg = FlowchartMermaidBackend.render_svg(&diagram.source, &palette)?;
        for label in ["between 1-100", "Correct?", "correct", "Finish"] {
            assert!(svg.svg.contains(label), "Missing label: {label}");
        }
        let ordinary = FlowchartMermaidBackend
            .render_svg("flowchart TD\n    A[Native Mermaid] --> B[Done]", &palette)?;
        assert!(ordinary.svg.contains("Native Mermaid"));

        let mut replacement = preview.block.clone();
        *replacement.kind_mut() = gpui_rich::model::block::BlockKind::leaf::<MermaidSpec>(
            MermaidData::new("flowchart TD\nA"),
        );
        assert!(
            presentation
                .serialize_block(&buffer, preview.lines.clone(), &replacement)
                .is_none()
        );
        assert_eq!(buffer.text(), raw);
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
}
