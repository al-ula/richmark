use super::*;

/// Normalizes label text for matching between rendered SVG lines and Mermaid source labels.
pub fn normalize_label_text(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    let mut index = 0usize;
    let bytes = raw.as_bytes();
    while index < bytes.len() {
        let rest = raw.get(index..).unwrap_or_default();
        if let Some(br_len) = match_br_tag(rest) {
            cleaned.push(' ');
            index += br_len;
            continue;
        }
        if let Some(ch) = rest.chars().next() {
            if ch.is_whitespace() {
                cleaned.push(' ');
            } else {
                cleaned.push(ch);
            }
            index += ch.len_utf8();
        } else {
            break;
        }
    }
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Locates the editable span in `source` corresponding to `label_text` at `occurrence`.
pub fn find_editable_mermaid_label(
    source: &str,
    label_text: &str,
    occurrence: usize,
) -> Option<MermaidLabelMatch> {
    let target = normalize_label_text(label_text);
    if target.is_empty() {
        return None;
    }

    let candidates = collect_source_label_candidates(source);
    for priority in [1u8, 2u8] {
        let matched: Vec<&CandidateSpan> = candidates
            .iter()
            .filter(|candidate| {
                candidate.priority == priority
                    && normalize_label_text(&candidate.display_text) == target
            })
            .collect();
        if !matched.is_empty() {
            let chosen = matched.get(occurrence).or_else(|| matched.last())?;
            return Some(MermaidLabelMatch {
                byte_range: chosen.byte_range.clone(),
                display_text: chosen.display_text.clone(),
                kind: chosen.kind,
            });
        }
    }

    None
}

/// Replaces the label matching `(label_text, occurrence)` inside `source` with `new_text`.
///
/// Returns `None` when the label cannot be located safely or `new_text` is empty or unchanged.
pub fn replace_mermaid_label(
    source: &str,
    label_text: &str,
    occurrence: usize,
    new_text: &str,
) -> Option<String> {
    let trimmed = new_text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let matched = find_editable_mermaid_label(source, label_text, occurrence)?;
    if matched.display_text.trim() == trimmed {
        return None;
    }
    let replacement = format_replacement(matched.kind, &matched.display_text, trimmed);
    let prefix = source.get(..matched.byte_range.start)?;
    let suffix = source.get(matched.byte_range.end..)?;
    let mut updated = String::with_capacity(prefix.len() + replacement.len() + suffix.len());
    updated.push_str(prefix);
    updated.push_str(&replacement);
    updated.push_str(suffix);
    Some(updated)
}

fn format_replacement(kind: LabelSpanKind, original_display: &str, new_text: &str) -> String {
    let inline_multiline = new_text.replace("\r\n", "\n").replace('\n', "<br/>");
    match kind {
        LabelSpanKind::QuotedString => escape_mermaid_quoted(&inline_multiline),
        LabelSpanKind::UnquotedBracket => {
            if needs_flowchart_quoting(&inline_multiline) {
                format!("\"{}\"", escape_mermaid_quoted(&inline_multiline))
            } else {
                inline_multiline
            }
        }
        LabelSpanKind::UnquotedPipe => {
            if needs_pipe_quoting(&inline_multiline) {
                format!("\"{}\"", escape_mermaid_quoted(&inline_multiline))
            } else {
                inline_multiline
            }
        }
        LabelSpanKind::InlineArrow => inline_multiline
            .replace("-->", "->")
            .replace("---", "--")
            .replace("==>", "=>")
            .replace(".->", "->"),
        LabelSpanKind::PlainLineTail => inline_multiline,
        LabelSpanKind::BareFlowchartNode => {
            let formatted = if needs_flowchart_quoting(&inline_multiline) {
                format!("\"{}\"", escape_mermaid_quoted(&inline_multiline))
            } else {
                inline_multiline
            };
            format!("{original_display}[{formatted}]")
        }
        LabelSpanKind::BareSequenceParticipant => {
            format!("{original_display} as {inline_multiline}")
        }
    }
}

fn escape_mermaid_quoted(raw: &str) -> String {
    raw.replace('"', "#quot;")
}

fn needs_flowchart_quoting(text: &str) -> bool {
    text.chars().any(|ch| {
        matches!(
            ch,
            '[' | ']' | '(' | ')' | '{' | '}' | '|' | '"' | '<' | '>' | ';' | '#'
        )
    }) || text.contains("-->")
        || text.contains("---")
}

fn needs_pipe_quoting(text: &str) -> bool {
    text.chars().any(|ch| matches!(ch, '|' | '"' | '\n' | '\r'))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DiagramFamily {
    Flowchart,
    Sequence,
    State,
    Other,
}

fn detect_diagram_family(source: &str) -> DiagramFamily {
    for line in source.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("%%") {
            continue;
        }
        let first = trimmed.split_whitespace().next().unwrap_or_default();
        if first.eq_ignore_ascii_case("flowchart") || first.eq_ignore_ascii_case("graph") {
            return DiagramFamily::Flowchart;
        }
        if first.eq_ignore_ascii_case("sequencediagram") {
            return DiagramFamily::Sequence;
        }
        if first.eq_ignore_ascii_case("statediagram")
            || first.eq_ignore_ascii_case("statediagram-v2")
        {
            return DiagramFamily::State;
        }
        return DiagramFamily::Other;
    }
    DiagramFamily::Other
}

fn collect_source_label_candidates(source: &str) -> Vec<CandidateSpan> {
    let family = detect_diagram_family(source);
    let mut candidates = Vec::new();
    let mut line_start = 0usize;
    let mut saw_header = false;

    for raw_line in source.split_inclusive('\n') {
        let line_no_nl = raw_line.trim_end_matches(['\r', '\n']);
        let leading_ws = line_no_nl.len() - line_no_nl.trim_start().len();
        let trimmed = line_no_nl.trim();
        let trimmed_start = line_start + leading_ws;

        if trimmed.is_empty() || trimmed.starts_with("%%") {
            line_start += raw_line.len();
            continue;
        }

        if !saw_header {
            saw_header = true;
            if is_diagram_header_line(trimmed) {
                line_start += raw_line.len();
                continue;
            }
        }

        scan_line_candidates(trimmed, trimmed_start, family, &mut candidates);
        line_start += raw_line.len();
    }

    candidates
}

fn is_diagram_header_line(trimmed: &str) -> bool {
    let first = trimmed.split_whitespace().next().unwrap_or_default();
    matches!(
        first.to_ascii_lowercase().as_str(),
        "flowchart"
            | "graph"
            | "sequencediagram"
            | "statediagram"
            | "statediagram-v2"
            | "classdiagram"
            | "erdiagram"
            | "pie"
            | "gantt"
            | "journey"
            | "gitgraph"
            | "mindmap"
            | "timeline"
            | "quadrantchart"
            | "requirementdiagram"
            | "c4context"
            | "c4container"
            | "c4component"
            | "sankey-beta"
            | "xychart-beta"
            | "block-beta"
    )
}

fn scan_line_candidates(
    trimmed: &str,
    base_offset: usize,
    family: DiagramFamily,
    candidates: &mut Vec<CandidateSpan>,
) {
    let first_word = trimmed.split_whitespace().next().unwrap_or_default();
    let lower_first = first_word.to_ascii_lowercase();

    // Skip non-label styling, class, and link directives.
    if matches!(
        lower_first.as_str(),
        "style" | "classdef" | "linkstyle" | "click" | "direction" | "end" | "autonumber"
    ) {
        return;
    }

    if lower_first == "title" || lower_first == "section" {
        if let Some((rel_start, rel_end)) = tail_after_keyword(trimmed, first_word.len()) {
            push_plain_candidate(
                trimmed,
                base_offset,
                rel_start,
                rel_end,
                LabelSpanKind::PlainLineTail,
                candidates,
            );
        }
        return;
    }

    if lower_first == "subgraph" {
        let rest = trimmed.get(first_word.len()..).unwrap_or_default();
        if rest.contains('[') {
            scan_flowchart_line(trimmed, base_offset, candidates);
        } else if let Some((rel_start, rel_end)) = tail_after_keyword(trimmed, first_word.len()) {
            push_maybe_quoted_candidate(
                trimmed,
                base_offset,
                rel_start,
                rel_end,
                LabelSpanKind::PlainLineTail,
                candidates,
            );
        }
        return;
    }

    match family {
        DiagramFamily::Sequence => {
            scan_sequence_line(trimmed, base_offset, &lower_first, candidates);
        }
        DiagramFamily::Flowchart => {
            scan_flowchart_line(trimmed, base_offset, candidates);
        }
        DiagramFamily::State => {
            scan_state_line(trimmed, base_offset, &lower_first, candidates);
        }
        DiagramFamily::Other => {
            scan_generic_line(trimmed, base_offset, candidates);
        }
    }
}

fn scan_sequence_line(
    trimmed: &str,
    base_offset: usize,
    lower_first: &str,
    candidates: &mut Vec<CandidateSpan>,
) {
    if lower_first == "participant" || lower_first == "actor" {
        let after_kw = trimmed
            .get(lower_first.len()..)
            .unwrap_or_default()
            .trim_start();
        let after_kw_offset = trimmed.len() - after_kw.len();
        if let Some(as_pos) = find_ascii_word_separator(after_kw, "as") {
            let alias_part = after_kw.get(as_pos + 4..).unwrap_or_default();
            let lead = alias_part.len() - alias_part.trim_start().len();
            let alias = alias_part.trim();
            if !alias.is_empty() {
                let start = after_kw_offset + as_pos + 4 + lead;
                let end = start + alias.len();
                candidates.push(CandidateSpan {
                    byte_range: (base_offset + start)..(base_offset + end),
                    display_text: alias.to_owned(),
                    kind: LabelSpanKind::PlainLineTail,
                    priority: 1,
                });
            }
        } else if !after_kw.is_empty() {
            candidates.push(CandidateSpan {
                byte_range: (base_offset + after_kw_offset)
                    ..(base_offset + after_kw_offset + after_kw.len()),
                display_text: after_kw.to_owned(),
                kind: LabelSpanKind::BareSequenceParticipant,
                priority: 2,
            });
        }
        return;
    }

    if matches!(
        lower_first,
        "loop" | "alt" | "else" | "opt" | "par" | "and" | "critical" | "option" | "break"
    ) {
        if let Some((rel_start, rel_end)) = tail_after_keyword(trimmed, lower_first.len()) {
            push_plain_candidate(
                trimmed,
                base_offset,
                rel_start,
                rel_end,
                LabelSpanKind::PlainLineTail,
                candidates,
            );
        }
        return;
    }

    if let Some(colon_index) = find_unquoted_char(trimmed, ':') {
        let after_colon = trimmed.get(colon_index + 1..).unwrap_or_default();
        let lead = after_colon.len() - after_colon.trim_start().len();
        let label = after_colon.trim();
        if !label.is_empty() {
            let start = colon_index + 1 + lead;
            let end = start + label.len();
            candidates.push(CandidateSpan {
                byte_range: (base_offset + start)..(base_offset + end),
                display_text: label.to_owned(),
                kind: LabelSpanKind::PlainLineTail,
                priority: 1,
            });
        }
    }
}

fn scan_state_line(
    trimmed: &str,
    base_offset: usize,
    lower_first: &str,
    candidates: &mut Vec<CandidateSpan>,
) {
    if lower_first == "state" {
        scan_quoted_strings(trimmed, base_offset, candidates);
        return;
    }
    if let Some(colon_index) = find_unquoted_char(trimmed, ':') {
        let after_colon = trimmed.get(colon_index + 1..).unwrap_or_default();
        let lead = after_colon.len() - after_colon.trim_start().len();
        let label = after_colon.trim();
        if !label.is_empty() {
            let start = colon_index + 1 + lead;
            let end = start + label.len();
            candidates.push(CandidateSpan {
                byte_range: (base_offset + start)..(base_offset + end),
                display_text: label.to_owned(),
                kind: LabelSpanKind::PlainLineTail,
                priority: 1,
            });
        }
    }
}

fn scan_generic_line(trimmed: &str, base_offset: usize, candidates: &mut Vec<CandidateSpan>) {
    scan_quoted_strings(trimmed, base_offset, candidates);
    scan_bracket_labels(trimmed, base_offset, candidates);
    if let Some(colon_index) = find_unquoted_char(trimmed, ':') {
        let after_colon = trimmed.get(colon_index + 1..).unwrap_or_default();
        let lead = after_colon.len() - after_colon.trim_start().len();
        let label = after_colon.trim();
        if !label.is_empty() && !label.starts_with('"') {
            let start = colon_index + 1 + lead;
            let end = start + label.len();
            candidates.push(CandidateSpan {
                byte_range: (base_offset + start)..(base_offset + end),
                display_text: label.to_owned(),
                kind: LabelSpanKind::PlainLineTail,
                priority: 1,
            });
        }
    }
}

fn scan_flowchart_line(trimmed: &str, base_offset: usize, candidates: &mut Vec<CandidateSpan>) {
    scan_bracket_labels(trimmed, base_offset, candidates);
    scan_pipe_edge_labels(trimmed, base_offset, candidates);
    scan_inline_arrow_labels(trimmed, base_offset, candidates);
    scan_bare_flowchart_nodes(trimmed, base_offset, candidates);
}

fn scan_quoted_strings(trimmed: &str, base_offset: usize, candidates: &mut Vec<CandidateSpan>) {
    let bytes = trimmed.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes.get(index) == Some(&b'"') {
            let content_start = index + 1;
            let mut cursor = content_start;
            while cursor < bytes.len() {
                if bytes.get(cursor) == Some(&b'\\') {
                    cursor = (cursor + 2).min(bytes.len());
                    continue;
                }
                if bytes.get(cursor) == Some(&b'"') {
                    break;
                }
                cursor += 1;
            }
            if cursor < bytes.len()
                && let Some(content) = trimmed.get(content_start..cursor)
                && !content.trim().is_empty()
            {
                candidates.push(CandidateSpan {
                    byte_range: (base_offset + content_start)..(base_offset + cursor),
                    display_text: unescape_mermaid_label(content),
                    kind: LabelSpanKind::QuotedString,
                    priority: 1,
                });
            }
            index = cursor + 1;
        } else {
            index += 1;
        }
    }
}
