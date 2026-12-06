//! Declarative catalog and per-item search index for the Settings dialog.

use crate::RichmarkApp;
use crate::app::commands::{
    ActiveStatusMetric, AppCommand, CollapsibleHeadings, FooterVisible, HardBreakMarkersVisible,
    SoftBreaksVisible, ThemeChoice, ThemeSelection, ThemeSettings, ThemeSettingsSnapshot,
};
use crate::app::persistence::AppSettings;
use crate::document_tab::StatusMetric;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, ThemeMode};
use gpui_kit::{
    Anchor, AnyElement, App, FontWeight, IntoElement, ParentElement as _, SharedString,
    Styled as _, WeakEntity, Window, div, px,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SettingsCategory {
    #[default]
    Appearance,
    Editor,
}

impl SettingsCategory {
    pub(super) const ALL: [Self; 2] = [Self::Appearance, Self::Editor];

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Editor => "Editor",
        }
    }

    pub(super) const fn sections(self) -> &'static [SettingsSection] {
        match self {
            Self::Appearance => &[SettingsSection::Theme, SettingsSection::Interface],
            Self::Editor => &[SettingsSection::LineBreaks, SettingsSection::Structure],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SettingsSection {
    Theme,
    Interface,
    LineBreaks,
    Structure,
}

impl SettingsSection {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Theme => "Theme",
            Self::Interface => "Interface",
            Self::LineBreaks => "Line Breaks",
            Self::Structure => "Structure",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SettingId {
    ThemeMode,
    LightTheme,
    DarkTheme,
    #[cfg(not(target_family = "wasm"))]
    ThemeDirectory,
    StatusBar,
    StatusBarMetric,
    SoftBreaks,
    HardBreakMarkers,
    CollapsibleHeadings,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct SettingItem {
    pub(super) id: SettingId,
    pub(super) category: SettingsCategory,
    pub(super) section: SettingsSection,
    pub(super) title: &'static str,
    pub(super) keywords: &'static str,
}

pub(super) const SETTING_ITEMS: &[SettingItem] = &[
    SettingItem {
        id: SettingId::ThemeMode,
        category: SettingsCategory::Appearance,
        section: SettingsSection::Theme,
        title: "Mode",
        keywords: "theme appearance dark light auto system color scheme",
    },
    SettingItem {
        id: SettingId::LightTheme,
        category: SettingsCategory::Appearance,
        section: SettingsSection::Theme,
        title: "Light theme",
        keywords: "theme palette light colors preset",
    },
    SettingItem {
        id: SettingId::DarkTheme,
        category: SettingsCategory::Appearance,
        section: SettingsSection::Theme,
        title: "Dark theme",
        keywords: "theme palette dark colors preset",
    },
    #[cfg(not(target_family = "wasm"))]
    SettingItem {
        id: SettingId::ThemeDirectory,
        category: SettingsCategory::Appearance,
        section: SettingsSection::Theme,
        title: "Theme directory",
        keywords: "custom themes folder json files open",
    },
    SettingItem {
        id: SettingId::StatusBar,
        category: SettingsCategory::Appearance,
        section: SettingsSection::Interface,
        title: "Status bar",
        keywords: "footer bottom bar visibility show hide",
    },
    SettingItem {
        id: SettingId::StatusBarMetric,
        category: SettingsCategory::Appearance,
        section: SettingsSection::Interface,
        title: "Status bar metric",
        keywords: "footer words characters count counter both",
    },
    SettingItem {
        id: SettingId::SoftBreaks,
        category: SettingsCategory::Editor,
        section: SettingsSection::LineBreaks,
        title: "Soft breaks",
        keywords: "newline line break wrap paragraph rich mode",
    },
    SettingItem {
        id: SettingId::HardBreakMarkers,
        category: SettingsCategory::Editor,
        section: SettingsSection::LineBreaks,
        title: "Hard break markers",
        keywords: "newline symbol invisible whitespace glyph pilcrow",
    },
    SettingItem {
        id: SettingId::CollapsibleHeadings,
        category: SettingsCategory::Editor,
        section: SettingsSection::Structure,
        title: "Collapsible headings",
        keywords: "fold outline chevron sections headings toggle",
    },
];

pub(super) struct SettingsSnapshot {
    pub(super) theme: ThemeSettingsSnapshot,
    pub(super) footer_visible: bool,
    pub(super) status_metric: StatusMetric,
    pub(super) soft_breaks_visible: bool,
    pub(super) hard_break_markers_visible: bool,
    pub(super) collapsible_headings: bool,
}

impl SettingsSnapshot {
    pub(super) fn read(app: &RichmarkApp, context: &App) -> Self {
        Self {
            theme: app.query(ThemeSettings, context),
            footer_visible: app.query(FooterVisible, context),
            status_metric: app.query(ActiveStatusMetric, context),
            soft_breaks_visible: app.query(SoftBreaksVisible, context),
            hard_break_markers_visible: app.query(HardBreakMarkersVisible, context),
            collapsible_headings: app.query(CollapsibleHeadings, context),
        }
    }

    pub(super) fn is_modified(&self, id: SettingId) -> bool {
        let defaults = AppSettings::default();
        match id {
            SettingId::ThemeMode => self.theme.selection != defaults.theme_selection,
            SettingId::LightTheme => self.theme.light != self.theme.default_light,
            SettingId::DarkTheme => self.theme.dark != self.theme.default_dark,
            #[cfg(not(target_family = "wasm"))]
            SettingId::ThemeDirectory => false,
            SettingId::StatusBar => self.footer_visible != defaults.footer_visible,
            SettingId::StatusBarMetric => self.status_metric != defaults.status_metric,
            SettingId::SoftBreaks => self.soft_breaks_visible != defaults.soft_breaks_visible,
            SettingId::HardBreakMarkers => {
                self.hard_break_markers_visible != defaults.hard_break_markers_visible
            }
            SettingId::CollapsibleHeadings => {
                self.collapsible_headings != defaults.collapsible_headings
            }
        }
    }

    pub(super) fn has_any_modification(&self) -> bool {
        SETTING_ITEMS.iter().any(|item| self.is_modified(item.id))
    }

    pub(super) fn reset_command(&self, id: SettingId) -> Option<AppCommand> {
        let defaults = AppSettings::default();
        match id {
            SettingId::ThemeMode => Some(AppCommand::SetThemeSelection(defaults.theme_selection)),
            SettingId::LightTheme => Some(AppCommand::AssignTheme {
                mode: ThemeMode::Light,
                name: self.theme.default_light.to_string(),
            }),
            SettingId::DarkTheme => Some(AppCommand::AssignTheme {
                mode: ThemeMode::Dark,
                name: self.theme.default_dark.to_string(),
            }),
            #[cfg(not(target_family = "wasm"))]
            SettingId::ThemeDirectory => None,
            SettingId::StatusBar => Some(AppCommand::SetFooterVisible(defaults.footer_visible)),
            SettingId::StatusBarMetric => Some(AppCommand::SetStatusMetric(defaults.status_metric)),
            SettingId::SoftBreaks => Some(AppCommand::SetSoftBreaksVisible(
                defaults.soft_breaks_visible,
            )),
            SettingId::HardBreakMarkers => Some(AppCommand::SetHardBreakMarkersVisible(
                defaults.hard_break_markers_visible,
            )),
            SettingId::CollapsibleHeadings => Some(AppCommand::SetCollapsibleHeadings(
                defaults.collapsible_headings,
            )),
        }
    }
}

/// Returns true when every whitespace-separated term in `query` matches this individual item.
pub(super) fn matches_item(item: &SettingItem, query: &str) -> bool {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return true;
    }
    let haystack = format!(
        "{} {} {} {}",
        item.title,
        item.keywords,
        item.section.label(),
        item.category.label()
    )
    .to_lowercase();
    trimmed
        .split_whitespace()
        .all(|term| haystack.contains(&term.to_lowercase()))
}

pub(super) fn count_category_matches(category: SettingsCategory, query: &str) -> usize {
    SETTING_ITEMS
        .iter()
        .filter(|item| item.category == category && matches_item(item, query))
        .count()
}

pub(super) fn render_setting_item_row(
    item: &SettingItem,
    snapshot: &SettingsSnapshot,
    app: &WeakEntity<RichmarkApp>,
    context: &App,
) -> AnyElement {
    let muted_foreground = context.theme().muted_foreground;
    let subtitle = item_subtitle(item.id, snapshot);
    let control = render_setting_control(item.id, snapshot, app);
    let reset_button = if snapshot.is_modified(item.id) {
        snapshot.reset_command(item.id).map(|command| {
            let reset_app = app.clone();
            let id = format!("settings-reset-{:?}", item.id);
            Button::new(SharedString::from(id))
                .ghost()
                .xsmall()
                .icon(IconName::Undo2)
                .tooltip("Reset to default")
                .on_click(move |_, window, application| {
                    dispatch_setting_command(&reset_app, &command, window, application);
                })
        })
    } else {
        None
    };

    let mut title_row = div().flex().items_center().gap_1().child(
        Label::new(item.title)
            .text_sm()
            .font_weight(FontWeight::MEDIUM),
    );
    if let Some(button) = reset_button {
        title_row = title_row.child(button);
    }

    let mut label_column = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(title_row);
    if let Some(description) = subtitle {
        label_column = label_column.child(
            Label::new(description)
                .text_xs()
                .text_color(muted_foreground),
        );
    }

    div()
        .w_full()
        .min_h(px(44.0))
        .px(px(14.0))
        .py(px(8.0))
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(label_column)
        .child(div().flex_shrink_0().child(control))
        .into_any_element()
}

fn item_subtitle(id: SettingId, snapshot: &SettingsSnapshot) -> Option<SharedString> {
    match id {
        SettingId::ThemeMode => match snapshot.theme.selection {
            ThemeSelection::Auto => Some(
                format!(
                    "System: {}",
                    match snapshot.theme.system_mode {
                        ThemeMode::Light => "Light",
                        ThemeMode::Dark => "Dark",
                    }
                )
                .into(),
            ),
            ThemeSelection::Light | ThemeSelection::Dark => None,
        },
        _ => None,
    }
}

fn render_setting_control(
    id: SettingId,
    snapshot: &SettingsSnapshot,
    app: &WeakEntity<RichmarkApp>,
) -> AnyElement {
    match id {
        SettingId::ThemeMode => {
            let selection_index = match snapshot.theme.selection {
                ThemeSelection::Auto => 0,
                ThemeSelection::Light => 1,
                ThemeSelection::Dark => 2,
            };
            let target_app = app.clone();
            TabBar::new("theme-selection-tabs")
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
                        &target_app,
                        AppCommand::SetThemeSelection(selection),
                        window,
                        application,
                    );
                })
                .child(Tab::new().label("Auto"))
                .child(Tab::new().label("Light"))
                .child(Tab::new().label("Dark"))
                .into_any_element()
        }
        SettingId::LightTheme => {
            let options = theme_options_for_slot(
                &snapshot.theme.available,
                ThemeMode::Light,
                &snapshot.theme.light,
            );
            render_theme_picker(
                "theme-light-picker",
                ThemeMode::Light,
                snapshot.theme.light.clone(),
                options,
                app.clone(),
            )
        }
        SettingId::DarkTheme => {
            let options = theme_options_for_slot(
                &snapshot.theme.available,
                ThemeMode::Dark,
                &snapshot.theme.dark,
            );
            render_theme_picker(
                "theme-dark-picker",
                ThemeMode::Dark,
                snapshot.theme.dark.clone(),
                options,
                app.clone(),
            )
        }
        #[cfg(not(target_family = "wasm"))]
        SettingId::ThemeDirectory => {
            let target_app = app.clone();
            Button::new("settings-open-theme-directory")
                .outline()
                .small()
                .label("Open")
                .on_click(move |_, window, application| {
                    dispatch_setting(
                        &target_app,
                        AppCommand::OpenThemeDirectory,
                        window,
                        application,
                    );
                })
                .into_any_element()
        }
        SettingId::StatusBar => {
            let target_app = app.clone();
            Switch::new("settings-status-bar")
                .small()
                .checked(snapshot.footer_visible)
                .on_change(move |checked: &bool, window, application| {
                    dispatch_setting(
                        &target_app,
                        AppCommand::SetFooterVisible(*checked),
                        window,
                        application,
                    );
                })
                .into_any_element()
        }
        SettingId::StatusBarMetric => {
            let metric_index = match snapshot.status_metric {
                StatusMetric::Words => 0,
                StatusMetric::Characters => 1,
                StatusMetric::WordsAndCharacters => 2,
            };
            let target_app = app.clone();
            TabBar::new("settings-status-metric")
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
                        &target_app,
                        AppCommand::SetStatusMetric(metric),
                        window,
                        application,
                    );
                })
                .child(Tab::new().label("Words"))
                .child(Tab::new().label("Chars"))
                .child(Tab::new().label("Both"))
                .into_any_element()
        }
        SettingId::SoftBreaks => {
            let target_app = app.clone();
            Switch::new("settings-soft-breaks")
                .small()
                .checked(snapshot.soft_breaks_visible)
                .on_change(move |checked: &bool, window, application| {
                    dispatch_setting(
                        &target_app,
                        AppCommand::SetSoftBreaksVisible(*checked),
                        window,
                        application,
                    );
                })
                .into_any_element()
        }
        SettingId::HardBreakMarkers => {
            let target_app = app.clone();
            Switch::new("settings-hard-break-markers")
                .small()
                .checked(snapshot.hard_break_markers_visible)
                .on_change(move |checked: &bool, window, application| {
                    dispatch_setting(
                        &target_app,
                        AppCommand::SetHardBreakMarkersVisible(*checked),
                        window,
                        application,
                    );
                })
                .into_any_element()
        }
        SettingId::CollapsibleHeadings => {
            let target_app = app.clone();
            Switch::new("settings-collapsible-headings")
                .small()
                .checked(snapshot.collapsible_headings)
                .on_change(move |checked: &bool, window, application| {
                    dispatch_setting(
                        &target_app,
                        AppCommand::SetCollapsibleHeadings(*checked),
                        window,
                        application,
                    );
                })
                .into_any_element()
        }
    }
}

