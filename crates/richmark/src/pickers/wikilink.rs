//! Wikilink `[[` and `![[` image embed caret completion providers and custom hover popup.

mod image_completion;

use self::image_completion::WikilinkImageCompletionProvider;
use crate::book::{BookIndexHandle, WikilinkResolution};
use crate::document_tab::{extract_outline_headings, resolve_heading_anchor_offset};
use crate::markdown::codec::{
    decode_wikilink_href, format_wikilink_markdown, split_wikilink_target,
};
use crate::pickers::media::open_link_picker_for_edit;
use crate::storage::DocumentLocation;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, px,
};
use gpui_rich::gpui::{
    completion::{
        CompletionAccept, CompletionBlockScope, CompletionItem, CompletionProvider,
        CompletionQueryContext, CompletionQueryResult, CompletionTrigger, PrefixBoundary,
        fuzzy_match_label,
    },
    extension::{ExtensionPlugin, ExtensionRegistrationError},
    theme::RichTheme,
    view::{HoverPopupContext, HoverPopupTarget, LinkEditRequest, RichDocumentView},
};
use gpui_rich::model::command::RichCommand;
use std::cell::RefCell;
use std::rc::Rc;

const MAX_COMPLETION_ITEMS: usize = 24;
const HOVER_POPUP_MAX_WIDTH_PX: f32 = 380.0;

/// [`ExtensionPlugin`] registering Richmark's `[[` wikilink autocomplete and custom hover popup.
#[derive(Clone, Debug)]
pub struct WikilinkExtension {
    document_location: Rc<RefCell<Option<DocumentLocation>>>,
    book_index: BookIndexHandle,
}

impl WikilinkExtension {
    /// Creates a [`WikilinkExtension`] bound to the active document location and shared book index.
    pub fn new(
        document_location: Rc<RefCell<Option<DocumentLocation>>>,
        book_index: BookIndexHandle,
    ) -> Self {
        Self {
            document_location,
            book_index,
        }
    }
}

impl ExtensionPlugin for WikilinkExtension {
    fn install(
        self,
        view: &mut RichDocumentView,
        view_context: &mut Context<RichDocumentView>,
    ) -> Result<(), ExtensionRegistrationError> {
        let provider = WikilinkCompletionProvider::new(
            Rc::clone(&self.document_location),
            self.book_index.clone(),
        );
        view.register_completion_provider(provider)?;

        let image_provider = WikilinkImageCompletionProvider::new(
            Rc::clone(&self.document_location),
            self.book_index.clone(),
        );
        view.register_completion_provider(image_provider)?;

        let hover_doc_location = self.document_location;
        let hover_book_index = self.book_index;
        view.set_hover_popup_renderer(
            Some(Rc::new(move |hover_context, _window, app| {
                render_wikilink_hover_popup(
                    hover_context,
                    &hover_doc_location,
                    &hover_book_index,
                    app,
                )
            })),
            view_context,
        );
        Ok(())
    }
}

struct WikilinkCompletionProvider {
    triggers: [CompletionTrigger; 1],
    document_location: Rc<RefCell<Option<DocumentLocation>>>,
    book_index: BookIndexHandle,
}

impl WikilinkCompletionProvider {
    fn new(
        document_location: Rc<RefCell<Option<DocumentLocation>>>,
        book_index: BookIndexHandle,
    ) -> Self {
        Self {
            triggers: [CompletionTrigger::prefix_with_spaces("[[")
                .with_boundary(PrefixBoundary::Any)
                .with_closed_by("]]")],
            document_location,
            book_index,
        }
    }
}

