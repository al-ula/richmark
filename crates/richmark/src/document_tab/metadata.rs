use crate::document_tab::{DocumentStats, OutlineHeading};
use crate::frontmatter::{detect_frontmatter_in_str, strip_frontmatter_str};
use crate::markdown::codec::parse_wikilink;
use gpui_kit::SharedString;
use std::collections::HashMap;

/// Computes a GitHub-style heading anchor slug from plain heading text.
pub fn heading_slug(text: &str) -> String {
    let mut slug = String::with_capacity(text.len());
    for ch in text.trim().chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                slug.push(lower);
            }
        } else if ch == ' ' || ch == '-' {
            slug.push('-');
        } else if ch == '_' {
            slug.push('_');
        }
    }
    slug
}

/// Resolves a Markdown fragment anchor (such as `#section-two`, `#intro-1`, or `#fn-1`)
/// to the UTF-8 byte offset of the matching heading or footnote definition inside `source`.
pub fn resolve_heading_anchor_offset(source: &str, fragment: &str) -> Option<usize> {
    let raw = fragment.strip_prefix('#').unwrap_or(fragment);
    if raw.is_empty() {
        return None;
    }
    let target = percent_decode_utf8(raw).to_lowercase();
    if let Some(footnote_label) = target.strip_prefix("fn-")
        && let Some(offset) = resolve_footnote_definition_offset(source, footnote_label)
    {
        return Some(offset);
    }
    let target_slug = heading_slug(&target);
    let mut seen: HashMap<String, usize> = HashMap::new();
    for heading in extract_outline_headings(source) {
        if heading.text.as_ref().trim().to_lowercase() == target {
            return Some(heading.content_offset);
        }
        let base = heading_slug(heading.text.as_ref());
        let count = seen.entry(base.clone()).or_insert(0);
        let candidate = if *count == 0 {
            base
        } else {
            format!("{base}-{count}")
        };
        *count += 1;
        if candidate == target || (!target_slug.is_empty() && candidate == target_slug) {
            return Some(heading.content_offset);
        }
    }
    None
}

fn resolve_footnote_definition_offset(source: &str, target_label: &str) -> Option<usize> {
    if target_label.is_empty() {
        return None;
    }
    let mut active_fence: Option<(char, usize)> = None;
    let mut offset = detect_frontmatter_in_str(source).map_or(0usize, |span| span.byte_end);
    let body = source.get(offset..).unwrap_or("");

    for raw_line in body.split_inclusive('\n') {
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

            if let Some(after_open) = trimmed_start.strip_prefix("[^")
                && let Some(close) = after_open.find("]:")
            {
                let label = &after_open[..close];
                if !label.is_empty()
                    && !label
                        .chars()
                        .any(|ch| ch.is_whitespace() || matches!(ch, '[' | ']' | '\n' | '\r'))
                    && label.to_lowercase() == target_label
                {
                    let body_start = leading_spaces + 2 + close + 2;
                    let after_colon = line.get(body_start..).unwrap_or("");
                    let skipped = if after_colon.starts_with(' ') {
                        1
                    } else {
                        after_colon
                            .bytes()
                            .take_while(|&byte| byte == b'\t')
                            .count()
                    };
                    return Some(offset + body_start + skipped);
                }
            }
        }

        offset += raw_line.len();
    }

    None
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && let Some(hex) = bytes.get(index + 1..index + 3)
            && let (Some(high), Some(low)) = (hex_nibble(hex[0]), hex_nibble(hex[1]))
        {
            decoded.push((high << 4) | low);
            index += 3;
            continue;
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(decoded).unwrap_or_else(|_| input.to_owned())
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Extracts Markdown ATX headings (`#` through `######`) outside fenced code blocks.
pub fn extract_outline_headings(source: &str) -> Vec<OutlineHeading> {
    let mut headings = Vec::new();
    let mut active_fence: Option<(char, usize)> = None;
    let mut offset = detect_frontmatter_in_str(source).map_or(0usize, |span| span.byte_end);
    let body = source.get(offset..).unwrap_or("");

    for raw_line in body.split_inclusive('\n') {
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

        if byte == b'<'
            && let Some((inner, after_angle)) = parse_angle_autolink_label(input, index)
        {
            output.push_str(inner);
            index = after_angle;
            continue;
        }

        if byte == b'['
            && bytes.get(index + 1) == Some(&b'[')
            && let Some(rest) = input.get(index..)
            && let Some(parsed) = parse_wikilink(rest)
        {
            output.push_str(parsed.display);
            index += parsed.consumed;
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
            && let Some((label, after_link)) = parse_inline_or_ref_link(input, open_bracket)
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

fn parse_angle_autolink_label(input: &str, open_angle: usize) -> Option<(&str, usize)> {
    let rest = input.get(open_angle + 1..)?;
    let close = rest.find('>')?;
    let inner = rest.get(..close)?;
    if inner.is_empty() || inner.chars().any(char::is_whitespace) {
        return None;
    }
    let is_uri = inner
        .split_once(':')
        .is_some_and(|(scheme, tail)| scheme.len() >= 2 && !tail.is_empty());
    let is_email = inner
        .split_once('@')
        .is_some_and(|(local, domain)| !local.is_empty() && domain.contains('.'));
    (is_uri || is_email).then_some((inner, open_angle + 1 + close + 1))
}

fn parse_inline_or_ref_link(input: &str, open_bracket: usize) -> Option<(&str, usize)> {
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

    if depth != 0 {
        return None;
    }

    let label = input.get(open_bracket + 1..cursor)?;
    match bytes.get(cursor + 1).copied() {
        Some(b'(') => {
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
        Some(b'[') => {
            let mut ref_cursor = cursor + 2;
            while ref_cursor < bytes.len() {
                match bytes.get(ref_cursor).copied() {
                    Some(b'\\') => ref_cursor += 2,
                    Some(b']') => return Some((label, ref_cursor + 1)),
                    Some(b'[') => return None,
                    _ => ref_cursor += 1,
                }
            }
            None
        }
        _ => None,
    }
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

    let body = strip_frontmatter_str(source);
    let words = body.split_whitespace().count();
    let characters = body.chars().count();

    DocumentStats {
        line,
        column,
        words,
        characters,
    }
}

/// Computes the next active tab index after removing the tab at `closed_index` from `tab_count`.
pub fn next_active_index_after_close(
    tab_count: usize,
    active_index: usize,
    closed_index: usize,
) -> usize {
    let remaining = tab_count.saturating_sub(1);
    if remaining == 0 {
        return 0;
    }
    if closed_index < active_index {
        active_index.saturating_sub(1)
    } else {
        active_index.min(remaining - 1)
    }
}

pub(crate) fn clamp_to_char_boundary(text: &str, byte_offset: usize) -> usize {
    let mut clamped = byte_offset.min(text.len());
    while clamped > 0 && !text.is_char_boundary(clamped) {
        clamped -= 1;
    }
    clamped
}
