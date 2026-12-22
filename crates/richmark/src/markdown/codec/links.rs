mod autolinks;
mod wikilinks;

pub(super) use self::autolinks::{parse_angle_autolink, parse_bare_autolink};
pub use self::wikilinks::{
    ParsedWikilink, ParsedWikilinkImage, ScannedWikilink, WIKILINK_IMAGE_SCHEME, WIKILINK_SCHEME,
    decode_wikilink_href, decode_wikilink_image_asset_id, encode_wikilink_href,
    encode_wikilink_image_asset_id, format_wikilink_image_markdown, format_wikilink_markdown,
    is_wikilink_image_extension, parse_wikilink, parse_wikilink_image,
    scan_wikilink_images_in_markdown, scan_wikilinks_in_markdown, split_wikilink_target,
};
use super::MarkdownCodecConfig;
use super::inline::decode_entities_in_string;
use super::source::edits::{is_code_fence_close, parse_code_fence_open};
use crate::frontmatter::detect_frontmatter_in_lines;
use gpui_rich::model::anchors::AnchorId;
use gpui_rich::model::style::LinkTarget;
use std::collections::HashMap;

/// Resolved target for a Markdown footnote reference (`[^label]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FootnoteTarget {
    /// Durable anchor ID inside a decoded `Document`.
    Anchor(AnchorId),
    /// One-based display number used in source-backed projection.
    Index(u32),
}

/// Document-wide link reference definitions and footnote definitions.
#[derive(Clone, Debug, Default)]
pub(super) struct MarkdownLinkContext {
    pub(super) references: HashMap<String, LinkTarget>,
    pub(super) footnotes: HashMap<String, FootnoteTarget>,
}

/// Parsed footnote definition collected from a Markdown document.
#[derive(Clone, Debug)]
pub(super) struct CollectedFootnoteDefinition {
    pub(super) normalized_label: String,
    pub(super) body_lines: Vec<String>,
}

/// Normalizes a CommonMark reference or footnote label for case-insensitive lookup.
pub(super) fn normalize_label(label: &str) -> String {
    let mut normalized = String::with_capacity(label.len());
    let mut pending_space = false;
    for ch in label.trim().chars() {
        if ch.is_whitespace() {
            pending_space = !normalized.is_empty();
        } else {
            if pending_space {
                normalized.push(' ');
                pending_space = false;
            }
            for lower in ch.to_lowercase() {
                normalized.push(lower);
            }
        }
    }
    normalized
}

/// Returns `true` when `target` is non-empty and uses a safe URI scheme.
pub(super) fn is_safe_link_target(target: &str) -> bool {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    !(lower.starts_with("javascript:")
        || lower.starts_with("vbscript:")
        || lower.starts_with("data:text/html"))
}

/// Parses a bracketed label (`[label]` or `![alt]`) starting at `input`, where `open_len`
/// is `1` for `[` or `2` for `![`. Handles `\` escapes, inline backtick code spans, and
/// balanced nested brackets (for example `[![alt](img.png)](url)`).
pub(super) fn parse_bracketed_label(input: &str, open_len: usize) -> Option<(&str, usize)> {
    let after_open = input.get(open_len..)?;
    let bytes = after_open.as_bytes();
    let mut cursor = 0usize;
    let mut depth = 1usize;
    let mut unmatched_ticks = 0u64;

    while cursor < bytes.len() {
        match bytes[cursor] {
            b'\\' => {
                cursor += 2;
            }
            b'`' => {
                let tick_len = bytes[cursor..]
                    .iter()
                    .take_while(|&&byte| byte == b'`')
                    .count();
                let tick_bit = (tick_len < 64).then_some(1u64 << tick_len);
                if tick_bit.is_some_and(|bit| unmatched_ticks & bit != 0) {
                    cursor += tick_len;
                    continue;
                }
                let mut search = cursor + tick_len;
                let mut closed = None;
                while search < bytes.len() {
                    if bytes[search] == b'`' {
                        let run = bytes[search..]
                            .iter()
                            .take_while(|&&byte| byte == b'`')
                            .count();
                        if run == tick_len {
                            closed = Some(search + run);
                            break;
                        }
                        search += run;
                    } else {
                        search += 1;
                    }
                }
                if let Some(after_code) = closed {
                    cursor = after_code;
                } else {
                    if let Some(bit) = tick_bit {
                        unmatched_ticks |= bit;
                    }
                    cursor += tick_len;
                }
            }
            b'[' => {
                depth += 1;
                cursor += 1;
            }
            b']' => {
                depth -= 1;
                if depth == 0 {
                    let label = after_open.get(..cursor)?;
                    return Some((label, open_len + cursor + 1));
                }
                cursor += 1;
            }
            _ => cursor += 1,
        }
    }
    None
}

