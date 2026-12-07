mod grid;
mod media;

use self::grid::plan_markdown_grid_edit;
use self::media::{plan_markdown_image_edit, plan_markdown_link_edit};
use super::super::blocks::quote_prefix;
use super::super::inline::{parse_markdown_inline_into, parse_markdown_inline_math};
use super::super::links::MarkdownLinkContext;
use super::super::{MarkdownCodecConfig, MarkdownSourcePresentation};
use super::paragraphs::{
    code_fence_language_range, is_source_paragraph_line, source_paragraph_break,
    split_table_row_ranges,
};
use super::tables::{
    find_markdown_table_containing, repair_pasted_markdown_table, split_at_source_line_break,
    table_column_at_offset, table_pipe_positions,
};
use gpui_rich::model::block::{
    BlockKind, BlockNode, Document, ListKind, NumberStyle, TableCell, TableRow,
};
use gpui_rich::model::command::RichCommand;
use gpui_rich::model::extensions::equation::UpdateInlineEquation;
use gpui_rich::model::inline::InlineContent;
use gpui_rich::model::source::{SourceBuffer, SourceEdit};
use gpui_rich::model::style::{BlockStyle, InlineStyle, TextAlign};
use std::ops::Range;

pub(crate) fn plan_markdown_source_edit(
    source: &SourceBuffer,
    selection: Range<usize>,
    command: &RichCommand,
    presentation: &MarkdownSourcePresentation,
) -> Option<Vec<SourceEdit>> {
    let (target_line, _) = source.line_position(selection.start)?;
    if let Some(update) = command.extension_args::<UpdateInlineEquation>() {
        let current = source.text().get(selection.clone())?;
        let (_, len) = parse_markdown_inline_math(current)?;
        if len != current.len() {
            return None;
        }
        let text = format!("${}$", update.source.trim());
        let (_, len) = parse_markdown_inline_math(&text)?;
        return (len == text.len()).then_some(vec![SourceEdit {
            range: selection,
            text,
        }]);
    }
    match command {
        RichCommand::ToggleChecklistItem(_) => {
            let range = source.lines().get(target_line)?;
            let text = source.text().get(range.clone())?;
            let item = parse_list_item_line(text)?;
            let (ListKind::Checklist, Some(checked)) = (item.kind, item.checked) else {
                return None;
            };
            let marker = text[..text.len() - item.body.len()].rfind('[')? + range.start + 1;
            let end = marker + usize::from(source.text().as_bytes()[marker] != b']');
            Some(vec![SourceEdit {
                range: marker..end,
                text: if checked { " " } else { "x" }.into(),
            }])
        }
        RichCommand::PasteText(text)
        | RichCommand::PasteHtml {
            plain_text: Some(text),
            ..
        }
        | RichCommand::PasteFragment {
            plain_text: Some(text),
            ..
        } => {
            let (end_line, _) = source.line_position(selection.end)?;
            if source.lines().get(target_line)?.start != selection.start
                || source.lines().get(end_line)?.end != selection.end
            {
                return None;
            }
            Some(vec![SourceEdit {
                range: selection,
                text: repair_pasted_markdown_table(text)?,
            }])
        }
        RichCommand::SplitBlock | RichCommand::InsertSoftBreak if presentation.paragraph_mode => {
            let split_paragraph = matches!(command, RichCommand::SplitBlock);
            if selection.is_empty()
                && let Some(edit) = split_at_source_line_break(
                    source,
                    target_line,
                    selection.start,
                    presentation.config,
                    split_paragraph,
                )
            {
                return Some(vec![edit]);
            }
            let line_range = source.lines().get(target_line)?;
            let text = source.text().get(line_range.clone())?;
            let prefix = quote_prefix(text);
            if !prefix.is_empty() {
                let separator = source.line_break_at(target_line);
                let text = if split_paragraph {
                    format!("{separator}{prefix}{separator}{prefix}")
                } else {
                    format!("{separator}{prefix}")
                };
                return Some(vec![SourceEdit {
                    range: selection,
                    text,
                }]);
            }
            if !is_source_paragraph_line(text, presentation.config) {
                return None;
            }
            if !split_paragraph && !presentation.show_soft_breaks {
                let before_caret = text
                    .get(..selection.start.saturating_sub(line_range.start))
                    .unwrap_or("");
                if source_paragraph_break(before_caret).1 != '\n' {
                    return Some(Vec::new());
                }
            }
            let separator = source.line_break_at(target_line);
            Some(vec![SourceEdit {
                range: selection,
                text: if split_paragraph {
                    separator.repeat(2)
                } else {
                    separator.to_owned()
                },
            }])
        }
        RichCommand::SetCodeBlockLanguage(language)
        | RichCommand::SetCodeBlockLanguageFor { language, .. } => {
            let lines: Vec<&str> = source
                .lines()
                .iter()
                .map(|range| &source.text()[range.clone()])
                .collect();
            let mut line = 0;
            while let Some(&text) = lines.get(line) {
                if let Some((fence_char, fence_len, _)) = parse_code_fence_open(text.trim()) {
                    let body = lines.get(line + 1..).unwrap_or(&[]);
                    let close = body.iter().position(|candidate| {
                        is_code_fence_close(candidate.trim(), fence_char, fence_len)
                    });
                    let end = line + close.map_or(lines.len() - line, |close_at| close_at + 2);
                    if target_line >= line && target_line < end {
                        let open_range = source.lines().get(line)?;
                        let lang_range =
                            code_fence_language_range(text, open_range.start, fence_len);
                        return Some(vec![SourceEdit {
                            range: lang_range,
                            text: language.clone().unwrap_or_default(),
                        }]);
                    }
                    line = end;
                    continue;
                }
                line += 1;
            }
            None
        }
        RichCommand::InsertTableRow { after } => {
            let (table_start, table_end, col_count) =
                find_markdown_table_containing(source, target_line)?;
            let header_range = source.lines().get(table_start)?;
            let header_text = source.text().get(header_range.clone())?;
            let indent = &header_text[..header_text.len() - header_text.trim_start().len()];
            let mut row_text = String::from(indent);
            row_text.push('|');
            for _ in 0..col_count {
                row_text.push_str("  |");
            }
            let line_break = source.line_break_at(table_start);
            let insert_line = if target_line == table_start {
                table_start + 2
            } else if *after {
                (target_line + 1).max(table_start + 2)
            } else {
                target_line.max(table_start + 2)
            };
            if insert_line < table_end {
                let offset = source.lines().get(insert_line)?.start;
                Some(vec![SourceEdit {
                    range: offset..offset,
                    text: format!("{row_text}{line_break}"),
                }])
            } else {
                let last_end = source.lines().get(table_end - 1)?.end;
                Some(vec![SourceEdit {
                    range: last_end..last_end,
                    text: format!("{line_break}{row_text}"),
                }])
            }
        }
        RichCommand::DeleteTableRow => {
            let (table_start, table_end, _) = find_markdown_table_containing(source, target_line)?;
            if target_line < table_start + 2 || target_line >= table_end {
                return None;
            }
            let line_range = source.lines().get(target_line)?.clone();
            let delete_range = if let Some(next) = source.lines().get(target_line + 1) {
                line_range.start..next.start
            } else if let Some(prev) = target_line
                .checked_sub(1)
                .and_then(|prev| source.lines().get(prev))
            {
                prev.end..line_range.end
            } else {
                line_range
            };
            Some(vec![SourceEdit {
                range: delete_range,
                text: String::new(),
            }])
        }
        RichCommand::InsertTableColumn { after } => {
            let (table_start, table_end, col_count) =
                find_markdown_table_containing(source, target_line)?;
            let col_index = table_column_at_offset(source, target_line, selection.start)
                .min(col_count.saturating_sub(1));
            let insert_col = if *after { col_index + 1 } else { col_index };
            let mut edits = Vec::new();
            for line_index in table_start..table_end {
                let line_range = source.lines().get(line_index)?;
                let line_text = source.text().get(line_range.clone())?;
                let pipes = table_pipe_positions(line_text, line_range.start);
                let is_sep = line_index == table_start + 1;
                let cell_snippet = if is_sep { " --- |" } else { "  |" };
                let insert_at = if let Some(&pipe_offset) = pipes.get(insert_col) {
                    pipe_offset + 1
                } else {
                    line_range.end
                };
                let text = if pipes.get(insert_col).is_some() || line_text.trim_end().ends_with('|')
                {
                    cell_snippet.to_owned()
                } else {
                    format!(" |{cell_snippet}")
                };
                edits.push(SourceEdit {
                    range: insert_at..insert_at,
                    text,
                });
            }
            Some(edits)
        }
        RichCommand::DeleteTableColumn => {
            let (table_start, table_end, col_count) =
                find_markdown_table_containing(source, target_line)?;
            if col_count <= 1 {
                return None;
            }
            let col_index =
                table_column_at_offset(source, target_line, selection.start).min(col_count - 1);
            let mut edits = Vec::new();
            for line_index in table_start..table_end {
                let line_range = source.lines().get(line_index)?;
                let line_text = source.text().get(line_range.clone())?;
                let pipes = table_pipe_positions(line_text, line_range.start);
                if let (Some(&left), Some(&right)) =
                    (pipes.get(col_index), pipes.get(col_index + 1))
                {
                    edits.push(SourceEdit {
                        range: left + 1..right + 1,
                        text: String::new(),
                    });
                }
            }
            (!edits.is_empty()).then_some(edits)
        }
        RichCommand::SetTextAlign(align) => {
            let (table_start, _, col_count) = find_markdown_table_containing(source, target_line)?;
            let col_index = table_column_at_offset(source, target_line, selection.start)
                .min(col_count.saturating_sub(1));
            let sep_line = table_start + 1;
            let sep_range = source.lines().get(sep_line)?;
            let sep_text = source.text().get(sep_range.clone())?;
            let sep_cells = split_table_row_ranges(sep_text, sep_range.start);
            let target_cell = sep_cells.get(col_index)?.clone();
            let marker = match align {
                TextAlign::Center => ":---:",
                TextAlign::Right => "---:",
                TextAlign::Left | TextAlign::Justify => "---",
            };
            Some(vec![SourceEdit {
                range: target_cell,
                text: marker.to_owned(),
            }])
        }
        RichCommand::Grid(grid_command) => {
            plan_markdown_grid_edit(source, target_line, selection.start, grid_command)
        }
        RichCommand::UpdateInlineImage { asset_id, alt, .. } => {
            plan_markdown_image_edit(source, selection, Some((asset_id.as_str(), alt.as_str())))
        }
        RichCommand::DeleteInlineObject { .. } => plan_markdown_image_edit(source, selection, None),
        RichCommand::UpdateLinkRange { text, target, .. } => {
            plan_markdown_link_edit(source, selection, text.as_deref(), target.as_ref())
        }
        RichCommand::DeleteBlock { .. } => {
            let line_range = source.lines().get(target_line)?.clone();
            let delete_range = if let Some(next) = source.lines().get(target_line + 1) {
                line_range.start..next.start
            } else if let Some(prev) = target_line
                .checked_sub(1)
                .and_then(|prev| source.lines().get(prev))
            {
                prev.end..line_range.end
            } else {
                line_range
            };
            Some(vec![SourceEdit {
                range: delete_range,
                text: String::new(),
            }])
        }
        _ => None,
    }
}

