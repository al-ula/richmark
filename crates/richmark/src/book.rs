//! Storage-agnostic book-level Markdown index, wikilink resolution, backlinks graph, rename
//! rewriter, and navigation history rooted at the active [`StorageLocation`].

mod images;
mod navigation;
mod resolve;
mod rewrite;
#[cfg(test)]
mod tests;

pub use self::images::BookImageEntry;
pub use self::navigation::{NavigationHistory, NavigationLocation};
pub use self::resolve::{LocalLinkResolution, PlannedNoteCreation, WikilinkResolution};
pub use self::rewrite::{RenameMapping, compute_rename_mappings, plan_wikilink_rewrites_in_source};

use self::images::{BookImageLookupTables, build_image_entry, build_image_lookup_tables};
use crate::document_tab::{decode_text_bytes, extract_outline_headings, is_markdown_extension};
use crate::markdown::codec::{
    is_wikilink_image_extension, scan_wikilinks_in_markdown, split_wikilink_target,
};
use crate::storage::{
    BoxFuture, DirectoryBackend, DocumentLocation, EntryKind, StorageLocation, StorageResult,
    VfsPath, WalkOptions,
};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::task::Poll;

const MAX_INDEXED_NOTES: usize = 10_000;
const MAX_INDEXED_IMAGES: usize = 10_000;
const MAX_CONCURRENT_BOOK_READS: usize = 8;
const SKIPPED_DIRECTORY_NAMES: &[&str] = &[
    "node_modules",
    "target",
    "vendor",
    "dist",
    "build",
    "venv",
    "__pycache__",
];

/// Metadata for a single indexed Markdown note within the active book root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookNoteEntry {
    /// Normalized relative path inside the book's [`StorageLocation`].
    pub path: VfsPath,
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
    pub resolved_path: Option<VfsPath>,
}

/// An incoming wikilink pointing to a target note from another note in the book.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BacklinkEntry {
    pub source_path: VfsPath,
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

/// Immutable snapshot of all indexed Markdown notes, image assets, and wikilinks under a book root.
#[derive(Clone, Debug)]
pub struct BookIndex {
    storage: StorageLocation,
    notes: Vec<BookNoteEntry>,
    by_path: HashMap<VfsPath, usize>,
    pub(super) lookup: BookLookupTables,
    images: Vec<BookImageEntry>,
    image_lookup: BookImageLookupTables,
    outgoing_by_path: HashMap<VfsPath, Vec<OutgoingLink>>,
    backlinks_by_path: HashMap<VfsPath, Vec<BacklinkEntry>>,
}

/// Shared handle providing document tabs, asset loaders, and editor extensions with the active [`BookIndex`].
#[derive(Clone, Debug, Default)]
pub struct BookIndexHandle {
    inner: Arc<RwLock<Option<Arc<BookIndex>>>>,
}

impl BookIndexHandle {
    /// Creates an empty handle with no active book root.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a cloned snapshot of the current [`BookIndex`], if a directory is open.
    pub fn get(&self) -> Option<Arc<BookIndex>> {
        self.inner.read().ok().and_then(|guard| guard.clone())
    }

    /// Replaces the current [`BookIndex`] snapshot.
    pub fn set(&self, index: Option<Arc<BookIndex>>) {
        if let Ok(mut guard) = self.inner.write() {
            *guard = index;
        }
    }

    /// Returns the active book [`StorageLocation`], if any.
    pub fn storage(&self) -> Option<StorageLocation> {
        self.inner
            .read()
            .ok()
            .and_then(|guard| guard.as_ref().map(|index| index.storage().clone()))
    }
}

type ParsedWikilink = (String, Option<String>);
type ScannedBookEntry = (BookNoteEntry, Vec<ParsedWikilink>);

impl BookIndex {
    /// Builds a [`BookIndex`] from preloaded `(vfs_path, source)` pairs under `storage`.
    pub fn from_sources(storage: StorageLocation, sources: Vec<(VfsPath, String)>) -> Self {
        Self::from_sources_with_images(storage, sources, Vec::new())
    }