impl CompletionProvider for WikilinkCompletionProvider {
    fn id(&self) -> &'static str {
        "richmark.wikilink"
    }

    fn triggers(&self) -> &[CompletionTrigger] {
        &self.triggers
    }

    fn block_scope(&self) -> CompletionBlockScope {
        CompletionBlockScope::ProseOnly
    }

    fn header_title(&self) -> Option<&str> {
        Some("Wikilink")
    }

    fn header_title_for(&self, context: &CompletionQueryContext<'_>) -> Option<String> {
        if context.query().contains('#') {
            Some("Heading".to_owned())
        } else {
            Some("Wikilink".to_owned())
        }
    }

    fn query(
        &self,
        context: &CompletionQueryContext<'_>,
        _view: WeakEntity<RichDocumentView>,
        _cx: &mut App,
    ) -> CompletionQueryResult {
        let query = context.query();
        if query.contains(['|', '[', ']']) {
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

        // Heading completion: `[[#heading` (current document) or `[[note#heading` (book note).
        if let Some((note_query, heading_query)) = query.split_once('#') {
            let trimmed_note = note_query.trim();
            if trimmed_note.is_empty() {
                let headings = context
                    .source_text()
                    .map(extract_outline_headings)
                    .unwrap_or_default();
                let mut items = Vec::new();
                for (idx, heading) in headings.into_iter().enumerate() {
                    let title = heading.text.to_string();
                    if let Some((score, indices)) = fuzzy_match_label(heading_query.trim(), &title)
                    {
                        let insert = format!("[[#{title}{closing}");
                        items.push(
                            CompletionItem::new(
                                format!("doc-heading-{idx}"),
                                title,
                                CompletionAccept::replace_text(insert),
                            )
                            .with_badge(format!("H{}", heading.level))
                            .with_match(score, indices),
                        );
                    }
                }
                items.sort_by_key(|item| std::cmp::Reverse(item.score));
                items.truncate(MAX_COMPLETION_ITEMS);
                return CompletionQueryResult::Ready(items);
            }

            let Some(index) = self.book_index.get() else {
                return CompletionQueryResult::Ready(Vec::new());
            };
            let active_vfs = current_doc_location(&self.document_location)
                .as_ref()
                .and_then(|loc| index.relative_path_for(loc));
            let WikilinkResolution::ResolvedNote {
                path,
                canonical_target,
                ..
            } = index.resolve_wikilink(trimmed_note, active_vfs.as_ref())
            else {
                return CompletionQueryResult::Ready(Vec::new());
            };
            let Some(note) = index.note_by_path(&path) else {
                return CompletionQueryResult::Ready(Vec::new());
            };
            let mut items = Vec::new();
            for (idx, heading) in note.headings.iter().enumerate() {
                if let Some((score, indices)) = fuzzy_match_label(heading_query.trim(), heading) {
                    let insert = format!("[[{canonical_target}#{heading}{closing}");
                    items.push(
                        CompletionItem::new(
                            format!("note-heading-{idx}"),
                            heading.clone(),
                            CompletionAccept::replace_text(insert),
                        )
                        .with_subtitle(canonical_target.clone())
                        .with_match(score, indices),
                    );
                }
            }
            items.sort_by_key(|item| std::cmp::Reverse(item.score));
            items.truncate(MAX_COMPLETION_ITEMS);
            return CompletionQueryResult::Ready(items);
        }

        // Note completion from the open book index.
        let Some(index) = self.book_index.get() else {
            return CompletionQueryResult::Ready(Vec::new());
        };
        let trimmed = query.trim();
        let mut items = Vec::new();
        let mut has_exact_match = false;

        for note in index.notes() {
            if !trimmed.is_empty()
                && (note.canonical_target.eq_ignore_ascii_case(trimmed)
                    || note.file_stem.eq_ignore_ascii_case(trimmed))
            {
                has_exact_match = true;
            }
            let stem_match = fuzzy_match_label(trimmed, &note.file_stem);
            let path_match = fuzzy_match_label(trimmed, &note.canonical_target);
            let best = match (stem_match, path_match) {
                (Some((s_score, s_indices)), Some((p_score, _))) => {
                    if s_score + 8 >= p_score {
                        Some((s_score + 8, s_indices))
                    } else {
                        Some((p_score, Vec::new()))
                    }
                }
                (Some((s_score, s_indices)), None) => Some((s_score + 8, s_indices)),
                (None, Some((p_score, _))) => Some((p_score, Vec::new())),
                (None, None) => None,
            };

            if let Some((score, indices)) = best {
                let insert = format!("[[{}{closing}", note.canonical_target);
                let mut item = CompletionItem::new(
                    note.canonical_target.clone(),
                    note.file_stem.clone(),
                    CompletionAccept::replace_text(insert),
                )
                .with_match(score, indices);
                if note.canonical_target != note.file_stem {
                    item = item.with_subtitle(note.canonical_target.clone());
                }
                items.push(item);
            }
        }

        items.sort_by(|left, right| {
            right
                .score
                .cmp(&left.score)
                .then_with(|| left.label.len().cmp(&right.label.len()))
                .then_with(|| left.label.cmp(&right.label))
        });
        items.truncate(MAX_COMPLETION_ITEMS);

        if !trimmed.is_empty()
            && !has_exact_match
            && let Some(planned) = index.plan_create_path(
                trimmed,
                current_doc_location(&self.document_location)
                    .as_ref()
                    .and_then(|loc| index.relative_path_for(loc))
                    .as_ref(),
            )
        {
            let insert = format!("[[{}{closing}", planned.canonical_target);
            items.push(
                CompletionItem::new(
                    format!("new-note:{}", planned.canonical_target),
                    planned.canonical_target.clone(),
                    CompletionAccept::replace_text(insert),
                )
                .with_subtitle(planned.relative_path)
                .with_badge("New")
                .with_match(i32::MIN + 1, Vec::new()),
            );
        }

        CompletionQueryResult::Ready(items)
    }
}

