//! Automatic wikilink rewriting when renaming or moving Markdown files or folders inside a book.

use super::{BookIndex, WikilinkResolution, canonical_target_from_vfs};
use crate::markdown::codec::{
    scan_wikilink_images_in_markdown, scan_wikilinks_in_markdown, split_wikilink_target,
};
use crate::storage::VfsPath;
use gpui_rich::model::source::SourceEdit;
use std::collections::HashMap;

/// Mapping from a pre-rename Markdown note or image path to its post-rename path and canonical target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameMapping {
    pub old_path: VfsPath,
    pub new_path: VfsPath,
    pub new_canonical_target: String,
}

/// Computes the list of affected Markdown note and image rename mappings when `old_path` is
/// renamed or moved to `new_path` (supporting both single files and folders).
pub fn compute_rename_mappings(
    index: &BookIndex,
    old_path: &VfsPath,
    new_path: &VfsPath,
) -> Vec<RenameMapping> {
    let mut mappings = Vec::new();

    for note in index.notes() {
        if let Some(target_path) = note.path.remap_prefix(old_path, new_path)
            && let Some(new_canonical_target) = canonical_target_from_vfs(&target_path)
        {
            mappings.push(RenameMapping {
                old_path: note.path.clone(),
                new_path: target_path,
                new_canonical_target,
            });
        }
    }

    for image in index.images() {
        if let Some(target_path) = image.path.remap_prefix(old_path, new_path)
            && !target_path.is_root()
        {
            let new_canonical_target = target_path.as_str().to_owned();
            mappings.push(RenameMapping {
                old_path: image.path.clone(),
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
    source_path: &VfsPath,
    index: &BookIndex,
    mappings: &[RenameMapping],
) -> Option<(Vec<SourceEdit>, String, usize)> {
    if mappings.is_empty() {
        return None;
    }

    let map_by_old: HashMap<&VfsPath, &RenameMapping> = mappings
        .iter()
        .map(|mapping| (&mapping.old_path, mapping))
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

        let Some(mapping) = map_by_old.get(&resolved_path) else {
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

    for image in scan_wikilink_images_in_markdown(source) {
        let Some(resolved) = index.resolve_wikilink_image(&image.target, Some(source_path)) else {
            continue;
        };
        let Some(mapping) = map_by_old.get(&resolved.path) else {
            continue;
        };
        if mapping.new_canonical_target == image.target {
            continue;
        }
        edits.push(SourceEdit {
            range: image.target_range,
            text: mapping.new_canonical_target.clone(),
        });
    }

    if edits.is_empty() {
        return None;
    }

    edits.sort_by_key(|edit| edit.range.start);
    let mut updated = String::with_capacity(source.len());
    let mut cursor = 0usize;
    let mut count = 0usize;
    for edit in &edits {
        if edit.range.start < cursor || edit.range.end > source.len() {
            continue;
        }
        updated.push_str(&source[cursor..edit.range.start]);
        updated.push_str(&edit.text);
        cursor = edit.range.end;
        count += 1;
    }
    updated.push_str(&source[cursor..]);

    if count == 0 {
        return None;
    }

    Some((edits, updated, count))
}
