//! Wikilink (`[[target]]`, `[[target|alias]]`, `[[target#heading]]`) parsing and scanning.

use super::super::inline::parse_markdown_inline_math;
use super::super::source::edits::{is_code_fence_close, parse_code_fence_open};
use crate::frontmatter::detect_frontmatter_in_str;
use gpui_rich::model::style::LinkTarget;
use std::ops::Range;

/// Internal URI scheme used on [`LinkTarget::href`] to identify wikilinks without leaking
/// Markdown-specific concepts into `gpui-rich`.
pub const WIKILINK_SCHEME: &str = "wikilink:";

/// Encodes a raw wikilink target (such as `chapters/intro#Setup`) into a `wikilink:` href.
pub fn encode_wikilink_href(target: &str) -> String {
    format!("{WIKILINK_SCHEME}{}", target.trim())
}

/// Extracts the raw wikilink target from a `wikilink:` href, returning `None` for other links.
pub fn decode_wikilink_href(href: &str) -> Option<&str> {
    href.strip_prefix(WIKILINK_SCHEME)
}

/// Splits a raw wikilink target into `(note_part, optional_heading_part)`.
///
/// For `chapters/intro#Setup`, returns `("chapters/intro", Some("Setup"))`.
/// For `#Overview`, returns `("", Some("Overview"))`.
pub fn split_wikilink_target(target: &str) -> (&str, Option<&str>) {
    let trimmed = target.trim();
    match trimmed.split_once('#') {
        Some((note, heading)) => {
            let note = note.trim();
            let heading = heading.trim();
            let heading = (!heading.is_empty()).then_some(heading);
            (note, heading)
        }
        None => (trimmed, None),
    }
}

/// Formats a wikilink back to Markdown syntax, preserving escaped pipes (`\|`) when requested.
pub fn format_wikilink_markdown(target: &str, alias: Option<&str>, escaped_pipe: bool) -> String {
    let clean_target = target.trim();
    match alias.map(str::trim).filter(|text| !text.is_empty()) {
        Some(label) if label != clean_target => {
            let separator = if escaped_pipe { "\\|" } else { "|" };
            format!("[[{clean_target}{separator}{label}]]")
        }
        _ => format!("[[{clean_target}]]"),
    }
}

/// Parsed inline wikilink starting at byte 0 of an input slice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedWikilink<'a> {
    /// Trimmed target portion before any `|` alias separator.
    pub target: &'a str,
    /// Visible display slice (alias when present, otherwise target).
    pub display: &'a str,
    /// Byte range of `target` within the input slice.
    pub target_range: Range<usize>,
    /// Byte range of `display` within the input slice.
    pub display_range: Range<usize>,
    /// Whether an explicit `|alias` or `\|alias` was present.
    pub has_alias: bool,
    /// Whether the alias separator used `\|` (GFM table escape).
    pub escaped_pipe: bool,
    /// Total bytes consumed from `[[` through `]]` inclusive.
    pub consumed: usize,
}

impl ParsedWikilink<'_> {
    /// Converts this parsed wikilink into a `gpui-rich` [`LinkTarget`].
    pub fn link_target(&self) -> LinkTarget {
        LinkTarget {
            href: encode_wikilink_href(self.target),
            title: None,
        }
    }
}

/// Parses a wikilink starting at `input` (`[[target]]`, `[[target|alias]]`, `[[target\|alias]]`,
/// `[[target#heading]]`, `[[#heading]]`).
pub fn parse_wikilink(input: &str) -> Option<ParsedWikilink<'_>> {
    let after_open = input.strip_prefix("[[")?;
    let bytes = after_open.as_bytes();
    let mut cursor = 0usize;
    let mut close_offset = None;

    while cursor < bytes.len() {
        match bytes[cursor] {
            b'\n' | b'\r' | b'[' => return None,
            b']' => {
                if bytes.get(cursor + 1) == Some(&b']') {
                    close_offset = Some(cursor);
                    break;
                }
                return None;
            }
            _ => cursor += 1,
        }
    }

    let close = close_offset?;
    let inner = after_open.get(..close)?;
    if inner.trim().is_empty() {
        return None;
    }

    let (raw_target, raw_target_start, alias_info) = split_alias_separator(inner);
    let target_trimmed = raw_target.trim();
    if target_trimmed.is_empty() {
        return None;
    }
    let (note_part, heading_part) = split_wikilink_target(target_trimmed);
    if note_part.is_empty() && heading_part.is_none() {
        return None;
    }

    let leading_trim = raw_target.len() - raw_target.trim_start().len();
    let target_start = 2 + raw_target_start + leading_trim;
    let target_end = target_start + target_trimmed.len();

    let (display, display_range, has_alias, escaped_pipe) =
        if let Some((alias, alias_start, escaped_pipe)) = alias_info {
            if alias.is_empty() {
                return None;
            }
            let start = 2 + alias_start;
            let end = start + alias.len();
            (alias, start..end, true, escaped_pipe)
        } else {
            (target_trimmed, target_start..target_end, false, false)
        };

    Some(ParsedWikilink {
        target: target_trimmed,
        display,
        target_range: target_start..target_end,
        display_range,
        has_alias,
        escaped_pipe,
        consumed: 2 + close + 2,
    })
}