fn render_wikilink_hover_popup(
    hover_context: &HoverPopupContext<'_>,
    document_location: &Rc<RefCell<Option<DocumentLocation>>>,
    book_index: &BookIndexHandle,
    app: &mut App,
) -> Option<AnyElement> {
    let HoverPopupTarget::Link {
        block_id,
        range,
        target,
    } = hover_context.target()
    else {
        return None;
    };
    let raw_target = decode_wikilink_href(&target.href)?.to_owned();
    let block_id = *block_id;
    let range = range.clone();
    let theme = hover_context.theme();
    let view = hover_context.view().clone();
    let editing_enabled = view.read(app).policy().editing.enabled;

    let (status_label, is_missing) =
        describe_wikilink_target(&raw_target, &view, document_location, book_index, app);

    let viewport_width = f32::from(hover_context.viewport_bounds().size.width);
    let max_width = (viewport_width - 16.0).clamp(1.0, HOVER_POPUP_MAX_WIDTH_PX);
    let pad_x = (theme.ui.spacing_sm * 0.9).max(6.0);
    let pad_y = (theme.ui.spacing_xs * 1.1).max(4.0);

    let open_href = target.href.clone();
    let open_view = view.clone();
    let copy_text = format_wikilink_markdown(&raw_target, None, false);

    let open_icon = if is_missing {
        IconName::FilePlus
    } else {
        IconName::ExternalLink
    };

    let mut actions = div()
        .flex()
        .items_center()
        .gap(px(2.0))
        .flex_shrink_0()
        .child(hover_action_button(
            "hover-wikilink-open",
            open_icon,
            false,
            theme,
            move |_window, cx| {
                let href = open_href.clone();
                open_view.update(cx, |this, cx| {
                    this.dismiss_hover_popup(cx);
                    this.dispatch_command(RichCommand::OpenLink(href), cx);
                });
            },
        ))
        .child(hover_action_button(
            "hover-wikilink-copy",
            IconName::Copy,
            false,
            theme,
            move |_window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
            },
        ));

    if editing_enabled {
        let edit_view = view.clone();
        let edit_range = range.clone();
        let edit_target = target.clone();
        let edit_doc_location = Rc::clone(document_location);
        let edit_book = book_index.clone();
        actions = actions.child(hover_action_button(
            "hover-wikilink-edit",
            IconName::Pencil,
            false,
            theme,
            move |_window, cx| {
                let range = edit_range.clone();
                let target = edit_target.clone();
                let doc_location = Rc::clone(&edit_doc_location);
                let book = edit_book.clone();
                edit_view.update(cx, |this, cx| {
                    let label = this
                        .document()
                        .find_block(block_id)
                        .and_then(|block| block.kind().inline_content())
                        .and_then(|inline| inline.text.get(range.clone()))
                        .unwrap_or("")
                        .to_owned();
                    this.dismiss_hover_popup(cx);
                    open_link_picker_for_edit(
                        this,
                        &LinkEditRequest {
                            block_id,
                            range,
                            text: label,
                            target,
                        },
                        &doc_location,
                        &book,
                        cx,
                    );
                });
            },
        ));

        let unlink_view = view;
        let unlink_range = range;
        actions = actions.child(hover_action_button(
            "hover-wikilink-unlink",
            IconName::Unlink,
            true,
            theme,
            move |_window, cx| {
                let range = unlink_range.clone();
                unlink_view.update(cx, |this, cx| {
                    this.dispatch_command(
                        RichCommand::UpdateLinkRange {
                            block_id,
                            range,
                            text: None,
                            target: None,
                        },
                        cx,
                    );
                });
            },
        ));
    }

    let label_color = if is_missing {
        theme.canvas.muted_text
    } else {
        theme.canvas.text
    };

    Some(
        div()
            .id("richmark-hover-popup-wikilink")
            .max_w(px(max_width))
            .px(px(pad_x))
            .py(px(pad_y))
            .font_family(theme.ui.font_family.clone())
            .rounded(px(theme.ui.popover_radius))
            .bg(theme.ui.popover_background)
            .border_1()
            .border_color(theme.ui.popover_border)
            .shadow(theme.ui.popover_shadow.clone())
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .min_w(px(0.0))
                    .flex_1()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(px(theme.ui.text_xs))
                    .text_color(label_color)
                    .child(status_label),
            )
            .child(actions)
            .into_any_element(),
    )
}

