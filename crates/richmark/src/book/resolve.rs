//! Wikilink and local Markdown link resolution against the open directory book root.

use super::{BookIndex, BookNoteEntry, path_to_posix, strip_markdown_extension};
use crate::document_tab::is_markdown_extension;
use crate::markdown::codec::{decode_wikilink_href, split_wikilink_target};
use std::path::{Path, PathBuf};

/// Target path planned when creating a missing note inside the book root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedNoteCreation {
    pub absolute_path: PathBuf,
    pub relative_path: String,
    pub canonical_target: String,
}

/// Result of resolving a wikilink target against a [`BookIndex`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WikilinkResolution {
    /// Same-document heading link (`[[#Heading]]`).
    SameDocumentHeading { heading: String },
    /// Resolved to an existing note in the book.
    ResolvedNote {
        path: PathBuf,
        relative_path: String,
        canonical_target: String,
        heading: Option<String>,
    },
    /// Target note does not currently exist in the book.
    MissingNote {
        planned: Option<PlannedNoteCreation>,
        raw_target: String,
        heading: Option<String>,
    },
}

/// Unified app-level link resolution for both `wikilink:` targets and local relative Markdown links.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalLinkResolution {
    /// Same-document heading or footnote fragment (`#section`).
    SameDocumentAnchor(String),
    /// Existing local note in the book (or relative to the active document for standard links).
    Note {
        path: PathBuf,
        heading: Option<String>,
    },
    /// Unresolved wikilink target that may be created inside the book root.
    MissingWikilink {
        raw_target: String,
        planned: Option<PlannedNoteCreation>,
    },
}

impl BookIndex {
    /// Resolves a raw wikilink target (such as `chapters/intro#Setup`, `intro`, or `#Overview`)
    /// using book-root-first semantics with folder-index and unique-stem fallbacks.
    pub fn resolve_wikilink(
        &self,
        raw_target: &str,
        active_document_path: Option<&Path>,
    ) -> WikilinkResolution {
        let (note_part, heading_part) = split_wikilink_target(raw_target);
        let heading = heading_part.map(str::to_owned);

        if note_part.is_empty() {
            if let Some(heading_text) = heading {
                return WikilinkResolution::SameDocumentHeading {
                    heading: heading_text,
                };
            }
            return WikilinkResolution::MissingNote {
                planned: None,
                raw_target: raw_target.trim().to_owned(),
                heading: None,
            };
        }

        let normalized_input = note_part.replace('\\', "/");
        let is_path_qualified = normalized_input.contains('/');

        let matched = if is_path_qualified {
            self.resolve_path_qualified(&normalized_input, active_document_path)
        } else {
            self.resolve_bare_name(&normalized_input, active_document_path)
        };

        if let Some(note) = matched {
            return WikilinkResolution::ResolvedNote {
                path: note.absolute_path.clone(),
                relative_path: note.relative_path.clone(),
                canonical_target: note.canonical_target.clone(),
                heading,
            };
        }

        let planned = self.plan_create_path(raw_target, active_document_path);
        WikilinkResolution::MissingNote {
            planned,
            raw_target: raw_target.trim().to_owned(),
            heading,
        }
    }

    /// Resolves a link `href` (either `wikilink:...`, `#anchor`, or a local relative Markdown path).
    pub fn resolve_local_href(
        &self,
        href: &str,
        active_document_path: Option<&Path>,
    ) -> Option<LocalLinkResolution> {
        let trimmed = href.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(wiki_target) = decode_wikilink_href(trimmed) {
            return Some(
                match self.resolve_wikilink(wiki_target, active_document_path) {
                    WikilinkResolution::SameDocumentHeading { heading } => {
                        LocalLinkResolution::SameDocumentAnchor(format!("#{heading}"))
                    }
                    WikilinkResolution::ResolvedNote { path, heading, .. } => {
                        LocalLinkResolution::Note { path, heading }
                    }
                    WikilinkResolution::MissingNote {
                        planned,
                        raw_target,
                        ..
                    } => LocalLinkResolution::MissingWikilink {
                        raw_target,
                        planned,
                    },
                },
            );
        }
        if trimmed.starts_with('#') {
            return Some(LocalLinkResolution::SameDocumentAnchor(trimmed.to_owned()));
        }
        if has_uri_scheme(trimmed) {
            return None;
        }

        let (path_part, fragment) = match trimmed.split_once('#') {
            Some((left, right)) => (
                left.trim(),
                (!right.trim().is_empty()).then_some(right.trim()),
            ),
            None => (trimmed, None),
        };
        if path_part.is_empty() {
            return fragment
                .map(|frag| LocalLinkResolution::SameDocumentAnchor(format!("#{frag}")));
        }

        let decoded_path = percent_decode_path(path_part);
        let active_dir_rel = active_dir_relative(self.root(), active_document_path);
        let normalized_rel = if let Some(stripped) = decoded_path.strip_prefix('/') {
            normalize_relative_posix(stripped, "")?
        } else {
            let base = active_dir_rel.as_deref().unwrap_or("");
            normalize_relative_posix(&decoded_path, base)?
        };
        let note = self.match_relative_candidate(&normalized_rel)?;
        Some(LocalLinkResolution::Note {
            path: note.absolute_path.clone(),
            heading: fragment.map(str::to_owned),
        })
    }

