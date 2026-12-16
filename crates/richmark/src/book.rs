//! Book-level Markdown index, wikilink resolution, backlinks graph, rename rewriter, and
//! navigation history rooted at the open directory.

mod navigation;
mod resolve;
mod rewrite;
#[cfg(test)]
mod tests;

pub use self::navigation::{NavigationHistory, NavigationLocation};
pub use self::resolve::{LocalLinkResolution, PlannedNoteCreation, WikilinkResolution};
pub use self::rewrite::{RenameMapping, compute_rename_mappings, plan_wikilink_rewrites_in_source};

use crate::document_tab::{extract_outline_headings, is_markdown_extension};
use crate::markdown::codec::{scan_wikilinks_in_markdown, split_wikilink_target};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

#[cfg(not(target_family = "wasm"))]
const MAX_INDEXED_NOTES: usize = 10_000;
#[cfg(not(target_family = "wasm"))]
const SKIPPED_DIRECTORY_NAMES: &[&str] = &[
    "node_modules",
    "target",
    "vendor",
    "dist",
    "build",
    "venv",
    "__pycache__",
];

/// Metadata for a single indexed Markdown note within the open directory book root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookNoteEntry {
    /// Canonical or normalized absolute path on disk.
    pub absolute_path: PathBuf,
    /// Forward-slash path relative to the book root (for example `chapters/intro.md`).
    pub relative_path: String,
    /// Canonical wikilink target relative to the book root without its Markdown extension
    /// (for example `chapters/intro` or `intro`).
    pub canonical_target: String,
    /// Basename without extension (for example `intro`).
    pub file_stem: String,
    /// Basename with extension (for example `intro.md`).
    pub file_name: String,
    /// ATX heading titles extracted from this note in document order.
    pub headings: Vec<String>,
}

/// An outgoing wikilink extracted from a note in the book.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutgoingLink {
    pub raw_target: String,
    pub heading: Option<String>,
    pub resolved_path: Option<PathBuf>,
}

/// An incoming wikilink pointing to a target note from another note in the book.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BacklinkEntry {
    pub source_path: PathBuf,
    pub source_relative_path: String,
    pub source_canonical_target: String,
    pub raw_target: String,
    pub heading: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct BookLookupTables {
    pub(super) by_relative_path: HashMap<String, usize>,
    pub(super) by_relative_path_lower: HashMap<String, usize>,
    pub(super) by_canonical_target: HashMap<String, usize>,
    pub(super) by_canonical_target_lower: HashMap<String, usize>,
    pub(super) best_anywhere_exact: HashMap<String, (u8, usize)>,
    pub(super) best_anywhere_lower: HashMap<String, (u8, usize)>,
}

/// Immutable snapshot of all indexed Markdown notes and their wikilink graph under a book root.
#[derive(Clone, Debug)]
pub struct BookIndex {
    root: PathBuf,
    notes: Vec<BookNoteEntry>,
    by_path: HashMap<PathBuf, usize>,
    pub(super) lookup: BookLookupTables,
    outgoing_by_path: HashMap<PathBuf, Vec<OutgoingLink>>,
    backlinks_by_path: HashMap<PathBuf, Vec<BacklinkEntry>>,
}

/// Shared handle providing document tabs and editor extensions with the active [`BookIndex`].
#[derive(Clone, Debug, Default)]
pub struct BookIndexHandle {
    inner: Rc<RefCell<Option<Arc<BookIndex>>>>,
}

impl BookIndexHandle {
    /// Creates an empty handle with no active book root.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a cloned snapshot of the current [`BookIndex`], if a directory is open.
    pub fn get(&self) -> Option<Arc<BookIndex>> {
        self.inner.borrow().clone()
    }

    /// Replaces the current [`BookIndex`] snapshot.
    pub fn set(&self, index: Option<Arc<BookIndex>>) {
        *self.inner.borrow_mut() = index;
    }

    /// Returns the active book root path, if any.
    pub fn root(&self) -> Option<PathBuf> {
        self.inner
            .borrow()
            .as_ref()
            .map(|index| index.root().to_path_buf())
    }
}

type ParsedWikilink = (String, Option<String>);
type ScannedBookEntry = (BookNoteEntry, Vec<ParsedWikilink>);

