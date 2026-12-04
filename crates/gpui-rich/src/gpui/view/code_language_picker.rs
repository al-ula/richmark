//! Built-in searchable code block language picker overlay and host override contract.

mod picker_view;

use self::picker_view::CodeBlockLanguagePickerView;
use super::*;
use crate::gpui::completion::fuzzy_match_label;
use crate::gpui::overlay::{
    CODE_BLOCK_LANGUAGE_PICKER_OVERLAY_ID, OverlayAnchor, OverlayDismissPolicy, OverlayId,
    OverlayOffscreenBehavior, OverlayPlacement, OverlaySpec, OverlayZLayer,
};
use crate::model::extensions::syntax::{SupportedSyntaxLanguagesQuery, SyntaxLanguageInfo};
use gpui_kit::{AnyElement, App, AppContext as _, Context, Entity, IntoElement, Window};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

const MAX_VISIBLE_ROWS: usize = 8;

const COMMON_LANGUAGES: &[(&str, &str, &[&str])] = &[
    ("rust", "Rust", &["rs"]),
    ("typescript", "TypeScript", &["ts", "tsx"]),
    ("javascript", "JavaScript", &["js", "jsx", "mjs", "cjs"]),
    ("python", "Python", &["py", "pyi"]),
    ("json", "JSON", &["jsonc"]),
    ("toml", "TOML", &[]),
    ("yaml", "YAML", &["yml"]),
    ("bash", "Bash / Shell", &["sh", "shell", "zsh"]),
    ("sql", "SQL", &[]),
    ("html", "HTML", &["htm"]),
    ("css", "CSS", &["scss"]),
    ("markdown", "Markdown", &["md", "mdx"]),
    ("go", "Go", &["golang"]),
    ("c", "C", &["h"]),
    ("cpp", "C++", &["c++", "cc", "cxx", "hpp"]),
    ("java", "Java", &[]),
];

/// Snapshot passed to a custom [`CodeBlockLanguagePickerRenderer`] overriding the default
/// code block language picker overlay UI.
pub struct CodeBlockLanguagePickerSnapshot<'render> {
    pub block_id: BlockId,
    pub current_language: Option<&'render str>,
    pub languages: &'render [SyntaxLanguageInfo],
    pub view: Entity<RichDocumentView>,
    pub theme: &'render RichTheme,
    pub zoom: f32,
}

impl CodeBlockLanguagePickerSnapshot<'_> {
    /// Applies `language` to the target code block and dismisses the picker overlay.
    pub fn select_language(&self, language: Option<String>, cx: &mut App) {
        let block_id = self.block_id;
        self.view.update(cx, |this, cx| {
            this.dispatch_command(
                RichCommand::SetCodeBlockLanguageFor { block_id, language },
                cx,
            );
            this.dismiss_code_block_language_picker(cx);
        });
    }

    /// Dismisses the active language picker overlay without modifying the document.
    pub fn dismiss(&self, cx: &mut App) {
        self.view.update(cx, |this, cx| {
            this.dismiss_code_block_language_picker(cx);
        });
    }
}

/// Optional host callback overriding the default code block language picker overlay UI.
pub type CodeBlockLanguagePickerRenderer =
    Rc<dyn Fn(&CodeBlockLanguagePickerSnapshot<'_>, &mut Window, &mut App) -> AnyElement>;

#[derive(Clone, Debug, PartialEq, Eq)]
struct PickerOption {
    value: Option<String>,
    label: String,
    badge: String,
    is_custom: bool,
}

pub(crate) fn merge_language_catalog(extra: Vec<SyntaxLanguageInfo>) -> Vec<SyntaxLanguageInfo> {
    let mut seen = HashSet::new();
    let mut catalog = Vec::with_capacity(COMMON_LANGUAGES.len() + extra.len());
    for &(id, name, aliases) in COMMON_LANGUAGES {
        seen.insert(id.to_owned());
        catalog.push(SyntaxLanguageInfo {
            id: id.to_owned(),
            name: name.to_owned(),
            aliases: aliases.iter().map(|alias| (*alias).to_owned()).collect(),
        });
    }
    let mut remaining: Vec<SyntaxLanguageInfo> = extra
        .into_iter()
        .filter(|entry| seen.insert(entry.id.to_ascii_lowercase()))
        .collect();
    remaining.sort_by(|left, right| {
        left.name
            .to_ascii_lowercase()
            .cmp(&right.name.to_ascii_lowercase())
    });
    catalog.extend(remaining);
    catalog
}

fn filter_language_options(languages: &[SyntaxLanguageInfo], query: &str) -> Vec<PickerOption> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        let mut options = Vec::with_capacity(languages.len() + 1);
        options.push(PickerOption {
            value: None,
            label: "Plain text".to_owned(),
            badge: String::new(),
            is_custom: false,
        });
        for language in languages {
            options.push(PickerOption {
                value: Some(language.id.clone()),
                label: language.name.clone(),
                badge: language.id.clone(),
                is_custom: false,
            });
        }
        return options;
    }

    let lowered_query = trimmed.to_ascii_lowercase();
    let mut scored: Vec<(i32, usize, PickerOption)> = Vec::new();
    let mut exact_seen = matches!(lowered_query.as_str(), "plain" | "plaintext" | "plain text");

    let plain_score = ["plain text", "plaintext", "plain", "text", "none"]
        .into_iter()
        .filter_map(|candidate| fuzzy_match_label(trimmed, candidate).map(|(score, _)| score))
        .max();
    if let Some(score) = plain_score {
        scored.push((
            score,
            0,
            PickerOption {
                value: None,
                label: "Plain text".to_owned(),
                badge: String::new(),
                is_custom: false,
            },
        ));
    }

    for (order, language) in languages.iter().enumerate() {
        if language.id.eq_ignore_ascii_case(trimmed) {
            exact_seen = true;
        }
        let id_score = fuzzy_match_label(trimmed, &language.id).map(|(score, _)| score + 8);
        let name_score = fuzzy_match_label(trimmed, &language.name).map(|(score, _)| score + 4);
        let alias_score = language
            .aliases
            .iter()
            .filter_map(|alias| fuzzy_match_label(trimmed, alias).map(|(score, _)| score))
            .max();
        let best_score = [id_score, name_score, alias_score]
            .into_iter()
            .flatten()
            .max();
        if let Some(score) = best_score {
            scored.push((
                score,
                order + 1,
                PickerOption {
                    value: Some(language.id.clone()),
                    label: language.name.clone(),
                    badge: language.id.clone(),
                    is_custom: false,
                },
            ));
        }
    }

    scored.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
    let mut options: Vec<PickerOption> = scored.into_iter().map(|(_, _, option)| option).collect();

    if !exact_seen {
        options.push(PickerOption {
            value: Some(trimmed.to_owned()),
            label: format!("Use \"{trimmed}\""),
            badge: "custom".to_owned(),
            is_custom: true,
        });
    }

    options
}

