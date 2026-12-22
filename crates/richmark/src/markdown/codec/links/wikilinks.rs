//! Wikilink (`[[target]]`, `[[target|alias]]`, `[[target#heading]]`) parsing and scanning.

use super::super::inline::parse_markdown_inline_math;
use super::super::source::edits::{is_code_fence_close, parse_code_fence_open};
use crate::frontmatter::detect_frontmatter_in_str;
use gpui_rich::model::style::LinkTarget;
use std::ops::Range;

/// Internal URI scheme used on [`LinkTarget::href`] to identify wikilinks without leaking
/// Markdown-specific concepts into `gpui-rich`.
pub const WIKILINK_SCHEME: &str = "wikilink:";

/// Internal URI scheme used on `ImageAssetId` to identify `![[...]]` wikilink image embeds.
pub const WIKILINK_IMAGE_SCHEME: &str = "wikilink-image:";

/// Encodes a raw wikilink target (such as `chapters/intro#Setup`) into a `wikilink:` href.
pub fn encode_wikilink_href(target: &str) -> String {
    format!("{WIKILINK_SCHEME}{}", target.trim())
}

/// Extracts the raw wikilink target from a `wikilink:` href, returning `None` for other links.
pub fn decode_wikilink_href(href: &str) -> Option<&str> {
    href.strip_prefix(WIKILINK_SCHEME)
}

/// Encodes a raw wikilink image target (such as `assets/diagram.svg`) into a `wikilink-image:` ID.
pub fn encode_wikilink_image_asset_id(target: &str) -> String {
    format!("{WIKILINK_IMAGE_SCHEME}{}", target.trim())
}

/// Extracts the raw wikilink image target from a `wikilink-image:` asset ID.
pub fn decode_wikilink_image_asset_id(asset_id: &str) -> Option<&str> {
    asset_id.strip_prefix(WIKILINK_IMAGE_SCHEME)
}

/// Returns `true` when `path` ends with a supported raster or SVG image file extension.
pub fn is_wikilink_image_extension(path: &str) -> bool {
    let trimmed = path.trim();
    let Some((_, ext)) = trimmed.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" | "tif" | "tiff"
    )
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

/// Parsed inline wikilink image embed starting at byte 0 of an input slice.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedWikilinkImage<'a> {
    /// Trimmed image target path or filename before any `|` modifier.
    pub target: &'a str,
    /// Optional explicit alt text.
    pub alt: Option<&'a str>,
    /// Optional explicit display width in CSS pixels.
    pub width_px: Option<f32>,
    /// Optional explicit display height in CSS pixels.
    pub height_px: Option<f32>,
    /// Byte range of `target` within the input slice.
    pub target_range: Range<usize>,
    /// Whether modifiers used escaped pipes (`\|`, GFM table convention).
    pub escaped_pipe: bool,
    /// Total bytes consumed from `![[` through `]]` inclusive.
    pub consumed: usize,
}

/// Parses a wikilink image embed (`![[target]]`, `![[target|480]]`, `![[target|480x320]]`,
/// `![[target|Alt text]]`, `![[target|Alt text|480]]`, or `\|` table variants).
///
/// Only targets with a supported image extension are parsed so note transclusions (`![[note]]`)
/// remain untouched literal text.
pub fn parse_wikilink_image(input: &str) -> Option<ParsedWikilinkImage<'_>> {
    let after_open = input.strip_prefix("![[")?;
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

    let (raw_target, _, first_rest) = split_alias_separator(inner);
    let target_trimmed = raw_target.trim();
    if target_trimmed.is_empty() || !is_wikilink_image_extension(target_trimmed) {
        return None;
    }

    let leading_trim = raw_target.len() - raw_target.trim_start().len();
    let target_start = 3 + leading_trim;
    let target_end = target_start + target_trimmed.len();

    let mut alt: Option<&str> = None;
    let mut width_px: Option<f32> = None;
    let mut height_px: Option<f32> = None;
    let mut escaped_pipe = false;

    if let Some((after_first, _, first_escaped)) = first_rest {
        escaped_pipe = first_escaped;
        let (first_mod, _, second_rest) = split_alias_separator(after_first);
        if let Some((second_mod, _, second_escaped)) = second_rest {
            escaped_pipe |= second_escaped;
            if let Some((w, h)) = parse_wikilink_image_dimensions(second_mod) {
                let first_trimmed = first_mod.trim();
                alt = (!first_trimmed.is_empty()).then_some(first_trimmed);
                width_px = Some(w);
                height_px = h;
            } else {
                let combined = after_first.trim();
                alt = (!combined.is_empty()).then_some(combined);
            }
        } else if let Some((w, h)) = parse_wikilink_image_dimensions(first_mod) {
            width_px = Some(w);
            height_px = h;
        } else {
            let trimmed_alt = first_mod.trim();
            alt = (!trimmed_alt.is_empty()).then_some(trimmed_alt);
        }
    }

    Some(ParsedWikilinkImage {
        target: target_trimmed,
        alt,
        width_px,
        height_px,
        target_range: target_start..target_end,
        escaped_pipe,
        consumed: 3 + close + 2,
    })
}

