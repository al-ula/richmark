//! Book-level image asset indexing and wikilink image target resolution.

use super::{BookIndex, path_to_posix};
use crate::markdown::codec::is_wikilink_image_extension;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Metadata for a single indexed image asset within the open directory book root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookImageEntry {
    /// Canonical or normalized absolute path on disk.
    pub absolute_path: PathBuf,
    /// Forward-slash path relative to the book root (for example `chapters/assets/flow.svg`).
    pub relative_path: String,
    /// Forward-slash folder prefix ending with `/` (or empty when directly under the book root).
    pub folder: String,
    /// Basename with extension (for example `flow.svg`).
    pub file_name: String,
    /// Basename without extension (for example `flow`).
    pub file_stem: String,
    /// Uppercase format badge derived from the file extension (for example `SVG`, `PNG`).
    pub format_badge: String,
}

#[derive(Clone, Debug, Default)]
pub(super) struct BookImageLookupTables {
    pub(super) by_relative_path: HashMap<String, usize>,
    pub(super) by_relative_path_lower: HashMap<String, usize>,
    pub(super) best_by_name_exact: HashMap<String, usize>,
    pub(super) best_by_name_lower: HashMap<String, usize>,
}

pub(super) fn build_image_entry(root: &Path, absolute_path: PathBuf) -> Option<BookImageEntry> {
    let relative = absolute_path.strip_prefix(root).ok()?;
    let relative_path = path_to_posix(relative);
    if relative_path.is_empty() || !is_wikilink_image_extension(&relative_path) {
        return None;
    }
    let file_name = absolute_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())?;
    let file_stem = absolute_path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| file_name.clone());
    let format_badge = absolute_path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_uppercase())
        .unwrap_or_default();
    let folder = match relative_path.rsplit_once('/') {
        Some((dir, _)) => format!("{dir}/"),
        None => String::new(),
    };

    Some(BookImageEntry {
        absolute_path,
        relative_path,
        folder,
        file_name,
        file_stem,
        format_badge,
    })
}

pub(super) fn build_image_lookup_tables(images: &[BookImageEntry]) -> BookImageLookupTables {
    let count = images.len();
    let mut tables = BookImageLookupTables {
        by_relative_path: HashMap::with_capacity(count),
        by_relative_path_lower: HashMap::with_capacity(count),
        best_by_name_exact: HashMap::with_capacity(count),
        best_by_name_lower: HashMap::with_capacity(count),
    };

    let insert_best = |map: &mut HashMap<String, usize>, key: String, index: usize| {
        let candidate = &images[index];
        match map.get(&key).copied() {
            None => {
                map.insert(key, index);
            }
            Some(best_index) => {
                let best = &images[best_index];
                if (candidate.relative_path.len(), &candidate.relative_path)
                    < (best.relative_path.len(), &best.relative_path)
                {
                    map.insert(key, index);
                }
            }
        }
    };

    for (index, image) in images.iter().enumerate() {
        tables
            .by_relative_path
            .entry(image.relative_path.clone())
            .or_insert(index);
        tables
            .by_relative_path_lower
            .entry(image.relative_path.to_ascii_lowercase())
            .or_insert(index);
        insert_best(
            &mut tables.best_by_name_exact,
            image.file_name.clone(),
            index,
        );
        insert_best(
            &mut tables.best_by_name_lower,
            image.file_name.to_ascii_lowercase(),
            index,
        );
    }

    tables
}

impl BookIndex {
    /// All indexed image assets sorted by relative path.
    pub fn images(&self) -> &[BookImageEntry] {
        &self.images
    }

    /// Resolves a raw `![[...]]` image target (book-root-relative path, document-relative path,
    /// or bare filename) against the indexed book image assets.
    pub fn resolve_wikilink_image(
        &self,
        raw_target: &str,
        active_document_path: Option<&Path>,
    ) -> Option<&BookImageEntry> {
        let trimmed = raw_target.trim();
        if trimmed.is_empty() {
            return None;
        }
        let normalized_input = trimmed.replace('\\', "/");
        let active_dir = active_document_path
            .and_then(Path::parent)
            .and_then(|parent| parent.strip_prefix(self.root()).ok())
            .map(path_to_posix);

        if normalized_input.starts_with("./") || normalized_input.starts_with("../") {
            let base = active_dir.as_deref()?;
            let relative = normalize_posix_path(&normalized_input, base)?;
            return self.match_image_relative(&relative);
        }

        if normalized_input.contains('/') {
            if let Some(relative) =
                normalize_posix_path(normalized_input.trim_start_matches('/'), "")
                && let Some(found) = self.match_image_relative(&relative)
            {
                return Some(found);
            }
            if let Some(base) = active_dir.as_deref()
                && !base.is_empty()
                && let Some(relative) = normalize_posix_path(&normalized_input, base)
                && let Some(found) = self.match_image_relative(&relative)
            {
                return Some(found);
            }
            return None;
        }

        // Bare filename: check active document's folder first, then book root, then book-wide.
        if let Some(base) = active_dir.as_deref()
            && !base.is_empty()
        {
            let scoped = format!("{base}/{normalized_input}");
            if let Some(found) = self.match_image_relative(&scoped) {
                return Some(found);
            }
        }
        if let Some(found) = self.match_image_relative(&normalized_input) {
            return Some(found);
        }
        if let Some(&idx) = self.image_lookup.best_by_name_exact.get(&normalized_input) {
            return self.images.get(idx);
        }
        let lower = normalized_input.to_ascii_lowercase();
        self.image_lookup
            .best_by_name_lower
            .get(&lower)
            .and_then(|&idx| self.images.get(idx))
    }

    fn match_image_relative(&self, relative: &str) -> Option<&BookImageEntry> {
        let key = relative.trim_matches('/');
        if key.is_empty() {
            return None;
        }
        if let Some(&idx) = self.image_lookup.by_relative_path.get(key) {
            return self.images.get(idx);
        }
        let lower = key.to_ascii_lowercase();
        self.image_lookup
            .by_relative_path_lower
            .get(&lower)
            .and_then(|&idx| self.images.get(idx))
    }
}

fn normalize_posix_path(path: &str, base_dir: &str) -> Option<String> {
    let mut segments: Vec<&str> = base_dir
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();

    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            part => segments.push(part),
        }
    }

    Some(segments.join("/"))
}