impl RichDocumentView {
    /// Opens or toggles the anchored code block language picker for `block_id`.
    pub(super) fn toggle_code_block_language_picker(
        &mut self,
        block_id: BlockId,
        cx: &mut Context<Self>,
    ) {
        let overlay_id = OverlayId::new(CODE_BLOCK_LANGUAGE_PICKER_OVERLAY_ID);
        if self.active_code_language_picker_block == Some(block_id)
            && self.overlays.contains(&overlay_id)
        {
            self.dismiss_code_block_language_picker(cx);
            return;
        }
        let supported = self
            .query(ExtensionRequest(&SupportedSyntaxLanguagesQuery))
            .unwrap_or_default();
        let languages = Rc::new(merge_language_catalog(supported));
        let picker_entity: Rc<RefCell<Option<Entity<CodeBlockLanguagePickerView>>>> =
            Rc::new(RefCell::new(None));
        let parent_weak = cx.entity().downgrade();

        let spec = OverlaySpec::new(
            overlay_id,
            OverlayAnchor::CodeBlockLanguage { block_id },
            move |context, window, cx| {
                let (current_language, custom_renderer) = {
                    let view = context.view.read(cx);
                    let language = view
                        .document
                        .find_block(block_id)
                        .and_then(|block| block.kind.code_block_data())
                        .and_then(|data| data.language.clone());
                    (language, view.code_block_language_picker_renderer.clone())
                };
                if let Some(renderer) = custom_renderer {
                    let snapshot = CodeBlockLanguagePickerSnapshot {
                        block_id,
                        current_language: current_language.as_deref(),
                        languages: languages.as_slice(),
                        view: context.view.clone(),
                        theme: context.theme,
                        zoom: context.zoom,
                    };
                    return renderer(&snapshot, window, cx);
                }

                let mut slot = picker_entity.borrow_mut();
                let entity = match slot.as_ref() {
                    Some(existing) => {
                        existing.update(cx, |picker, _| {
                            picker.sync(current_language.as_deref(), context.theme, context.zoom);
                        });
                        existing.clone()
                    }
                    None => {
                        let created = cx.new(|cx| {
                            CodeBlockLanguagePickerView::new(
                                block_id,
                                current_language.clone(),
                                (*languages).clone(),
                                context.theme,
                                context.zoom,
                                parent_weak.clone(),
                                window,
                                cx,
                            )
                        });
                        *slot = Some(created.clone());
                        created
                    }
                };
                entity.into_any_element()
            },
        )
        .with_z_layer(OverlayZLayer::Menu)
        .with_placement(
            OverlayPlacement::below_start()
                .with_gap_px(4.0)
                .with_offscreen(OverlayOffscreenBehavior::Dismiss),
        )
        // Focusing the picker's search input blurs `RichDocumentView`, so blur dismissal is
        // handled by the picker's own focus subscription instead of the document's `on_blur`.
        .with_dismiss_policy(OverlayDismissPolicy {
            on_outside_click: true,
            on_blur: false,
            on_scroll: false,
            on_selection_change: true,
            on_document_edit: true,
            hover_bridge: false,
        });

        self.active_code_language_picker_block = Some(block_id);
        self.set_overlay(spec, cx);
    }

    /// Dismisses the active code block language picker overlay, if open.
    pub fn dismiss_code_block_language_picker(&mut self, cx: &mut Context<Self>) {
        self.active_code_language_picker_block = None;
        self.remove_overlay(&OverlayId::new(CODE_BLOCK_LANGUAGE_PICKER_OVERLAY_ID), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_language_options_matches_aliases_and_offers_custom_fallback() {
        let catalog = merge_language_catalog(vec![SyntaxLanguageInfo {
            id: "zig".to_owned(),
            name: "Zig".to_owned(),
            aliases: vec!["zig".to_owned()],
        }]);

        let empty = filter_language_options(&catalog, "");
        assert_eq!(empty.first().and_then(|o| o.value.as_deref()), None);
        assert_eq!(empty.get(1).and_then(|o| o.value.as_deref()), Some("rust"));

        let by_alias = filter_language_options(&catalog, "py");
        assert_eq!(
            by_alias.first().and_then(|o| o.value.as_deref()),
            Some("python")
        );

        let custom = filter_language_options(&catalog, "mycustomlang");
        assert_eq!(custom.len(), 1);
        assert!(custom[0].is_custom);
        assert_eq!(custom[0].value.as_deref(), Some("mycustomlang"));
    }
}