pub(crate) fn complete_markdown_source_fence(
    source: &SourceBuffer,
    line: usize,
) -> Option<(SourceEdit, usize)> {
    let range = source.lines().get(line)?;
    let opening = source.text().get(range.clone())?;
    let trimmed = opening.trim_start();
    let (_, fence_len) = code_fence_marker(trimmed)?;
    let marker = opening.get(..opening.len() - trimmed.len() + fence_len)?;
    let separator = source.line_break_at(line);
    Some((
        SourceEdit {
            range: range.end..range.end,
            text: format!("{separator}{separator}{marker}"),
        },
        range.end + separator.len(),
    ))
}

fn code_fence_marker(trimmed: &str) -> Option<(char, usize)> {
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let fence_len = trimmed.chars().take_while(|&ch| ch == first).count();
    (fence_len >= 3).then_some((first, fence_len))
}

pub(in crate::markdown::codec) fn parse_code_fence_open(
    trimmed: &str,
) -> Option<(char, usize, Option<String>)> {
    let (first, fence_len) = code_fence_marker(trimmed)?;
    let rest = trimmed[fence_len..].trim();
    if first == '`' && rest.contains('`') {
        return None;
    }
    let language = if rest.is_empty() {
        None
    } else {
        Some(rest.split_whitespace().next().unwrap_or(rest).to_string())
    };
    Some((first, fence_len, language))
}

