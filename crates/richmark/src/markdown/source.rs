//! Richmark's source-edit commands and Markdown presentation configuration.

use crate::book::{BookIndexHandle, WikilinkResolution};
use crate::document_tab::{extract_outline_headings, heading_slug};
use crate::flowchart::fence_codec;
use crate::markdown::codec::{
    MarkdownSourcePresentation as RichMarkdownPresentation, decode_wikilink_href,
    split_wikilink_target,
};
use crate::storage::DocumentLocation;
use gpui_rich::model::{
    block::BlockNode,
    command::RichCommand,
    decoration::{BlockByteOffset, BlockByteRange, DecorationWriter, InlineDecorationStyle},
    selection::Affinity,
    source::{
        SourceBuffer, SourceChangeSet, SourceEdit, SourceLinePresentation, SourcePresentation,
        SourceRichPresentation, SourceTextMap,
    },
    style::RgbaColor,
};
use std::collections::HashSet;
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
};

type CachedHeadingKeys = Rc<RefCell<Option<(u64, HashSet<String>)>>>;

/// Configures Markdown projection and app-specific editing commands.
#[derive(Clone, Debug)]
pub struct MarkdownSourcePresentation {
    presentation: RichMarkdownPresentation,
    hard_break_markers: Rc<Cell<bool>>,
    book_index: BookIndexHandle,
    document_location: Rc<RefCell<Option<DocumentLocation>>>,
    cached_heading_keys: CachedHeadingKeys,
}

impl Default for MarkdownSourcePresentation {
    fn default() -> Self {
        Self {
            presentation: RichMarkdownPresentation::default()
                .with_paragraph_mode(true)
                .with_fence_codec(fence_codec()),
            hard_break_markers: Rc::default(),
            book_index: BookIndexHandle::new(),
            document_location: Rc::default(),
            cached_heading_keys: Rc::default(),
        }
    }
}

impl MarkdownSourcePresentation {
    pub(crate) fn with_visible_soft_breaks(mut self, visible: bool) -> Self {
        self.presentation = self.presentation.with_visible_soft_breaks(visible);
        self
    }

    pub(crate) fn with_hidden_frontmatter(mut self, hidden: bool) -> Self {
        self.presentation = self.presentation.with_hidden_frontmatter(hidden);
        self
    }

    pub(crate) fn with_hard_break_markers(mut self, visible: Rc<Cell<bool>>) -> Self {
        self.hard_break_markers = visible;
        self
    }

    pub(crate) fn with_book_context(
        mut self,
        book_index: BookIndexHandle,
        document_location: Rc<RefCell<Option<DocumentLocation>>>,
    ) -> Self {
        self.book_index = book_index;
        self.document_location = document_location;
        self
    }

    fn decorate_unresolved_wikilinks(
        &self,
        source: &SourceBuffer,
        inline: &gpui_rich::model::inline::InlineContent,
        writer: &mut DecorationWriter<'_>,
    ) {
        let has_wikilinks = inline.spans.iter().any(|span| {
            span.style
                .link
                .as_ref()
                .is_some_and(|link| decode_wikilink_href(&link.href).is_some())
        });
        if !has_wikilinks {
            return;
        }

        let index = self.book_index.get();
        let active_location_guard = self.document_location.borrow();
        let active_location = active_location_guard.as_ref();

        for span in &inline.spans {
            let Some(link) = span.style.link.as_ref() else {
                continue;
            };
            let Some(raw_target) = decode_wikilink_href(&link.href) else {
                continue;
            };
            if is_wikilink_resolved(
                raw_target,
                source,
                &self.cached_heading_keys,
                index.as_deref(),
                active_location,
            ) {
                continue;
            }
            if let Err(error) = writer.push_inline(
                BlockByteRange::from_usize_range(span.range.clone()),
                InlineDecorationStyle::new().with_foreground(RgbaColor::MUTED),
            ) {
                #[cfg(target_family = "wasm")]
                log::warn!("richmark: skipped invalid wikilink decoration range: {error:?}");
                #[cfg(not(target_family = "wasm"))]
                eprintln!("richmark: skipped invalid wikilink decoration range: {error:?}");
            }
        }
    }
}

