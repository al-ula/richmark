//! Incremental single-block and single-line Markdown projection cache for
//! [`super::MarkdownSourcePresentation`].

use super::MarkdownSourcePresentation;
use super::blocks::{
    parse_source_heading, project_markdown_source_with_links, project_source_atx_heading,
};
use super::inline::{SourceMarkdownInline, parse_markdown_inline_into};
use super::links::MarkdownLinkContext;
use super::source::paragraphs::{
    build_source_paragraph, is_source_paragraph_continuation, is_source_paragraph_line,
};
use gpui_rich::model::block::{BlockId, BlockKind, BlockNode, block_kinds};
use gpui_rich::model::source::{
    SourceBlockInteraction, SourceBlockMapping, SourceBlockPresentation, SourceBuffer,
    SourceChangeSet, SourceInlinePresentation, SourceLinePresentation, SourceRichPresentation,
    SourceTextMap,
};
use gpui_rich::model::style::{BlockStyle, InlineStyle};

#[derive(Clone, Debug)]
pub(super) struct CachedProjection {
    revision: u64,
    line_count: usize,
    links: MarkdownLinkContext,
    projection: SourceRichPresentation,
}

impl CachedProjection {
    pub(super) fn project_or_rebuild(
        cache: &mut Option<Self>,
        source: &SourceBuffer,
        change: Option<&SourceChangeSet>,
        presentation: &MarkdownSourcePresentation,
    ) -> SourceRichPresentation {
        if let (Some(existing), Some(change_set)) = (cache.as_mut(), change)
            && existing.try_apply_incremental(source, change_set, presentation)
        {
            return existing.projection.clone();
        }
        let (projection, links) = project_markdown_source_with_links(source, presentation);
        *cache = Some(Self {
            revision: source.revision(),
            line_count: source.lines().len(),
            links,
            projection: projection.clone(),
        });
        projection
    }

    fn try_apply_incremental(
        &mut self,
        source: &SourceBuffer,
        change_set: &SourceChangeSet,
        presentation: &MarkdownSourcePresentation,
    ) -> bool {
        if change_set.before_revision != self.revision
            || change_set.revision != source.revision()
            || self.line_count != source.lines().len()
        {
            return false;
        }
        let [only] = change_set.changes.as_slice() else {
            return false;
        };
        let byte_delta = only.new.len() as isize - only.old.len() as isize;
        let Some((edit_line, _)) = source.line_position(only.new.start) else {
            return false;
        };
        let Some((edit_end_line, _)) = source.line_position(only.new.end) else {
            return false;
        };
        if edit_line != edit_end_line {
            return false;
        }
        if self
            .projection
            .hidden_lines
            .iter()
            .any(|range| range.contains(&edit_line))
            || self
                .projection
                .protected_hidden_lines
                .iter()
                .any(|range| range.contains(&edit_line))
        {
            return false;
        }

        let Some(edited_line_range) = source.lines().get(edit_line) else {
            return false;
        };
        let edited_text = &source.text()[edited_line_range.clone()];

        let block_index = self
            .projection
            .blocks
            .partition_point(|block| block.lines.end <= edit_line);
        let inside_cached_block = self
            .projection
            .blocks
            .get(block_index)
            .is_some_and(|block| block.lines.contains(&edit_line));

        if inside_cached_block {
            let existing_block = &self.projection.blocks[block_index];
            let semantic_kind = existing_block.block.kind().semantic_kind();
            let is_atx_heading =
                semantic_kind == block_kinds::HEADING && existing_block.lines.len() == 1;
            let is_multiline_paragraph =
                semantic_kind == block_kinds::PARAGRAPH && existing_block.lines.len() >= 2;
            if !is_atx_heading && !is_multiline_paragraph {
                return false;
            }
            if !is_safe_incremental_line(edited_text, is_atx_heading) {
                return false;
            }
            let target_lines = existing_block.lines.clone();
            let reprojected = if is_atx_heading {
                let Some((level, body)) = parse_source_heading(edited_text) else {
                    return false;
                };
                project_source_atx_heading(
                    source,
                    edit_line,
                    edited_text,
                    level,
                    body,
                    presentation.config,
                    &self.links,
                )
            } else {
                if !presentation.paragraph_mode {
                    return false;
                }
                let first_text = &source.text()[source.lines()[target_lines.start].clone()];
                if !is_source_paragraph_line(first_text, presentation.config) {
                    return false;
                }
                for line_idx in (target_lines.start + 1)..target_lines.end {
                    let line_text = &source.text()[source.lines()[line_idx].clone()];
                    if !is_source_paragraph_continuation(line_text, presentation.config) {
                        return false;
                    }
                }
                // Guard against turning the line immediately after into a setext underline.
                if let Some(next_range) = source.lines().get(target_lines.end) {
                    let next_trimmed = source.text()[next_range.clone()].trim();
                    if next_trimmed.starts_with('=') || next_trimmed.starts_with('-') {
                        return false;
                    }
                }
                let (content, mapping) = build_source_paragraph(
                    source,
                    target_lines.clone(),
                    |line| &source.text()[source.lines()[line].clone()],
                    presentation,
                    &self.links,
                );
                SourceBlockPresentation {
                    lines: target_lines,
                    block: BlockNode::new(
                        BlockId(0),
                        BlockKind::paragraph(content),
                        BlockStyle::default(),
                    ),
                    interaction: SourceBlockInteraction::Interactive,
                    mapping: SourceBlockMapping::Text(mapping),
                }
            };

            self.projection.blocks[block_index] = reprojected;
            if byte_delta != 0 {
                for trailing in &mut self.projection.blocks[(block_index + 1)..] {
                    shift_block_mapping(&mut trailing.mapping, byte_delta);
                }
            }
            self.revision = source.revision();
            return true;
        }

        // Single-line plain paragraph stored in `projection.lines` / `projection.inline_styles`.
        if !is_safe_incremental_line(edited_text, false) {
            return false;
        }
        // Ensure surrounding blank/non-paragraph boundaries prevent paragraph merge or setext.
        if edit_line > 0
            && let Some(prev_range) = source.lines().get(edit_line - 1)
            && !source.text()[prev_range.clone()].trim().is_empty()
            && self
                .projection
                .blocks
                .get(block_index.saturating_sub(1))
                .is_none_or(|block| block.lines.end != edit_line)
        {
            return false;
        }
        if let Some(next_range) = source.lines().get(edit_line + 1)
            && !source.text()[next_range.clone()].trim().is_empty()
        {
            return false;
        }

        let mut entry = SourceLinePresentation {
            line: edit_line,
            ..Default::default()
        };
        let mut inline = SourceInlinePresentation {
            line: edit_line,
            spans: Vec::new(),
        };
        let mut styled = SourceMarkdownInline {
            hidden: &mut entry.hidden,
            spans: &mut inline.spans,
            has_objects: false,
        };
        parse_markdown_inline_into(
            edited_text,
            0,
            &InlineStyle::default(),
            presentation.config,
            &self.links,
            &mut styled,
        );
        if styled.has_objects {
            return false;
        }

        upsert_line_presentation(&mut self.projection.lines, edit_line, entry);
        upsert_inline_presentation(&mut self.projection.inline_styles, edit_line, inline);
        if byte_delta != 0 {
            for trailing in &mut self.projection.blocks[block_index..] {
                shift_block_mapping(&mut trailing.mapping, byte_delta);
            }
        }
        self.revision = source.revision();
        true
    }
}

