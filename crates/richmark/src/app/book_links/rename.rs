//! Incoming wikilink rewrites triggered when renaming a file or folder in the Files sidebar.

use crate::RichmarkApp;
use crate::book::{BookIndex, compute_rename_mappings, plan_wikilink_rewrites_in_source};
use crate::directory_tree::normalize_path;
use gpui_kit::{App, Context};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

impl RichmarkApp {
    /// Rewrites incoming wikilinks across open tabs and disk files after renaming `old_path` to
    /// `new_path`, then rebuilds the book index and notifies the user if any links were updated.
    pub(crate) fn rewrite_wikilinks_after_rename(
        &mut self,
        pre_rename_index: Option<Arc<BookIndex>>,
        old_path: PathBuf,
        new_path: PathBuf,
        context: &mut Context<Self>,
    ) {
        let Some(index) = pre_rename_index else {
            self.refresh_book_index(context);
            return;
        };

        let mappings = compute_rename_mappings(&index, &old_path, &new_path);
        if mappings.is_empty() {
            self.refresh_book_index(context);
            return;
        }

        let mut open_paths: HashSet<PathBuf> = HashSet::new();
        let mut updated_links = 0usize;
        let mut updated_files = 0usize;

        // 1. Update open tabs (dirty tabs in-memory, clean tabs on disk + in-memory).
        let post_to_pre: HashMap<PathBuf, PathBuf> = mappings
            .iter()
            .map(|mapping| (mapping.new_path.clone(), mapping.old_path.clone()))
            .collect();

        for tab in &mut self.tabs {
            let Some(current_path) = tab.path().map(normalize_path) else {
                continue;
            };
            if !current_path.starts_with(index.root()) {
                continue;
            }
            open_paths.insert(current_path.clone());
            let pre_path = post_to_pre
                .get(&current_path)
                .cloned()
                .unwrap_or_else(|| current_path.clone());

            let Some(source) = tab.source(context).map(str::to_owned) else {
                continue;
            };
            let Some((edits, updated_source, link_count)) =
                plan_wikilink_rewrites_in_source(&source, &pre_path, &index, &mappings)
            else {
                continue;
            };

            let was_dirty = tab.is_dirty(context);
            if tab.apply_source_edits(edits, context) {
                updated_links += link_count;
                updated_files += 1;
                if !was_dirty {
                    if let Err(error) =
                        super::super::files::io::write_markdown(&current_path, &updated_source)
                    {
                        eprintln!(
                            "richmark: failed to persist updated wikilinks to {}: {error}",
                            current_path.display()
                        );
                    } else {
                        tab.record_saved_path(current_path, updated_source, context);
                    }
                }
            }
        }

        // 2. Collect candidate closed files on disk referencing any renamed note (plus renamed
        //    notes themselves for self-links).
        let mut candidate_pre_paths: HashSet<PathBuf> = HashSet::new();
        for mapping in &mappings {
            candidate_pre_paths.insert(mapping.old_path.clone());
            for backlink in index.backlinks(&mapping.old_path) {
                candidate_pre_paths.insert(backlink.source_path.clone());
            }
        }

        let mut disk_candidates: Vec<(PathBuf, PathBuf)> = Vec::new();
        for pre_path in candidate_pre_paths {
            let disk_path = if pre_path == old_path {
                new_path.clone()
            } else if let Ok(suffix) = pre_path.strip_prefix(&old_path) {
                new_path.join(suffix)
            } else {
                pre_path.clone()
            };
            let normalized_disk = normalize_path(&disk_path);
            if open_paths.contains(&normalized_disk) {
                continue;
            }
            disk_candidates.push((pre_path, normalized_disk));
        }

        if disk_candidates.is_empty() {
            if updated_links > 0 {
                self.notify_wikilink_updates(updated_links, updated_files, context);
            }
            self.refresh_book_index(context);
            return;
        }

        context
            .spawn(async move |weak_app, async_app| {
                let (disk_links, disk_files) = async_app
                    .background_executor()
                    .spawn(async move {
                        let mut links = 0usize;
                        let mut files = 0usize;
                        for (pre_path, disk_path) in disk_candidates {
                            let Ok(source) = std::fs::read_to_string(&disk_path) else {
                                continue;
                            };
                            let Some((_, updated_source, count)) = plan_wikilink_rewrites_in_source(
                                &source, &pre_path, &index, &mappings,
                            ) else {
                                continue;
                            };
                            match super::super::files::io::write_markdown(
                                &disk_path,
                                &updated_source,
                            ) {
                                Ok(()) => {
                                    links += count;
                                    files += 1;
                                }
                                Err(error) => {
                                    eprintln!(
                                        "richmark: failed to update wikilinks in {}: {error}",
                                        disk_path.display()
                                    );
                                }
                            }
                        }
                        (links, files)
                    })
                    .await;

                if let Err(error) = weak_app.update(async_app, |app, context| {
                    let total_links = updated_links + disk_links;
                    let total_files = updated_files + disk_files;
                    if total_links > 0 {
                        app.notify_wikilink_updates(total_links, total_files, context);
                    }
                    app.refresh_book_index(context);
                }) {
                    eprintln!("richmark: could not finish wikilink rename updates: {error}");
                }
            })
            .detach();
    }

    fn notify_wikilink_updates(&self, links: usize, files: usize, context: &mut App) {
        let link_word = if links == 1 { "wikilink" } else { "wikilinks" };
        let file_word = if files == 1 { "file" } else { "files" };
        self.report_info(
            format!("Updated {links} {link_word} in {files} {file_word}."),
            context,
        );
    }
}