fn has_local_heading(
    source: &SourceBuffer,
    cache: &RefCell<Option<(u64, HashSet<String>)>>,
    heading: &str,
) -> bool {
    let target_slug = heading_slug(heading);
    if target_slug.is_empty() {
        return false;
    }
    let revision = source.revision();
    let mut guard = cache.borrow_mut();
    let needs_rebuild = guard
        .as_ref()
        .is_none_or(|(cached_rev, _)| *cached_rev != revision);
    if needs_rebuild {
        let slugs: HashSet<String> = extract_outline_headings(source.text())
            .into_iter()
            .map(|entry| heading_slug(&entry.text))
            .filter(|slug| !slug.is_empty())
            .collect();
        *guard = Some((revision, slugs));
    }
    guard
        .as_ref()
        .is_some_and(|(_, slugs)| slugs.contains(&target_slug))
}

fn is_wikilink_resolved(
    raw_target: &str,
    source: &SourceBuffer,
    heading_cache: &RefCell<Option<(u64, HashSet<String>)>>,
    index: Option<&crate::book::BookIndex>,
    active_document: Option<&DocumentLocation>,
) -> bool {
    let (note_part, heading_part) = split_wikilink_target(raw_target);
    if note_part.is_empty() {
        return heading_part
            .is_some_and(|heading| has_local_heading(source, heading_cache, heading));
    }
    let Some(index) = index else {
        return false;
    };
    let active_vfs = active_document.and_then(|loc| index.relative_path_for(loc));
    match index.resolve_wikilink(raw_target, active_vfs.as_ref()) {
        WikilinkResolution::SameDocumentHeading { heading } => {
            has_local_heading(source, heading_cache, &heading)
        }
        WikilinkResolution::ResolvedNote { path, heading, .. } => {
            let Some(expected_heading) = heading else {
                return true;
            };
            let Some(note) = index.note_by_path(&path) else {
                return false;
            };
            let expected_lower = expected_heading.trim().to_lowercase();
            let expected_slug = heading_slug(&expected_heading);
            note.headings.iter().any(|candidate| {
                candidate.trim().to_lowercase() == expected_lower
                    || (!expected_slug.is_empty() && heading_slug(candidate) == expected_slug)
            })
        }
        WikilinkResolution::MissingNote { .. } => false,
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
        let Some(inline) = block.kind().inline_content() else {
            return;
        };

        self.decorate_unresolved_wikilinks(source, inline, writer);

        if !self.hard_break_markers.get() {
            return;
        }
        for change in &mapping.substitutions {
            if inline.text.get(change.new.clone()) != Some("\n") {
                continue;
            }
            let Some((ending, _)) = source
                .text()
                .get(change.old.clone())
                .and_then(|slice| slice.split_once(['\r', '\n']))
            else {
                continue;
            };
            if (ending.ends_with("  ") || ending == "\\")
                && let Err(error) = writer.push_ghost_text(
                    BlockByteOffset::new(change.new.start),
                    Affinity::Upstream,
                    "\u{2009}↩",
                    None,
                )
            {
                #[cfg(target_family = "wasm")]
                log::warn!("richmark: skipped invalid hard-break marker offset: {error:?}");
                #[cfg(not(target_family = "wasm"))]
                eprintln!("richmark: skipped invalid hard-break marker offset: {error:?}");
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

mod extensions;
mod formatting;
#[cfg(test)]
mod tests;

use self::extensions::plan_extension_edit;
use self::formatting::{
    plan_insert_horizontal_rule, plan_insert_table, plan_outdent, plan_pipe_table,
    plan_set_heading, plan_toggle_blockquote, plan_toggle_code_block, plan_toggle_list,
    plan_toggle_mark,
};
