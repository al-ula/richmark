use super::super::inline::project_source_inline;
use super::super::links::{
    FootnoteTarget, MarkdownLinkContext, is_definition_line, normalize_label,
    parse_footnote_definition, parse_link_reference_definition,
};
use super::super::source::edits::{
    ParsedListItem, is_horizontal_rule, parse_atx_heading, parse_code_fence_open,
    parse_list_item_line,
};
use super::super::source::paragraphs::{
    build_source_paragraph, is_source_paragraph_continuation, is_source_paragraph_line,
};
use super::super::{MarkdownCodecConfig, MarkdownSourcePresentation};
use gpui_rich::model::anchors::{FootnoteBodyData, footnote_body_kind_with_data};
use gpui_rich::model::block::{BlockId, BlockKind, BlockNode, Document, ListId};
use gpui_rich::model::extensions::equation::{EquationBlockData, EquationBlockSpec};
use gpui_rich::model::inline::InlineContent;
use gpui_rich::model::source::{
    SourceBlockInteraction, SourceBlockMapping, SourceBlockPresentation, SourceBuffer,
    SourceChange, SourceRichPresentation, SourceTextMap,
};
use gpui_rich::model::style::{BlockStyle, StyleId};

/// Strips up to 3 leading ASCII spaces (CommonMark block-starter indentation rule).
/// Returns `(stripped_slice, spaces_stripped)` or `None` if indented by 4+ spaces or a tab.
pub(in crate::markdown::codec) fn strip_up_to_three_spaces(line: &str) -> Option<(&str, usize)> {
    let spaces = line.bytes().take_while(|&byte| byte == b' ').count();
    if spaces > 3 || line.as_bytes().get(spaces) == Some(&b'\t') {
        return None;
    }
    Some((line.get(spaces..)?, spaces))
}

/// Strips up to `max_spaces` leading ASCII spaces from a fenced code body line (CommonMark §4.5).
pub(in crate::markdown::codec) fn strip_fence_body_indent(line: &str, max_spaces: usize) -> &str {
    if max_spaces == 0 {
        return line;
    }
    let spaces = line
        .bytes()
        .take(max_spaces)
        .take_while(|&byte| byte == b' ')
        .count();
    line.get(spaces..).unwrap_or(line)
}

/// Parses a CommonMark Setext heading underline (`===` -> level 1, `---` -> level 2).
pub(in crate::markdown::codec) fn parse_setext_underline(line: &str) -> Option<u8> {
    let (rest, _) = strip_up_to_three_spaces(line)?;
    let trimmed = rest.trim_end_matches([' ', '\t']);
    if trimmed.is_empty() {
        return None;
    }
    let first = *trimmed.as_bytes().first()?;
    if !matches!(first, b'=' | b'-') {
        return None;
    }
    trimmed
        .bytes()
        .all(|byte| byte == first)
        .then_some(if first == b'=' { 1 } else { 2 })
}

/// Strips a CommonMark indented code block prefix (4 spaces, or 0–3 spaces followed by `\t`).
/// Returns `(stripped_body, prefix_bytes)`.
pub(in crate::markdown::codec) fn strip_indented_code_prefix(line: &str) -> Option<(&str, usize)> {
    if let Some(rest) = line.strip_prefix("    ") {
        return Some((rest, 4));
    }
    let spaces = line
        .bytes()
        .take(3)
        .take_while(|&byte| byte == b' ')
        .count();
    if line.as_bytes().get(spaces) == Some(&b'\t') {
        let prefix = spaces + 1;
        return Some((line.get(prefix..)?, prefix));
    }
    None
}