    /// Builds a [`BookIndex`] from preloaded note sources and image asset paths under `storage`.
    pub fn from_sources_with_images(
        storage: StorageLocation,
        sources: Vec<(VfsPath, String)>,
        image_paths: Vec<VfsPath>,
    ) -> Self {
        let mut entries: Vec<ScannedBookEntry> = Vec::with_capacity(sources.len());

        for (path, source) in sources {
            let Some(entry) = build_note_entry(path, &source) else {
                continue;
            };
            let raw_links = extract_raw_wikilinks(&source);
            entries.push((entry, raw_links));
        }

        let images: Vec<BookImageEntry> = image_paths
            .into_iter()
            .filter_map(build_image_entry)
            .collect();

        Self::from_entries(storage, entries, images)
    }

    fn from_entries(
        storage: StorageLocation,
        mut entries: Vec<ScannedBookEntry>,
        mut images: Vec<BookImageEntry>,
    ) -> Self {
        entries.sort_by_cached_key(|(entry, _)| {
            (
                entry.relative_path.to_lowercase(),
                entry.relative_path.clone(),
            )
        });
        images.sort_by_cached_key(|image| {
            (
                image.relative_path.to_lowercase(),
                image.relative_path.clone(),
            )
        });

        let mut notes = Vec::with_capacity(entries.len());
        let mut raw_links_by_note = Vec::with_capacity(entries.len());
        let mut by_path = HashMap::with_capacity(entries.len());
        for (index, (entry, raw_links)) in entries.into_iter().enumerate() {
            by_path.insert(entry.path.clone(), index);
            notes.push(entry);
            raw_links_by_note.push(raw_links);
        }

        let image_lookup = build_image_lookup_tables(&images);

        let mut book = Self {
            storage,
            notes,
            by_path,
            lookup: BookLookupTables::default(),
            images,
            image_lookup,
            outgoing_by_path: HashMap::new(),
            backlinks_by_path: HashMap::new(),
        };
        book.rebuild_lookup_tables();
        book.rebuild_link_graph(raw_links_by_note);
        book
    }

