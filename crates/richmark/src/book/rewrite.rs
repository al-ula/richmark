//! Automatic wikilink rewriting when renaming Markdown files or folders inside a book.

use super::{BookIndex, WikilinkResolution, canonical_target_from_relative};
use crate::markdown::codec::{scan_wikilinks_in_markdown, split_wikilink_target};
use gpui_rich::model::source::SourceEdit;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Mapping from a pre-rename Markdown note path to its post-rename path and canonical target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameMapping {
    pub old_path: PathBuf,
    pub new_path: PathBuf,
    pub new_canonical_target: String,
}

/// Computes the list of affected Markdown note rename mappings when `old_path` is renamed to
/// `new_path` (supporting both single Markdown file renames and folder renames).
pub fn compute_rename_mappings(
    index: &BookIndex,
    old_path: &Path,
    new_path: &Path,
) -> Vec<RenameMapping> {
    let mut mappings = Vec::new();

    for note in index.notes() {
        let mapped_path = if note.absolute_path == old_path {
            Some(new_path.to_path_buf())
        } else if let Ok(suffix) = note.absolute_path.strip_prefix(old_path) {
            Some(new_path.join(suffix))
        } else {
            None
        };

        if let Some(target_path) = mapped_path
            && let Some(new_canonical_target) =
                canonical_target_from_relative(index.root(), &target_path)
        {
            mappings.push(RenameMapping {
                old_path: note.absolute_path.clone(),
                new_path: target_path,
                new_canonical_target,
            });
        }
    }

    mappings
}

/// Plans wikilink target rewrites for `source` (located at `source_path` prior to rename) given
/// `mappings` computed against the pre-rename `index`.
///
/// Rewrites matched wikilinks to canonical book-root-relative paths without `.md` while preserving
/// any `#heading` fragment and `|alias` / `\|alias` text.
pub fn plan_wikilink_rewrites_in_source(
    source: &str,
    source_path: &Path,
    index: &BookIndex,
    mappings: &[RenameMapping],
) -> Option<(Vec<SourceEdit>, String, usize)> {
    if mappings.is_empty() {
        return None;
    }

    let map_by_old: HashMap<&Path, &RenameMapping> = mappings
        .iter()
        .map(|mapping| (mapping.old_path.as_path(), mapping))
        .collect();

    let scanned = scan_wikilinks_in_markdown(source);
    let mut edits = Vec::new();

    for link in scanned {
        let WikilinkResolution::ResolvedNote {
            path: resolved_path,
            ..
        } = index.resolve_wikilink(&link.target, Some(source_path))
        else {
            continue;
        };

        let Some(mapping) = map_by_old.get(resolved_path.as_path()) else {
            continue;
        };

        let (_, heading) = split_wikilink_target(&link.target);
        let replacement_target = match heading {
            Some(heading_text) => format!("{}#{heading_text}", mapping.new_canonical_target),
            None => mapping.new_canonical_target.clone(),
        };

        if replacement_target == link.target {
            continue;
        }

        edits.push(SourceEdit {
            range: link.target_range,
            text: replacement_target,
        });
    }

    if edits.is_empty() {
        return None;
    }

    let link_count = edits.len();
    let mut updated = source.to_owned();
    for edit in edits.iter().rev() {
        if updated.is_char_boundary(edit.range.start)
            && updated.is_char_boundary(edit.range.end)
            && edit.range.start <= edit.range.end
            && edit.range.end <= updated.len()
        {
            updated.replace_range(edit.range.clone(), &edit.text);
        }
    }

    Some((edits, updated, link_count))
}