pub(in crate::markdown::codec) fn is_code_fence_close(
    trimmed: &str,
    fence_char: char,
    min_len: usize,
) -> bool {
    let count = trimmed.chars().take_while(|&ch| ch == fence_char).count();
    count >= min_len && trimmed[count..].trim().is_empty()
}

pub(in crate::markdown::codec) fn is_horizontal_rule(trimmed: &str) -> bool {
    let mut marker: Option<char> = None;
    let mut count = 0usize;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            continue;
        }
        if matches!(ch, '-' | '*' | '_') {
            match marker {
                None => {
                    marker = Some(ch);
                    count += 1;
                }
                Some(prev) if prev == ch => count += 1,
                _ => return false,
            }
        } else {
            return false;
        }
    }
    count >= 3
}

pub(in crate::markdown::codec) fn parse_atx_heading(trimmed: &str) -> Option<(u8, &str)> {
    let hashes = trimmed.bytes().take_while(|&byte| byte == b'#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = trimmed.get(hashes..)?;
    if !rest.is_empty() && !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    let content = rest.trim();
    let before_closing = content.trim_end_matches('#');
    let content = if before_closing.is_empty() || before_closing.ends_with([' ', '\t']) {
        before_closing.trim_end()
    } else {
        content
    };
    Some((hashes as u8, content))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::markdown::codec) struct ParsedListItem<'a> {
    pub(in crate::markdown::codec) kind: ListKind,
    pub(in crate::markdown::codec) marker_char: u8,
    pub(in crate::markdown::codec) indent_level: u8,
    pub(in crate::markdown::codec) checked: Option<bool>,
    pub(in crate::markdown::codec) start: Option<u32>,
    pub(in crate::markdown::codec) body: &'a str,
}