    /// Computes the target path under `book_root` for creating a missing note from `raw_target`.
    ///
    /// Returns `None` when the target is empty, invalid, or attempts to escape `book_root`.
    pub fn plan_create_path(
        &self,
        raw_target: &str,
        active_document_path: Option<&Path>,
    ) -> Option<PlannedNoteCreation> {
        let (note_part, _) = split_wikilink_target(raw_target);
        if note_part.is_empty() {
            return None;
        }
        let normalized_input = note_part.replace('\\', "/");
        let base_dir = if normalized_input.starts_with("./") || normalized_input.starts_with("../")
        {
            active_dir_relative(self.root(), active_document_path)?
        } else {
            String::new()
        };
        let without_leading_slash = normalized_input.trim_start_matches('/');
        let normalized = normalize_relative_posix(without_leading_slash, &base_dir)?;
        if normalized.is_empty() {
            return None;
        }
        for segment in normalized.split('/') {
            if segment.is_empty() || segment == "." || segment == ".." || segment.contains('\0') {
                return None;
            }
        }

        let has_markdown_ext = Path::new(&normalized)
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(is_markdown_extension);
        let relative_path = if has_markdown_ext {
            normalized
        } else {
            format!("{normalized}.md")
        };
        let canonical_target = strip_markdown_extension(&relative_path).to_owned();
        let absolute_path = join_posix(self.root(), &relative_path);

        Some(PlannedNoteCreation {
            absolute_path,
            relative_path,
            canonical_target,
        })
    }

    fn resolve_path_qualified(
        &self,
        normalized_input: &str,
        active_document_path: Option<&Path>,
    ) -> Option<&BookNoteEntry> {
        let is_explicit_relative =
            normalized_input.starts_with("./") || normalized_input.starts_with("../");
        let relative = if is_explicit_relative {
            let base = active_dir_relative(self.root(), active_document_path)?;
            normalize_relative_posix(normalized_input, &base)?
        } else {
            normalize_relative_posix(normalized_input.trim_start_matches('/'), "")?
        };
        self.match_relative_candidate(&relative)
    }

    fn resolve_bare_name(
        &self,
        name: &str,
        active_document_path: Option<&Path>,
    ) -> Option<&BookNoteEntry> {
        // 1. Check book root directly (exact file, markdown extension, or folder index).
        if let Some(root_match) = self.match_relative_candidate(name) {
            return Some(root_match);
        }

        // 2. Check active document's folder.
        if let Some(active_dir) = active_dir_relative(self.root(), active_document_path)
            && !active_dir.is_empty()
        {
            let scoped = format!("{active_dir}/{name}");
            if let Some(local_match) = self.match_relative_candidate(&scoped) {
                return Some(local_match);
            }
        }

        // 3. Match by stem/filename/folder-index anywhere in the book (exact case before fallback).
        if let Some(exact) = self.match_stem_anywhere(name, false) {
            return Some(exact);
        }
        self.match_stem_anywhere(name, true)
    }

    fn match_relative_candidate(&self, candidate: &str) -> Option<&BookNoteEntry> {
        let trimmed = candidate.trim_matches('/');
        if trimmed.is_empty() {
            return None;
        }
        if let Some(exact) = self.match_relative_with_case(trimmed, false) {
            return Some(exact);
        }
        self.match_relative_with_case(trimmed, true)
    }