    /// Recursively scans `backend` for Markdown notes and image assets using bounded concurrent
    /// reads and builds a complete [`BookIndex`].
    pub fn scan_backend(
        backend: Arc<dyn DirectoryBackend>,
    ) -> BoxFuture<'static, StorageResult<Self>> {
        Box::pin(async move {
            let storage = backend.location().clone();
            let walked = backend
                .walk_entries(WalkOptions {
                    skip_hidden: true,
                    skip_dir_names: SKIPPED_DIRECTORY_NAMES,
                    max_entries: MAX_INDEXED_NOTES + MAX_INDEXED_IMAGES,
                })
                .await?;

            let mut markdown_paths = Vec::new();
            let mut images = Vec::new();

            for entry in walked {
                if entry.kind != EntryKind::File {
                    continue;
                }
                if entry.path.extension().is_some_and(is_markdown_extension) {
                    if markdown_paths.len() < MAX_INDEXED_NOTES {
                        markdown_paths.push(entry.path);
                    }
                    continue;
                }
                if images.len() < MAX_INDEXED_IMAGES
                    && entry
                        .path
                        .file_name()
                        .is_some_and(is_wikilink_image_extension)
                    && let Some(image_entry) = build_image_entry(entry.path)
                {
                    images.push(image_entry);
                }
            }

            let mut scanned_entries = Vec::with_capacity(markdown_paths.len());
            for chunk in markdown_paths.chunks(MAX_CONCURRENT_BOOK_READS) {
                let futures: Vec<_> = chunk
                    .iter()
                    .map(|path| {
                        let backend_clone = Arc::clone(&backend);
                        let note_path = path.clone();
                        Box::pin(async move {
                            let result = backend_clone.read_file(&note_path).await.ok()?;
                            let text = decode_text_bytes(result.bytes)?;
                            // Release raw source immediately after extracting headings and links.
                            let note_entry = build_note_entry(note_path, &text)?;
                            let raw_links = extract_raw_wikilinks(&text);
                            Some((note_entry, raw_links))
                        }) as BoxFuture<'static, Option<ScannedBookEntry>>
                    })
                    .collect();

                scanned_entries.extend(join_all(futures).await.into_iter().flatten());
            }

            Ok(Self::from_entries(storage, scanned_entries, images))
        })
    }

    /// Storage root identity for this book.
    pub fn storage(&self) -> &StorageLocation {
        &self.storage
    }

    /// Builds a [`DocumentLocation`] for `path` inside this book.
    pub fn document_location(&self, path: &VfsPath) -> DocumentLocation {
        DocumentLocation::entry(self.storage.clone(), path.clone())
    }

    /// Resolves `location` into a [`VfsPath`] inside this book, returning `None` if outside.
    pub fn relative_path_for(&self, location: &DocumentLocation) -> Option<VfsPath> {
        location
            .relative_to(&self.storage)
            .filter(|path| !path.is_root())
    }

    /// Returns whether `location` resides strictly inside this book's root directory.
    pub fn contains_location(&self, location: &DocumentLocation) -> bool {
        self.relative_path_for(location).is_some()
    }

    /// All indexed Markdown notes sorted by relative path.
    pub fn notes(&self) -> &[BookNoteEntry] {
        &self.notes
    }

    /// Looks up an indexed note by its relative [`VfsPath`].
    pub fn note_by_path(&self, path: &VfsPath) -> Option<&BookNoteEntry> {
        self.by_path
            .get(path)
            .and_then(|&index| self.notes.get(index))
    }

    /// Returns the canonical book-root-relative wikilink target for `path`.
    pub fn canonical_target_for_path(&self, path: &VfsPath) -> Option<String> {
        if let Some(note) = self.note_by_path(path) {
            return Some(note.canonical_target.clone());
        }
        canonical_target_from_vfs(path)
    }

    /// Outgoing wikilinks extracted from `path`.
    pub fn outgoing_links(&self, path: &VfsPath) -> &[OutgoingLink] {
        self.outgoing_by_path
            .get(path)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Incoming backlinks pointing to `path` from notes across the book.
    pub fn backlinks(&self, path: &VfsPath) -> &[BacklinkEntry] {
        self.backlinks_by_path
            .get(path)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Returns a cloned index updated with fresh `source` contents for `path`.
    pub fn with_updated_note(&self, path: &VfsPath, source: &str) -> Self {
        let mut next = self.clone();
        let Some(entry) = build_note_entry(path.clone(), source) else {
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
                next.by_path.insert(note.path.clone(), idx);
            }
            next.rebuild_lookup_tables();
        }

        // Remove previous backlink edges contributed by `path`.
        if let Some(previous_outgoing) = next.outgoing_by_path.remove(path) {
            for link in previous_outgoing {
                if let Some(target_path) = link.resolved_path
                    && let Some(backlinks) = next.backlinks_by_path.get_mut(&target_path)
                {
                    backlinks.retain(|entry| &entry.source_path != path);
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
                        source_path: source_entry.path.clone(),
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
        next.outgoing_by_path.insert(path.clone(), outgoing);
        next
    }

    fn rebuild_link_graph(&mut self, raw_links_by_note: Vec<Vec<(String, Option<String>)>>) {
        self.outgoing_by_path.clear();
        self.backlinks_by_path.clear();

        for (index, raw_links) in raw_links_by_note.into_iter().enumerate() {
            let Some(note) = self.notes.get(index) else {
                continue;
            };
            let source_path = note.path.clone();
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

async fn join_all<T>(mut futures: Vec<BoxFuture<'static, T>>) -> Vec<T> {
    let mut outputs: Vec<Option<T>> = (0..futures.len()).map(|_| None).collect();
    std::future::poll_fn(|cx| {
        let mut all_ready = true;
        for (index, future) in futures.iter_mut().enumerate() {
            if outputs[index].is_some() {
                continue;
            }
            match future.as_mut().poll(cx) {
                Poll::Ready(value) => outputs[index] = Some(value),
                Poll::Pending => all_ready = false,
            }
        }
        if all_ready {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
    outputs.into_iter().flatten().collect()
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

fn build_note_entry(path: VfsPath, source: &str) -> Option<BookNoteEntry> {
    if path.is_root() {
        return None;
    }
    let relative_path = path.as_str().to_owned();
    let canonical_target = strip_markdown_extension(&relative_path).to_owned();
    let file_name = path.file_name()?.to_owned();
    let file_stem = path
        .file_stem()
        .map(str::to_owned)
        .unwrap_or_else(|| file_name.clone());
    let headings = extract_outline_headings(source)
        .into_iter()
        .map(|heading| heading.text.to_string())
        .collect();

    Some(BookNoteEntry {
        path,
        relative_path,
        canonical_target,
        file_stem,
        file_name,
        headings,
    })
}

pub(crate) fn canonical_target_from_vfs(path: &VfsPath) -> Option<String> {
    if path.is_root() {
        return None;
    }
    Some(strip_markdown_extension(path.as_str()).to_owned())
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
