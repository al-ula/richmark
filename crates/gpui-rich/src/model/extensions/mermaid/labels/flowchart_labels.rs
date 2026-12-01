use super::*;

pub(super) fn scan_bracket_labels(
    trimmed: &str,
    base_offset: usize,
    candidates: &mut Vec<CandidateSpan>,
) {
    const DELIMITERS: [(&str, &str); 14] = [
        ("(((", ")))"),
        ("((", "))"),
        ("([", "])"),
        ("[[", "]]"),
        ("[(", ")]"),
        ("{{", "}}"),
        ("[/", "/]"),
        ("[/", "\\]"),
        ("[\\", "\\]"),
        ("[\\", "/]"),
        ("[", "]"),
        ("(", ")"),
        ("{", "}"),
        (">", "]"),
    ];

    let bytes = trimmed.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes.get(index) == Some(&b'"') {
            index = skip_quoted_literal(bytes, index);
            continue;
        }

        // Only match node shape delimiters when immediately preceded by an alphanumeric or `_`
        // node-id character (so arrows such as `-->` or `==>` never match the `>...]` flag shape).
        let preceded_by_ident = index > 0
            && bytes
                .get(index - 1)
                .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_');
        if !preceded_by_ident {
            index += 1;
            continue;
        }

        let rest = trimmed.get(index..).unwrap_or_default();
        let mut matched_pair: Option<(&str, &str, usize)> = None;
        for (open, close) in DELIMITERS {
            if rest.starts_with(open) {
                let inner_start = index + open.len();
                if let Some(close_pos) = find_closing_delimiter(trimmed, inner_start, close) {
                    matched_pair = Some((open, close, close_pos));
                    break;
                }
            }
        }

        if let Some((open, close, close_pos)) = matched_pair {
            let inner_start = index + open.len();
            let raw_inner = trimmed.get(inner_start..close_pos).unwrap_or_default();
            let trimmed_inner = raw_inner.trim();
            if !trimmed_inner.is_empty() {
                if trimmed_inner.starts_with('"')
                    && trimmed_inner.ends_with('"')
                    && trimmed_inner.len() >= 2
                {
                    let lead = raw_inner.len() - raw_inner.trim_start().len();
                    let quote_inner_start = inner_start + lead + 1;
                    let quote_inner_end = quote_inner_start + trimmed_inner.len() - 2;
                    if let Some(inner_text) = trimmed.get(quote_inner_start..quote_inner_end) {
                        candidates.push(CandidateSpan {
                            byte_range: (base_offset + quote_inner_start)
                                ..(base_offset + quote_inner_end),
                            display_text: unescape_mermaid_label(inner_text),
                            kind: LabelSpanKind::QuotedString,
                            priority: 1,
                        });
                    }
                } else {
                    candidates.push(CandidateSpan {
                        byte_range: (base_offset + inner_start)..(base_offset + close_pos),
                        display_text: unescape_mermaid_label(trimmed_inner),
                        kind: LabelSpanKind::UnquotedBracket,
                        priority: 1,
                    });
                }
            }
            index = close_pos + close.len();
            continue;
        }

        index += 1;
    }
}

pub(super) fn scan_pipe_edge_labels(
    trimmed: &str,
    base_offset: usize,
    candidates: &mut Vec<CandidateSpan>,
) {
    let bytes = trimmed.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes.get(index) == Some(&b'"') {
            index = skip_quoted_literal(bytes, index);
            continue;
        }
        if bytes.get(index) == Some(&b'|') {
            let inner_start = index + 1;
            let mut cursor = inner_start;
            let mut in_quotes = false;
            while cursor < bytes.len() {
                match bytes.get(cursor) {
                    Some(b'"') => in_quotes = !in_quotes,
                    Some(b'|') if !in_quotes => break,
                    _ => {}
                }
                cursor += 1;
            }
            if cursor < bytes.len() {
                let raw_inner = trimmed.get(inner_start..cursor).unwrap_or_default();
                let trimmed_inner = raw_inner.trim();
                if !trimmed_inner.is_empty() {
                    if trimmed_inner.starts_with('"')
                        && trimmed_inner.ends_with('"')
                        && trimmed_inner.len() >= 2
                    {
                        let lead = raw_inner.len() - raw_inner.trim_start().len();
                        let quote_start = inner_start + lead + 1;
                        let quote_end = quote_start + trimmed_inner.len() - 2;
                        if let Some(inner_text) = trimmed.get(quote_start..quote_end) {
                            candidates.push(CandidateSpan {
                                byte_range: (base_offset + quote_start)..(base_offset + quote_end),
                                display_text: unescape_mermaid_label(inner_text),
                                kind: LabelSpanKind::QuotedString,
                                priority: 1,
                            });
                        }
                    } else {
                        candidates.push(CandidateSpan {
                            byte_range: (base_offset + inner_start)..(base_offset + cursor),
                            display_text: unescape_mermaid_label(trimmed_inner),
                            kind: LabelSpanKind::UnquotedPipe,
                            priority: 1,
                        });
                    }
                }
                index = cursor + 1;
                continue;
            }
        }
        index += 1;
    }
}

