use crate::document_tab::{DocumentStats, OutlineHeading, clamp_to_char_boundary};
use gpui_kit::SharedString;

/// Extracts Markdown ATX headings (`#` through `######`) outside fenced code blocks.
pub fn extract_outline_headings(source: &str) -> Vec<OutlineHeading> {
    let mut headings = Vec::new();
    let mut active_fence: Option<(char, usize)> = None;
    let mut offset = 0usize;

    for raw_line in source.split_inclusive('\n') {
        let line = raw_line.trim_end_matches(['\r', '\n']);
        let trimmed_start = line.trim_start_matches(' ');
        let leading_spaces = line.len().saturating_sub(trimmed_start.len());

        if leading_spaces <= 3 {
            if let Some((fence_char, fence_len)) = active_fence {
                let run_len = trimmed_start
                    .chars()
                    .take_while(|character| *character == fence_char)
                    .count();
                if run_len >= fence_len && trimmed_start[run_len..].trim().is_empty() {
                    active_fence = None;
                }
                offset += raw_line.len();
                continue;
            }

            if let Some(first_char) = trimmed_start.chars().next()
                && (first_char == '`' || first_char == '~')
            {
                let run_len = trimmed_start
                    .chars()
                    .take_while(|character| *character == first_char)
                    .count();
                if run_len >= 3 {
                    active_fence = Some((first_char, run_len));
                    offset += raw_line.len();
                    continue;
                }
            }

            if let Some((level, text, text_start_in_trimmed)) = parse_atx_heading(trimmed_start) {
                headings.push(OutlineHeading {
                    level,
                    text: SharedString::from(text),
                    line_offset: offset,
                    content_offset: offset + leading_spaces + text_start_in_trimmed,
                });
            }
        }

        offset += raw_line.len();
    }

    headings
}

fn parse_atx_heading(trimmed: &str) -> Option<(u8, String, usize)> {
    let hashes = trimmed.bytes().take_while(|byte| *byte == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }

    let rest = trimmed.get(hashes..)?;
    if !rest.is_empty() && !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }

    let leading_ws = rest
        .bytes()
        .take_while(|byte| *byte == b' ' || *byte == b'\t')
        .count();
    let content = rest.get(leading_ws..)?.trim_end_matches([' ', '\t']);
    let without_closing_hashes = strip_closing_atx_hashes(content);
    let label = strip_inline_markdown(without_closing_hashes);
    let label = label.trim();
    if label.is_empty() {
        return None;
    }

    Some((hashes as u8, label.to_string(), hashes + leading_ws))
}

fn strip_closing_atx_hashes(content: &str) -> &str {
    let without_hashes = content.trim_end_matches('#');
    if without_hashes.len() == content.len() {
        return content;
    }
    if without_hashes.is_empty() {
        return "";
    }
    if without_hashes.ends_with([' ', '\t']) {
        without_hashes.trim_end_matches([' ', '\t'])
    } else {
        content
    }
}

fn strip_inline_markdown(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut index = 0usize;

    while index < bytes.len() {
        let Some(byte) = bytes.get(index).copied() else {
            break;
        };

        if byte == b'\\'
            && let Some(next_byte) = bytes.get(index + 1).copied()
            && next_byte.is_ascii_punctuation()
        {
            output.push(char::from(next_byte));
            index += 2;
            continue;
        }

        if byte == b'`' {
            let ticks = bytes
                .get(index..)
                .map(|slice| {
                    slice
                        .iter()
                        .take_while(|candidate| **candidate == b'`')
                        .count()
                })
                .unwrap_or(1);
            if let Some((inner, after_close)) = find_matching_backticks(input, index + ticks, ticks)
            {
                let trimmed = if inner.len() >= 2
                    && inner.starts_with(' ')
                    && inner.ends_with(' ')
                    && inner.bytes().any(|candidate| candidate != b' ')
                {
                    inner.get(1..inner.len() - 1).unwrap_or(inner)
                } else {
                    inner
                };
                output.push_str(trimmed);
                index = after_close;
                continue;
            }
            if let Some(run) = input.get(index..index + ticks) {
                output.push_str(run);
            }
            index += ticks;
            continue;
        }

        let link_open = if byte == b'!' && bytes.get(index + 1) == Some(&b'[') {
            Some(index + 1)
        } else if byte == b'[' {
            Some(index)
        } else {
            None
        };
        if let Some(open_bracket) = link_open
            && let Some((label, after_link)) = parse_inline_link(input, open_bracket)
        {
            output.push_str(&strip_inline_markdown(label));
            index = after_link;
            continue;
        }

        if let Some((delimiter, is_underscore)) = match_emphasis_delimiter(bytes, index)
            && let Some((inner, after_close)) =
                find_closing_delimiter(input, index, delimiter, is_underscore)
        {
            output.push_str(&strip_inline_markdown(inner));
            index = after_close;
            continue;
        }

        let Some(character) = input.get(index..).and_then(|slice| slice.chars().next()) else {
            break;
        };
        output.push(character);
        index += character.len_utf8();
    }

    output
}