/// Parses an inline link/image destination and optional title starting at `(`:
/// `(destination)`, `(<destination with spaces>)`, or `(destination "title")`.
pub(super) fn parse_inline_destination(input: &str) -> Option<(LinkTarget, usize)> {
    let after_open = input.strip_prefix('(')?;
    let mut cursor = skip_spaces_and_tabs(after_open);
    let rest = after_open.get(cursor..)?;
    if rest.starts_with(')') {
        return None;
    }

    let (href, dest_len) = parse_destination_token(rest, true)?;
    cursor += dest_len;

    let after_dest = after_open.get(cursor..)?;
    let ws_len = skip_spaces_and_tabs(after_dest);
    cursor += ws_len;

    let mut title = None;
    let after_ws = after_open.get(cursor..)?;
    if !after_ws.starts_with(')') {
        if ws_len == 0 {
            return None;
        }
        let (parsed_title, title_len) = parse_link_title(after_ws)?;
        title = Some(parsed_title);
        cursor += title_len;
        cursor += skip_spaces_and_tabs(after_open.get(cursor..)?);
    }

    let closing = after_open.get(cursor..)?;
    if !closing.starts_with(')') {
        return None;
    }
    if !is_safe_link_target(&href) {
        return None;
    }

    Some((LinkTarget { href, title }, 1 + cursor + 1))
}

/// Parses a link or image starting at `input` (`[` or `![`), supporting inline links
/// (with optional titles, `<destination>`, and balanced parentheses), full references
/// (`[label][ref]`), collapsed references (`[label][]`), and shortcut references (`[label]`).
pub(super) fn parse_link_or_image<'a>(
    input: &'a str,
    open_len: usize,
    links: &MarkdownLinkContext,
) -> Option<(&'a str, LinkTarget, usize)> {
    let (label, after_label) = parse_bracketed_label(input, open_len)?;
    let tail = input.get(after_label..)?;

    if tail.starts_with('(')
        && let Some((target, dest_len)) = parse_inline_destination(tail)
    {
        return Some((label, target, after_label + dest_len));
    }

    if tail.starts_with('[')
        && let Some((ref_label, ref_len)) = parse_bracketed_label(tail, 1)
    {
        let lookup_key = if ref_label.is_empty() {
            normalize_label(label)
        } else {
            normalize_label(ref_label)
        };
        if !lookup_key.is_empty()
            && let Some(target) = links.references.get(&lookup_key)
        {
            return Some((label, target.clone(), after_label + ref_len));
        }
        return None;
    }

    let lookup_key = normalize_label(label);
    if !lookup_key.is_empty()
        && let Some(target) = links.references.get(&lookup_key)
    {
        return Some((label, target.clone(), after_label));
    }
    None
}

/// Parses a footnote reference (`[^label]`), returning `(label, total_bytes_consumed)`.
/// Rejects `[^label](...)` and `[^label][...]` so regular links with `^` labels still work.
pub(super) fn parse_footnote_reference(input: &str) -> Option<(&str, usize)> {
    let after_open = input.strip_prefix("[^")?;
    let close = after_open.find(']')?;
    let label = after_open.get(..close)?;
    if label.is_empty()
        || label
            .chars()
            .any(|ch| ch.is_whitespace() || matches!(ch, '[' | ']' | '\n' | '\r'))
    {
        return None;
    }
    let after_close = after_open.get(close + 1..).unwrap_or("");
    if after_close.starts_with('(') || after_close.starts_with('[') {
        return None;
    }
    Some((label, 2 + close + 1))
}

/// Parses a CommonMark link reference definition starting at `lines[0]`:
/// `[label]: destination "optional title"` (with optional title on `lines[1]`).
/// Returns `(normalized_label, LinkTarget, lines_consumed)`.
pub(super) fn parse_link_reference_definition(
    lines: &[&str],
) -> Option<(String, LinkTarget, usize)> {
    let first = lines.first()?;
    let trimmed_start = trim_up_to_three_spaces(first)?;
    if !trimmed_start.starts_with('[') || trimmed_start.starts_with("[^") {
        return None;
    }
    let (raw_label, after_label) = parse_bracketed_label(trimmed_start, 1)?;
    let normalized = normalize_label(raw_label);
    if normalized.is_empty() {
        return None;
    }
    let after_colon = trimmed_start.get(after_label..)?.strip_prefix(':')?;
    let mut rest = after_colon.trim_start_matches([' ', '\t']);
    let mut dest_line = 0usize;
    if rest.is_empty() {
        dest_line = 1;
        rest = lines.get(1)?.trim_start_matches([' ', '\t']);
        if rest.is_empty() {
            return None;
        }
    }

    let (href, dest_len) = parse_destination_token(rest, false)?;
    if !is_safe_link_target(&href) {
        return None;
    }
    let after_dest = rest.get(dest_len..)?;
    let ws_len = skip_spaces_and_tabs(after_dest);
    let tail = after_dest.get(ws_len..)?;

    if tail.is_empty() {
        if let Some(next_line) = lines.get(dest_line + 1) {
            let next_trimmed = next_line.trim();
            if !next_trimmed.is_empty()
                && let Some((title, title_len)) = parse_link_title(next_trimmed)
                && next_trimmed
                    .get(title_len..)
                    .is_some_and(|s| s.trim().is_empty())
            {
                return Some((
                    normalized,
                    LinkTarget {
                        href,
                        title: Some(title),
                    },
                    dest_line + 2,
                ));
            }
        }
        return Some((normalized, LinkTarget { href, title: None }, dest_line + 1));
    }

    if ws_len == 0 {
        return None;
    }
    let (title, title_len) = parse_link_title(tail)?;
    if !tail.get(title_len..)?.trim().is_empty() {
        return None;
    }
    Some((
        normalized,
        LinkTarget {
            href,
            title: Some(title),
        },
        dest_line + 1,
    ))
}

