//! Zed-style two-column modal settings dialog with live per-item search and inline reset controls.

mod catalog;
mod controls;
mod widgets;

use self::catalog::{
    SETTING_ITEMS, SettingItem, SettingsCategory, SettingsSection, SettingsSnapshot,
    dispatch_setting, matches_item, render_setting_item_row, setting_is_visible,
};
use self::widgets::collect_available_fonts;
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
    IntoElement, ParentElement as _, Pixels, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity, Window, div, point, px,
};

const DIALOG_WIDTH: Pixels = px(720.0);
const SIDEBAR_WIDTH: Pixels = px(216.0);
const DIALOG_BODY_MAX_HEIGHT: f32 = 410.0;
const DIALOG_BODY_MIN_HEIGHT: f32 = 180.0;
const DIALOG_VERTICAL_CHROME_ALLOWANCE: f32 = 140.0;

struct SettingsDialogState {
    visible_items: Vec<&'static SettingItem>,
    active_category: SettingsCategory,
    active_section: Option<SettingsSection>,
    expanded: [bool; 3],
    available_fonts: Vec<SharedString>,
    content_scroll_handle: ScrollHandle,
    search_input: Entity<InputState>,
    _search_subscription: Subscription,
}

impl SettingsDialogState {
    fn is_expanded(&self, category: SettingsCategory) -> bool {
        self.expanded[category.index()]
    }

    fn set_expanded(&mut self, category: SettingsCategory, expanded: bool) {
        self.expanded[category.index()] = expanded;
    }

    fn scroll_to_top(&self) {
        self.content_scroll_handle
            .set_offset(point(px(0.0), px(0.0)));
        self.content_scroll_handle.scroll_to_top_of_item(0);
    }

    fn scroll_to_section(&self, category: SettingsCategory, section: SettingsSection) {
        let index = category
            .sections()
            .iter()
            .filter(|&&candidate| {
                self.visible_items
                    .iter()
                    .any(|item| item.category == category && item.section == candidate)
            })
            .position(|&candidate| candidate == section)
            .unwrap_or(0);
        if index == 0 {
            self.scroll_to_top();
        } else {
            self.content_scroll_handle.scroll_to_top_of_item(index);
        }
    }
}

