//! App-level open directory state and lazily expanded tree cache backed by [`DirectoryBackend`].
//!
//! All storage I/O happens asynchronously through [`DirectoryBackend`]; [`OpenDirectory`] holds
//! the synchronous in-memory tree cache rendered by the Files sidebar.

use crate::storage::{
    BoxFuture, DirEntry, DirectoryBackend, EntryKind, StorageCapabilities, StorageLocation,
    VfsPath, normalize_native_path,
};
use gpui_kit::SharedString;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Alias for [`EntryKind`] shown in the directory tree.
pub type DirectoryEntryKind = EntryKind;

const MAX_EXPANDED_IN_OP: usize = 256;

/// A single flattened visible row in the sidebar directory tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectoryRow {
    pub path: VfsPath,
    pub name: SharedString,
    pub kind: EntryKind,
    pub depth: usize,
    pub is_hidden: bool,
    pub is_expanded: bool,
}

/// App-level state for the currently mounted directory and its lazily expanded tree cache.
pub struct OpenDirectory {
    backend: Arc<dyn DirectoryBackend>,
    display_name: SharedString,
    expanded: HashSet<VfsPath>,
    entries_by_dir: HashMap<VfsPath, Vec<DirEntry>>,
    visible_rows: Vec<DirectoryRow>,
}

impl OpenDirectory {
    /// Creates an [`OpenDirectory`] initialized with the root's immediate children.
    pub fn from_root_entries(
        backend: Arc<dyn DirectoryBackend>,
        root_entries: Vec<DirEntry>,
    ) -> Self {
        let display_name = backend.display_name();
        let mut entries_by_dir = HashMap::new();
        entries_by_dir.insert(VfsPath::root(), root_entries);

        let mut directory = Self {
            backend,
            display_name,
            expanded: HashSet::new(),
            entries_by_dir,
            visible_rows: Vec::new(),
        };
        directory.rebuild_visible_rows();
        directory
    }

    /// Returns the underlying [`DirectoryBackend`].
    pub fn backend(&self) -> &Arc<dyn DirectoryBackend> {
        &self.backend
    }

    /// Public location identity of this open directory root.
    pub fn location(&self) -> &StorageLocation {
        self.backend.location()
    }

    /// Capabilities exposed by the active storage backend.
    pub fn capabilities(&self) -> StorageCapabilities {
        self.backend.capabilities()
    }

    /// Display label for the open directory header.
    pub fn display_name(&self) -> &SharedString {
        &self.display_name
    }

    /// Flattened visible rows ready for rendering in the sidebar.
    pub fn visible_rows(&self) -> &[DirectoryRow] {
        &self.visible_rows
    }

    /// Returns whether `path` is currently expanded in the sidebar tree.
    pub fn is_expanded(&self, path: &VfsPath) -> bool {
        self.expanded.contains(path)
    }

    /// Returns the root and all currently expanded subdirectories that should be watched.
    pub fn watched_directories(&self) -> Vec<VfsPath> {
        let mut directories = Vec::with_capacity(self.expanded.len() + 1);
        directories.push(VfsPath::root());
        directories.extend(self.expanded.iter().cloned());
        directories
    }

    /// Returns all currently expanded subdirectory paths in sorted order.
    pub fn expanded_directories(&self) -> Vec<VfsPath> {
        let mut expanded: Vec<VfsPath> = self.expanded.iter().cloned().collect();
        expanded.sort();
        expanded
    }

    /// Returns the root and all known directories currently cached in the tree (sorted).
    pub fn known_directories(&self) -> Vec<VfsPath> {
        let mut dirs: HashSet<VfsPath> = HashSet::new();
        dirs.insert(VfsPath::root());
        for (parent, entries) in &self.entries_by_dir {
            dirs.insert(parent.clone());
            for entry in entries {
                if entry.kind == EntryKind::Directory {
                    dirs.insert(entry.path.clone());
                }
            }
        }
        let mut sorted: Vec<VfsPath> = dirs.into_iter().collect();
        sorted.sort();
        sorted
    }

    /// Returns whether the cached tree currently knows about an entry at `path`.
    pub fn has_cached_entry(&self, path: &VfsPath) -> bool {
        let Some(parent) = path.parent() else {
            return true;
        };
        self.entries_by_dir
            .get(&parent)
            .is_some_and(|entries| entries.iter().any(|entry| &entry.path == path))
    }

    /// Applies a freshly fetched listing for `directory`, optionally marking it expanded.
    ///
    /// Returns `true` if the visible tree changed.
    pub fn apply_directory_children(
        &mut self,
        directory: VfsPath,
        children: Vec<DirEntry>,
        expand: bool,
    ) -> bool {
        let entries_changed = self
            .entries_by_dir
            .get(&directory)
            .is_none_or(|previous| previous != &children);
        self.entries_by_dir.insert(directory.clone(), children);
        let expanded_changed = if expand && !directory.is_root() {
            self.expanded.insert(directory)
        } else {
            false
        };
        if entries_changed || expanded_changed {
            self.rebuild_visible_rows();
            true
        } else {
            false
        }
    }