/// Parses a GFM footnote definition starting at `lines[0]`:
/// `[^label]: body` with optional indented continuation lines.
/// Returns `(normalized_label, body_lines, lines_consumed)`.
pub(crate) fn parse_footnote_definition(lines: &[&str]) -> Option<(String, Vec<String>, usize)> {
    let first = lines.first()?;
    let trimmed_start = trim_up_to_three_spaces(first)?;
    let after_open = trimmed_start.strip_prefix("[^")?;
    let close = after_open.find(']')?;
    let raw_label = after_open.get(..close)?;
    if raw_label.is_empty()
        || raw_label
            .chars()
            .any(|ch| ch.is_whitespace() || matches!(ch, '[' | ']' | '\n' | '\r'))
    {
        return None;
    }
    let after_colon = after_open.get(close + 1..)?.strip_prefix(':')?;
    let first_body = after_colon
        .strip_prefix(' ')
        .unwrap_or(after_colon.trim_start_matches('\t'));

    let mut body_lines = Vec::new();
    if !first_body.trim().is_empty() {
        body_lines.push(first_body.to_owned());
    }

    let mut consumed = 1usize;
    while consumed < lines.len() {
        let candidate = lines[consumed];
        if candidate.trim().is_empty() {
            let mut lookahead = consumed + 1;
            while lookahead < lines.len() && lines[lookahead].trim().is_empty() {
                lookahead += 1;
            }
            if lines
                .get(lookahead)
                .is_some_and(|line| strip_footnote_indent(line).is_some())
            {
                body_lines.push(String::new());
                consumed += 1;
                continue;
            }
            break;
        }
        if let Some(indented) = strip_footnote_indent(candidate) {
            body_lines.push(indented.to_owned());
            consumed += 1;
        } else {
            break;
        }
    }

    Some((normalize_label(raw_label), body_lines, consumed))
}

/// Returns `true` if `line` starts a link reference definition or footnote definition.
pub(super) fn is_definition_line(line: &str) -> bool {
    parse_link_reference_definition(&[line]).is_some()
        || parse_footnote_definition(&[line]).is_some()
}

/// Scans `lines` (skipping fenced code blocks and display math) and collects link reference
/// definitions and footnote definitions.
pub(super) fn collect_document_definitions(
    lines: &[&str],
    config: MarkdownCodecConfig,
) -> (
    HashMap<String, LinkTarget>,
    Vec<CollectedFootnoteDefinition>,
) {
    let mut references = HashMap::new();
    let mut footnotes = Vec::new();
    let mut seen_footnotes = HashMap::new();
    let mut index = if config.frontmatter
        && let Some(frontmatter) = detect_frontmatter_in_lines(lines)
    {
        frontmatter.end_line
    } else {
        0usize
    };

    while index < lines.len() {
        let trimmed = lines[index].trim();
        if config.math_expressions && trimmed.starts_with("$$") {
            let after_open = trimmed.get(2..).unwrap_or("");
            if after_open.strip_suffix("$$").is_some() && !after_open.trim().is_empty() {
                index += 1;
                continue;
            }
            if after_open.trim().is_empty() {
                index += 1;
                while index < lines.len() && lines[index].trim() != "$$" {
                    index += 1;
                }
                if index < lines.len() {
                    index += 1;
                }
                continue;
            }
        }
        if let Some((fence_char, fence_len, _)) = parse_code_fence_open(trimmed) {
            index += 1;
            while index < lines.len()
                && !is_code_fence_close(lines[index].trim(), fence_char, fence_len)
            {
                index += 1;
            }
            if index < lines.len() {
                index += 1;
            }
            continue;
        }
        if let Some((label, target, consumed)) = parse_link_reference_definition(&lines[index..]) {
            // CommonMark: first definition for a label wins.
            references.entry(label).or_insert(target);
            index += consumed;
            continue;
        }
        if let Some((label, body_lines, consumed)) = parse_footnote_definition(&lines[index..]) {
            if !seen_footnotes.contains_key(&label) {
                seen_footnotes.insert(label.clone(), ());
                footnotes.push(CollectedFootnoteDefinition {
                    normalized_label: label,
                    body_lines,
                });
            }
            index += consumed;
            continue;
        }
        index += 1;
    }

    (references, footnotes)
}

