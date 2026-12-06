//! Zed-style two-column modal settings dialog with live per-item search and inline reset controls.

mod catalog;
mod controls;
mod widgets;

use self::catalog::{
    SETTING_ITEMS, SettingsCategory, SettingsSection, SettingsSnapshot, count_category_matches,
    dispatch_setting, matches_item, render_setting_item_row,
};
use crate::RichmarkApp;
use crate::app::commands::AppCommand;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::separator::Separator;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Entity, Focusable as _, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, WeakEntity, Window, div, px,
};

const DIALOG_WIDTH: Pixels = px(720.0);
const SIDEBAR_WIDTH: Pixels = px(216.0);
const DIALOG_BODY_MAX_HEIGHT: f32 = 410.0;
const DIALOG_BODY_MIN_HEIGHT: f32 = 180.0;
const DIALOG_VERTICAL_CHROME_ALLOWANCE: f32 = 140.0;

struct SettingsDialogState {
    active_category: SettingsCategory,
    active_section: Option<SettingsSection>,
    appearance_expanded: bool,
    editor_expanded: bool,
    available_fonts: Vec<SharedString>,
    search_input: Entity<InputState>,
    _search_subscription: Subscription,
}

fn collect_available_fonts(window: &Window) -> Vec<SharedString> {
    #[cfg(not(target_family = "wasm"))]
    {
        let mut names = window.text_system().all_font_names();
        names.sort_by_cached_key(|name| name.to_lowercase());
        names.dedup();
        names.into_iter().map(SharedString::from).collect()
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = window;
        [
            "Inter",
            "IBM Plex Sans",
            "Noto Sans",
            "Georgia",
            "Noto Serif",
            "JetBrains Mono",
            "sans-serif",
            "serif",
            "monospace",
        ]
        .into_iter()
        .map(SharedString::from)
        .collect()
    }
}

impl SettingsDialogState {
    fn is_expanded(&self, category: SettingsCategory) -> bool {
        match category {
            SettingsCategory::Appearance => self.appearance_expanded,
            SettingsCategory::Editor => self.editor_expanded,
        }
    }

    fn set_expanded(&mut self, category: SettingsCategory, expanded: bool) {
        match category {
            SettingsCategory::Appearance => self.appearance_expanded = expanded,
            SettingsCategory::Editor => self.editor_expanded = expanded,
        }
    }
}