fn parse_task_prefix(body: &str) -> Option<(bool, &str)> {
    if let Some(task_body) = body
        .strip_prefix("[ ] ")
        .or_else(|| body.strip_prefix("[] "))
    {
        return Some((false, task_body));
    }
    if let Some(task_body) = body
        .strip_prefix("[x] ")
        .or_else(|| body.strip_prefix("[X] "))
    {
        return Some((true, task_body));
    }
    None
}

pub(in crate::markdown::codec) fn parse_list_item_line(line: &str) -> Option<ParsedListItem<'_>> {
    let leading_spaces: usize = line
        .chars()
        .take_while(|&ch| ch == ' ' || ch == '\t')
        .map(|ch| if ch == '\t' { 2 } else { 1 })
        .sum();
    let indent_level = (leading_spaces / 2).min(6) as u8;
    let trimmed = line.trim_start();

    for (marker_char, bullet) in [(b'-', "- "), (b'*', "* "), (b'+', "+ ")] {
        if let Some(body) = trimmed.strip_prefix(bullet) {
            if let Some((checked, task_body)) = parse_task_prefix(body) {
                return Some(ParsedListItem {
                    kind: ListKind::Checklist,
                    marker_char,
                    indent_level,
                    checked: Some(checked),
                    start: None,
                    body: task_body,
                });
            }
            return Some(ParsedListItem {
                kind: ListKind::Bullet,
                marker_char,
                indent_level,
                checked: None,
                start: None,
                body,
            });
        }
    }

    let digit_count = trimmed
        .bytes()
        .take(9)
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if digit_count > 0
        && let Some(after_digits) = trimmed.get(digit_count..)
        && let Some((marker_char, body)) = after_digits
            .strip_prefix(". ")
            .map(|body| (b'.', body))
            .or_else(|| after_digits.strip_prefix(") ").map(|body| (b')', body)))
    {
        let start = trimmed.get(..digit_count)?.parse::<u32>().ok();
        if let Some((checked, task_body)) = parse_task_prefix(body) {
            return Some(ParsedListItem {
                kind: ListKind::Checklist,
                marker_char,
                indent_level,
                checked: Some(checked),
                start,
                body: task_body,
            });
        }
        return Some(ParsedListItem {
            kind: ListKind::Ordered(NumberStyle::Decimal),
            marker_char,
            indent_level,
            checked: None,
            start,
            body,
        });
    }

    None
}