    /// Applies multiple refreshed directory snapshots (`None` means an expanded subdirectory no
    /// longer exists and should be pruned).
    ///
    /// Returns `true` if any visible rows changed.
    pub fn apply_refresh_snapshot(
        &mut self,
        snapshots: Vec<(VfsPath, Option<Vec<DirEntry>>)>,
    ) -> bool {
        let mut any_changed = false;
        let mut missing_expanded = Vec::new();

        for (directory, children) in snapshots {
            if !directory.is_root() && !self.expanded.contains(&directory) {
                continue;
            }
            match children {
                Some(entries) => {
                    let changed = self
                        .entries_by_dir
                        .get(&directory)
                        .is_none_or(|previous| previous != &entries);
                    if changed {
                        self.entries_by_dir.insert(directory, entries);
                        any_changed = true;
                    }
                }
                None if !directory.is_root() => {
                    missing_expanded.push(directory);
                    any_changed = true;
                }
                None => {}
            }
        }

        for missing in missing_expanded {
            self.expanded.remove(&missing);
            self.entries_by_dir.remove(&missing);
        }

        if any_changed {
            self.rebuild_visible_rows();
        }
        any_changed
    }

    /// Applies a batch of expanded subdirectories (for session restore or Expand All).
    pub fn apply_expanded_batch(&mut self, batches: Vec<(VfsPath, Vec<DirEntry>)>) -> bool {
        let mut changed = false;
        for (directory, children) in batches {
            let entries_changed = self
                .entries_by_dir
                .get(&directory)
                .is_none_or(|previous| previous != &children);
            self.entries_by_dir.insert(directory.clone(), children);
            if !directory.is_root() {
                changed |= self.expanded.insert(directory);
            }
            changed |= entries_changed;
        }
        if changed {
            self.rebuild_visible_rows();
        }
        changed
    }

    /// Collapses a single expanded subdirectory. Returns `true` if the visible tree changed.
    pub fn collapse_directory(&mut self, path: &VfsPath) -> bool {
        if self.expanded.remove(path) {
            self.rebuild_visible_rows();
            true
        } else {
            false
        }
    }

    /// Collapses `scope` (if it is a subdirectory) and all expanded descendants under `scope`.
    pub fn collapse_all(&mut self, scope: &VfsPath) -> bool {
        let before = self.expanded.len();
        self.expanded.retain(|path| !path.is_within(scope));
        let changed = self.expanded.len() != before;
        if changed {
            self.rebuild_visible_rows();
        }
        changed
    }

    /// Remaps expanded subdirectory entries when a folder is renamed or moved.
    pub fn remap_renamed_paths(&mut self, old_path: &VfsPath, new_path: &VfsPath) {
        let remapped: HashSet<VfsPath> = self
            .expanded
            .drain()
            .map(|path| path.remap_prefix(old_path, new_path).unwrap_or(path))
            .collect();
        self.expanded = remapped;
    }

    /// Asynchronously fetches refreshed directory listings for `directories`.
    pub fn fetch_refresh_snapshot(
        backend: Arc<dyn DirectoryBackend>,
        directories: Vec<VfsPath>,
    ) -> BoxFuture<'static, Vec<(VfsPath, Option<Vec<DirEntry>>)>> {
        Box::pin(async move {
            let mut results = Vec::with_capacity(directories.len());
            for directory in directories {
                match backend.list_dir(&directory).await {
                    Ok(entries) => results.push((directory, Some(entries))),
                    Err(_) => results.push((directory, None)),
                }
            }
            results
        })
    }

    /// Asynchronously performs a bounded BFS listing under `scope` for Expand All.
    pub fn fetch_expand_all(
        backend: Arc<dyn DirectoryBackend>,
        scope: VfsPath,
    ) -> BoxFuture<'static, Vec<(VfsPath, Vec<DirEntry>)>> {
        Box::pin(async move {
            let mut queue = VecDeque::from([scope]);
            let mut visited = 0usize;
            let mut batches = Vec::new();

            while let Some(directory) = queue.pop_front() {
                if visited >= MAX_EXPANDED_IN_OP {
                    break;
                }
                visited += 1;
                let Ok(children) = backend.list_dir(&directory).await else {
                    continue;
                };
                for child in &children {
                    if child.kind == EntryKind::Directory {
                        queue.push_back(child.path.clone());
                    }
                }
                batches.push((directory, children));
            }
            batches
        })
    }

    fn rebuild_visible_rows(&mut self) {
        self.visible_rows.clear();
        self.collect_rows(&VfsPath::root(), 0);
    }

    fn collect_rows(&mut self, directory: &VfsPath, depth: usize) {
        let Some(children) = self.entries_by_dir.get(directory).cloned() else {
            return;
        };

        for child in children {
            let is_expanded =
                child.kind == EntryKind::Directory && self.expanded.contains(&child.path);
            let child_path = child.path.clone();
            self.visible_rows.push(DirectoryRow {
                path: child.path,
                name: child.name,
                kind: child.kind,
                depth,
                is_hidden: child.is_hidden,
                is_expanded,
            });
            if is_expanded {
                self.collect_rows(&child_path, depth + 1);
            }
        }
    }
}

/// Normalizes a native filesystem path for reliable comparison against open tabs.
pub fn normalize_path(path: &Path) -> PathBuf {
    normalize_native_path(path)
}

#[cfg(test)]
mod tests;
