//! Modal keymap dialog with collapsible category navigation, live search, conflict filter,
//! and inline keystroke recording.

mod rows;

use self::rows::{
    KEYMAP_CATEGORIES, count_category_matches, dispatch_keymap_command, matches_entry,
    render_keymap_entry_row, sections_for_category,
};
use crate::RichmarkApp;
use crate::app::commands::{AppCommand, KeymapSettings};
use crate::app::keymap::KeymapSnapshot;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::separator::Separator;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Entity, FocusHandle, Focusable as _, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity, Window, div, px,
};
use std::collections::HashSet;

const DIALOG_WIDTH: Pixels = px(720.0);
const SIDEBAR_WIDTH: Pixels = px(216.0);
const DIALOG_BODY_MAX_HEIGHT: f32 = 410.0;
const DIALOG_BODY_MIN_HEIGHT: f32 = 180.0;
const DIALOG_VERTICAL_CHROME_ALLOWANCE: f32 = 140.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum KeymapFilter {
    #[default]
    All,
    Modified,
    Conflicts,
}

pub(super) struct KeymapDialogState {
    active_category: &'static str,
    active_section: Option<&'static str>,
    expanded_categories: HashSet<&'static str>,
    filter: KeymapFilter,
    pub(super) recording_action: Option<String>,
    pub(super) captured_chord: Option<String>,
    recorder_focus: FocusHandle,
    search_input: Entity<InputState>,
    _search_subscription: Subscription,
}

