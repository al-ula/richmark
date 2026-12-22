//! Caret completion provider for `![[` wikilink image embeds with side image preview cards
//! and `|` width/alt modifier completion.

use super::current_doc_location;
use crate::book::{BookImageEntry, BookIndexHandle};
use crate::markdown::codec::encode_wikilink_image_asset_id;
#[cfg(not(target_family = "wasm"))]
use crate::markdown::codec::is_wikilink_image_extension;
use crate::pickers::media::{OpenImagePicker, fallback_image_alt};
use crate::storage::DocumentLocation;
#[cfg(not(target_family = "wasm"))]
use crate::storage::VfsPath;
use gpui_kit::{App, WeakEntity};
use gpui_rich::gpui::{
    completion::{
        CompletionAccept, CompletionBlockScope, CompletionDetail, CompletionItem,
        CompletionProvider, CompletionQueryContext, CompletionQueryResult, CompletionTrigger,
        PrefixBoundary, fuzzy_match_label, inline_preview_suffix,
    },
    view::RichDocumentView,
};
use gpui_rich::model::{command::RichCommand, inline::ImageAssetId};
use std::cell::RefCell;
#[cfg(not(target_family = "wasm"))]
use std::path::Path;
use std::rc::Rc;

const MAX_COMPLETION_ITEMS: usize = 24;

const WIDTH_PRESETS: &[(&str, &str)] =
    &[("320", "Small"), ("480", "Medium"), ("640", "Full width")];

pub(super) struct WikilinkImageCompletionProvider {
    triggers: [CompletionTrigger; 1],
    document_location: Rc<RefCell<Option<DocumentLocation>>>,
    book_index: BookIndexHandle,
}

impl WikilinkImageCompletionProvider {
    pub(super) fn new(
        document_location: Rc<RefCell<Option<DocumentLocation>>>,
        book_index: BookIndexHandle,
    ) -> Self {
        Self {
            triggers: [CompletionTrigger::prefix_with_spaces("![[")
                .with_boundary(PrefixBoundary::Any)
                .with_closed_by("]]")],
            document_location,
            book_index,
        }
    }

    fn collect_candidates(&self) -> (Vec<BookImageEntry>, Option<String>) {
        let active_location = current_doc_location(&self.document_location);
        if let Some(index) = self.book_index.get() {
            let active_dir = active_location
                .as_ref()
                .and_then(|loc| index.relative_path_for(loc))
                .and_then(|path| path.parent())
                .map(|dir| dir.as_str().to_owned());
            return (index.images().to_vec(), active_dir);
        }

        #[cfg(not(target_family = "wasm"))]
        {
            let native_path = active_location.and_then(|loc| loc.native_path());
            let candidates = scan_sibling_images(native_path.as_deref());
            (candidates, Some(String::new()))
        }
        #[cfg(target_family = "wasm")]
        {
            (Vec::new(), None)
        }
    }

    fn query_pipe_modifiers(
        &self,
        target_part: &str,
        modifier_query: &str,
        closing: &str,
    ) -> Vec<CompletionItem> {
        let target = target_part.trim();
        if target.is_empty() {
            return Vec::new();
        }
        let active_location = current_doc_location(&self.document_location);
        let resolved = self.book_index.get().and_then(|index| {
            let active_vfs = active_location
                .as_ref()
                .and_then(|loc| index.relative_path_for(loc));
            index
                .resolve_wikilink_image(target, active_vfs.as_ref())
                .cloned()
        });

        let detail = build_image_detail(
            resolved
                .as_ref()
                .map_or(file_name_from_target(target), |entry| {
                    entry.file_name.as_str()
                }),
            resolved
                .as_ref()
                .map_or(target, |entry| entry.relative_path.as_str()),
            resolved
                .as_ref()
                .map_or(target, |entry| entry.relative_path.as_str()),
        );

        let query = modifier_query.trim();
        let mut items = Vec::new();
        let mut exact_seen = false;

        for (index, &(width, hint)) in WIDTH_PRESETS.iter().enumerate() {
            if width.eq_ignore_ascii_case(query) {
                exact_seen = true;
            }
            let matched = fuzzy_match_label(query, width).or_else(|| {
                fuzzy_match_label(query, hint).map(|(score, _)| (score - 8, Vec::new()))
            });
            if let Some((score, indices)) = matched {
                let insert = format!("![[{target}|{width}{closing}");
                let mut item = CompletionItem::new(
                    format!("wiki-img-mod:w:{index}"),
                    width,
                    CompletionAccept::replace_text(insert),
                )
                .with_command_hint(hint)
                .with_badge("px")
                .with_match(400 + score - (index as i32 * 4), indices);
                if let Some(detail) = &detail {
                    item = item.with_detail(detail.clone());
                }
                if let Some(suffix) = inline_preview_suffix(query, width) {
                    item = item.with_inline_preview(format!("{suffix}{closing}"));
                }
                items.push(item);
            }
        }

        let suggested_alt = fallback_image_alt(target);
        if suggested_alt.eq_ignore_ascii_case(query) {
            exact_seen = true;
        }
        let alt_match = fuzzy_match_label(query, &suggested_alt).or_else(|| {
            fuzzy_match_label(query, "alt text").map(|(score, _)| (score - 8, Vec::new()))
        });
        if let Some((score, indices)) = alt_match {
            let insert = format!("![[{target}|{suggested_alt}{closing}");
            let mut item = CompletionItem::new(
                "wiki-img-mod:alt",
                suggested_alt.clone(),
                CompletionAccept::replace_text(insert),
            )
            .with_command_hint("Alt text")
            .with_badge("alt")
            .with_match(360 + score, indices);
            if let Some(detail) = &detail {
                item = item.with_detail(detail.clone());
            }
            if let Some(suffix) = inline_preview_suffix(query, &suggested_alt) {
                item = item.with_inline_preview(format!("{suffix}{closing}"));
            }
            items.push(item);
        }

        if !query.is_empty() && !exact_seen {
            let is_numeric_size = is_dimension_token(query);
            let insert = format!("![[{target}|{query}{closing}");
            let mut item = CompletionItem::new(
                format!("wiki-img-mod:custom:{query}"),
                query,
                CompletionAccept::replace_text(insert),
            )
            .with_command_hint(if is_numeric_size { "Width" } else { "Alt text" })
            .with_badge(if is_numeric_size { "px" } else { "alt" })
            .with_match(340, Vec::new());
            if let Some(detail) = &detail {
                item = item.with_detail(detail.clone());
            }
            items.push(item);
        }

        items
    }
}