pub(super) fn dispatch_setting(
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

fn dispatch_setting_command(
    app: &WeakEntity<RichmarkApp>,
    command: &AppCommand,
    window: &mut Window,
    application: &mut App,
) {
    let cloned = match command {
        AppCommand::SetThemeSelection(selection) => AppCommand::SetThemeSelection(*selection),
        AppCommand::AssignTheme { mode, name } => AppCommand::AssignTheme {
            mode: *mode,
            name: name.clone(),
        },
        AppCommand::SetFooterVisible(visible) => AppCommand::SetFooterVisible(*visible),
        AppCommand::SetStatusMetric(metric) => AppCommand::SetStatusMetric(*metric),
        AppCommand::SetSoftBreaksVisible(visible) => AppCommand::SetSoftBreaksVisible(*visible),
        AppCommand::SetHardBreakMarkersVisible(visible) => {
            AppCommand::SetHardBreakMarkersVisible(*visible)
        }
        AppCommand::SetCollapsibleHeadings(enabled) => AppCommand::SetCollapsibleHeadings(*enabled),
        _ => return,
    };
    dispatch_setting(app, cloned, window, application);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_indexes_individual_items_not_only_sections() {
        let matched: Vec<SettingId> = SETTING_ITEMS
            .iter()
            .filter(|item| matches_item(item, "soft"))
            .map(|item| item.id)
            .collect();
        assert_eq!(matched, vec![SettingId::SoftBreaks]);

        let keyword_matched: Vec<SettingId> = SETTING_ITEMS
            .iter()
            .filter(|item| matches_item(item, "words"))
            .map(|item| item.id)
            .collect();
        assert_eq!(keyword_matched, vec![SettingId::StatusBarMetric]);

        let multi_term: Vec<SettingId> = SETTING_ITEMS
            .iter()
            .filter(|item| matches_item(item, "dark palette"))
            .map(|item| item.id)
            .collect();
        assert_eq!(multi_term, vec![SettingId::DarkTheme]);
    }
}