/// Decodes a CommonMark indented code block starting at `lines[0]`.
pub(in crate::markdown::codec) fn parse_indented_code_block(
    lines: &[&str],
    document: &mut Document,
) -> Option<(BlockNode, usize)> {
    let (first_body, _) = strip_indented_code_prefix(lines.first()?)?;
    if first_body.trim().is_empty() {
        return None;
    }

    let mut code_lines = vec![first_body];
    let mut consumed = 1usize;
    let mut pending_blanks: Vec<&str> = Vec::new();

    while let Some(&candidate) = lines.get(consumed) {
        if let Some((body, _)) = strip_indented_code_prefix(candidate) {
            code_lines.append(&mut pending_blanks);
            code_lines.push(body);
            consumed += 1;
        } else if candidate.trim().is_empty() {
            pending_blanks.push("");
            consumed += 1;
        } else {
            break;
        }
    }

    // Do not consume trailing blank lines that are not followed by more indented code.
    let actual_consumed = consumed - pending_blanks.len();
    let block = BlockNode::new(
        document.alloc_block_id(),
        BlockKind::code_block(None, InlineContent::plain(code_lines.join("\n"))),
        BlockStyle::named(StyleId::CODE_BLOCK),
    );
    Some((block, actual_consumed))
}

/// Projects a CommonMark indented code block in live source mode.
pub(in crate::markdown::codec) fn project_source_indented_code(
    source: &SourceBuffer,
    lines: &[&str],
    line_index: usize,
    presentation: &MarkdownSourcePresentation,
    document: &mut Document,
) -> Option<SourceBlockPresentation> {
    let first_line = *lines.get(line_index)?;
    let (first_body, first_prefix) = strip_indented_code_prefix(first_line)?;
    if first_body.trim().is_empty() {
        return None;
    }

    let first_range = source.lines().get(line_index)?;
    let mut code_lines = vec![first_body];
    let mut body_ranges = Vec::new();
    body_ranges.push(first_range.start + first_prefix..first_range.end);
    let mut pending_blanks: Vec<(&str, std::ops::Range<usize>)> = Vec::new();
    let mut cursor = line_index + 1;

    while let Some(&candidate) = lines.get(cursor) {
        let range = source.lines().get(cursor)?;
        if let Some((body, prefix)) = strip_indented_code_prefix(candidate) {
            for (blank_text, blank_range) in pending_blanks.drain(..) {
                code_lines.push(blank_text);
                body_ranges.push(blank_range);
            }
            code_lines.push(body);
            body_ranges.push(range.start + prefix..range.end);
            cursor += 1;
        } else if candidate.trim().is_empty() {
            pending_blanks.push(("", range.end..range.end));
            cursor += 1;
        } else {
            break;
        }
    }

    let end_line = cursor - pending_blanks.len();
    let block = BlockNode::new(
        document.alloc_block_id(),
        BlockKind::code_block(None, InlineContent::plain(code_lines.join("\n"))),
        BlockStyle::named(StyleId::CODE_BLOCK),
    );
    Some(SourceBlockPresentation {
        lines: line_index..end_line,
        block,
        interaction: presentation.code_block_interaction,
        mapping: SourceBlockMapping::CodeBlock {
            language: first_range.start..first_range.start,
            body_lines: body_ranges,
            closing_line: None,
        },
    })
}

/// Projects a CommonMark Setext heading (`text\n===` or `text\n---`) in live source mode.
pub(in crate::markdown::codec) fn project_source_setext_heading(
    source: &SourceBuffer,
    lines: &[&str],
    start: usize,
    presentation: &MarkdownSourcePresentation,
    links: &MarkdownLinkContext,
) -> Option<SourceBlockPresentation> {
    let config = presentation.config;
    if !is_source_paragraph_line(lines.get(start)?, config) {
        return None;
    }
    let mut end = start + 1;
    let mut level = None;
    while let Some(&next) = lines.get(end) {
        if let Some(parsed_level) = parse_setext_underline(next) {
            level = Some(parsed_level);
            break;
        }
        if !is_source_paragraph_continuation(next, config) {
            return None;
        }
        end += 1;
    }
    let level = level?;
    let (content, mut mapping) =
        build_source_paragraph(source, start..end, |line| lines[line], presentation, links);
    let underline_end = source.lines().get(end)?.end;
    let prev_end = mapping.source.end;
    mapping.source.end = underline_end;
    let projected_end = content.len();
    mapping.substitutions.push(SourceChange {
        old: prev_end..underline_end,
        new: projected_end..projected_end,
    });
    Some(SourceBlockPresentation {
        lines: start..end + 1,
        block: BlockNode::new(
            BlockId(0),
            BlockKind::heading(level, false, content),
            BlockStyle::named(StyleId::heading(level)),
        ),
        interaction: SourceBlockInteraction::Interactive,
        mapping: SourceBlockMapping::Text(mapping),
    })
}

