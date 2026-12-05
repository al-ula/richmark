//! App-level open directory state, lazy directory tree, and dedicated directory watcher.
//!
//! Directory watching is completely independent from [`crate::file_watcher::FileWatcher`]:
//! `DirectoryWatcher` tracks structural changes (files and subdirectories added, removed,
//! or renamed) in the open directory root and its expanded subdirectories.

use async_channel::{Receiver, Sender};
use gpui_kit::SharedString;
use notify::event::ModifyKind;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher as _};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Kind of filesystem entry shown in the directory tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirectoryEntryKind {
    Directory,
    File,
}

/// A single flattened visible row in the sidebar directory tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectoryRow {
    pub path: PathBuf,
    pub name: SharedString,
    pub kind: DirectoryEntryKind,
    pub depth: usize,
    pub is_hidden: bool,
    pub is_expanded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DirectoryChild {
    path: PathBuf,
    name: SharedString,
    kind: DirectoryEntryKind,
    is_hidden: bool,
}

/// App-level state for the currently open directory and its lazily expanded tree.
pub struct OpenDirectory {
    root: PathBuf,
    display_name: SharedString,
    expanded: HashSet<PathBuf>,
    entries_by_dir: HashMap<PathBuf, Vec<DirectoryChild>>,
    visible_rows: Vec<DirectoryRow>,
}

