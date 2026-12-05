//! Modal settings dialog for appearance and editor preferences.

use crate::RichmarkApp;
use crate::app::commands::{
    ActiveStatusMetric, AppCommand, HardBreakMarkersVisible, SoftBreaksVisible, ThemeChoice,
    ThemeSelection, ThemeSettings,
};
use crate::document_tab::StatusMetric;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::group_box::{GroupBox, GroupBoxVariants as _};
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::separator::Separator;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, ThemeMode, WindowExt as _};
use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, FontWeight, IntoElement, ParentElement as _, Pixels,
    SharedString, Styled as _, WeakEntity, Window, div, px,
};

#[cfg(not(target_family = "wasm"))]
const SETTINGS_PANEL_HEIGHT: Pixels = px(284.0);
#[cfg(target_family = "wasm")]
const SETTINGS_PANEL_HEIGHT: Pixels = px(216.0);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SettingsTab {
    #[default]
    Appearance,
    Editor,
}

#[derive(Default)]
struct SettingsDialogState {
    active_tab: SettingsTab,
}

/// Opens the modal settings dialog for configuring appearance and editor preferences.
pub fn open_settings_dialog(app: WeakEntity<RichmarkApp>, window: &mut Window, context: &mut App) {
    if window.has_active_dialog(context) {
        return;
    }

    let state = context.new(|_| SettingsDialogState::default());

    window.open_dialog(context, move |dialog, _window, context| {
        let Some(app_entity) = app.upgrade() else {
            return dialog;
        };
        let active_tab = state.read(context).active_tab;
        let active_tab_index = match active_tab {
            SettingsTab::Appearance => 0,
            SettingsTab::Editor => 1,
        };
        let tab_state = state.clone();
        let tab_bar = TabBar::new("settings-tabs")
            .underline()
            .small()
            .w_full()
            .selected_index(active_tab_index)
            .on_click(move |index: &usize, window, application| {
                let next_tab = match index {
                    1 => SettingsTab::Editor,
                    _ => SettingsTab::Appearance,
                };
                tab_state.update(application, |state, _context| {
                    state.active_tab = next_tab;
                });
                window.refresh();
            })
            .child(Tab::new().label("Appearance"))
            .child(Tab::new().label("Editor"));

        let muted_foreground = context.theme().muted_foreground;
        let panel = match active_tab {
            SettingsTab::Appearance => {
                render_appearance_panel(&app, &app_entity, muted_foreground, context)
            }
            SettingsTab::Editor => {
                render_editor_panel(&app, &app_entity, muted_foreground, context)
            }
        };

        dialog
            .title("Settings")
            .w(px(480.0))
            .centered()
            .overlay_closable(true)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(tab_bar)
                    .child(div().h(SETTINGS_PANEL_HEIGHT).child(panel)),
            )
            .footer(
                DialogFooter::new().child(
                    Button::new("settings-done")
                        .primary()
                        .label("Done")
                        .on_click(move |_, window, application| {
                            window.close_dialog(application);
                        }),
                ),
            )
    });
}

fn render_appearance_panel(
    app: &WeakEntity<RichmarkApp>,
    app_entity: &gpui_kit::Entity<RichmarkApp>,
    muted_foreground: gpui_kit::Hsla,
    context: &App,
) -> AnyElement {
    let snapshot = app_entity.read(context).query(ThemeSettings, context);
    let selection_index = match snapshot.selection {
        ThemeSelection::Auto => 0,
        ThemeSelection::Light => 1,
        ThemeSelection::Dark => 2,
    };
    let mode_description: Option<SharedString> = match snapshot.selection {
        ThemeSelection::Auto => Some(
            format!(
                "System: {}",
                match snapshot.system_mode {
                    ThemeMode::Light => "Light",
                    ThemeMode::Dark => "Dark",
                }
            )
            .into(),
        ),
        ThemeSelection::Light | ThemeSelection::Dark => None,
    };

    let light_options =
        theme_options_for_slot(&snapshot.available, ThemeMode::Light, &snapshot.light);
    let dark_options = theme_options_for_slot(&snapshot.available, ThemeMode::Dark, &snapshot.dark);

    let selection_app = app.clone();
    let selection_control = TabBar::new("theme-selection-tabs")
        .segmented()
        .small()
        .selected_index(selection_index)
        .on_click(move |index: &usize, window, application| {
            let selection = match index {
                1 => ThemeSelection::Light,
                2 => ThemeSelection::Dark,
                _ => ThemeSelection::Auto,
            };
            dispatch_setting(
                &selection_app,
                AppCommand::SetThemeSelection(selection),
                window,
                application,
            );
        })
        .child(Tab::new().label("Auto"))
        .child(Tab::new().label("Light"))
        .child(Tab::new().label("Dark"));

    let light_picker = render_theme_picker(
        "theme-light-picker",
        ThemeMode::Light,
        snapshot.light.clone(),
        light_options,
        app.clone(),
    );
    let dark_picker = render_theme_picker(
        "theme-dark-picker",
        ThemeMode::Dark,
        snapshot.dark.clone(),
        dark_options,
        app.clone(),
    );

    let group = GroupBox::new()
        .outline()
        .child(render_setting_row(
            "Mode",
            mode_description,
            muted_foreground,
            selection_control,
        ))
        .child(Separator::horizontal())
        .child(render_setting_row(
            "Light theme",
            None,
            muted_foreground,
            light_picker,
        ))
        .child(Separator::horizontal())
        .child(render_setting_row(
            "Dark theme",
            None,
            muted_foreground,
            dark_picker,
        ));

    #[cfg(not(target_family = "wasm"))]
    let group = {
        let import_app = app.clone();
        group
            .child(Separator::horizontal())
            .child(render_setting_row(
                "Custom theme",
                None,
                muted_foreground,
                Button::new("settings-import-theme")
                    .outline()
                    .small()
                    .label("Import…")
                    .on_click(move |_, window, application| {
                        if let Some(entity) = import_app.upgrade() {
                            entity.update(application, |app, context| {
                                app.prompt_import_theme(window, context);
                            });
                        }
                    }),
            ))
    };

    group.into_any_element()
}