/// Collects link reference definitions and 1-based footnote indices for source-backed projection.
pub(super) fn collect_source_link_context(
    lines: &[&str],
    config: MarkdownCodecConfig,
) -> MarkdownLinkContext {
    let (references, footnote_defs) = collect_document_definitions(lines, config);
    let mut footnotes = HashMap::with_capacity(footnote_defs.len());
    for (idx, def) in footnote_defs.into_iter().enumerate() {
        footnotes.insert(
            def.normalized_label,
            FootnoteTarget::Index((idx + 1) as u32),
        );
    }
    MarkdownLinkContext {
        references,
        footnotes,
    }
}

fn trim_up_to_three_spaces(line: &str) -> Option<&str> {
    let spaces = line.bytes().take_while(|&byte| byte == b' ').count();
    (spaces <= 3).then(|| line.get(spaces..)).flatten()
}

fn strip_footnote_indent(line: &str) -> Option<&str> {
    if let Some(rest) = line.strip_prefix('\t') {
        return Some(rest);
    }
    if let Some(rest) = line.strip_prefix("    ") {
        return Some(rest);
    }
    if let Some(rest) = line.strip_prefix("  ") {
        return Some(rest);
    }
    None
}

fn skip_spaces_and_tabs(input: &str) -> usize {
    input
        .bytes()
        .take_while(|&byte| byte == b' ' || byte == b'\t')
        .count()
}

fn parse_destination_token(input: &str, stop_at_unbalanced_paren: bool) -> Option<(String, usize)> {
    if let Some(after_lt) = input.strip_prefix('<') {
        let mut out = String::new();
        let mut chars = after_lt.char_indices();
        while let Some((idx, ch)) = chars.next() {
            match ch {
                '\\' => {
                    if let Some((_, escaped)) = chars.next() {
                        if escaped.is_ascii_punctuation() {
                            out.push(escaped);
                        } else {
                            out.push('\\');
                            out.push(escaped);
                        }
                    } else {
                        return None;
                    }
                }
                '>' => return Some((decode_entities_in_string(&out), 1 + idx + 1)),
                '<' | '\n' | '\r' => return None,
                _ => out.push(ch),
            }
        }
        return None;
    }

    let mut out = String::new();
    let mut paren_depth = 0usize;
    let mut end = 0usize;
    let mut chars = input.char_indices();
    while let Some((idx, ch)) = chars.next() {
        if ch.is_whitespace() || ch.is_control() {
            break;
        }
        match ch {
            '\\' => {
                if let Some((esc_idx, escaped)) = chars.next() {
                    if escaped.is_ascii_punctuation() {
                        out.push(escaped);
                    } else {
                        out.push('\\');
                        out.push(escaped);
                    }
                    end = esc_idx + escaped.len_utf8();
                } else {
                    out.push('\\');
                    end = idx + 1;
                }
            }
            '(' => {
                paren_depth += 1;
                out.push('(');
                end = idx + 1;
            }
            ')' => {
                if paren_depth == 0 {
                    if stop_at_unbalanced_paren {
                        break;
                    }
                    out.push(')');
                    end = idx + 1;
                } else {
                    paren_depth -= 1;
                    out.push(')');
                    end = idx + 1;
                }
            }
            _ => {
                out.push(ch);
                end = idx + ch.len_utf8();
            }
        }
    }
    if end == 0 || paren_depth != 0 {
        return None;
    }
    Some((decode_entities_in_string(&out), end))
}

fn parse_link_title(input: &str) -> Option<(String, usize)> {
    let (open, close) = match input.as_bytes().first().copied()? {
        b'"' => ('"', '"'),
        b'\'' => ('\'', '\''),
        b'(' => ('(', ')'),
        _ => return None,
    };
    let after_open = input.get(1..)?;
    let mut out = String::new();
    let mut chars = after_open.char_indices();
    while let Some((idx, ch)) = chars.next() {
        if ch == '\\' {
            if let Some((_, escaped)) = chars.next() {
                if escaped.is_ascii_punctuation() {
                    out.push(escaped);
                } else {
                    out.push('\\');
                    out.push(escaped);
                }
            } else {
                return None;
            }
        } else if ch == close {
            return Some((decode_entities_in_string(&out), 1 + idx + 1));
        } else if open == '(' && ch == '(' {
            return None;
        } else {
            out.push(ch);
        }
    }
    None
}
