//! Richmark's source-edit commands and Markdown presentation configuration.

use crate::flowchart::fence_codec;
use crate::markdown_codec::MarkdownSourcePresentation as RichMarkdownPresentation;
use gpui_rich::model::{
    block::{BlockNode, ListKind},
    command::{MarkKind, RichCommand},
    decoration::{BlockByteOffset, DecorationWriter},
    extensions::{
        equation::{InsertEquationBlock, InsertInlineEquation},
        mermaid::{InsertFlowchartDiagram, InsertMermaidDiagram},
    },
    selection::Affinity,
    source::{
        SourceBuffer, SourceChangeSet, SourceEdit, SourceLinePresentation, SourcePresentation,
        SourceRichPresentation, SourceTextMap,
    },
};
use std::{cell::Cell, ops::Range, rc::Rc};

/// Configures Markdown projection and app-specific editing commands.
#[derive(Clone, Debug)]
pub struct MarkdownSourcePresentation {
    presentation: RichMarkdownPresentation,
    hard_break_markers: Rc<Cell<bool>>,
}

impl Default for MarkdownSourcePresentation {
    fn default() -> Self {
        Self {
            presentation: RichMarkdownPresentation::default()
                .with_paragraph_mode(true)
                .with_fence_codec(fence_codec()),
            hard_break_markers: Rc::default(),
        }
    }
}

impl MarkdownSourcePresentation {
    pub(crate) fn with_visible_soft_breaks(mut self, visible: bool) -> Self {
        self.presentation = self.presentation.with_visible_soft_breaks(visible);
        self
    }

    pub(crate) fn with_hard_break_markers(mut self, visible: Rc<Cell<bool>>) -> Self {
        self.hard_break_markers = visible;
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

    fn decorate_text(
        &self,
        source: &SourceBuffer,
        mapping: &SourceTextMap,
        block: &BlockNode,
        writer: &mut DecorationWriter<'_>,
    ) {
        if !self.hard_break_markers.get() {
            return;
        }
        let Some(inline) = block.kind().inline_content() else {
            return;
        };
        for change in &mapping.substitutions {
            if inline.text.get(change.new.clone()) != Some("\n") {
                continue;
            }
            let Some((ending, _)) = source.text()[change.old.clone()].split_once(['\r', '\n'])
            else {
                continue;
            };
            if ending.ends_with("  ") || ending == "\\" {
                writer
                    .push_ghost_text(
                        BlockByteOffset::new(change.new.start),
                        Affinity::Upstream,
                        "\u{2009}↩",
                        None,
                    )
                    .expect("projected break is a valid text offset");
            }
        }
    }

    fn complete_code_block(
        &self,
        source: &SourceBuffer,
        opening_line: usize,
    ) -> Option<(SourceEdit, usize)> {
        self.presentation.complete_code_block(source, opening_line)
    }

    fn encode_table_cell_text<'a>(&self, text: &'a str) -> std::borrow::Cow<'a, str> {
        self.presentation.encode_table_cell_text(text)
    }

    fn serialize_block(
        &mut self,
        source: &SourceBuffer,
        lines: Range<usize>,
        block: &BlockNode,
    ) -> Option<Vec<SourceEdit>> {
        self.presentation.serialize_block(source, lines, block)
    }

    fn plan_edit(
        &mut self,
        source: &SourceBuffer,
        selection: Range<usize>,
        command: &RichCommand,
    ) -> Option<Vec<SourceEdit>> {
        match command {
            RichCommand::SplitBlock => plan_pipe_table(source, &selection)
                .or_else(|| self.presentation.plan_edit(source, selection, command)),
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

#[path = "source_formatting.rs"]
mod source_formatting;
use source_formatting::{
    plan_extension_edit, plan_insert_horizontal_rule, plan_insert_table, plan_outdent,
    plan_pipe_table, plan_set_heading, plan_toggle_blockquote, plan_toggle_code_block,
    plan_toggle_list, plan_toggle_mark,
};

#[cfg(test)]
#[path = "source_formatting_tests.rs"]
mod tests;