impl CompletionProvider for WikilinkImageCompletionProvider {
    fn id(&self) -> &'static str {
        "richmark.wikilink_image"
    }

    fn triggers(&self) -> &[CompletionTrigger] {
        &self.triggers
    }

    fn block_scope(&self) -> CompletionBlockScope {
        CompletionBlockScope::ProseOnly
    }

    fn header_title(&self) -> Option<&str> {
        Some("Image")
    }

    fn header_title_for(&self, context: &CompletionQueryContext<'_>) -> Option<String> {
        if let Some((target_part, _)) = context.query().split_once('|') {
            let target = target_part.trim();
            if !target.is_empty() {
                return Some(format!("![[{target}|"));
            }
        }
        Some("Image".to_owned())
    }

    fn query(
        &self,
        context: &CompletionQueryContext<'_>,
        _view: WeakEntity<RichDocumentView>,
        _cx: &mut App,
    ) -> CompletionQueryResult {
        let query = context.query();
        if query.contains(['[', ']']) {
            return CompletionQueryResult::Ready(Vec::new());
        }

        let after_caret = context
            .block_kind()
            .inline_content()
            .and_then(|inline| inline.text.get(context.caret_offset()..))
            .unwrap_or("");
        let closing = if after_caret.starts_with("]]") {
            ""
        } else {
            "]]"
        };

        if let Some((target_part, modifier_query)) = query.split_once('|') {
            return CompletionQueryResult::Ready(self.query_pipe_modifiers(
                target_part,
                modifier_query,
                closing,
            ));
        }

        let (candidates, active_dir) = self.collect_candidates();
        let trimmed = query.trim();
        let is_unfiltered = trimmed.is_empty();

        struct RankedImage {
            entry: BookImageEntry,
            is_nearby: bool,
            score: i32,
            match_indices: Vec<usize>,
        }

        let mut ranked = Vec::new();
        for entry in candidates {
            let is_nearby = is_entry_nearby(&entry, active_dir.as_deref());
            if is_unfiltered {
                ranked.push(RankedImage {
                    entry,
                    is_nearby,
                    score: if is_nearby { 100 } else { 0 },
                    match_indices: Vec::new(),
                });
                continue;
            }

            let name_match = fuzzy_match_label(trimmed, &entry.file_name);
            let path_match = fuzzy_match_label(trimmed, &entry.relative_path);
            let best = match (name_match, path_match) {
                (Some((n_score, n_indices)), Some((p_score, _))) => {
                    if n_score + 16 >= p_score {
                        Some((n_score + 16, n_indices))
                    } else {
                        Some((p_score, Vec::new()))
                    }
                }
                (Some((n_score, n_indices)), None) => Some((n_score + 16, n_indices)),
                (None, Some((p_score, _))) => Some((p_score, Vec::new())),
                (None, None) => None,
            };

            if let Some((score, indices)) = best {
                ranked.push(RankedImage {
                    entry,
                    is_nearby,
                    score: score + if is_nearby { 6 } else { 0 },
                    match_indices: indices,
                });
            }
        }

        if is_unfiltered {
            ranked.sort_by(|left, right| {
                right
                    .is_nearby
                    .cmp(&left.is_nearby)
                    .then_with(|| left.entry.relative_path.cmp(&right.entry.relative_path))
            });
        } else {
            ranked.sort_by(|left, right| {
                right
                    .score
                    .cmp(&left.score)
                    .then_with(|| left.entry.file_name.len().cmp(&right.entry.file_name.len()))
                    .then_with(|| left.entry.relative_path.cmp(&right.entry.relative_path))
            });
        }
        ranked.truncate(MAX_COMPLETION_ITEMS);

        if ranked.is_empty() {
            let browse = CompletionItem::new(
                "wiki-img:browse",
                "Browse…",
                CompletionAccept::command(RichCommand::extension(OpenImagePicker)),
            )
            .with_command_hint("Image picker")
            .with_badge("File")
            .with_match(i32::MIN + 1, Vec::new());
            return CompletionQueryResult::Ready(vec![browse]);
        }

        let mut items = Vec::with_capacity(ranked.len());
        for (index, item_data) in ranked.into_iter().enumerate() {
            let entry = item_data.entry;
            let insert = format!("![[{}{closing}", entry.relative_path);
            let tab_input = format!("![[{}|", entry.relative_path);
            let score = if is_unfiltered {
                let base = if item_data.is_nearby { 2000 } else { 1000 };
                base - (index as i32)
            } else {
                item_data.score
            };

            let mut item = CompletionItem::new(
                format!("wiki-img:{}", entry.relative_path),
                entry.file_name.clone(),
                CompletionAccept::replace_text(insert),
            )
            .with_tab_accept(CompletionAccept::complete_input(tab_input))
            .with_match(score, item_data.match_indices);

            if !entry.folder.is_empty() {
                item = item.with_command_hint(entry.folder.clone());
            }
            if !entry.format_badge.is_empty() {
                item = item.with_badge(entry.format_badge.clone());
            }
            if is_unfiltered {
                item = item.with_category(if item_data.is_nearby {
                    "Nearby"
                } else {
                    "Book"
                });
            }
            if let Some(suffix) = inline_preview_suffix(trimmed, &entry.file_name) {
                item = item.with_inline_preview(format!("{suffix}{closing}"));
            }
            if let Some(detail) =
                build_image_detail(&entry.file_name, &entry.relative_path, &entry.relative_path)
            {
                item = item.with_detail(detail);
            }

            items.push(item);
        }

        CompletionQueryResult::Ready(items)
    }
}