/// Opens the modal keymap dialog for viewing and customizing keyboard shortcuts.
pub fn open_keymap_dialog(app: WeakEntity<RichmarkApp>, window: &mut Window, context: &mut App) {
    if window.has_active_dialog(context) {
        return;
    }

    let search_input = context
        .new(|input_context| InputState::new(window, input_context).placeholder("Search keymap…"));
    let search_focus = search_input.read(context).focus_handle(context);
    window.focus(&search_focus, context);

    let state = context.new(|state_context| {
        let search_subscription =
            state_context.subscribe_in(&search_input, window, |_, _, event, window, _| {
                if matches!(event, InputEvent::Change) {
                    window.refresh();
                }
            });
        let mut expanded_categories = HashSet::new();
        expanded_categories.insert("Application");
        KeymapDialogState {
            active_category: "Application",
            active_section: Some("File & Tabs"),
            expanded_categories,
            filter: KeymapFilter::All,
            recording_action: None,
            captured_chord: None,
            recorder_focus: state_context.focus_handle(),
            search_input: search_input.clone(),
            _search_subscription: search_subscription,
        }
    });

    window.open_dialog(context, move |dialog, window, context| {
        let Some(app_entity) = app.upgrade() else {
            return dialog;
        };

        let app_view = app_entity.read(context);
        let snapshot = app_view.query(KeymapSettings, context);
        let can_reset_keymap = app_view
            .policy
            .allows_user_command(&AppCommand::ResetKeymap);
        #[cfg(not(target_family = "wasm"))]
        let can_open_keymap_file = app_view
            .policy
            .allows_user_command(&AppCommand::OpenKeymapFile);
        let dialog_state = state.read(context);
        let active_category = dialog_state.active_category;
        let active_section = dialog_state.active_section;
        let expanded_categories = dialog_state.expanded_categories.clone();
        let filter = dialog_state.filter;
        let recording_action = dialog_state.recording_action.clone();
        let captured_chord = dialog_state.captured_chord.clone();
        let recorder_focus = dialog_state.recorder_focus.clone();
        let search_input = dialog_state.search_input.clone();
        let query = search_input.read(context).value().to_string();
        let searching = !query.trim().is_empty() || filter != KeymapFilter::All;

        let viewport_height = f32::from(window.viewport_size().height);
        let max_body_height = (viewport_height - DIALOG_VERTICAL_CHROME_ALLOWANCE)
            .clamp(DIALOG_BODY_MIN_HEIGHT, DIALOG_BODY_MAX_HEIGHT);
        let body_height = px(max_body_height);

        let theme = context.theme();
        let border_color = theme.border;
        let sidebar_bg = theme.sidebar;
        let card_bg = theme.popover;
        let radius = theme.radius;

        let sidebar = render_sidebar(
            &state,
            &search_input,
            &snapshot,
            active_category,
            active_section,
            &expanded_categories,
            filter,
            &query,
            context,
        );

        let right_title = if !query.trim().is_empty() {
            "Search Results"
        } else {
            match filter {
                KeymapFilter::All => active_category,
                KeymapFilter::Modified => "Modified Keybindings",
                KeymapFilter::Conflicts => "Conflicts",
            }
        };

        let filter_index = match filter {
            KeymapFilter::All => 0,
            KeymapFilter::Modified => 1,
            KeymapFilter::Conflicts => 2,
        };
        let filter_state = state.clone();
        let conflicts_label: SharedString = if snapshot.conflict_count > 0 {
            format!("Conflicts ({})", snapshot.conflict_count).into()
        } else {
            "Conflicts".into()
        };
        let filter_tabs = TabBar::new("keymap-filter-tabs")
            .segmented()
            .small()
            .selected_index(filter_index)
            .on_click(move |index: &usize, window, application| {
                let next_filter = match index {
                    1 => KeymapFilter::Modified,
                    2 => KeymapFilter::Conflicts,
                    _ => KeymapFilter::All,
                };
                filter_state.update(application, |dialog_state, _| {
                    dialog_state.filter = next_filter;
                    dialog_state.recording_action = None;
                    dialog_state.captured_chord = None;
                });
                window.refresh();
            })
            .child(Tab::new().label("All"))
            .child(Tab::new().label("Modified"))
            .child(Tab::new().label(conflicts_label));

        let right_header = div()
            .h(px(48.0))
            .flex_shrink_0()
            .pl(px(20.0))
            .pr(px(12.0))
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                Label::new(right_title)
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(filter_tabs)
                    .child(
                        Button::new("keymap-close")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .on_click(move |_, window, application| {
                                window.close_dialog(application);
                            }),
                    ),
            );

        let content_pane = render_content_pane(
            &app,
            &state,
            &snapshot,
            active_category,
            active_section,
            filter,
            searching,
            &query,
            recording_action.as_deref(),
            captured_chord.as_deref(),
            &recorder_focus,
            context,
        );

        let reset_app = app.clone();
        let reset_state = state.clone();
        let footer_left = div()
            .flex()
            .items_center()
            .gap_2()
            .when(can_reset_keymap, |row| {
                row.child(
                    Button::new("keymap-reset-all")
                        .ghost()
                        .small()
                        .label("Reset to Default")
                        .disabled(!snapshot.has_modifications)
                        .on_click(move |_, window, application| {
                            reset_state.update(application, |dialog_state, _| {
                                dialog_state.recording_action = None;
                                dialog_state.captured_chord = None;
                            });
                            dispatch_keymap_command(
                                &reset_app,
                                AppCommand::ResetKeymap,
                                window,
                                application,
                            );
                        }),
                )
            });

        #[cfg(not(target_family = "wasm"))]
        let footer_left = {
            let open_file_app = app.clone();
            footer_left.when(can_open_keymap_file, |row| {
                row.child(
                    Button::new("keymap-open-file")
                        .outline()
                        .small()
                        .label("Open keymap.json")
                        .on_click(move |_, window, application| {
                            dispatch_keymap_command(
                                &open_file_app,
                                AppCommand::OpenKeymapFile,
                                window,
                                application,
                            );
                        }),
                )
            })
        };

        let footer = div()
            .w_full()
            .px(px(14.0))
            .py(px(10.0))
            .border_t_1()
            .border_color(border_color)
            .bg(card_bg)
            .flex()
            .items_center()
            .justify_between()
            .child(footer_left)
            .child(
                Button::new("keymap-done")
                    .primary()
                    .small()
                    .label("Done")
                    .on_click(move |_, window, application| {
                        window.close_dialog(application);
                    }),
            );

        dialog
            .p_0()
            .close_button(false)
            .w(DIALOG_WIDTH)
            .centered()
            .overlay_closable(true)
            .child(
                div()
                    .w_full()
                    .rounded(radius)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .w_full()
                            .h(body_height)
                            .min_h_0()
                            .flex()
                            .child(
                                div()
                                    .w(SIDEBAR_WIDTH)
                                    .h_full()
                                    .min_h_0()
                                    .flex_shrink_0()
                                    .bg(sidebar_bg)
                                    .border_r_1()
                                    .border_color(border_color)
                                    .flex()
                                    .flex_col()
                                    .child(sidebar),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .min_h_0()
                                    .bg(card_bg)
                                    .flex()
                                    .flex_col()
                                    .child(right_header)
                                    .child(content_pane),
                            ),
                    )
                    .child(footer),
            )
    });
}