/// Formats a wikilink image embed back to Markdown syntax, preserving optional alt text,
/// CSS pixel dimensions, and escaped pipes (`\|`) when requested.
pub fn format_wikilink_image_markdown(
    target: &str,
    alt: Option<&str>,
    width_px: Option<f32>,
    height_px: Option<f32>,
    escaped_pipe: bool,
) -> String {
    let clean_target = target.trim();
    let separator = if escaped_pipe { "\\|" } else { "|" };
    let clean_alt = alt.map(str::trim).filter(|text| !text.is_empty());
    let dim_segment = match (
        width_px.filter(|&w| w > 0.0),
        height_px.filter(|&h| h > 0.0),
    ) {
        (Some(w), Some(h)) => Some(format!("{}x{}", w.round() as u32, h.round() as u32)),
        (Some(w), None) => Some(format!("{}", w.round() as u32)),
        _ => None,
    };

    let mut out = format!("![[{clean_target}");
    if let Some(alt_text) = clean_alt {
        out.push_str(separator);
        out.push_str(alt_text);
    }
    if let Some(dim) = dim_segment {
        out.push_str(separator);
        out.push_str(&dim);
    }
    out.push_str("]]");
    out
}

fn parse_wikilink_image_dimensions(raw: &str) -> Option<(f32, Option<f32>)> {
    const MAX_DIM: u32 = 10_000;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((w_str, h_str)) = trimmed
        .split_once('x')
        .or_else(|| trimmed.split_once('X'))
        .or_else(|| trimmed.split_once('×'))
    {
        let width = w_str.trim().parse::<u32>().ok()?;
        let height = h_str.trim().parse::<u32>().ok()?;
        if (1..=MAX_DIM).contains(&width) && (1..=MAX_DIM).contains(&height) {
            return Some((width as f32, Some(height as f32)));
        }
        return None;
    }
    let width = trimmed.parse::<u32>().ok()?;
    ((1..=MAX_DIM).contains(&width)).then_some((width as f32, None))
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
    scan_wikilink_kind_in_markdown(source, false)
}

/// Scans `source` for all `![[image]]` wikilink embeds outside fenced code blocks, display math
/// blocks, inline code spans, inline math spans, and escapes.
pub fn scan_wikilink_images_in_markdown(source: &str) -> Vec<ScannedWikilink> {
    scan_wikilink_kind_in_markdown(source, true)
}

fn scan_wikilink_kind_in_markdown(source: &str, images_only: bool) -> Vec<ScannedWikilink> {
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

        scan_wikilinks_in_line(line, offset, images_only, &mut found);
        offset += raw_line.len();
    }

    found
}

fn scan_wikilinks_in_line(
    line: &str,
    line_offset: usize,
    images_only: bool,
    output: &mut Vec<ScannedWikilink>,
) {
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
            if images_only && let Some(parsed) = parse_wikilink_image(rest) {
                let full_start = line_offset + cursor;
                output.push(ScannedWikilink {
                    full_range: full_start..full_start + parsed.consumed,
                    target_range: full_start + parsed.target_range.start
                        ..full_start + parsed.target_range.end,
                    target: parsed.target.to_owned(),
                    alias: parsed.alt.map(str::to_owned),
                    escaped_pipe: parsed.escaped_pipe,
                });
                cursor += parsed.consumed;
                continue;
            }
            // Skip `![[` embed syntax without matching its inner `[[`.
            cursor += 3;
            continue;
        }

        if !images_only
            && rest.starts_with("[[")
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