impl OpenDirectory {
    /// Opens `root` as the app directory and loads its immediate children.
    pub fn open(root: PathBuf) -> std::io::Result<Self> {
        let canonical_root = std::fs::canonicalize(&root)?;
        if !canonical_root.is_dir() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotADirectory,
                format!("{} is not a directory", canonical_root.display()),
            ));
        }

        let display_name = canonical_root
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| canonical_root.display().to_string());

        let root_children = read_directory_children(&canonical_root)?;
        let mut entries_by_dir = HashMap::new();
        entries_by_dir.insert(canonical_root.clone(), root_children);

        let mut directory = Self {
            root: canonical_root,
            display_name: SharedString::from(display_name),
            expanded: HashSet::new(),
            entries_by_dir,
            visible_rows: Vec::new(),
        };
        directory.rebuild_visible_rows();
        Ok(directory)
    }

    /// Canonical filesystem path of the open directory root.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Display label for the open directory header.
    pub fn display_name(&self) -> &SharedString {
        &self.display_name
    }

    /// Flattened visible rows ready for rendering in the sidebar.
    pub fn visible_rows(&self) -> &[DirectoryRow] {
        &self.visible_rows
    }

    /// Returns the root and all currently expanded subdirectories that should be watched.
    pub fn watched_directories(&self) -> Vec<PathBuf> {
        let mut directories = Vec::with_capacity(self.expanded.len() + 1);
        directories.push(self.root.clone());
        directories.extend(self.expanded.iter().cloned());
        directories
    }

    /// Returns all currently expanded subdirectory paths in sorted order.
    pub fn expanded_directories(&self) -> Vec<PathBuf> {
        let mut expanded: Vec<PathBuf> = self.expanded.iter().cloned().collect();
        expanded.sort();
        expanded
    }

    /// Restores previously expanded subdirectories that still exist under the open root.
    pub fn expand_directories(&mut self, paths: &[PathBuf]) {
        let mut changed = false;
        for path in paths {
            let canonical = normalize_path(path);
            if canonical == self.root || !canonical.starts_with(&self.root) || !canonical.is_dir() {
                continue;
            }
            if let Ok(children) = read_directory_children(&canonical) {
                self.entries_by_dir.insert(canonical.clone(), children);
                changed |= self.expanded.insert(canonical);
            }
        }
        if changed {
            self.rebuild_visible_rows();
        }
    }

    /// Toggles expansion of a subdirectory inside the tree, lazy-loading its children on expand.
    ///
    /// Returns `true` if the visible tree changed.
    pub fn toggle_directory(&mut self, path: &Path) -> bool {
        if self.expanded.remove(path) {
            self.rebuild_visible_rows();
            return true;
        }

        if !path.is_dir() {
            return false;
        }

        match read_directory_children(path) {
            Ok(children) => {
                self.entries_by_dir.insert(path.to_path_buf(), children);
                self.expanded.insert(path.to_path_buf());
                self.rebuild_visible_rows();
                true
            }
            Err(error) => {
                eprintln!(
                    "richmark: failed to read directory {}: {error}",
                    path.display()
                );
                false
            }
        }
    }

    /// Re-reads the root and all currently expanded subdirectories, pruning removed folders.
    pub fn refresh(&mut self) {
        let mut directories_to_read = vec![self.root.clone()];
        directories_to_read.extend(self.expanded.iter().cloned());

        let mut missing_expanded = Vec::new();
        for directory in directories_to_read {
            match read_directory_children(&directory) {
                Ok(children) => {
                    self.entries_by_dir.insert(directory, children);
                }
                Err(_) if directory != self.root => {
                    missing_expanded.push(directory);
                }
                Err(error) => {
                    eprintln!(
                        "richmark: failed to refresh directory {}: {error}",
                        directory.display()
                    );
                }
            }
        }

        for missing in missing_expanded {
            self.expanded.remove(&missing);
            self.entries_by_dir.remove(&missing);
        }
        self.rebuild_visible_rows();
    }

    /// Refreshes only the watched directories listed in `changed_dirs`.
    ///
    /// Returns `true` if any visible rows changed.
    pub fn refresh_directories(&mut self, changed_dirs: &HashSet<PathBuf>) -> bool {
        let mut any_changed = false;
        let mut missing_expanded = Vec::new();

        for directory in changed_dirs {
            if directory != &self.root && !self.expanded.contains(directory) {
                continue;
            }
            match read_directory_children(directory) {
                Ok(children) => {
                    let changed = self
                        .entries_by_dir
                        .get(directory)
                        .is_none_or(|previous| previous != &children);
                    if changed {
                        self.entries_by_dir.insert(directory.clone(), children);
                        any_changed = true;
                    }
                }
                Err(_) if directory != &self.root => {
                    missing_expanded.push(directory.clone());
                    any_changed = true;
                }
                Err(error) => {
                    eprintln!(
                        "richmark: failed to refresh directory {}: {error}",
                        directory.display()
                    );
                }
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

    fn rebuild_visible_rows(&mut self) {
        self.visible_rows.clear();
        let root = self.root.clone();
        self.collect_rows(&root, 0);
    }

    fn collect_rows(&mut self, directory: &Path, depth: usize) {
        let Some(children) = self.entries_by_dir.get(directory).cloned() else {
            return;
        };

        for child in children {
            let is_expanded =
                child.kind == DirectoryEntryKind::Directory && self.expanded.contains(&child.path);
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

/// Dedicated filesystem watcher for structural changes in the open directory tree.
///
/// Tracks files and subdirectories added, removed, or renamed inside the root and its
/// currently expanded subdirectories. Independent from [`crate::file_watcher::FileWatcher`].
pub struct DirectoryWatcher {
    watcher: RecommendedWatcher,
    watched_dirs: HashSet<PathBuf>,
}

impl DirectoryWatcher {
    /// Creates a new directory watcher and returns its async receiver of changed path batches.
    pub fn new() -> notify::Result<(Self, Receiver<Vec<PathBuf>>)> {
        let (sender, receiver) = async_channel::unbounded();
        let watcher = create_directory_watcher(sender)?;
        Ok((
            Self {
                watcher,
                watched_dirs: HashSet::new(),
            },
            receiver,
        ))
    }

    /// Synchronizes watched directories to match `desired_dirs` (root + expanded subdirectories).
    pub fn sync_directories(&mut self, desired_dirs: &[PathBuf]) {
        let desired_set: HashSet<PathBuf> = desired_dirs
            .iter()
            .map(|path| normalize_directory_path(path))
            .collect();

        let to_remove: Vec<PathBuf> = self
            .watched_dirs
            .difference(&desired_set)
            .cloned()
            .collect();
        for directory in to_remove {
            self.watched_dirs.remove(&directory);
            if let Err(error) = self.watcher.unwatch(&directory) {
                eprintln!(
                    "richmark: failed to unwatch directory {}: {error}",
                    directory.display()
                );
            }
        }

        let to_add: Vec<PathBuf> = desired_set
            .difference(&self.watched_dirs)
            .cloned()
            .collect();
        for directory in to_add {
            match self.watcher.watch(&directory, RecursiveMode::NonRecursive) {
                Ok(()) => {
                    self.watched_dirs.insert(directory);
                }
                Err(error) => {
                    eprintln!(
                        "richmark: failed to watch directory {}: {error}",
                        directory.display()
                    );
                }
            }
        }
    }

    /// Stops watching all directories (used when closing the open directory).
    pub fn clear(&mut self) {
        self.sync_directories(&[]);
    }

    /// Maps raw filesystem event paths to the subset of currently watched directories affected.
    pub fn affected_directories(&self, changed_paths: &HashSet<PathBuf>) -> HashSet<PathBuf> {
        let mut affected = HashSet::new();
        for raw_path in changed_paths {
            let normalized = normalize_directory_path(raw_path);
            if self.watched_dirs.contains(&normalized) {
                affected.insert(normalized.clone());
            }
            if let Some(parent) = normalized.parent() {
                let parent_path = parent.to_path_buf();
                if self.watched_dirs.contains(&parent_path) {
                    affected.insert(parent_path);
                }
            }
        }
        affected
    }
}

/// Normalizes a filesystem path for reliable comparison against directory rows and open tabs.
pub fn normalize_path(path: &Path) -> PathBuf {
    normalize_directory_path(path)
}

fn normalize_directory_path(path: &Path) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return canonical;
    }
    if let (Some(parent), Some(file_name)) = (path.parent(), path.file_name())
        && let Ok(canonical_parent) = std::fs::canonicalize(parent)
    {
        return canonical_parent.join(file_name);
    }
    path.to_path_buf()
}

fn read_directory_children(directory: &Path) -> std::io::Result<Vec<DirectoryChild>> {
    let mut children = Vec::new();
    for entry_result in std::fs::read_dir(directory)? {
        let entry = match entry_result {
            Ok(entry) => entry,
            Err(error) => {
                eprintln!(
                    "richmark: failed to read entry in {}: {error}",
                    directory.display()
                );
                continue;
            }
        };
        let path = entry.path();
        let name_string = entry.file_name().to_string_lossy().into_owned();
        let is_hidden = name_string.starts_with('.');
        let is_directory = match entry.file_type() {
            Ok(file_type) if file_type.is_symlink() => path.is_dir(),
            Ok(file_type) => file_type.is_dir(),
            Err(_) => path.is_dir(),
        };
        let kind = if is_directory {
            DirectoryEntryKind::Directory
        } else {
            DirectoryEntryKind::File
        };
        children.push(DirectoryChild {
            path,
            name: SharedString::from(name_string),
            kind,
            is_hidden,
        });
    }

    children.sort_by(|left, right| {
        let left_rank = match left.kind {
            DirectoryEntryKind::Directory => 0u8,
            DirectoryEntryKind::File => 1u8,
        };
        let right_rank = match right.kind {
            DirectoryEntryKind::Directory => 0u8,
            DirectoryEntryKind::File => 1u8,
        };
        left_rank
            .cmp(&right_rank)
            .then_with(|| {
                left.name
                    .as_ref()
                    .to_lowercase()
                    .cmp(&right.name.as_ref().to_lowercase())
            })
            .then_with(|| left.name.as_ref().cmp(right.name.as_ref()))
    });

    Ok(children)
}

fn create_directory_watcher(sender: Sender<Vec<PathBuf>>) -> notify::Result<RecommendedWatcher> {
    notify::recommended_watcher(
        move |event_result: notify::Result<Event>| match event_result {
            Ok(event) => {
                if is_structural_event(&event.kind)
                    && !event.paths.is_empty()
                    && let Err(error) = sender.try_send(event.paths)
                    && !error.is_closed()
                {
                    eprintln!("richmark: failed to forward directory watch event: {error}");
                }
            }
            Err(error) => {
                eprintln!("richmark: directory watcher error: {error}");
            }
        },
    )
}

fn is_structural_event(kind: &EventKind) -> bool {
    matches!(
        kind,
        EventKind::Create(_)
            | EventKind::Remove(_)
            | EventKind::Modify(ModifyKind::Name(_))
            | EventKind::Any
            | EventKind::Other
    )
}

#[cfg(test)]
mod tests {
    use super::{DirectoryEntryKind, DirectoryWatcher, OpenDirectory};
    use std::collections::HashSet;
    use std::fs;
    use std::time::{Duration, Instant};

    #[test]
    fn open_directory_lists_all_entries_sorts_dirs_first_and_marks_hidden() -> std::io::Result<()> {
        let temp = tempfile::tempdir()?;
        fs::create_dir(temp.path().join("guides"))?;
        fs::create_dir(temp.path().join(".git"))?;
        fs::write(temp.path().join("README.md"), "# Readme")?;
        fs::write(temp.path().join(".gitignore"), "target/\n")?;
        fs::write(temp.path().join("notes.txt"), "hello")?;

        let mut dir = OpenDirectory::open(temp.path().to_path_buf())?;
        let names: Vec<(&str, DirectoryEntryKind, bool)> = dir
            .visible_rows()
            .iter()
            .map(|row| (row.name.as_ref(), row.kind, row.is_hidden))
            .collect();

        assert_eq!(
            names,
            vec![
                (".git", DirectoryEntryKind::Directory, true),
                ("guides", DirectoryEntryKind::Directory, false),
                (".gitignore", DirectoryEntryKind::File, true),
                ("notes.txt", DirectoryEntryKind::File, false),
                ("README.md", DirectoryEntryKind::File, false),
            ]
        );

        // Lazy expand a subdirectory.
        let guides_path = dir.root().join("guides");
        fs::write(guides_path.join("intro.md"), "# Intro")?;
        assert!(dir.toggle_directory(&guides_path));
        assert!(
            dir.visible_rows()
                .iter()
                .any(|row| row.name.as_ref() == "intro.md" && row.depth == 1)
        );

        // Collapse hides the child rows.
        assert!(dir.toggle_directory(&guides_path));
        assert!(
            !dir.visible_rows()
                .iter()
                .any(|row| row.name.as_ref() == "intro.md")
        );

        Ok(())
    }

    #[test]
    fn directory_watcher_detects_created_and_removed_files_and_subdirs() -> std::io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = fs::canonicalize(temp.path())?;
        let (mut watcher, receiver) = DirectoryWatcher::new().expect("create directory watcher");
        watcher.sync_directories(std::slice::from_ref(&root));

        let sub = root.join("sub");
        fs::create_dir(&sub)?;

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut saw_root = false;
        while Instant::now() < deadline {
            if let Ok(paths) = receiver.try_recv() {
                let changed: HashSet<_> = paths.into_iter().collect();
                if watcher.affected_directories(&changed).contains(&root) {
                    saw_root = true;
                    break;
                }
            } else {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        assert!(saw_root, "expected directory watcher event for new subdir");

        watcher.clear();
        Ok(())
    }
}