pub(super) fn scan_inline_arrow_labels(
    trimmed: &str,
    base_offset: usize,
    candidates: &mut Vec<CandidateSpan>,
) {
    const PATTERNS: [(&str, &str); 4] = [
        (" -- ", " --> "),
        (" -- ", " --- "),
        (" -. ", " .-> "),
        (" == ", " ==> "),
    ];
    for (start_pat, end_pat) in PATTERNS {
        let mut search_from = 0usize;
        while let Some(rel_start) = trimmed
            .get(search_from..)
            .and_then(|slice| slice.find(start_pat))
        {
            let content_start = search_from + rel_start + start_pat.len();
            let Some(rel_end) = trimmed
                .get(content_start..)
                .and_then(|slice| slice.find(end_pat))
            else {
                break;
            };
            let content_end = content_start + rel_end;
            let raw = trimmed.get(content_start..content_end).unwrap_or_default();
            let label = raw.trim();
            if !label.is_empty() {
                let lead = raw.len() - raw.trim_start().len();
                candidates.push(CandidateSpan {
                    byte_range: (base_offset + content_start + lead)
                        ..(base_offset + content_start + lead + label.len()),
                    display_text: unescape_mermaid_label(label),
                    kind: LabelSpanKind::InlineArrow,
                    priority: 1,
                });
            }
            search_from = content_end + end_pat.len();
        }
    }
}

pub(super) fn scan_bare_flowchart_nodes(
    trimmed: &str,
    base_offset: usize,
    candidates: &mut Vec<CandidateSpan>,
) {
    let bytes = trimmed.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes.get(index) == Some(&b'"') {
            index = skip_quoted_literal(bytes, index);
            continue;
        }
        if bytes.get(index) == Some(&b'|') {
            index += 1;
            while index < bytes.len() && bytes.get(index) != Some(&b'|') {
                index += 1;
            }
            index = (index + 1).min(bytes.len());
            continue;
        }
        if bytes
            .get(index)
            .is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_')
        {
            let start = index;
            while index < bytes.len() && bytes.get(index).is_some_and(|byte| is_ident_byte(*byte)) {
                index += 1;
            }
            let next_byte = bytes.get(index).copied();
            let has_shape = matches!(next_byte, Some(b'[' | b'(' | b'{' | b'>'));
            if !has_shape
                && let Some(token) = trimmed.get(start..index)
                && !matches!(
                    token.to_ascii_lowercase().as_str(),
                    "subgraph" | "end" | "flowchart" | "graph" | "class"
                )
            {
                candidates.push(CandidateSpan {
                    byte_range: (base_offset + start)..(base_offset + index),
                    display_text: token.to_owned(),
                    kind: LabelSpanKind::BareFlowchartNode,
                    priority: 2,
                });
            }
            continue;
        }
        index += 1;
    }
}

pub(super) fn push_plain_candidate(
    trimmed: &str,
    base_offset: usize,
    rel_start: usize,
    rel_end: usize,
    kind: LabelSpanKind,
    candidates: &mut Vec<CandidateSpan>,
) {
    if let Some(slice) = trimmed.get(rel_start..rel_end)
        && !slice.is_empty()
    {
        candidates.push(CandidateSpan {
            byte_range: (base_offset + rel_start)..(base_offset + rel_end),
            display_text: unescape_mermaid_label(slice),
            kind,
            priority: 1,
        });
    }
}