/// Returns `true` if `line` is an indented continuation line belonging to the preceding list item.
pub(in crate::markdown::codec) fn is_list_continuation_line(
    line: &str,
    config: MarkdownCodecConfig,
) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return false;
    }
    let indented = line.starts_with("  ") || line.starts_with('\t');
    if !indented || parse_list_item_line(line).is_some() || is_definition_line(line) {
        return false;
    }
    !(config.math_expressions && trimmed.starts_with("$$"))
        && !trimmed.starts_with('>')
        && parse_code_fence_open(trimmed).is_none()
        && !is_horizontal_rule(trimmed)
        && parse_atx_heading(trimmed).is_none()
}

pub(super) fn project_source_special_block(
    lines: &[&str],
    line: usize,
    presentation: &MarkdownSourcePresentation,
) -> Option<SourceBlockPresentation> {
    let trimmed = lines[line].trim();
    let (block, len, interaction) = if let Some(rest) = trimmed
        .strip_prefix("$$")
        .filter(|_| presentation.config.math_expressions)
    {
        let (body, len) = if rest.is_empty() {
            let close = lines[line + 1..]
                .iter()
                .position(|line| line.trim() == "$$")?
                + line
                + 1;
            (lines[line + 1..close].join("\n"), close - line + 1)
        } else {
            (rest.strip_suffix("$$")?.trim().to_owned(), 1)
        };
        (
            BlockNode::new(
                BlockId(0),
                BlockKind::leaf::<EquationBlockSpec>(EquationBlockData::new(body)),
                BlockStyle::default().with_spacing(Some(8.0), Some(10.0)),
            ),
            len,
            presentation.fence_interaction,
        )
    } else if strip_up_to_three_spaces(lines[line])
        .is_some_and(|(rest, _)| is_horizontal_rule(rest.trim_end()))
    {
        (
            BlockNode::new(
                BlockId(0),
                BlockKind::horizontal_rule(),
                BlockStyle::default().with_spacing(Some(10.0), Some(10.0)),
            ),
            1,
            SourceBlockInteraction::CollapseOnFocus,
        )
    } else {
        return None;
    };
    Some(SourceBlockPresentation {
        lines: line..line + len,
        block,
        interaction,
        mapping: SourceBlockMapping::Opaque,
    })
}

pub(super) fn project_source_list_item(
    source: &SourceBuffer,
    lines: &[&str],
    line: usize,
    item: ParsedListItem<'_>,
    list: ListId,
    presentation: &MarkdownSourcePresentation,
    links: &MarkdownLinkContext,
) -> SourceBlockPresentation {
    let config = presentation.config;
    let mut end_line = line + 1;
    if presentation.paragraph_mode {
        while lines
            .get(end_line)
            .is_some_and(|candidate| is_list_continuation_line(candidate, config))
        {
            end_line += 1;
        }
    }
    let (content, mapping) = if end_line > line + 1 {
        build_source_paragraph(
            source,
            line..end_line,
            |line_idx| {
                if line_idx == line {
                    item.body
                } else {
                    lines[line_idx]
                }
            },
            presentation,
            links,
        )
    } else {
        let range = source.lines()[line].clone();
        let body_start = range.end - item.body.len();
        let mut mapping = SourceTextMap {
            substitutions: vec![SourceChange {
                old: range.start..body_start,
                new: 0..0,
            }],
            source: range,
            hidden: Vec::new(),
        };
        let content =
            project_source_inline(item.body, 0..item.body.len(), config, links, &mut mapping);
        (content, mapping)
    };
    let style = BlockStyle::default()
        .with_indent(24.0 * (f32::from(item.indent_level) + 1.0), 0.0)
        .with_spacing(None, Some(4.0));
    SourceBlockPresentation {
        lines: line..end_line,
        block: BlockNode::new(
            BlockId(0),
            BlockKind::list_item(list, item.kind, item.indent_level, item.checked, content),
            style,
        ),
        interaction: SourceBlockInteraction::Interactive,
        mapping: SourceBlockMapping::Text(mapping),
    }
}

