//! Incoming wikilink rewrites triggered when renaming or moving a file or folder in the
//! active directory.

use crate::RichmarkApp;
use crate::book::{BookIndex, compute_rename_mappings, plan_wikilink_rewrites_in_source};
use crate::document_tab::decode_text_bytes;
use crate::storage::{VfsPath, WriteCondition};
use gpui_kit::{App, Context};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

impl RichmarkApp {
    /// Rewrites incoming wikilinks across open tabs and closed workspace files after renaming or
    /// moving `old_path` to `new_path`, then rebuilds the book index and notifies the user.
    pub(crate) fn rewrite_wikilinks_after_rename(
        &mut self,
        pre_rename_index: Option<Arc<BookIndex>>,
        old_path: VfsPath,
        new_path: VfsPath,
        context: &mut Context<Self>,
    ) {
        let Some(index) = pre_rename_index else {
            self.refresh_book_index(context);
            return;
        };
        let Some(directory) = self.open_directory.as_ref() else {
            self.refresh_book_index(context);
            return;
        };
        let backend = Arc::clone(directory.backend());
        let storage = index.storage().clone();

        let mappings = compute_rename_mappings(&index, &old_path, &new_path);
        if mappings.is_empty() {
            self.refresh_book_index(context);
            return;
        }

        let mut open_paths: HashSet<VfsPath> = HashSet::new();
        let mut updated_links = 0usize;
        let mut updated_files = 0usize;

        let post_to_pre: HashMap<VfsPath, VfsPath> = mappings
            .iter()
            .map(|mapping| (mapping.new_path.clone(), mapping.old_path.clone()))
            .collect();

        let mut clean_tab_writes: Vec<(u64, VfsPath, String)> = Vec::new();

        for tab in &mut self.tabs {
            let Some(current_vfs) = tab.location().and_then(|loc| index.relative_path_for(loc))
            else {
                continue;
            };
            open_paths.insert(current_vfs.clone());
            let pre_path = post_to_pre
                .get(&current_vfs)
                .cloned()
                .unwrap_or_else(|| current_vfs.clone());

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
                    clean_tab_writes.push((tab.id(), current_vfs, updated_source));
                }
            }
        }

        let mut candidate_pre_paths: HashSet<VfsPath> = HashSet::new();
        for mapping in &mappings {
            candidate_pre_paths.insert(mapping.old_path.clone());
            for backlink in index.backlinks(&mapping.old_path) {
                candidate_pre_paths.insert(backlink.source_path.clone());
            }
        }

        let mut closed_candidates: Vec<(VfsPath, VfsPath)> = Vec::new();
        for pre_path in candidate_pre_paths {
            let current_path = pre_path
                .remap_prefix(&old_path, &new_path)
                .unwrap_or_else(|| pre_path.clone());
            if !open_paths.contains(&current_path) {
                closed_candidates.push((pre_path, current_path));
            }
        }

        if clean_tab_writes.is_empty() && closed_candidates.is_empty() {
            if updated_links > 0 {
                notify_rename_rewrites(self, updated_links, updated_files, context);
            }
            self.refresh_book_index(context);
            return;
        }

        context
            .spawn(async move |weak_app, async_app| {
                let mut saved_tab_results = Vec::new();
                for (tab_id, vfs_path, updated_source) in clean_tab_writes {
                    if let Ok(written) = backend
                        .write_file(
                            &vfs_path,
                            updated_source.as_bytes().to_vec(),
                            WriteCondition::Unconditional,
                        )
                        .await
                    {
                        saved_tab_results.push((
                            tab_id,
                            vfs_path,
                            updated_source,
                            written.revision,
                        ));
                    }
                }

                let mut bg_links = 0usize;
                let mut bg_files = 0usize;
                for (pre_path, current_path) in closed_candidates {
                    let Ok(loaded) = backend.read_file(&current_path).await else {
                        continue;
                    };
                    let Some(source) = decode_text_bytes(loaded.bytes) else {
                        continue;
                    };
                    let Some((_, updated_source, count)) =
                        plan_wikilink_rewrites_in_source(&source, &pre_path, &index, &mappings)
                    else {
                        continue;
                    };
                    if backend
                        .write_file(
                            &current_path,
                            updated_source.into_bytes(),
                            WriteCondition::Unconditional,
                        )
                        .await
                        .is_ok()
                    {
                        bg_links += count;
                        bg_files += 1;
                    }
                }

                let _ = weak_app.update(async_app, |app, context| {
                    for (tab_id, vfs_path, updated_source, revision) in saved_tab_results {
                        if let Some(tab) = app.tabs.iter_mut().find(|tab| tab.id() == tab_id) {
                            tab.record_saved_location(
                                crate::storage::DocumentLocation::entry(storage.clone(), vfs_path),
                                updated_source,
                                revision,
                                context,
                            );
                        }
                    }
                    let total_links = updated_links + bg_links;
                    let total_files = updated_files + bg_files;
                    if total_links > 0 {
                        notify_rename_rewrites(app, total_links, total_files, context);
                    }
                    app.refresh_book_index(context);
                });
            })
            .detach();
    }
}

fn notify_rename_rewrites(app: &RichmarkApp, links: usize, files: usize, context: &mut App) {
    let link_word = if links == 1 { "link" } else { "links" };
    let file_word = if files == 1 { "file" } else { "files" };
    app.report_info(
        format!("Updated {links} {link_word} across {files} {file_word}."),
        context,
    );
}