fn upsert_line_presentation(
    lines: &mut Vec<SourceLinePresentation>,
    line: usize,
    entry: SourceLinePresentation,
) {
    let keep = !entry.hidden.is_empty() || entry.style != BlockStyle::default();
    match lines.binary_search_by_key(&line, |existing| existing.line) {
        Ok(index) => {
            if keep {
                lines[index] = entry;
            } else {
                lines.remove(index);
            }
        }
        Err(index) => {
            if keep {
                lines.insert(index, entry);
            }
        }
    }
}

fn upsert_inline_presentation(
    styles: &mut Vec<SourceInlinePresentation>,
    line: usize,
    inline: SourceInlinePresentation,
) {
    let keep = !inline.spans.is_empty();
    match styles.binary_search_by_key(&line, |existing| existing.line) {
        Ok(index) => {
            if keep {
                styles[index] = inline;
            } else {
                styles.remove(index);
            }
        }
        Err(index) => {
            if keep {
                styles.insert(index, inline);
            }
        }
    }
}

fn is_safe_incremental_line(line: &str, expect_atx_heading: bool) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return false;
    }
    if expect_atx_heading {
        return trimmed.starts_with('#');
    }
    if line.starts_with("    ") || line.starts_with('\t') {
        return false;
    }
    let Some(first) = trimmed.as_bytes().first().copied() else {
        return false;
    };
    if matches!(
        first,
        b'#' | b'>' | b'-' | b'*' | b'+' | b'`' | b'~' | b'|' | b'[' | b'=' | b'_' | b'$'
    ) {
        return false;
    }
    if first.is_ascii_digit() {
        return false;
    }
    !trimmed.contains('|')
}

fn shift_block_mapping(mapping: &mut SourceBlockMapping, byte_delta: isize) {
    match mapping {
        SourceBlockMapping::Opaque => {}
        SourceBlockMapping::Text(map) => shift_text_map(map, byte_delta),
        SourceBlockMapping::TextLeaves(maps) => {
            for map in maps {
                shift_text_map(map, byte_delta);
            }
        }
        SourceBlockMapping::CodeBlock {
            language,
            body_lines,
            ..
        } => {
            language.start = (language.start as isize + byte_delta) as usize;
            language.end = (language.end as isize + byte_delta) as usize;
            for line in body_lines {
                line.start = (line.start as isize + byte_delta) as usize;
                line.end = (line.end as isize + byte_delta) as usize;
            }
        }
        SourceBlockMapping::Table { cells, .. } => {
            for row in cells {
                for cell in row {
                    shift_text_map(cell, byte_delta);
                }
            }
        }
    }
}

fn shift_text_map(map: &mut SourceTextMap, byte_delta: isize) {
    map.source.start = (map.source.start as isize + byte_delta) as usize;
    map.source.end = (map.source.end as isize + byte_delta) as usize;
    for substitution in &mut map.substitutions {
        substitution.old.start = (substitution.old.start as isize + byte_delta) as usize;
        substitution.old.end = (substitution.old.end as isize + byte_delta) as usize;
    }
}