/// Opens the modal settings dialog for configuring appearance and editor preferences.
pub fn open_settings_dialog(app: WeakEntity<RichmarkApp>, window: &mut Window, context: &mut App) {
    if window.has_active_dialog(context) {
        return;
    }

    let Some(app_entity) = app.upgrade() else {
        return;
    };
    let app_view = app_entity.read(context);
    let snapshot = SettingsSnapshot::read(app_view, context);
    let visible_items: Vec<_> = SETTING_ITEMS
        .iter()
        .filter(|item| setting_is_visible(item, &snapshot, &app_view.policy))
        .collect();
    let preferred = visible_items
        .iter()
        .find(|item| item.category == SettingsCategory::Appearance)
        .copied()
        .or_else(|| visible_items.first().copied());
    let active_category = preferred.map_or(SettingsCategory::General, |item| item.category);
    let active_section = preferred.map(|item| item.section);
    let mut expanded = [false; 3];
    expanded[active_category.index()] = true;

    let search_input = context.new(|input_context| {
        InputState::new(window, input_context).placeholder("Search settings…")
    });
    let search_focus = search_input.read(context).focus_handle(context);
    window.focus(&search_focus, context);

    let available_fonts = collect_available_fonts(window);
    let state = context.new(|state_context| {
        let search_subscription = state_context.subscribe_in(
            &search_input,
            window,
            |dialog_state: &mut SettingsDialogState, input, event, window, context| {
                if matches!(event, InputEvent::Change) {
                    if input.read(context).value().trim().is_empty() {
                        if let Some(section) = dialog_state.active_section {
                            dialog_state.scroll_to_section(dialog_state.active_category, section);
                        } else {
                            dialog_state.scroll_to_top();
                        }
                    } else {
                        dialog_state.scroll_to_top();
                    }
                    window.refresh();
                }
            },
        );
        SettingsDialogState {
            visible_items,
            active_category,
            active_section,
            expanded,
            available_fonts,
            content_scroll_handle: ScrollHandle::new(),
            search_input: search_input.clone(),
            _search_subscription: search_subscription,
        }
    });

    window.open_dialog(context, move |dialog, window, context| {
        let Some(app_entity) = app.upgrade() else {
            return dialog;
        };

        let app_view = app_entity.read(context);
        let snapshot = SettingsSnapshot::read(app_view, context);
        let can_reset = app_view
            .policy
            .allows_user_command(&AppCommand::ResetSettings);
        let dialog_state = state.read(context);
        let query = dialog_state.search_input.read(context).value().to_string();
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

        let sidebar = render_sidebar(&state, dialog_state, &query, context);

        let right_title = if searching {
            "Search Results"
        } else {
            dialog_state.active_category.label()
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
                    .on_click(move |_, window, application| {
                        window.close_dialog(application);
                    }),
            );

        let content_pane = render_content_pane(&app, &snapshot, dialog_state, &query, context);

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
            .when(can_reset, |footer| {
                footer.child(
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
            })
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

fn render_sidebar(
    state: &Entity<SettingsDialogState>,
    dialog_state: &SettingsDialogState,
    query: &str,
    context: &App,
) -> AnyElement {
    let search_input = &dialog_state.search_input;
    let active_category = dialog_state.active_category;
    let active_section = dialog_state.active_section;
    let expanded = dialog_state.expanded;
    let theme = context.theme();
    let foreground = theme.foreground;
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
        let is_expanded = expanded[category.index()];
        let category_items = || {
            dialog_state
                .visible_items
                .iter()
                .filter(|item| item.category == category)
        };
        if category_items().next().is_none() {
            continue;
        }
        let match_count = category_items()
            .filter(|item| matches_item(item, query))
            .count();
        let first_section = category
            .sections()
            .iter()
            .copied()
            .find(|section| category_items().any(|item| item.section == *section));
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
                    dialog_state.active_category = category;
                    dialog_state.active_section = first_section;
                    dialog_state.set_expanded(category, true);
                    dialog_state.scroll_to_top();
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
                if !category_items().any(|item| item.section == section) {
                    continue;
                }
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
                        foreground
                    })
                    .when(is_child_active, |element| element.bg(secondary_bg))
                    .hover(move |style| style.bg(accent_bg).text_color(accent_fg))
                    .on_click(move |_, window, application| {
                        child_state.update(application, |dialog_state, _| {
                            dialog_state.active_category = category;
                            dialog_state.active_section = Some(section);
                            dialog_state.scroll_to_section(category, section);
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
    dialog_state: &SettingsDialogState,
    query: &str,
    context: &App,
) -> AnyElement {
    let available_fonts = &dialog_state.available_fonts;
    let content_scroll_handle = &dialog_state.content_scroll_handle;
    let active_category = dialog_state.active_category;
    let active_section = dialog_state.active_section;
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
            SettingsCategory::General => &[SettingsCategory::General],
            SettingsCategory::Appearance => &[SettingsCategory::Appearance],
            SettingsCategory::Editor => &[SettingsCategory::Editor],
        }
    };

    let mut content = div()
        .id("settings-content-pane")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .restrict_scroll_to_axis()
        .track_scroll(content_scroll_handle)
        .px(px(20.0))
        .pb(px(18.0))
        .flex()
        .flex_col()
        .gap(px(14.0));

    let mut total_rendered = 0usize;

    for &category in categories {
        for &section in category.sections() {
            let matched_items: Vec<_> = dialog_state
                .visible_items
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
                .flex_shrink_0()
                .pt(px(4.0))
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
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(muted_foreground),
                ),
        );
    }

    div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(content)
        .vertical_scrollbar(content_scroll_handle)
        .into_any_element()
}
