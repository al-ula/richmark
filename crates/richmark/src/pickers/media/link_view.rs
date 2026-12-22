use super::autocomplete::{PathCandidate, complete_local_paths};
use super::chrome::{
    AutocompletePrefix, render_autocomplete_list, render_autocomplete_row, render_picker_shell,
};
use super::{HeadingAnchorCandidate, LINK_PICKER_OVERLAY_ID, commit_link};
use crate::book::{BookIndexHandle, WikilinkResolution};
use crate::markdown::codec::decode_wikilink_href;
use crate::storage::DocumentLocation;
use gpui_kit::assets::IconName;
use gpui_kit::base::Theme as BaseTheme;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Render,
    SharedString, Subscription, Task, Window, div,
};
use gpui_rich::gpui::{
    completion::fuzzy_match_label,
    overlay::OverlayId,
    theme::RichTheme,
    view::{LinkEditRequest, RichDocumentView},
};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

const MAX_AUTOCOMPLETE_ITEMS: usize = 6;

enum LinkCandidate {
    Heading(HeadingAnchorCandidate),
    Path(PathCandidate),
    WikilinkNote { display: String, target: String },
    WikilinkHeading { display: String, target: String },
}

pub(super) struct LinkPickerView {
    view: Entity<RichDocumentView>,
    headings: Vec<HeadingAnchorCandidate>,
    base_dir: Option<PathBuf>,
    book_index: BookIndexHandle,
    document_location: Rc<RefCell<Option<DocumentLocation>>>,
    is_wikilink: bool,
    url_input: Entity<InputState>,
    label_input: Entity<InputState>,
    selected_index: usize,
    autocomplete_dismissed: bool,
    suppress_url_change: bool,
    cached_path_candidates: Vec<PathCandidate>,
    path_generation: u64,
    _path_task: Option<Task<()>>,
    /// Remembers `(href, heading_title)` when a heading was picked from autocomplete so leaving
    /// the label field empty still uses the human-readable heading title.
    picked_heading: Option<(String, String)>,
    edit_target: Option<LinkEditRequest>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl LinkPickerView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        view: Entity<RichDocumentView>,
        headings: Vec<HeadingAnchorCandidate>,
        base_dir: Option<PathBuf>,
        book_index: BookIndexHandle,
        document_location: Rc<RefCell<Option<DocumentLocation>>>,
        edit_target: Option<LinkEditRequest>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let wikilink_target = edit_target
            .as_ref()
            .and_then(|target| decode_wikilink_href(&target.target.href))
            .map(str::to_owned);
        let is_wikilink = wikilink_target.is_some();
        let initial_url = wikilink_target
            .or_else(|| {
                edit_target
                    .as_ref()
                    .map(|target| target.target.href.clone())
            })
            .unwrap_or_default();
        let initial_label = edit_target
            .as_ref()
            .map(|target| target.text.clone())
            .filter(|label| !is_wikilink || label.trim() != initial_url.trim())
            .unwrap_or_default();
        let url_placeholder = if is_wikilink {
            "Note or #heading"
        } else {
            "URL or #heading"
        };
        let label_placeholder = if is_wikilink {
            "Alias (optional)"
        } else {
            "Link text (optional)"
        };
        let url_input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder(url_placeholder);
            if !initial_url.is_empty() {
                state.set_value(initial_url, window, cx);
            }
            state
        });
        let label_input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder(label_placeholder);
            if !initial_label.is_empty() {
                state.set_value(initial_label, window, cx);
            }
            state
        });

        let url_focus = url_input.read(cx).focus_handle(cx);
        window.focus(&url_focus, cx);

        let url_sub = cx.subscribe_in(
            &url_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    if this.suppress_url_change {
                        this.suppress_url_change = false;
                        return;
                    }
                    this.autocomplete_dismissed = false;
                    this.selected_index = 0;
                    let query = this.url_input.read(cx).value().to_string();
                    this.schedule_path_candidates(query, cx);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.handle_enter(window, cx);
                }
                _ => {}
            },
        );
        let label_sub = cx.subscribe_in(&label_input, window, |this, _, event, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.confirm(window, cx);
            }
        });

        let mut picker = Self {
            view,
            headings,
            base_dir,
            book_index,
            document_location,
            is_wikilink,
            url_input,
            label_input,
            selected_index: 0,
            autocomplete_dismissed: false,
            suppress_url_change: false,
            cached_path_candidates: Vec::new(),
            path_generation: 0,
            _path_task: None,
            picked_heading: None,
            edit_target,
            focus_handle: cx.focus_handle(),
            _subscriptions: vec![url_sub, label_sub],
        };
        let initial_query = picker.url_input.read(cx).value().to_string();
        picker.schedule_path_candidates(initial_query, cx);
        picker
    }

    fn schedule_path_candidates(&mut self, query: String, cx: &mut Context<Self>) {
        if self.is_wikilink || query.trim().starts_with('#') {
            self.cached_path_candidates.clear();
            self._path_task = None;
            return;
        }
        self.path_generation = self.path_generation.wrapping_add(1);
        let generation = self.path_generation;
        let base_dir = self.base_dir.clone();
        self._path_task = Some(cx.spawn(async move |this, cx| {
            let candidates = cx
                .background_executor()
                .spawn(async move {
                    complete_local_paths(
                        query.trim(),
                        base_dir.as_deref(),
                        false,
                        MAX_AUTOCOMPLETE_ITEMS,
                    )
                })
                .await;
            if let Some(view) = this.upgrade() {
                view.update(cx, |picker, cx| {
                    if picker.path_generation == generation {
                        picker.cached_path_candidates = candidates;
                        cx.notify();
                    }
                });
            }
        }));
    }

    fn candidates(&self, window: &Window, cx: &App) -> Vec<LinkCandidate> {
        if self.autocomplete_dismissed {
            return Vec::new();
        }
        let url_focused = self.url_input.read(cx).focus_handle(cx).is_focused(window);
        if !url_focused {
            return Vec::new();
        }
        let raw_query = self.url_input.read(cx).value();
        let trimmed = raw_query.trim();
        if self.is_wikilink {
            return self.wikilink_candidates(trimmed);
        }
        if let Some(fragment) = trimmed.strip_prefix('#') {
            let query = fragment.to_lowercase();
            return self
                .headings
                .iter()
                .filter(|heading| {
                    query.is_empty()
                        || heading.title.to_lowercase().contains(&query)
                        || heading.slug.to_lowercase().contains(&query)
                })
                .take(MAX_AUTOCOMPLETE_ITEMS)
                .cloned()
                .map(LinkCandidate::Heading)
                .collect();
        }
        self.cached_path_candidates
            .iter()
            .cloned()
            .map(LinkCandidate::Path)
            .collect()
    }

    fn wikilink_candidates(&self, trimmed: &str) -> Vec<LinkCandidate> {
        if let Some((note_query, heading_query)) = trimmed.split_once('#') {
            let note_part = note_query.trim();
            if note_part.is_empty() {
                let query = heading_query.trim().to_lowercase();
                return self
                    .headings
                    .iter()
                    .filter(|heading| {
                        query.is_empty()
                            || heading.title.to_lowercase().contains(&query)
                            || heading.slug.to_lowercase().contains(&query)
                    })
                    .take(MAX_AUTOCOMPLETE_ITEMS)
                    .map(|heading| LinkCandidate::WikilinkHeading {
                        display: heading.title.clone(),
                        target: format!("#{}", heading.title),
                    })
                    .collect();
            }
            let Some(index) = self.book_index.get() else {
                return Vec::new();
            };
            let active_vfs = self
                .document_location
                .borrow()
                .as_ref()
                .and_then(|loc| index.relative_path_for(loc));
            let WikilinkResolution::ResolvedNote {
                path,
                canonical_target,
                ..
            } = index.resolve_wikilink(note_part, active_vfs.as_ref())
            else {
                return Vec::new();
            };
            let Some(note) = index.note_by_path(&path) else {
                return Vec::new();
            };
            let query = heading_query.trim();
            let mut matched: Vec<(i32, LinkCandidate)> = note
                .headings
                .iter()
                .filter_map(|heading| {
                    let (score, _) = fuzzy_match_label(query, heading)?;
                    Some((
                        score,
                        LinkCandidate::WikilinkHeading {
                            display: heading.clone(),
                            target: format!("{canonical_target}#{heading}"),
                        },
                    ))
                })
                .collect();
            matched.sort_by_key(|entry| std::cmp::Reverse(entry.0));
            return matched
                .into_iter()
                .take(MAX_AUTOCOMPLETE_ITEMS)
                .map(|(_, candidate)| candidate)
                .collect();
        }

        let Some(index) = self.book_index.get() else {
            return Vec::new();
        };
        let mut matched: Vec<(i32, LinkCandidate)> = index
            .notes()
            .iter()
            .filter_map(|note| {
                let stem_score = fuzzy_match_label(trimmed, &note.file_stem).map(|(s, _)| s + 8);
                let path_score = fuzzy_match_label(trimmed, &note.canonical_target).map(|(s, _)| s);
                let score = stem_score.max(path_score)?;
                Some((
                    score,
                    LinkCandidate::WikilinkNote {
                        display: note.canonical_target.clone(),
                        target: note.canonical_target.clone(),
                    },
                ))
            })
            .collect();
        matched.sort_by_key(|entry| std::cmp::Reverse(entry.0));
        matched
            .into_iter()
            .take(MAX_AUTOCOMPLETE_ITEMS)
            .map(|(_, candidate)| candidate)
            .collect()
    }

    pub(super) fn move_selection(&mut self, delta: isize, window: &Window, cx: &mut Context<Self>) {
        let candidates = self.candidates(window, cx);
        if candidates.is_empty() {
            return;
        }
        let total = candidates.len() as isize;
        let current = self.selected_index.min(candidates.len() - 1) as isize;
        self.selected_index = (current + delta).rem_euclid(total) as usize;
        cx.notify();
    }

    fn apply_candidate(
        &mut self,
        candidate: &LinkCandidate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.suppress_url_change = true;
        self.selected_index = 0;
        match candidate {
            LinkCandidate::Heading(heading) => {
                let href = format!("#{}", heading.slug);
                self.picked_heading = Some((href.clone(), heading.title.clone()));
                self.url_input.update(cx, |input, input_cx| {
                    input.set_value(href, window, input_cx);
                });
                self.autocomplete_dismissed = true;
            }
            LinkCandidate::Path(path) => {
                self.picked_heading = None;
                let next_value = path.insert_value.clone();
                self.url_input.update(cx, |input, input_cx| {
                    input.set_value(next_value, window, input_cx);
                });
                self.autocomplete_dismissed = !path.is_directory;
                if path.is_directory {
                    let next_query = path.insert_value.clone();
                    self.schedule_path_candidates(next_query, cx);
                    let url_focus = self.url_input.read(cx).focus_handle(cx);
                    window.focus(&url_focus, cx);
                }
            }
            LinkCandidate::WikilinkNote { target, .. }
            | LinkCandidate::WikilinkHeading { target, .. } => {
                self.picked_heading = None;
                let next_value = target.clone();
                self.url_input.update(cx, |input, input_cx| {
                    input.set_value(next_value, window, input_cx);
                });
                self.autocomplete_dismissed = true;
            }
        }
        cx.notify();
    }

    fn handle_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let candidates = self.candidates(window, cx);
        if let Some(candidate) =
            candidates.get(self.selected_index.min(candidates.len().saturating_sub(1)))
        {
            self.apply_candidate(candidate, window, cx);
            return;
        }
        let url_focus = self.url_input.read(cx).focus_handle(cx);
        let label_focus = self.label_input.read(cx).focus_handle(cx);
        if url_focus.is_focused(window) {
            window.focus(&label_focus, cx);
        } else {
            window.focus(&url_focus, cx);
        }
    }

    pub(super) fn handle_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let candidates = self.candidates(window, cx);
        if let Some(candidate) =
            candidates.get(self.selected_index.min(candidates.len().saturating_sub(1)))
        {
            self.apply_candidate(candidate, window, cx);
            return;
        }
        self.confirm(window, cx);
    }

    pub(super) fn confirm(&self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.url_input.read(cx).value().to_string();
        let trimmed_url = url.trim();
        if trimmed_url.is_empty() {
            return;
        }
        let custom_label = self.label_input.read(cx).value().to_string();
        let label = if !custom_label.trim().is_empty() {
            custom_label
        } else if let Some((picked_href, heading_title)) = &self.picked_heading
            && picked_href == trimmed_url
        {
            heading_title.clone()
        } else {
            String::new()
        };
        let document_focus = self.view.read(cx).focus_handle(cx);
        self.view.update(cx, |document_view, document_context| {
            commit_link(
                document_view,
                trimmed_url,
                &label,
                self.edit_target.as_ref(),
                document_context,
            );
        });
        window.focus(&document_focus, cx);
    }

    fn dismiss(&self, window: &mut Window, cx: &mut Context<Self>) {
        let document_focus = self.view.read(cx).focus_handle(cx);
        self.view.update(cx, |document_view, document_context| {
            document_view.remove_overlay(&OverlayId::new(LINK_PICKER_OVERLAY_ID), document_context);
        });
        window.focus(&document_focus, cx);
    }
}

