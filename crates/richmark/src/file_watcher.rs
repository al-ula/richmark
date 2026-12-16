//! Native filesystem watcher for open document tabs.
//!
//! Watches each open file's parent directory (non-recursively) rather than the file inode directly,
//! so atomic save-and-rename patterns used by external editors continue to emit change events.

use async_channel::{Receiver, Sender};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher as _};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Native file watcher tracking open document tabs and forwarding relevant path change events.
pub struct FileWatcher {
    watcher: RecommendedWatcher,
    tab_paths: HashMap<u64, PathBuf>,
    watched_dirs: HashMap<PathBuf, usize>,
}

impl FileWatcher {
    /// Creates a new watcher and returns its async receiver of changed path batches.
    pub fn new() -> notify::Result<(Self, Receiver<Vec<PathBuf>>)> {
        let (sender, receiver) = async_channel::bounded(256);
        let watcher = create_recommended_watcher(sender)?;
        Ok((
            Self {
                watcher,
                tab_paths: HashMap::new(),
                watched_dirs: HashMap::new(),
            },
            receiver,
        ))
    }

    /// Registers `tab_id` to watch `path` for external modifications.
    pub fn watch_tab(&mut self, tab_id: u64, path: &Path) -> notify::Result<()> {
        self.unwatch_tab(tab_id);

        let normalized = normalize_watch_path(path);
        let Some(parent_dir) = normalized.parent().map(Path::to_path_buf) else {
            return Ok(());
        };

        let count = self.watched_dirs.entry(parent_dir.clone()).or_insert(0);
        if *count == 0 {
            self.watcher
                .watch(&parent_dir, RecursiveMode::NonRecursive)?;
        }
        *count += 1;
        self.tab_paths.insert(tab_id, normalized);
        Ok(())
    }

    /// Stops watching the path associated with `tab_id`, unwatching its parent directory when unused.
    pub fn unwatch_tab(&mut self, tab_id: u64) {
        let Some(path) = self.tab_paths.remove(&tab_id) else {
            return;
        };
        let Some(parent_dir) = path.parent().map(Path::to_path_buf) else {
            return;
        };

        let should_unwatch = if let Some(count) = self.watched_dirs.get_mut(&parent_dir) {
            *count = count.saturating_sub(1);
            *count == 0
        } else {
            false
        };

        if should_unwatch {
            self.watched_dirs.remove(&parent_dir);
            if let Err(error) = self.watcher.unwatch(&parent_dir) {
                eprintln!(
                    "richmark: failed to unwatch {}: {error}",
                    parent_dir.display()
                );
            }
        }
    }

    /// Returns all `(tab_id, watched_path)` pairs affected by the given filesystem event paths.
    pub fn matching_tabs(&self, changed_paths: &HashSet<PathBuf>) -> Vec<(u64, PathBuf)> {
        let normalized_changed: HashSet<PathBuf> = changed_paths
            .iter()
            .map(|path| normalize_watch_path(path))
            .collect();

        self.tab_paths
            .iter()
            .filter_map(|(&tab_id, watched_path)| {
                if normalized_changed.contains(watched_path) {
                    Some((tab_id, watched_path.clone()))
                } else {
                    None
                }
            })
            .collect()
    }
}

fn create_recommended_watcher(sender: Sender<Vec<PathBuf>>) -> notify::Result<RecommendedWatcher> {
    notify::recommended_watcher(
        move |event_result: notify::Result<Event>| match event_result {
            Ok(event) => {
                if is_relevant_event(&event.kind)
                    && !event.paths.is_empty()
                    && let Err(error) = sender.try_send(event.paths)
                    && !error.is_closed()
                {
                    eprintln!("richmark: failed to forward file watch event: {error}");
                }
            }
            Err(error) => {
                eprintln!("richmark: file watcher error: {error}");
            }
        },
    )
}

fn is_relevant_event(kind: &EventKind) -> bool {
    matches!(
        kind,
        EventKind::Modify(_) | EventKind::Create(_) | EventKind::Any | EventKind::Other
    )
}

fn normalize_watch_path(path: &Path) -> PathBuf {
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

#[cfg(test)]
mod tests {
    use super::FileWatcher;
    use std::collections::HashSet;
    use std::path::PathBuf;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("richmark-{name}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    fn wait_for_matching_tab(
        watcher: &FileWatcher,
        receiver: &async_channel::Receiver<Vec<PathBuf>>,
        expected_tab_id: u64,
        timeout: Duration,
    ) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            match receiver.try_recv() {
                Ok(paths) => {
                    let changed: HashSet<PathBuf> = paths.into_iter().collect();
                    if watcher
                        .matching_tabs(&changed)
                        .iter()
                        .any(|(tab_id, _)| *tab_id == expected_tab_id)
                    {
                        return true;
                    }
                }
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        false
    }

    #[test]
    fn watcher_detects_in_place_write_and_atomic_rename() {
        let dir = unique_temp_dir("watcher");
        let file_path = dir.join("note.md");
        std::fs::write(&file_path, "# Initial\n").expect("write initial file");

        let (mut watcher, receiver) = FileWatcher::new().expect("create file watcher");
        watcher.watch_tab(42, &file_path).expect("watch file");

        // In-place modification.
        std::fs::write(&file_path, "# Updated\n").expect("write updated file");
        assert!(
            wait_for_matching_tab(&watcher, &receiver, 42, Duration::from_secs(3)),
            "expected in-place write event for watched tab"
        );

        // Drain any remaining events from the first write.
        while receiver.try_recv().is_ok() {}

        // Atomic save via temp file + rename.
        let temp_path = dir.join("note.md.tmp");
        std::fs::write(&temp_path, "# Atomic\n").expect("write temp file");
        std::fs::rename(&temp_path, &file_path).expect("rename temp over target");
        assert!(
            wait_for_matching_tab(&watcher, &receiver, 42, Duration::from_secs(3)),
            "expected atomic rename event for watched tab"
        );

        watcher.unwatch_tab(42);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