#[allow(clippy::too_many_arguments)]
fn render_sidebar(
    state: &Entity<KeymapDialogState>,
    search_input: &Entity<InputState>,
    snapshot: &KeymapSnapshot,
    active_category: &'static str,
    active_section: Option<&'static str>,
    expanded_categories: &HashSet<&'static str>,
    filter: KeymapFilter,
    query: &str,
    context: &App,
) -> AnyElement {
    let theme = context.theme();
    let foreground = theme.foreground;
    let muted_foreground = theme.muted_foreground;
    let secondary_bg = theme.secondary;
    let secondary_fg = theme.secondary_foreground;
    let accent_bg = theme.accent;
    let accent_fg = theme.accent_foreground;
    let radius = theme.radius;
    let searching = !query.trim().is_empty() || filter != KeymapFilter::All;

    let search_box = div().flex_shrink_0().p(px(10.0)).pb(px(8.0)).child(
        Input::new(search_input).small().cleanable(true).prefix(
            Icon::new(IconName::Search)
                .xsmall()
                .text_color(muted_foreground),
        ),
    );

    let mut tree = div()
        .id("keymap-sidebar-nav")
        .flex_1()
        .min_h_0()
        .overflow_y_scrollbar()
        .px(px(8.0))
        .pb(px(10.0))
        .flex()
        .flex_col()
        .gap(px(2.0));

    for &category in KEYMAP_CATEGORIES {
        let is_expanded = expanded_categories.contains(category);
        let match_count = count_category_matches(&snapshot.entries, category, filter, query);
        let is_row_active = !searching && active_category == category && !is_expanded;
        let sections = sections_for_category(&snapshot.entries, category);

        let chevron_state = state.clone();
        let chevron_icon = if is_expanded {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };
        let chevron_id = SharedString::from(format!("keymap-chevron-{category}"));
        let chevron_btn = Button::new(chevron_id)
            .ghost()
            .xsmall()
            .icon(chevron_icon)
            .on_click(move |_, window, application| {
                application.stop_propagation();
                chevron_state.update(application, |dialog_state, _| {
                    if !dialog_state.expanded_categories.remove(category) {
                        dialog_state.expanded_categories.insert(category);
                    }
                });
                window.refresh();
            });

        let row_state = state.clone();
        let row_search = search_input.clone();
        let first_section = sections.first().copied();
        let row_id = SharedString::from(format!("keymap-cat-{category}"));
        let mut category_row = div()
            .id(row_id)
            .w_full()
            .px(px(4.0))
            .py(px(4.0))
            .rounded(radius)
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_between()
            .gap_1()
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .text_color(if is_row_active {
                secondary_fg
            } else {
                foreground
            })
            .when(is_row_active, |element| element.bg(secondary_bg))
            .hover(move |style| style.bg(accent_bg).text_color(accent_fg))
            .on_click(move |_, window, application| {
                if !row_search.read(application).value().is_empty() {
                    row_search.update(application, |input, input_context| {
                        input.set_value("", window, input_context);
                    });
                }
                row_state.update(application, |dialog_state, _| {
                    dialog_state.filter = KeymapFilter::All;
                    dialog_state.active_category = category;
                    dialog_state.active_section = first_section;
                    dialog_state.expanded_categories.insert(category);
                    dialog_state.recording_action = None;
                    dialog_state.captured_chord = None;
                });
                window.refresh();
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .min_w_0()
                    .child(chevron_btn)
                    .child(category),
            );

        if searching {
            category_row = category_row.child(
                div()
                    .pr(px(4.0))
                    .text_xs()
                    .text_color(muted_foreground)
                    .child(match_count.to_string()),
            );
        }

        let mut group = div().flex().flex_col().gap(px(1.0)).child(category_row);

        if !searching && is_expanded {
            for section in sections {
                let is_child_active =
                    active_category == category && active_section == Some(section);
                let child_state = state.clone();
                let child_id = SharedString::from(format!("keymap-sec-{category}-{section}"));
                let child_row = div()
                    .id(child_id)
                    .w_full()
                    .pl(px(30.0))
                    .pr(px(10.0))
                    .py(px(5.0))
                    .rounded(radius)
                    .cursor_pointer()
                    .text_sm()
                    .font_weight(if is_child_active {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if is_child_active {
                        secondary_fg
                    } else {
                        foreground
                    })
                    .when(is_child_active, |element| element.bg(secondary_bg))
                    .hover(move |style| style.bg(accent_bg).text_color(accent_fg))
                    .on_click(move |_, window, application| {
                        child_state.update(application, |dialog_state, _| {
                            dialog_state.active_category = category;
                            dialog_state.active_section = Some(section);
                            dialog_state.recording_action = None;
                            dialog_state.captured_chord = None;
                        });
                        window.refresh();
                    })
                    .child(section);
                group = group.child(child_row);
            }
        }

        tree = tree.child(group);
    }

    div()
        .size_full()
        .min_h_0()
        .flex()
        .flex_col()
        .child(search_box)
        .child(tree)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_content_pane(
    app: &WeakEntity<RichmarkApp>,
    state: &Entity<KeymapDialogState>,
    snapshot: &KeymapSnapshot,
    active_category: &'static str,
    active_section: Option<&'static str>,
    filter: KeymapFilter,
    searching: bool,
    query: &str,
    recording_action: Option<&str>,
    captured_chord: Option<&str>,
    recorder_focus: &FocusHandle,
    context: &App,
) -> AnyElement {
    let theme = context.theme();
    let border_color = theme.border;
    let background = theme.background;
    let muted_foreground = theme.muted_foreground;
    let radius = theme.radius;

    let categories: Vec<&'static str> = if searching {
        KEYMAP_CATEGORIES.to_vec()
    } else {
        vec![active_category]
    };

    let mut content = div()
        .id("keymap-content-pane")
        .flex_1()
        .min_h_0()
        .overflow_y_scrollbar()
        .px(px(20.0))
        .pt(px(4.0))
        .pb(px(18.0))
        .flex()
        .flex_col()
        .gap(px(18.0));

    let mut total_rendered = 0usize;

    for category in categories {
        let sections = sections_for_category(&snapshot.entries, category);
        for &section in &sections {
            let matched: Vec<_> = snapshot
                .entries
                .iter()
                .filter(|entry| {
                    entry.category == category
                        && entry.section == section
                        && matches_entry(entry, filter, query)
                })
                .collect();

            if matched.is_empty() {
                continue;
            }
            total_rendered += matched.len();

            let header_text: SharedString = if searching {
                format!("{category} / {section}").into()
            } else {
                section.into()
            };

            let is_highlighted =
                !searching && active_section == Some(section) && sections.len() > 1;

            let mut list_box = div()
                .w_full()
                .rounded(radius)
                .border_1()
                .border_color(border_color)
                .bg(background)
                .overflow_hidden()
                .flex()
                .flex_col();

            for (index, entry) in matched.iter().enumerate() {
                if index > 0 {
                    list_box = list_box.child(Separator::horizontal());
                }
                let is_recording = recording_action == Some(entry.action_id);
                list_box = list_box.child(render_keymap_entry_row(
                    entry,
                    is_recording,
                    captured_chord,
                    recorder_focus,
                    state,
                    app,
                    context,
                ));
            }

            content = content.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        Label::new(header_text)
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if is_highlighted {
                                theme.foreground
                            } else {
                                muted_foreground
                            }),
                    )
                    .child(list_box),
            );
        }
    }

    if total_rendered == 0 {
        content = content.child(
            div()
                .w_full()
                .py(px(48.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_1()
                .child(
                    Label::new("No matching keybindings")
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(muted_foreground),
                ),
        );
    }

    content.into_any_element()
}