fn find_matching_backticks(input: &str, start: usize, ticks: usize) -> Option<(&str, usize)> {
    let bytes = input.as_bytes();
    let mut cursor = start;
    while cursor < bytes.len() {
        if bytes.get(cursor) == Some(&b'`') {
            let run = bytes
                .get(cursor..)
                .map(|slice| {
                    slice
                        .iter()
                        .take_while(|candidate| **candidate == b'`')
                        .count()
                })
                .unwrap_or(0);
            if run == ticks {
                let inner = input.get(start..cursor)?;
                return Some((inner, cursor + run));
            }
            cursor += run.max(1);
        } else {
            cursor += 1;
        }
    }
    None
}

fn parse_inline_link(input: &str, open_bracket: usize) -> Option<(&str, usize)> {
    let bytes = input.as_bytes();
    let mut cursor = open_bracket + 1;
    let mut depth = 1usize;

    while cursor < bytes.len() {
        match bytes.get(cursor).copied() {
            Some(b'\\') => cursor += 2,
            Some(b'[') => {
                depth += 1;
                cursor += 1;
            }
            Some(b']') => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
                cursor += 1;
            }
            _ => cursor += 1,
        }
    }

    if depth != 0 || bytes.get(cursor + 1) != Some(&b'(') {
        return None;
    }

    let label = input.get(open_bracket + 1..cursor)?;
    let mut dest_cursor = cursor + 2;
    let mut paren_depth = 1usize;
    while dest_cursor < bytes.len() {
        match bytes.get(dest_cursor).copied() {
            Some(b'\\') => dest_cursor += 2,
            Some(b'(') => {
                paren_depth += 1;
                dest_cursor += 1;
            }
            Some(b')') => {
                paren_depth -= 1;
                if paren_depth == 0 {
                    return Some((label, dest_cursor + 1));
                }
                dest_cursor += 1;
            }
            _ => dest_cursor += 1,
        }
    }

    None
}

fn match_emphasis_delimiter(bytes: &[u8], index: usize) -> Option<(&'static str, bool)> {
    let slice = bytes.get(index..)?;
    if slice.starts_with(b"**") {
        Some(("**", false))
    } else if slice.starts_with(b"__") {
        Some(("__", true))
    } else if slice.starts_with(b"~~") {
        Some(("~~", false))
    } else if slice.starts_with(b"*") {
        Some(("*", false))
    } else if slice.starts_with(b"_") {
        Some(("_", true))
    } else {
        None
    }
}

fn is_word_char_before(input: &str, index: usize) -> bool {
    input
        .get(..index)
        .and_then(|prefix| prefix.chars().next_back())
        .is_some_and(char::is_alphanumeric)
}

fn is_word_char_at(input: &str, index: usize) -> bool {
    input
        .get(index..)
        .and_then(|suffix| suffix.chars().next())
        .is_some_and(char::is_alphanumeric)
}

fn find_closing_delimiter<'a>(
    input: &'a str,
    open_index: usize,
    delimiter: &str,
    is_underscore: bool,
) -> Option<(&'a str, usize)> {
    if is_underscore && is_word_char_before(input, open_index) {
        return None;
    }

    let start = open_index + delimiter.len();
    let delimiter_bytes = delimiter.as_bytes();
    let bytes = input.as_bytes();
    if bytes.get(start).is_none_or(u8::is_ascii_whitespace) {
        return None;
    }

    let mut cursor = start;
    while cursor + delimiter_bytes.len() <= bytes.len() {
        if bytes.get(cursor) == Some(&b'\\') {
            cursor += 2;
            continue;
        }
        if bytes.get(cursor) == Some(&b'`') {
            let ticks = bytes
                .get(cursor..)
                .map(|slice| {
                    slice
                        .iter()
                        .take_while(|candidate| **candidate == b'`')
                        .count()
                })
                .unwrap_or(1);
            if let Some((_, after_close)) = find_matching_backticks(input, cursor + ticks, ticks) {
                cursor = after_close;
                continue;
            }
            cursor += ticks;
            continue;
        }
        if bytes
            .get(cursor..)
            .is_some_and(|slice| slice.starts_with(delimiter_bytes))
        {
            let before_close = bytes.get(cursor.saturating_sub(1)).copied();
            let after_close = cursor + delimiter_bytes.len();
            let valid_close = cursor > start
                && !before_close.is_some_and(|byte| byte.is_ascii_whitespace())
                && (!is_underscore || !is_word_char_at(input, after_close));
            if valid_close {
                let inner = input.get(start..cursor)?;
                return Some((inner, after_close));
            }
        }
        cursor += 1;
    }

    None
}

/// Computes one-based line/column and word/character counts from UTF-8 `source` and byte offset.
pub fn compute_document_stats(source: &str, cursor_byte_offset: usize) -> DocumentStats {
    let clamped_offset = clamp_to_char_boundary(source, cursor_byte_offset);
    let prefix = source.get(..clamped_offset).unwrap_or("");

    let mut line = 1usize;
    let mut column = 1usize;
    for character in prefix.chars() {
        if character == '\n' {
            line += 1;
            column = 1;
        } else if character != '\r' {
            column += 1;
        }
    }

    let words = source.split_whitespace().count();
    let characters = source.chars().count();

    DocumentStats {
        line,
        column,
        words,
        characters,
    }
}
