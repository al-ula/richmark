//! Reusable setting control widgets (steppers, font pickers, theme pickers, margin controls).

use super::catalog::dispatch_setting;
use crate::RichmarkApp;
use crate::app::commands::{AppCommand, LaunchBehavior, ThemeChoice};
use crate::app::presentation::MarginPreset;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, ThemeMode};
use gpui_kit::{
    Anchor, AnyElement, App, FontWeight, IntoElement, ParentElement as _, SharedString,
    Styled as _, WeakEntity, Window, div, px,
};
use gpui_rich::model::style::Edges;

/// Renders the custom four-edge margin stepper strip beneath the Margins preset row.
pub(super) fn render_custom_margins_strip(
    margins: Edges,
    app: &WeakEntity<RichmarkApp>,
    context: &App,
) -> AnyElement {
    let muted_foreground = context.theme().muted_foreground;
    type EdgeUpdater = fn(Edges, f32) -> Edges;
    let edges: [(&'static str, f32, EdgeUpdater); 4] = [
        ("Top", margins.top, |mut e, v| {
            e.top = v;
            e
        }),
        ("Right", margins.right, |mut e, v| {
            e.right = v;
            e
        }),
        ("Bottom", margins.bottom, |mut e, v| {
            e.bottom = v;
            e
        }),
        ("Left", margins.left, |mut e, v| {
            e.left = v;
            e
        }),
    ];

    let mut row = div()
        .w_full()
        .px(px(14.0))
        .pb(px(10.0))
        .flex()
        .items_center()
        .justify_between()
        .gap_2();

    for (label, value, updater) in edges {
        let dec_app = app.clone();
        let inc_app = app.clone();
        let cell = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(Label::new(label).text_xs().text_color(muted_foreground))
            .child(render_stepper(
                SharedString::from(format!("settings-margin-{label}")),
                format!("{:.0}pt", value),
                value <= 0.01,
                value >= 288.0 - 0.01,
                move |window, application| {
                    let next = updater(margins, (value - 6.0).max(0.0));
                    dispatch_setting(&dec_app, AppCommand::SetMargins(next), window, application);
                },
                move |window, application| {
                    let next = updater(margins, (value + 6.0).min(288.0));
                    dispatch_setting(&inc_app, AppCommand::SetMargins(next), window, application);
                },
            ));
        row = row.child(cell);
    }

    row.into_any_element()
}

const LAUNCH_BEHAVIOR_OPTIONS: [(LaunchBehavior, &str); 3] = [
    (LaunchBehavior::RestoreSession, "Restore session"),
    (LaunchBehavior::NewDocument, "New document"),
    (LaunchBehavior::EmptyWindow, "Empty window"),
];

pub(super) fn render_launch_behavior_picker(
    current: LaunchBehavior,
    app: WeakEntity<RichmarkApp>,
) -> AnyElement {
    let label = LAUNCH_BEHAVIOR_OPTIONS
        .iter()
        .find_map(|(behavior, text)| (*behavior == current).then_some(*text))
        .unwrap_or("Restore session");
    Button::new("settings-launch-behavior")
        .outline()
        .small()
        .max_w(px(170.0))
        .label(label)
        .dropdown_caret(true)
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            LAUNCH_BEHAVIOR_OPTIONS
                .into_iter()
                .fold(menu, |menu, (behavior, text)| {
                    let checked = behavior == current;
                    let target_app = app.clone();
                    menu.item(PopupMenuItem::new(text).checked(checked).on_click(
                        move |_, window, application| {
                            dispatch_setting(
                                &target_app,
                                AppCommand::SetLaunchBehavior(behavior),
                                window,
                                application,
                            );
                        },
                    ))
                })
        })
        .into_any_element()
}

pub(super) fn render_margin_preset_picker(
    margins: Edges,
    app: WeakEntity<RichmarkApp>,
) -> AnyElement {
    let current = MarginPreset::from_edges(margins);
    Button::new("settings-margins-preset")
        .outline()
        .small()
        .max_w(px(150.0))
        .label(current.label())
        .dropdown_caret(true)
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            MarginPreset::NAMED.into_iter().fold(menu, |menu, preset| {
                let checked = preset == current;
                let target_app = app.clone();
                menu.item(
                    PopupMenuItem::new(preset.label())
                        .checked(checked)
                        .on_click(move |_, window, application| {
                            if let Some(edges) = preset.edges_pt() {
                                dispatch_setting(
                                    &target_app,
                                    AppCommand::SetMargins(edges),
                                    window,
                                    application,
                                );
                            }
                        }),
                )
            })
        })
        .into_any_element()
}

pub(super) fn collect_available_fonts(window: &Window) -> Vec<SharedString> {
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

pub(super) fn render_font_picker(
    id: &'static str,
    selected: Option<&str>,
    available_fonts: &[SharedString],
    app: WeakEntity<RichmarkApp>,
    build_command: fn(Option<String>) -> AppCommand,
) -> AnyElement {
    let label: SharedString = selected
        .map(|name| SharedString::from(name.to_owned()))
        .unwrap_or_else(|| SharedString::from("Default"));
    let selected_owned = selected.map(str::to_owned);
    let options = available_fonts.to_vec();

    Button::new(id)
        .outline()
        .small()
        .max_w(px(190.0))
        .label(label)
        .dropdown_caret(true)
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            let default_app = app.clone();
            let mut menu = menu.item(
                PopupMenuItem::new("Default")
                    .checked(selected_owned.is_none())
                    .on_click(move |_, window, application| {
                        dispatch_setting(&default_app, build_command(None), window, application);
                    }),
            );
            for option in &options {
                let checked = selected_owned.as_deref() == Some(option.as_ref());
                let option_name = option.to_string();
                let target_app = app.clone();
                menu = menu.item(
                    PopupMenuItem::new(option.clone())
                        .checked(checked)
                        .on_click(move |_, window, application| {
                            dispatch_setting(
                                &target_app,
                                build_command(Some(option_name.clone())),
                                window,
                                application,
                            );
                        }),
                );
            }
            menu.max_h(px(280.0)).scrollable(true)
        })
        .into_any_element()
}

pub(super) fn render_stepper(
    id_prefix: impl Into<SharedString>,
    value_label: String,
    disable_dec: bool,
    disable_inc: bool,
    on_dec: impl Fn(&mut Window, &mut App) + 'static,
    on_inc: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let prefix = id_prefix.into();
    div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .child(
            Button::new(SharedString::from(format!("{prefix}-dec")))
                .outline()
                .xsmall()
                .icon(IconName::Minus)
                .disabled(disable_dec)
                .on_click(move |_, window, application| on_dec(window, application)),
        )
        .child(
            div().min_w(px(46.0)).flex().justify_center().child(
                Label::new(value_label)
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM),
            ),
        )
        .child(
            Button::new(SharedString::from(format!("{prefix}-inc")))
                .outline()
                .xsmall()
                .icon(IconName::Plus)
                .disabled(disable_inc)
                .on_click(move |_, window, application| on_inc(window, application)),
        )
        .into_any_element()
}

pub(super) fn theme_options_for_slot(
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

pub(super) fn render_theme_picker(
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
        .max_w(px(190.0))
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

pub(super) fn format_pt(value: f32) -> String {
    if (value - value.round()).abs() < 0.05 {
        format!("{:.0} pt", value.round())
    } else {
        format!("{:.1} pt", value)
    }
}