fn describe_wikilink_target(
    raw_target: &str,
    view: &gpui_kit::Entity<RichDocumentView>,
    document_location: &Rc<RefCell<Option<DocumentLocation>>>,
    book_index: &BookIndexHandle,
    app: &App,
) -> (String, bool) {
    let (note_part, heading_part) = split_wikilink_target(raw_target);
    if note_part.is_empty() {
        let Some(heading) = heading_part else {
            return (raw_target.to_owned(), true);
        };
        let found = view
            .read(app)
            .source_buffer()
            .and_then(|buffer| resolve_heading_anchor_offset(buffer.text(), &format!("#{heading}")))
            .is_some();
        return if found {
            (format!("#{heading}"), false)
        } else {
            (format!("Missing heading: #{heading}"), true)
        };
    }

    let Some(index) = book_index.get() else {
        return (format!("{raw_target} (no open folder)"), true);
    };
    let active_location = current_doc_location(document_location);
    let Some(active_vfs) = active_location
        .as_ref()
        .and_then(|loc| index.relative_path_for(loc))
    else {
        return (format!("{raw_target} (outside open folder)"), true);
    };
    match index.resolve_wikilink(raw_target, Some(&active_vfs)) {
        WikilinkResolution::SameDocumentHeading { heading } => (format!("#{heading}"), false),
        WikilinkResolution::ResolvedNote {
            relative_path,
            heading,
            ..
        } => {
            let label = match heading {
                Some(heading_text) => format!("{relative_path}#{heading_text}"),
                None => relative_path,
            };
            (label, false)
        }
        WikilinkResolution::MissingNote { planned, .. } => {
            let label = match planned {
                Some(plan) => format!("Missing: {}", plan.relative_path),
                None => format!("Missing: {raw_target}"),
            };
            (label, true)
        }
    }
}

fn hover_action_button(
    id: &'static str,
    icon: IconName,
    danger: bool,
    theme: &RichTheme,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let ui = &theme.ui;
    let fg = ui.control_foreground;
    let hover_bg = if danger {
        ui.danger_background
    } else {
        ui.control_hover_background
    };
    let hover_fg = if danger {
        ui.danger_foreground
    } else {
        ui.control_foreground
    };
    div()
        .id(id)
        .w(px(24.0))
        .h(px(24.0))
        .rounded(px((ui.control_radius - 1.0).max(3.0)))
        .text_color(fg)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |style| style.bg(hover_bg).text_color(hover_fg))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_event, window, cx| on_click(window, cx))
        .child(Icon::new(icon).size(px(13.0)))
        .into_any_element()
}

pub(super) fn current_doc_location(
    document_location: &Rc<RefCell<Option<DocumentLocation>>>,
) -> Option<DocumentLocation> {
    document_location.borrow().clone()
}