pub(in crate::markdown::codec) fn looks_like_table_row(trimmed: &str) -> bool {
    trimmed.contains('|')
}

pub(in crate::markdown::codec) fn split_table_row(trimmed: &str) -> Vec<String> {
    let inner = trimmed
        .strip_prefix('|')
        .unwrap_or(trimmed)
        .strip_suffix('|')
        .unwrap_or(trimmed.strip_prefix('|').unwrap_or(trimmed));
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut escaped = false;
    for ch in inner.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '|' {
            cells.push(current.trim().to_string());
            current.clear();
        } else {
            current.push(ch);
        }
    }
    if escaped {
        current.push('\\');
    }
    cells.push(current.trim().to_string());
    cells
}

pub(in crate::markdown::codec) fn parse_table_separator(trimmed: &str) -> Option<Vec<TextAlign>> {
    if !trimmed.contains('-') || !trimmed.contains('|') {
        return None;
    }
    let parts = split_table_row(trimmed);
    if parts.is_empty() {
        return None;
    }
    let mut alignments = Vec::with_capacity(parts.len());
    for part in parts {
        let cell = part.trim();
        if cell.is_empty() {
            return None;
        }
        let left_colon = cell.starts_with(':');
        let right_colon = cell.ends_with(':');
        let core = cell.trim_matches(':');
        if core.is_empty() || !core.bytes().all(|byte| byte == b'-') {
            return None;
        }
        let align = match (left_colon, right_colon) {
            (true, true) => TextAlign::Center,
            (false, true) => TextAlign::Right,
            _ => TextAlign::Left,
        };
        alignments.push(align);
    }
    Some(alignments)
}

pub(in crate::markdown::codec) fn build_markdown_table_row(
    raw_cells: &[String],
    alignments: &[TextAlign],
    col_count: usize,
    is_header: bool,
    config: MarkdownCodecConfig,
    links: &MarkdownLinkContext,
    document: &mut Document,
) -> TableRow {
    let mut cells = Vec::with_capacity(col_count);
    for col in 0..col_count {
        let raw = raw_cells.get(col).map(String::as_str).unwrap_or("");
        let align = alignments.get(col).copied().unwrap_or(TextAlign::Left);
        let cell_id = document.alloc_block_id();
        let para_id = document.alloc_block_id();
        let normalized = raw.replace("<br>", "\n").replace("<br/>", "\n");
        let content = parse_markdown_inline(&normalized, config, links);
        cells.push(TableCell::simple(
            cell_id,
            vec![BlockNode::new(
                para_id,
                BlockKind::paragraph(content),
                BlockStyle::default().with_align(align),
            )],
        ));
    }
    TableRow { is_header, cells }
}

pub(in crate::markdown::codec) fn parse_markdown_inline(
    input: &str,
    config: MarkdownCodecConfig,
    links: &MarkdownLinkContext,
) -> InlineContent {
    let mut output = InlineContent::empty();
    parse_markdown_inline_into(
        input,
        0,
        &InlineStyle::default(),
        config,
        links,
        &mut output,
    );
    output
}