fn render_editor_panel(
    app: &WeakEntity<RichmarkApp>,
    app_entity: &gpui_kit::Entity<RichmarkApp>,
    muted_foreground: gpui_kit::Hsla,
    context: &App,
) -> AnyElement {
    let soft_breaks_visible = app_entity.read(context).query(SoftBreaksVisible, context);
    let hard_break_markers_visible = app_entity
        .read(context)
        .query(HardBreakMarkersVisible, context);
    let status_metric = app_entity.read(context).query(ActiveStatusMetric, context);

    let soft_breaks_app = app.clone();
    let soft_breaks_switch = Switch::new("settings-soft-breaks")
        .small()
        .checked(soft_breaks_visible)
        .on_change(move |checked: &bool, window, application| {
            dispatch_setting(
                &soft_breaks_app,
                AppCommand::SetSoftBreaksVisible(*checked),
                window,
                application,
            );
        });

    let hard_breaks_app = app.clone();
    let hard_breaks_switch = Switch::new("settings-hard-break-markers")
        .small()
        .checked(hard_break_markers_visible)
        .on_change(move |checked: &bool, window, application| {
            dispatch_setting(
                &hard_breaks_app,
                AppCommand::SetHardBreakMarkersVisible(*checked),
                window,
                application,
            );
        });

    let metric_index = match status_metric {
        StatusMetric::Words => 0,
        StatusMetric::Characters => 1,
        StatusMetric::WordsAndCharacters => 2,
    };
    let metric_app = app.clone();
    let metric_control = TabBar::new("settings-status-metric")
        .segmented()
        .small()
        .selected_index(metric_index)
        .on_click(move |index: &usize, window, application| {
            let metric = match index {
                1 => StatusMetric::Characters,
                2 => StatusMetric::WordsAndCharacters,
                _ => StatusMetric::Words,
            };
            dispatch_setting(
                &metric_app,
                AppCommand::SetStatusMetric(metric),
                window,
                application,
            );
        })
        .child(Tab::new().label("Words"))
        .child(Tab::new().label("Chars"))
        .child(Tab::new().label("Both"));

    GroupBox::new()
        .outline()
        .child(render_setting_row(
            "Soft breaks",
            None,
            muted_foreground,
            soft_breaks_switch,
        ))
        .child(Separator::horizontal())
        .child(render_setting_row(
            "Hard break markers",
            None,
            muted_foreground,
            hard_breaks_switch,
        ))
        .child(Separator::horizontal())
        .child(render_setting_row(
            "Status bar metric",
            None,
            muted_foreground,
            metric_control,
        ))
        .into_any_element()
}

fn dispatch_setting(
    app: &WeakEntity<RichmarkApp>,
    command: AppCommand,
    window: &mut Window,
    application: &mut App,
) {
    if let Some(entity) = app.upgrade() {
        entity.update(application, |app, context| {
            app.dispatch_command_in_window(command, window, context);
        });
        window.refresh();
    }
}

fn theme_options_for_slot(
    available: &[ThemeChoice],
    mode: ThemeMode,
    selected: &SharedString,
) -> Vec<SharedString> {
    let mut options: Vec<SharedString> = available
        .iter()
        .filter(|choice| choice.mode == mode)
        .map(|choice| choice.name.clone())
        .collect();
    if !options.iter().any(|name| name == selected) {
        options.insert(0, selected.clone());
    }
    options
}

fn render_theme_picker(
    id: &'static str,
    mode: ThemeMode,
    selected: SharedString,
    options: Vec<SharedString>,
    app: WeakEntity<RichmarkApp>,
) -> AnyElement {
    let label = selected.clone();
    Button::new(id)
        .outline()
        .small()
        .max_w(px(200.0))
        .label(label)
        .dropdown_caret(true)
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            let menu = options.iter().fold(menu, |menu, option| {
                let checked = option == &selected;
                let option_name = option.to_string();
                let target_app = app.clone();
                menu.item(
                    PopupMenuItem::new(option.clone())
                        .checked(checked)
                        .on_click(move |_, window, application| {
                            dispatch_setting(
                                &target_app,
                                AppCommand::AssignTheme {
                                    mode,
                                    name: option_name.clone(),
                                },
                                window,
                                application,
                            );
                        }),
                )
            });
            menu.max_h(px(280.0)).scrollable(true)
        })
        .into_any_element()
}

fn render_setting_row(
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    muted_foreground: gpui_kit::Hsla,
    control: impl IntoElement,
) -> AnyElement {
    let mut label_column = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            Label::new(title.into())
                .text_sm()
                .font_weight(FontWeight::MEDIUM),
        );
    if let Some(description) = description {
        label_column = label_column.child(
            Label::new(description)
                .text_xs()
                .text_color(muted_foreground),
        );
    }

    div()
        .w_full()
        .min_h(px(36.0))
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(label_column)
        .child(div().flex_shrink_0().child(control))
        .into_any_element()
}