/// Projects an ATX heading (`#`..`######`) as a native `BlockKind::Heading` in live source mode.
pub(in crate::markdown::codec) fn project_source_atx_heading(
    source: &SourceBuffer,
    line: usize,
    text: &str,
    level: u8,
    body: &str,
    config: MarkdownCodecConfig,
    links: &MarkdownLinkContext,
) -> SourceBlockPresentation {
    let start = if body.is_empty() {
        text.len()
    } else {
        body.as_ptr() as usize - text.as_ptr() as usize
    };
    let end = start + body.len();
    let mut mapping = SourceTextMap {
        source: source.lines()[line].clone(),
        substitutions: Vec::new(),
        hidden: Vec::new(),
    };
    let content = project_source_inline(text, start..end, config, links, &mut mapping);
    SourceBlockPresentation {
        lines: line..line + 1,
        block: BlockNode::new(
            BlockId(0),
            BlockKind::heading(level, false, content),
            BlockStyle::named(StyleId::heading(level)),
        ),
        interaction: SourceBlockInteraction::Interactive,
        mapping: SourceBlockMapping::Text(mapping),
    }
}

/// Consumes a single- or multi-line link reference definition or footnote definition in live
/// source projection so indented continuation lines are not misclassified as indented code blocks
/// or merged into paragraphs. Returns `(next_line, is_footnote_definition)` when handled.
pub(super) fn project_source_definition_lines(
    source: &SourceBuffer,
    lines: &[&str],
    line: usize,
    config: MarkdownCodecConfig,
    links: &MarkdownLinkContext,
    previous_was_footnote: bool,
    projection: &mut SourceRichPresentation,
) -> Option<(usize, bool)> {
    if let Some((_, _, consumed)) = parse_link_reference_definition(&lines[line..]) {
        projection
            .protected_hidden_lines
            .push(line..line + consumed);
        return Some((line + consumed, false));
    }
    if let Some((raw_label, _, consumed)) = parse_footnote_definition(&lines[line..]) {
        let normalized = normalize_label(&raw_label);
        let display_label = match links.footnotes.get(&normalized) {
            Some(FootnoteTarget::Index(number)) => format!("{number}."),
            _ => format!("{raw_label}."),
        };
        let mut children = Vec::with_capacity(consumed);
        let mut maps = Vec::with_capacity(consumed);
        for offset_in_def in 0..consumed {
            let current_line = line + offset_in_def;
            let Some(line_range) = source.lines().get(current_line).cloned() else {
                break;
            };
            let line_text = &source.text()[line_range.clone()];
            let body_start = if offset_in_def == 0 {
                footnote_definition_body_offset(line_text).unwrap_or(line_text.len())
            } else {
                line_text.len() - line_text.trim_start_matches([' ', '\t']).len()
            };
            let mut map = SourceTextMap {
                source: line_range,
                substitutions: Vec::new(),
                hidden: Vec::new(),
            };
            let content = project_source_inline(
                line_text,
                body_start..line_text.len(),
                config,
                links,
                &mut map,
            );
            maps.push(map);
            children.push(BlockNode::new(
                BlockId(0),
                BlockKind::paragraph(content),
                BlockStyle::default().with_spacing(None, Some(2.0)),
            ));
        }
        if !children.is_empty() && children.len() == consumed {
            let block = BlockNode::new(
                BlockId(0),
                footnote_body_kind_with_data(
                    children,
                    FootnoteBodyData {
                        label: display_label,
                        show_divider: !previous_was_footnote,
                    },
                ),
                BlockStyle::default(),
            );
            projection.blocks.push(SourceBlockPresentation {
                lines: line..line + consumed,
                block,
                interaction: SourceBlockInteraction::Interactive,
                mapping: SourceBlockMapping::TextLeaves(maps),
            });
        }
        return Some((line + consumed, true));
    }
    None
}

fn footnote_definition_body_offset(line: &str) -> Option<usize> {
    parse_footnote_definition(&[line])?;
    let colon = line.find("]:")?;
    let after_colon = colon + 2;
    let rest = line.get(after_colon..)?;
    let skipped = if rest.starts_with(' ') {
        1
    } else {
        rest.bytes().take_while(|&byte| byte == b'\t').count()
    };
    Some(after_colon + skipped)
}