impl BookIndex {
    /// Builds a [`BookIndex`] from preloaded `(absolute_path, source)` pairs under `root`.
    pub fn from_sources(root: PathBuf, sources: Vec<(PathBuf, String)>) -> Self {
        type RawWikilinks = Vec<(String, Option<String>)>;
        let mut entries: Vec<(BookNoteEntry, RawWikilinks)> = Vec::with_capacity(sources.len());

        for (absolute_path, source) in sources {
            let Some(entry) = build_note_entry(&root, absolute_path, &source) else {
                continue;
            };
            let raw_links = extract_raw_wikilinks(&source);
            entries.push((entry, raw_links));
        }

        Self::from_entries(root, entries)
    }

    fn from_entries(root: PathBuf, mut entries: Vec<ScannedBookEntry>) -> Self {
        entries.sort_by_cached_key(|(entry, _)| {
            (
                entry.relative_path.to_lowercase(),
                entry.relative_path.clone(),
            )
        });

        let mut notes = Vec::with_capacity(entries.len());
        let mut raw_links_by_note = Vec::with_capacity(entries.len());
        let mut by_path = HashMap::with_capacity(entries.len());
        for (index, (entry, raw_links)) in entries.into_iter().enumerate() {
            by_path.insert(entry.absolute_path.clone(), index);
            notes.push(entry);
            raw_links_by_note.push(raw_links);
        }

        let mut book = Self {
            root,
            notes,
            by_path,
            lookup: BookLookupTables::default(),
            outgoing_by_path: HashMap::new(),
            backlinks_by_path: HashMap::new(),
        };
        book.rebuild_lookup_tables();
        book.rebuild_link_graph(raw_links_by_note);
        book
    }

    /// Recursively scans `root` for Markdown files and builds a complete [`BookIndex`].
    #[cfg(not(target_family = "wasm"))]
    pub fn scan_directory(root: &Path) -> std::io::Result<Self> {
        let canonical_root = std::fs::canonicalize(root)?;
        let mut entries = Vec::new();
        let mut stack = vec![canonical_root.clone()];

        while let Some(directory) = stack.pop() {
            if entries.len() >= MAX_INDEXED_NOTES {
                break;
            }
            let read_dir = match std::fs::read_dir(&directory) {
                Ok(dir_entries) => dir_entries,
                Err(error) => {
                    eprintln!(
                        "richmark: failed to scan directory {}: {error}",
                        directory.display()
                    );
                    continue;
                }
            };

            let mut subdirs = Vec::new();
            for entry_result in read_dir {
                let Ok(entry) = entry_result else {
                    continue;
                };
                let file_name = entry.file_name();
                let name = file_name.to_string_lossy();
                if name.starts_with('.') {
                    continue;
                }
                let path = entry.path();
                let is_dir = entry
                    .file_type()
                    .map(|kind| kind.is_dir() && !kind.is_symlink())
                    .unwrap_or(false);
                if is_dir {
                    if !SKIPPED_DIRECTORY_NAMES
                        .iter()
                        .any(|skipped| name.eq_ignore_ascii_case(skipped))
                    {
                        subdirs.push(path);
                    }
                    continue;
                }
                let is_markdown = path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(is_markdown_extension);
                if !is_markdown {
                    continue;
                }
                if entries.len() >= MAX_INDEXED_NOTES {
                    break;
                }
                // Stream each file and immediately release its raw text to bound peak RAM.
                if let Ok(text) = std::fs::read_to_string(&path)
                    && let Some(note_entry) = build_note_entry(&canonical_root, path, &text)
                {
                    let raw_links = extract_raw_wikilinks(&text);
                    entries.push((note_entry, raw_links));
                }
            }
            stack.extend(subdirs);
        }

        Ok(Self::from_entries(canonical_root, entries))
    }

    /// Canonical filesystem path of the book root.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns whether `path` resides strictly inside this book's root directory.
    pub fn contains_path(&self, path: &Path) -> bool {
        path != self.root && path.starts_with(&self.root)
    }

    /// All indexed Markdown notes sorted by relative path.
    pub fn notes(&self) -> &[BookNoteEntry] {
        &self.notes
    }

    /// Looks up an indexed note by its absolute path.
    pub fn note_by_path(&self, path: &Path) -> Option<&BookNoteEntry> {
        self.by_path
            .get(path)
            .and_then(|&index| self.notes.get(index))
    }

    /// Returns the canonical book-root-relative wikilink target for `path` if inside this book.
    pub fn canonical_target_for_path(&self, path: &Path) -> Option<String> {
        if let Some(note) = self.note_by_path(path) {
            return Some(note.canonical_target.clone());
        }
        canonical_target_from_relative(&self.root, path)
    }