pub(super) fn push_maybe_quoted_candidate(
    trimmed: &str,
    base_offset: usize,
    rel_start: usize,
    rel_end: usize,
    fallback_kind: LabelSpanKind,
    candidates: &mut Vec<CandidateSpan>,
) {
    let Some(slice) = trimmed.get(rel_start..rel_end) else {
        return;
    };
    if slice.starts_with('"') && slice.ends_with('"') && slice.len() >= 2 {
        let inner_start = rel_start + 1;
        let inner_end = rel_end - 1;
        push_plain_candidate(
            trimmed,
            base_offset,
            inner_start,
            inner_end,
            LabelSpanKind::QuotedString,
            candidates,
        );
    } else {
        push_plain_candidate(
            trimmed,
            base_offset,
            rel_start,
            rel_end,
            fallback_kind,
            candidates,
        );
    }
}

pub(super) fn tail_after_keyword(trimmed: &str, keyword_len: usize) -> Option<(usize, usize)> {
    let rest = trimmed.get(keyword_len..)?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let lead = rest.len() - rest.trim_start().len();
    let label = rest.trim();
    if label.is_empty() {
        return None;
    }
    let start = keyword_len + lead;
    Some((start, start + label.len()))
}

pub(super) fn find_ascii_word_separator(haystack: &str, word: &str) -> Option<usize> {
    let bytes = haystack.as_bytes();
    let needle = word.as_bytes();
    if bytes.len() < needle.len() + 2 {
        return None;
    }
    for index in 0..=(bytes.len() - needle.len() - 2) {
        let before_ws = bytes.get(index).is_some_and(u8::is_ascii_whitespace);
        let after_ws = bytes
            .get(index + 1 + needle.len())
            .is_some_and(u8::is_ascii_whitespace);
        if before_ws
            && after_ws
            && haystack
                .get(index + 1..index + 1 + needle.len())
                .is_some_and(|slice| slice.eq_ignore_ascii_case(word))
        {
            return Some(index);
        }
    }
    None
}

pub(super) fn find_unquoted_char(input: &str, target: char) -> Option<usize> {
    let mut in_quotes = false;
    for (index, ch) in input.char_indices() {
        if ch == '"' {
            in_quotes = !in_quotes;
        } else if ch == target && !in_quotes {
            return Some(index);
        }
    }
    None
}

fn find_closing_delimiter(input: &str, start: usize, close: &str) -> Option<usize> {
    let bytes = input.as_bytes();
    let close_bytes = close.as_bytes();
    let mut cursor = start;
    let mut in_quotes = false;
    while cursor + close_bytes.len() <= bytes.len() {
        if bytes.get(cursor) == Some(&b'"') {
            in_quotes = !in_quotes;
            cursor += 1;
            continue;
        }
        if !in_quotes
            && input
                .get(cursor..cursor + close_bytes.len())
                .is_some_and(|slice| slice == close)
        {
            return Some(cursor);
        }
        cursor += 1;
    }
    None
}

fn skip_quoted_literal(bytes: &[u8], open_quote: usize) -> usize {
    let mut cursor = open_quote + 1;
    while cursor < bytes.len() {
        if bytes.get(cursor) == Some(&b'\\') {
            cursor = (cursor + 2).min(bytes.len());
            continue;
        }
        if bytes.get(cursor) == Some(&b'"') {
            return cursor + 1;
        }
        cursor += 1;
    }
    bytes.len()
}

fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

pub(super) fn unescape_mermaid_label(raw: &str) -> String {
    let with_quotes = raw.replace("#quot;", "\"");
    let mut out = String::with_capacity(with_quotes.len());
    let mut index = 0usize;
    let bytes = with_quotes.as_bytes();
    while index < bytes.len() {
        let rest = with_quotes.get(index..).unwrap_or_default();
        if let Some(br_len) = match_br_tag(rest) {
            out.push('\n');
            index += br_len;
            continue;
        }
        if let Some(ch) = rest.chars().next() {
            out.push(ch);
            index += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

pub(super) fn match_br_tag(rest: &str) -> Option<usize> {
    if !rest.starts_with('<') {
        return None;
    }
    let close = rest.find('>')?;
    let inside = rest.get(1..close)?.trim();
    if inside.eq_ignore_ascii_case("br")
        || inside.eq_ignore_ascii_case("br/")
        || inside.eq_ignore_ascii_case("br /")
    {
        Some(close + 1)
    } else {
        None
    }
}

// --- SVG scanning & geometry helpers ---

#[derive(Clone, Copy, Debug)]
pub(super) struct Affine2D {
    pub(super) a: f32,
    pub(super) b: f32,
    pub(super) c: f32,
    pub(super) d: f32,
    pub(super) e: f32,
    pub(super) f: f32,
}