impl Focusable for LinkPickerView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for LinkPickerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let base_theme = BaseTheme::global(cx);
        let theme = RichTheme::from_gpui_theme(&base_theme);
        let ui = &theme.ui;
        let muted = base_theme.tokens.colors.muted_foreground;
        let can_submit = !self.url_input.read(cx).value().trim().is_empty();
        let candidates = self.candidates(window, cx);
        let selected = if candidates.is_empty() {
            0
        } else {
            self.selected_index.min(candidates.len() - 1)
        };

        let mut body_children: Vec<AnyElement> = vec![
            div()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(Input::new(&self.url_input).small())
                .into_any_element(),
        ];

        if !candidates.is_empty() {
            let rows: Vec<AnyElement> = candidates
                .into_iter()
                .enumerate()
                .map(|(index, candidate)| {
                    let is_selected = index == selected;
                    let (prefix, label) = match &candidate {
                        LinkCandidate::Heading(heading) => (
                            AutocompletePrefix::Text(SharedString::from(format!(
                                "H{}",
                                heading.level
                            ))),
                            SharedString::from(heading.title.clone()),
                        ),
                        LinkCandidate::Path(path) => (
                            AutocompletePrefix::Icon(if path.is_directory {
                                IconName::FolderOpen
                            } else {
                                IconName::File
                            }),
                            SharedString::from(path.display_name.clone()),
                        ),
                        LinkCandidate::WikilinkNote { display, .. } => (
                            AutocompletePrefix::Icon(IconName::File),
                            SharedString::from(display.clone()),
                        ),
                        LinkCandidate::WikilinkHeading { display, .. } => (
                            AutocompletePrefix::Icon(IconName::Hash),
                            SharedString::from(display.clone()),
                        ),
                    };
                    let picked = candidate;
                    render_autocomplete_row(
                        ("richmark-link-ac", index),
                        prefix,
                        label,
                        is_selected,
                        ui,
                        muted,
                        cx.listener(move |this, _, window, cx| {
                            this.apply_candidate(&picked, window, cx);
                        }),
                    )
                })
                .collect();
            body_children.push(render_autocomplete_list(rows, ui).into_any_element());
        }

        body_children.push(
            div()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(Input::new(&self.label_input).small())
                .into_any_element(),
        );

        let is_edit = self.edit_target.is_some();
        let footer_action = Button::new("richmark-link-insert")
            .primary()
            .xsmall()
            .disabled(!can_submit)
            .label(if is_edit { "Save" } else { "Insert" })
            .on_click(cx.listener(|this, _, window, cx| {
                this.confirm(window, cx);
            }))
            .into_any_element();

        render_picker_shell(
            "richmark-link-picker",
            &self.focus_handle,
            if self.is_wikilink {
                "Edit Wikilink"
            } else if is_edit {
                "Edit Link"
            } else {
                "Insert Link"
            },
            ui,
            body_children,
            footer_action,
            cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => {
                        cx.stop_propagation();
                        this.dismiss(window, cx);
                    }
                    "tab" => {
                        cx.stop_propagation();
                        this.handle_tab(window, cx);
                    }
                    "up" => {
                        cx.stop_propagation();
                        this.move_selection(-1, window, cx);
                    }
                    "down" => {
                        cx.stop_propagation();
                        this.move_selection(1, window, cx);
                    }
                    _ => {}
                }
            }),
        )
    }
}