    fn match_relative_with_case(
        &self,
        candidate: &str,
        case_insensitive: bool,
    ) -> Option<&BookNoteEntry> {
        let eq = |left: &str, right: &str| -> bool {
            if case_insensitive {
                left.eq_ignore_ascii_case(right)
            } else {
                left == right
            }
        };

        // 1. Exact relative path match.
        if let Some(note) = self
            .notes
            .iter()
            .find(|note| eq(&note.relative_path, candidate))
        {
            return Some(note);
        }

        // 2. Prefer `.md`, then any other Markdown extension.
        let md_candidate = format!("{candidate}.md");
        if let Some(note) = self
            .notes
            .iter()
            .find(|note| eq(&note.relative_path, &md_candidate))
        {
            return Some(note);
        }
        if let Some(note) = self
            .notes
            .iter()
            .find(|note| eq(&note.canonical_target, candidate))
        {
            return Some(note);
        }

        // 3. Folder index fallback (`<candidate>/index.md`, then `<candidate>/README.md`).
        let index_md = format!("{candidate}/index.md");
        if let Some(note) = self
            .notes
            .iter()
            .find(|note| eq(&note.relative_path, &index_md))
        {
            return Some(note);
        }
        let readme_md = format!("{candidate}/README.md");
        if let Some(note) = self
            .notes
            .iter()
            .find(|note| eq(&note.relative_path, &readme_md))
        {
            return Some(note);
        }
        let index_stem = format!("{candidate}/index");
        if let Some(note) = self
            .notes
            .iter()
            .find(|note| eq(&note.canonical_target, &index_stem))
        {
            return Some(note);
        }
        let readme_stem = format!("{candidate}/README");
        self.notes
            .iter()
            .find(|note| eq(&note.canonical_target, &readme_stem))
    }

    fn match_stem_anywhere(&self, name: &str, case_insensitive: bool) -> Option<&BookNoteEntry> {
        let eq = |left: &str, right: &str| -> bool {
            if case_insensitive {
                left.eq_ignore_ascii_case(right)
            } else {
                left == right
            }
        };

        let mut best: Option<(u8, &BookNoteEntry)> = None;
        for note in &self.notes {
            let rank = if eq(&note.file_name, name) {
                Some(0u8)
            } else if eq(&note.file_stem, name) && note.relative_path.ends_with(".md") {
                Some(1u8)
            } else if eq(&note.file_stem, name) {
                Some(2u8)
            } else if is_named_folder_index(note, name, case_insensitive) {
                Some(3u8)
            } else {
                None
            };

            let Some(rank) = rank else {
                continue;
            };
            let is_better = match best {
                None => true,
                Some((best_rank, best_note)) => {
                    (rank, note.relative_path.len(), &note.relative_path)
                        < (
                            best_rank,
                            best_note.relative_path.len(),
                            &best_note.relative_path,
                        )
                }
            };
            if is_better {
                best = Some((rank, note));
            }
        }
        best.map(|(_, note)| note)
    }
}

fn is_named_folder_index(note: &BookNoteEntry, folder_name: &str, case_insensitive: bool) -> bool {
    let Some((dir, file)) = note.relative_path.rsplit_once('/') else {
        return false;
    };
    let leaf_dir = dir.rsplit('/').next().unwrap_or(dir);
    let folder_matches = if case_insensitive {
        leaf_dir.eq_ignore_ascii_case(folder_name)
    } else {
        leaf_dir == folder_name
    };
    if !folder_matches {
        return false;
    }
    let stem = strip_markdown_extension(file);
    stem.eq_ignore_ascii_case("index") || stem.eq_ignore_ascii_case("readme")
}

fn active_dir_relative(root: &Path, active_document_path: Option<&Path>) -> Option<String> {
    let active_path = active_document_path?;
    let parent = active_path.parent()?;
    let relative = parent.strip_prefix(root).ok()?;
    Some(path_to_posix(relative))
}

fn normalize_relative_posix(path: &str, base_dir: &str) -> Option<String> {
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

fn join_posix(root: &Path, posix_relative: &str) -> PathBuf {
    let mut full = root.to_path_buf();
    for segment in posix_relative.split('/') {
        if !segment.is_empty() {
            full.push(segment);
        }
    }
    full
}

fn has_uri_scheme(href: &str) -> bool {
    let Some((scheme, rest)) = href.split_once(':') else {
        return false;
    };
    !scheme.is_empty()
        && !rest.is_empty()
        && scheme
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
}

fn percent_decode_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && let Some(hex) = bytes.get(index + 1..index + 3)
            && let (Some(high), Some(low)) = (hex_nibble(hex[0]), hex_nibble(hex[1]))
        {
            decoded.push((high << 4) | low);
            index += 3;
            continue;
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(decoded).unwrap_or_else(|_| input.to_owned())
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