/// Opens the modal settings dialog for configuring appearance and editor preferences.
pub fn open_settings_dialog(app: WeakEntity<RichmarkApp>, window: &mut Window, context: &mut App) {
    if window.has_active_dialog(context) {
        return;
    }

    let search_input = context.new(|input_context| {
        InputState::new(window, input_context).placeholder("Search settings…")
    });
    let search_focus = search_input.read(context).focus_handle(context);
    window.focus(&search_focus, context);

    let available_fonts = collect_available_fonts(window);
    let state = context.new(|state_context| {
        let search_subscription =
            state_context.subscribe_in(&search_input, window, |_, _, event, window, _| {
                if matches!(event, InputEvent::Change) {
                    window.refresh();
                }
            });
        SettingsDialogState {
            active_category: SettingsCategory::Appearance,
            active_section: Some(SettingsSection::Theme),
            appearance_expanded: true,
            editor_expanded: false,
            available_fonts,
            search_input: search_input.clone(),
            _search_subscription: search_subscription,
        }
    });

    window.open_dialog(context, move |dialog, window, context| {
        let Some(app_entity) = app.upgrade() else {
            return dialog;
        };

        let snapshot = SettingsSnapshot::read(app_entity.read(context), context);
        let dialog_state = state.read(context);
        let active_category = dialog_state.active_category;
        let active_section = dialog_state.active_section;
        let appearance_expanded = dialog_state.appearance_expanded;
        let editor_expanded = dialog_state.editor_expanded;
        let available_fonts = dialog_state.available_fonts.clone();
        let search_input = dialog_state.search_input.clone();
        let query = search_input.read(context).value().to_string();
        let searching = !query.trim().is_empty();
        let has_modifications = snapshot.has_any_modification();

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
            active_category,
            active_section,
            appearance_expanded,
            editor_expanded,
            &query,
            context,
        );

        let right_title = if searching {
            "Search Results"
        } else {
            active_category.label()
        };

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
                Button::new("settings-close")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Close)
                    .tooltip("Close")
                    .on_click(move |_, window, application| {
                        window.close_dialog(application);
                    }),
            );

        let content_pane = render_content_pane(
            &app,
            &snapshot,
            &available_fonts,
            active_category,
            active_section,
            &query,
            context,
        );

        let reset_app = app.clone();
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
            .child(
                Button::new("settings-reset-all")
                    .ghost()
                    .small()
                    .label("Reset to Default")
                    .disabled(!has_modifications)
                    .on_click(move |_, window, application| {
                        dispatch_setting(
                            &reset_app,
                            AppCommand::ResetSettings,
                            window,
                            application,
                        );
                    }),
            )
            .child(
                Button::new("settings-done")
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
    state: &Entity<SettingsDialogState>,
    search_input: &Entity<InputState>,
    active_category: SettingsCategory,
    active_section: Option<SettingsSection>,
    appearance_expanded: bool,
    editor_expanded: bool,
    query: &str,
    context: &App,
) -> AnyElement {
    let theme = context.theme();
    let muted_foreground = theme.muted_foreground;
    let secondary_bg = theme.secondary;
    let secondary_fg = theme.secondary_foreground;
    let accent_bg = theme.accent;
    let accent_fg = theme.accent_foreground;
    let radius = theme.radius;
    let searching = !query.trim().is_empty();

    let search_box = div().flex_shrink_0().p(px(10.0)).pb(px(8.0)).child(
        Input::new(search_input).small().cleanable(true).prefix(
            Icon::new(IconName::Search)
                .xsmall()
                .text_color(muted_foreground),
        ),
    );

    let mut tree = div()
        .id("settings-sidebar-nav")
        .flex_1()
        .min_h_0()
        .overflow_y_scrollbar()
        .px(px(8.0))
        .pb(px(10.0))
        .flex()
        .flex_col()
        .gap(px(2.0));

    for category in SettingsCategory::ALL {
        let is_expanded = match category {
            SettingsCategory::Appearance => appearance_expanded,
            SettingsCategory::Editor => editor_expanded,
        };
        let match_count = count_category_matches(category, query);
        let is_row_active = !searching && active_category == category && !is_expanded;

        let chevron_state = state.clone();
        let chevron_icon = if is_expanded {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };
        let chevron_id = SharedString::from(format!("settings-chevron-{category:?}"));
        let chevron_btn = Button::new(chevron_id)
            .ghost()
            .xsmall()
            .icon(chevron_icon)
            .on_click(move |_, window, application| {
                application.stop_propagation();
                chevron_state.update(application, |dialog_state, _| {
                    let next = !dialog_state.is_expanded(category);
                    dialog_state.set_expanded(category, next);
                });
                window.refresh();
            });

        let row_state = state.clone();
        let row_search = search_input.clone();
        let row_id = SharedString::from(format!("settings-cat-{category:?}"));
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
                muted_foreground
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
                    dialog_state.active_category = category;
                    dialog_state.active_section = category.sections().first().copied();
                    dialog_state.set_expanded(category, true);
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
                    .child(category.label()),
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
            for &section in category.sections() {
                let is_child_active =
                    active_category == category && active_section == Some(section);
                let child_state = state.clone();
                let child_id = SharedString::from(format!("settings-sec-{section:?}"));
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
                        muted_foreground
                    })
                    .when(is_child_active, |element| element.bg(secondary_bg))
                    .hover(move |style| style.bg(accent_bg).text_color(accent_fg))
                    .on_click(move |_, window, application| {
                        child_state.update(application, |dialog_state, _| {
                            dialog_state.active_category = category;
                            dialog_state.active_section = Some(section);
                        });
                        window.refresh();
                    })
                    .child(section.label());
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

fn render_content_pane(
    app: &WeakEntity<RichmarkApp>,
    snapshot: &SettingsSnapshot,
    available_fonts: &[SharedString],
    active_category: SettingsCategory,
    active_section: Option<SettingsSection>,
    query: &str,
    context: &App,
) -> AnyElement {
    let theme = context.theme();
    let border_color = theme.border;
    let background = theme.background;
    let muted_foreground = theme.muted_foreground;
    let radius = theme.radius;
    let searching = !query.trim().is_empty();

    let categories: &[SettingsCategory] = if searching {
        &SettingsCategory::ALL
    } else {
        match active_category {
            SettingsCategory::Appearance => &[SettingsCategory::Appearance],
            SettingsCategory::Editor => &[SettingsCategory::Editor],
        }
    };

    let mut content = div()
        .id("settings-content-pane")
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

    for &category in categories {
        for &section in category.sections() {
            let matched_items: Vec<_> = SETTING_ITEMS
                .iter()
                .filter(|item| {
                    item.category == category
                        && item.section == section
                        && matches_item(item, query)
                })
                .collect();

            if matched_items.is_empty() {
                continue;
            }

            total_rendered += matched_items.len();

            let header_text: SharedString = if searching {
                format!("{} / {}", category.label(), section.label()).into()
            } else {
                section.label().into()
            };

            let is_highlighted_section =
                !searching && active_section == Some(section) && category.sections().len() > 1;

            let mut list_box = div()
                .w_full()
                .rounded(radius)
                .border_1()
                .border_color(border_color)
                .bg(background)
                .overflow_hidden()
                .flex()
                .flex_col();

            for (index, item) in matched_items.iter().enumerate() {
                if index > 0 {
                    list_box = list_box.child(Separator::horizontal());
                }
                list_box = list_box.child(render_setting_item_row(
                    item,
                    snapshot,
                    available_fonts,
                    app,
                    context,
                ));
            }

            let section_block = div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    Label::new(header_text)
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if is_highlighted_section {
                            theme.foreground
                        } else {
                            muted_foreground
                        }),
                )
                .child(list_box);

            content = content.child(section_block);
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
                    Label::new("No matching settings")
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(
                    Label::new("Try a different search term.")
                        .text_xs()
                        .text_color(muted_foreground),
                ),
        );
    }

    content.into_any_element()
}