    /// Outgoing wikilinks extracted from `path`.
    pub fn outgoing_links(&self, path: &Path) -> &[OutgoingLink] {
        self.outgoing_by_path
            .get(path)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Incoming backlinks pointing to `path` from notes across the book.
    pub fn backlinks(&self, path: &Path) -> &[BacklinkEntry] {
        self.backlinks_by_path
            .get(path)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Returns a cloned index updated with fresh `source` contents for `path` (if inside `root`).
    pub fn with_updated_note(&self, path: &Path, source: &str) -> Self {
        let mut next = self.clone();
        let Some(entry) = build_note_entry(&self.root, path.to_path_buf(), source) else {
            return next;
        };
        let raw_links = extract_raw_wikilinks(source);

        if let Some(&existing_index) = next.by_path.get(path) {
            if let Some(slot) = next.notes.get_mut(existing_index) {
                *slot = entry;
            }
        } else {
            next.notes.push(entry);
            next.notes.sort_by_cached_key(|note| {
                (
                    note.relative_path.to_lowercase(),
                    note.relative_path.clone(),
                )
            });
            next.by_path.clear();
            for (idx, note) in next.notes.iter().enumerate() {
                next.by_path.insert(note.absolute_path.clone(), idx);
            }
            next.rebuild_lookup_tables();
        }

        // Remove previous backlink edges contributed by `path`.
        if let Some(previous_outgoing) = next.outgoing_by_path.remove(path) {
            for link in previous_outgoing {
                if let Some(target_path) = link.resolved_path
                    && let Some(backlinks) = next.backlinks_by_path.get_mut(&target_path)
                {
                    backlinks.retain(|entry| entry.source_path != path);
                }
            }
        }

        let Some(source_entry) = next.note_by_path(path).cloned() else {
            return next;
        };
        let mut outgoing = Vec::with_capacity(raw_links.len());
        for (raw_target, heading) in raw_links {
            let resolved_path = match next.resolve_wikilink(&raw_target, Some(path)) {
                WikilinkResolution::ResolvedNote { path, .. } => Some(path),
                _ => None,
            };
            if let Some(target_path) = resolved_path.clone() {
                next.backlinks_by_path
                    .entry(target_path)
                    .or_default()
                    .push(BacklinkEntry {
                        source_path: source_entry.absolute_path.clone(),
                        source_relative_path: source_entry.relative_path.clone(),
                        source_canonical_target: source_entry.canonical_target.clone(),
                        raw_target: raw_target.clone(),
                        heading: heading.clone(),
                    });
            }
            outgoing.push(OutgoingLink {
                raw_target,
                heading,
                resolved_path,
            });
        }
        next.outgoing_by_path.insert(path.to_path_buf(), outgoing);
        next
    }

    fn rebuild_lookup_tables(&mut self) {
        let count = self.notes.len();
        let mut tables = BookLookupTables {
            by_relative_path: HashMap::with_capacity(count),
            by_relative_path_lower: HashMap::with_capacity(count),
            by_canonical_target: HashMap::with_capacity(count),
            by_canonical_target_lower: HashMap::with_capacity(count),
            best_anywhere_exact: HashMap::with_capacity(count * 2),
            best_anywhere_lower: HashMap::with_capacity(count * 2),
        };

        let insert_best = |map: &mut HashMap<String, (u8, usize)>,
                           notes: &[BookNoteEntry],
                           key: String,
                           rank: u8,
                           index: usize| {
            let candidate = &notes[index];
            match map.get(&key).copied() {
                None => {
                    map.insert(key, (rank, index));
                }
                Some((best_rank, best_index)) => {
                    let best = &notes[best_index];
                    if (
                        rank,
                        candidate.relative_path.len(),
                        &candidate.relative_path,
                    ) < (best_rank, best.relative_path.len(), &best.relative_path)
                    {
                        map.insert(key, (rank, index));
                    }
                }
            }
        };

        for (index, note) in self.notes.iter().enumerate() {
            tables
                .by_relative_path
                .entry(note.relative_path.clone())
                .or_insert(index);
            tables
                .by_relative_path_lower
                .entry(note.relative_path.to_ascii_lowercase())
                .or_insert(index);
            tables
                .by_canonical_target
                .entry(note.canonical_target.clone())
                .or_insert(index);
            tables
                .by_canonical_target_lower
                .entry(note.canonical_target.to_ascii_lowercase())
                .or_insert(index);

            insert_best(
                &mut tables.best_anywhere_exact,
                &self.notes,
                note.file_name.clone(),
                0,
                index,
            );
            insert_best(
                &mut tables.best_anywhere_lower,
                &self.notes,
                note.file_name.to_ascii_lowercase(),
                0,
                index,
            );

            let stem_rank = if note.relative_path.ends_with(".md") {
                1
            } else {
                2
            };
            insert_best(
                &mut tables.best_anywhere_exact,
                &self.notes,
                note.file_stem.clone(),
                stem_rank,
                index,
            );
            insert_best(
                &mut tables.best_anywhere_lower,
                &self.notes,
                note.file_stem.to_ascii_lowercase(),
                stem_rank,
                index,
            );

            if let Some((dir, file)) = note.relative_path.rsplit_once('/') {
                let is_index = file.eq_ignore_ascii_case("index.md")
                    || file.eq_ignore_ascii_case("readme.md")
                    || note.file_stem.eq_ignore_ascii_case("index")
                    || note.file_stem.eq_ignore_ascii_case("readme");
                if is_index {
                    let leaf_dir = dir.rsplit('/').next().unwrap_or(dir);
                    insert_best(
                        &mut tables.best_anywhere_exact,
                        &self.notes,
                        leaf_dir.to_owned(),
                        3,
                        index,
                    );
                    insert_best(
                        &mut tables.best_anywhere_lower,
                        &self.notes,
                        leaf_dir.to_ascii_lowercase(),
                        3,
                        index,
                    );
                }
            }
        }

        self.lookup = tables;
    }

    fn rebuild_link_graph(&mut self, raw_links_by_note: Vec<Vec<(String, Option<String>)>>) {
        self.outgoing_by_path.clear();
        self.backlinks_by_path.clear();

        for (index, raw_links) in raw_links_by_note.into_iter().enumerate() {
            let Some(note) = self.notes.get(index) else {
                continue;
            };
            let source_path = note.absolute_path.clone();
            let source_relative_path = note.relative_path.clone();
            let source_canonical_target = note.canonical_target.clone();

            let mut outgoing = Vec::with_capacity(raw_links.len());
            for (raw_target, heading) in raw_links {
                let resolved_path = match self.resolve_wikilink(&raw_target, Some(&source_path)) {
                    WikilinkResolution::ResolvedNote { path, .. } => Some(path),
                    _ => None,
                };
                if let Some(target_path) = resolved_path.clone() {
                    self.backlinks_by_path
                        .entry(target_path)
                        .or_default()
                        .push(BacklinkEntry {
                            source_path: source_path.clone(),
                            source_relative_path: source_relative_path.clone(),
                            source_canonical_target: source_canonical_target.clone(),
                            raw_target: raw_target.clone(),
                            heading: heading.clone(),
                        });
                }
                outgoing.push(OutgoingLink {
                    raw_target,
                    heading,
                    resolved_path,
                });
            }
            self.outgoing_by_path.insert(source_path, outgoing);
        }
    }
}

fn extract_raw_wikilinks(source: &str) -> Vec<(String, Option<String>)> {
    scan_wikilinks_in_markdown(source)
        .into_iter()
        .map(|link| {
            let (_, heading) = split_wikilink_target(&link.target);
            (link.target.clone(), heading.map(str::to_owned))
        })
        .collect()
}

fn build_note_entry(root: &Path, absolute_path: PathBuf, source: &str) -> Option<BookNoteEntry> {
    let relative = absolute_path.strip_prefix(root).ok()?;
    let relative_path = path_to_posix(relative);
    if relative_path.is_empty() {
        return None;
    }
    let canonical_target = strip_markdown_extension(&relative_path).to_owned();
    let file_name = absolute_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())?;
    let file_stem = absolute_path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| file_name.clone());
    let headings = extract_outline_headings(source)
        .into_iter()
        .map(|heading| heading.text.to_string())
        .collect();

    Some(BookNoteEntry {
        absolute_path,
        relative_path,
        canonical_target,
        file_stem,
        file_name,
        headings,
    })
}

pub(crate) fn canonical_target_from_relative(root: &Path, absolute_path: &Path) -> Option<String> {
    let relative = absolute_path.strip_prefix(root).ok()?;
    let posix = path_to_posix(relative);
    if posix.is_empty() {
        return None;
    }
    Some(strip_markdown_extension(&posix).to_owned())
}

pub(crate) fn strip_markdown_extension(posix_path: &str) -> &str {
    if let Some((prefix, extension)) = posix_path.rsplit_once('.')
        && !extension.contains('/')
        && is_markdown_extension(extension)
    {
        return prefix;
    }
    posix_path
}

pub(crate) fn path_to_posix(path: &Path) -> String {
    let mut parts = Vec::new();
    for component in path.components() {
        if let std::path::Component::Normal(part) = component {
            parts.push(part.to_string_lossy().into_owned());
        }
    }
    parts.join("/")
}