fn split_alias_separator(inner: &str) -> (&str, usize, Option<(&str, usize, bool)>) {
    let bytes = inner.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'\\' && bytes.get(index + 1) == Some(&b'|') {
            let target = &inner[..index];
            let alias_start = index + 2;
            let alias = &inner[alias_start..];
            return (target, 0, Some((alias, alias_start, true)));
        }
        if bytes[index] == b'|' {
            let target = &inner[..index];
            let alias_start = index + 1;
            let alias = &inner[alias_start..];
            return (target, 0, Some((alias, alias_start, false)));
        }
        index += 1;
    }
    (inner, 0, None)
}

/// Wikilink occurrence extracted from a full Markdown source document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScannedWikilink {
    /// Byte range covering `[[...]]` in the source document.
    pub full_range: Range<usize>,
    /// Byte range covering only the trimmed target inside `[[...]]`.
    pub target_range: Range<usize>,
    /// Raw trimmed target string (including any `#heading` fragment).
    pub target: String,
    /// Optional explicit alias text.
    pub alias: Option<String>,
    /// Whether the alias separator used `\|`.
    pub escaped_pipe: bool,
}

/// Scans `source` for all wikilinks outside fenced code blocks, display math blocks, inline code
/// spans, inline math spans, escaped `\[[`, and `![[` embeds.
pub fn scan_wikilinks_in_markdown(source: &str) -> Vec<ScannedWikilink> {
    let mut found = Vec::new();
    let mut active_fence: Option<(char, usize)> = None;
    let mut in_display_math = false;
    let mut offset = detect_frontmatter_in_str(source).map_or(0usize, |span| span.byte_end);
    let body = source.get(offset..).unwrap_or("");

    for raw_line in body.split_inclusive('\n') {
        let line = raw_line.trim_end_matches(['\r', '\n']);
        let trimmed = line.trim();

        if in_display_math {
            if trimmed == "$$" {
                in_display_math = false;
            }
            offset += raw_line.len();
            continue;
        }

        if let Some((fence_char, fence_len)) = active_fence {
            if is_code_fence_close(trimmed, fence_char, fence_len) {
                active_fence = None;
            }
            offset += raw_line.len();
            continue;
        }

        if trimmed.starts_with("$$") {
            let after_open = trimmed.get(2..).unwrap_or("");
            if after_open.trim().is_empty() {
                in_display_math = true;
                offset += raw_line.len();
                continue;
            }
            if after_open.strip_suffix("$$").is_some() {
                offset += raw_line.len();
                continue;
            }
        }

        if let Some((fence_char, fence_len, _)) = parse_code_fence_open(trimmed) {
            active_fence = Some((fence_char, fence_len));
            offset += raw_line.len();
            continue;
        }

        scan_wikilinks_in_line(line, offset, &mut found);
        offset += raw_line.len();
    }

    found
}

fn scan_wikilinks_in_line(line: &str, line_offset: usize, output: &mut Vec<ScannedWikilink>) {
    let bytes = line.as_bytes();
    let mut cursor = 0usize;

    while cursor < bytes.len() {
        let Some(rest) = line.get(cursor..) else {
            break;
        };

        if bytes[cursor] == b'\\'
            && let Some(next) = rest.chars().nth(1)
            && next.is_ascii_punctuation()
        {
            cursor += 1 + next.len_utf8();
            continue;
        }

        if bytes[cursor] == b'`' {
            let tick_len = bytes[cursor..]
                .iter()
                .take_while(|&&byte| byte == b'`')
                .count();
            if let Some(after_code) = find_closing_backticks(bytes, cursor + tick_len, tick_len) {
                cursor = after_code;
            } else {
                cursor += tick_len;
            }
            continue;
        }

        if bytes[cursor] == b'$'
            && let Some((_, consumed)) = parse_markdown_inline_math(rest)
        {
            cursor += consumed;
            continue;
        }

        if rest.starts_with("![[") {
            // Skip `![[` embed syntax without matching its inner `[[`.
            cursor += 3;
            continue;
        }

        if rest.starts_with("[[")
            && let Some(parsed) = parse_wikilink(rest)
        {
            let full_start = line_offset + cursor;
            output.push(ScannedWikilink {
                full_range: full_start..full_start + parsed.consumed,
                target_range: full_start + parsed.target_range.start
                    ..full_start + parsed.target_range.end,
                target: parsed.target.to_owned(),
                alias: parsed.has_alias.then(|| parsed.display.to_owned()),
                escaped_pipe: parsed.escaped_pipe,
            });
            cursor += parsed.consumed;
            continue;
        }

        let Some(character) = rest.chars().next() else {
            break;
        };
        cursor += character.len_utf8();
    }
}

fn find_closing_backticks(bytes: &[u8], start: usize, tick_len: usize) -> Option<usize> {
    let mut search = start;
    while search < bytes.len() {
        if bytes[search] == b'`' {
            let run = bytes[search..]
                .iter()
                .take_while(|&&byte| byte == b'`')
                .count();
            if run == tick_len {
                return Some(search + run);
            }
            search += run;
        } else {
            search += 1;
        }
    }
    None
}