fn build_image_detail(title: &str, description: &str, target: &str) -> Option<CompletionDetail> {
    let encoded = encode_wikilink_image_asset_id(target);
    let asset_id = ImageAssetId::new(&encoded).ok()?;
    Some(CompletionDetail::new(title, description).with_image(asset_id))
}

fn is_entry_nearby(entry: &BookImageEntry, active_dir: Option<&str>) -> bool {
    let Some(dir) = active_dir else {
        return false;
    };
    if dir.is_empty() {
        entry.folder.is_empty()
    } else {
        let prefix = format!("{dir}/");
        entry.folder == prefix || entry.folder.starts_with(&prefix)
    }
}

fn file_name_from_target(target: &str) -> &str {
    target.rsplit('/').next().unwrap_or(target)
}

fn is_dimension_token(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    if let Some((w, h)) = trimmed
        .split_once('x')
        .or_else(|| trimmed.split_once('X'))
        .or_else(|| trimmed.split_once('×'))
    {
        return w.trim().parse::<u32>().is_ok() && h.trim().parse::<u32>().is_ok();
    }
    trimmed.parse::<u32>().is_ok()
}

#[cfg(not(target_family = "wasm"))]
fn scan_sibling_images(active_document_path: Option<&Path>) -> Vec<BookImageEntry> {
    let Some(parent) = active_document_path.and_then(Path::parent) else {
        return Vec::new();
    };
    let Ok(read_dir) = std::fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut images = Vec::new();
    for entry in read_dir.flatten() {
        let path = entry.path();
        let is_file = entry
            .file_type()
            .map(|kind| kind.is_file())
            .unwrap_or(false);
        if !is_file {
            continue;
        }
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if file_name.starts_with('.') || !is_wikilink_image_extension(&file_name) {
            continue;
        }
        let file_stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| file_name.clone());
        let format_badge = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.to_ascii_uppercase())
            .unwrap_or_default();
        let Ok(vfs_path) = VfsPath::parse(&file_name) else {
            continue;
        };
        images.push(BookImageEntry {
            path: vfs_path,
            relative_path: file_name.clone(),
            folder: String::new(),
            file_name,
            file_stem,
            format_badge,
        });
    }
    images.sort_by(|left, right| left.file_name.cmp(&right.file_name));
    images
}
