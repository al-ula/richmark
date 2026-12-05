//! Resolves gpui-kit theme files independently from the active light and dark assignments.

use super::commands::{
    AppCommand, ThemeChoice, ThemeSelection, ThemeSettings, ThemeSettingsSnapshot,
};
use crate::RichmarkApp;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::group_box::{GroupBox, GroupBoxVariants as _};
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::separator::Separator;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, Theme, ThemeConfig, ThemeMode, ThemeRegistry,
    ThemeSet, WindowExt as _,
};
use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, Entity, FontWeight, Global, IntoElement,
    ParentElement as _, SharedString, Styled as _, WeakEntity, Window, WindowAppearance, div, px,
};
use gpui_rich::model::command::CommandOutcome;
use std::collections::HashMap;
use std::rc::Rc;

// Kit's registry is keyed by name alone. Keep variant families here so its
// registry observer cannot replace our active palette with a different variant.
#[derive(Default)]
struct ThemeCatalog {
    by_name: HashMap<SharedString, ThemeVariants>,
}

impl Global for ThemeCatalog {}

#[derive(Default)]
struct ThemeVariants {
    light: Option<Rc<ThemeConfig>>,
    dark: Option<Rc<ThemeConfig>>,
}

impl ThemeVariants {
    fn for_slot(&self, mode: ThemeMode) -> Option<&Rc<ThemeConfig>> {
        match mode {
            ThemeMode::Light => self.light.as_ref().or(self.dark.as_ref()),
            ThemeMode::Dark => self.dark.as_ref().or(self.light.as_ref()),
        }
    }
}

impl ThemeCatalog {
    fn insert(&mut self, config: Rc<ThemeConfig>) -> bool {
        let variants = self.by_name.entry(config.name.clone()).or_default();
        let slot = match config.mode {
            ThemeMode::Light => &mut variants.light,
            ThemeMode::Dark => &mut variants.dark,
        };
        if slot.is_some() {
            return false;
        }
        *slot = Some(config);
        true
    }

    fn import(&mut self, themes: ThemeSet) -> bool {
        let mut inserted = false;
        for config in themes.themes {
            inserted |= self.insert(Rc::new(config));
        }
        inserted
    }

    fn resolve(&self, name: &str) -> Option<(&SharedString, &ThemeVariants)> {
        self.by_name.get_key_value(name)
    }

    #[cfg(not(target_family = "wasm"))]
    fn resolve_case_insensitive(&self, name: &str) -> Option<(&SharedString, &ThemeVariants)> {
        if let Some(exact) = self.by_name.get_key_value(name) {
            return Some(exact);
        }
        self.by_name
            .iter()
            .find(|(candidate, _)| candidate.as_ref().eq_ignore_ascii_case(name))
    }

    fn choices(&self) -> Vec<ThemeChoice> {
        let mut configs: Vec<_> = self
            .by_name
            .values()
            .flat_map(|variants| [&variants.light, &variants.dark].into_iter().flatten())
            .collect();
        configs.sort_by_cached_key(|config| {
            (
                !config.is_default,
                config.mode,
                config.name.to_lowercase(),
                config.name.clone(),
            )
        });
        configs
            .into_iter()
            .map(|config| ThemeChoice {
                name: config.name.clone(),
                mode: config.mode,
            })
            .collect()
    }
}

struct ThemePreferences {
    selection: ThemeSelection,
    system_mode: ThemeMode,
    light: SharedString,
    dark: SharedString,
}

impl Global for ThemePreferences {}

impl ThemePreferences {
    fn effective_mode(&self) -> ThemeMode {
        match self.selection {
            ThemeSelection::Auto => self.system_mode,
            ThemeSelection::Light => ThemeMode::Light,
            ThemeSelection::Dark => ThemeMode::Dark,
        }
    }
}

/// Registers gpui-kit's bundled theme sets after `gpui_kit::init`.
///
/// The files are unmodified from gpui-kit 0.10.0, commit
/// `f697c3133d55c64fa8a5b67926147fb3dadd276d`, under `themes/`.
pub fn register_bundled_themes(context: &mut App) {
    let registry = ThemeRegistry::global(context);
    let mut catalog = ThemeCatalog::default();
    catalog.insert(Rc::clone(registry.default_light_theme()));
    catalog.insert(Rc::clone(registry.default_dark_theme()));
    let preferences = ThemePreferences {
        selection: ThemeSelection::Auto,
        system_mode: ThemeMode::Light,
        light: registry.default_light_theme().name.clone(),
        dark: registry.default_dark_theme().name.clone(),
    };
    for json in [
        include_str!("../../themes/adventure.json"),
        include_str!("../../themes/alduin.json"),
        include_str!("../../themes/asciinema.json"),
        include_str!("../../themes/aurora.json"),
        include_str!("../../themes/ayu.json"),
        include_str!("../../themes/catppuccin.json"),
        include_str!("../../themes/everforest.json"),
        include_str!("../../themes/fahrenheit.json"),
        include_str!("../../themes/flexoki.json"),
        include_str!("../../themes/gruvbox.json"),
        include_str!("../../themes/harper.json"),
        include_str!("../../themes/hybrid.json"),
        include_str!("../../themes/jellybeans.json"),
        include_str!("../../themes/kibble.json"),
        include_str!("../../themes/macos-classic.json"),
        include_str!("../../themes/mellifluous.json"),
        include_str!("../../themes/molokai.json"),
        include_str!("../../themes/solarized.json"),
        include_str!("../../themes/spaceduck.json"),
        include_str!("../../themes/tokyonight.json"),
        include_str!("../../themes/twilight.json"),
    ] {
        match serde_json::from_str(json) {
            Ok(themes) => {
                catalog.import(themes);
            }
            Err(error) => {
                #[cfg(target_family = "wasm")]
                log::error!("richmark: failed to register bundled theme: {error}");
                #[cfg(not(target_family = "wasm"))]
                eprintln!("richmark: failed to register bundled theme: {error}");
            }
        }
    }
    context.set_global(catalog);
    context.set_global(preferences);
}

pub(crate) fn load_persisted_themes_and_settings(
    settings: &super::persistence::AppSettings,
    context: &mut App,
) {
    for json in super::persistence::load_imported_themes() {
        match serde_json::from_str::<ThemeSet>(&json) {
            Ok(themes) => {
                context.global_mut::<ThemeCatalog>().import(themes);
            }
            Err(error) => {
                #[cfg(target_family = "wasm")]
                log::warn!("richmark: failed to load persisted theme: {error}");
                #[cfg(not(target_family = "wasm"))]
                eprintln!("richmark: failed to load persisted theme: {error}");
            }
        }
    }

    let light_name = settings.light_theme.as_deref().and_then(|name| {
        context
            .global::<ThemeCatalog>()
            .resolve(name)
            .map(|(canonical, _)| canonical.clone())
    });
    let dark_name = settings.dark_theme.as_deref().and_then(|name| {
        context
            .global::<ThemeCatalog>()
            .resolve(name)
            .map(|(canonical, _)| canonical.clone())
    });

    let preferences = context.global_mut::<ThemePreferences>();
    preferences.selection = settings.theme_selection;
    if let Some(light_name) = light_name {
        preferences.light = light_name;
    }
    if let Some(dark_name) = dark_name {
        preferences.dark = dark_name;
    }
    refresh_theme(context);
}

pub(crate) fn current_preferences(context: &App) -> (ThemeSelection, String, String) {
    let preferences = context.global::<ThemePreferences>();
    (
        preferences.selection,
        preferences.light.to_string(),
        preferences.dark.to_string(),
    )
}

pub(crate) fn follow_appearance(appearance: WindowAppearance, context: &mut App) {
    let mode = ThemeMode::from(appearance);
    if context.global::<ThemePreferences>().system_mode != mode {
        context.global_mut::<ThemePreferences>().system_mode = mode;
        refresh_theme(context);
    }
}

pub(crate) fn import(json: &str, context: &mut App) -> CommandOutcome {
    let themes: ThemeSet = match serde_json::from_str(json) {
        Ok(themes) => themes,
        Err(error) => {
            #[cfg(target_family = "wasm")]
            log::warn!("richmark: invalid theme JSON: {error}");
            #[cfg(not(target_family = "wasm"))]
            eprintln!("richmark: invalid theme JSON: {error}");
            return CommandOutcome::RejectedByPolicy;
        }
    };

    let name_hint = themes
        .themes
        .first()
        .map(|config| config.name.to_string())
        .unwrap_or_else(|| "imported-theme".to_owned());

    if context.global_mut::<ThemeCatalog>().import(themes) {
        super::persistence::save_imported_theme(&name_hint, json);
        refresh_theme(context);
        CommandOutcome::Executed
    } else {
        CommandOutcome::NoOp
    }
}

pub(crate) fn assign(mode: ThemeMode, name: &str, context: &mut App) -> CommandOutcome {
    let Some((name, _)) = context.global::<ThemeCatalog>().resolve(name) else {
        return CommandOutcome::RejectedByPolicy;
    };
    let name = name.clone();
    let preferences = context.global_mut::<ThemePreferences>();
    let slot = match mode {
        ThemeMode::Light => &mut preferences.light,
        ThemeMode::Dark => &mut preferences.dark,
    };
    if *slot == name {
        return CommandOutcome::NoOp;
    }
    *slot = name;
    if preferences.effective_mode() == mode {
        refresh_theme(context);
    }
    CommandOutcome::Executed
}

pub(crate) fn set_selection(selection: ThemeSelection, context: &mut App) -> CommandOutcome {
    let preferences = context.global_mut::<ThemePreferences>();
    if preferences.selection == selection {
        return CommandOutcome::NoOp;
    }
    preferences.selection = selection;
    refresh_theme(context);
    CommandOutcome::Executed
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn apply_cli_theme(
    appearance: Option<ThemeSelection>,
    theme_name: Option<&str>,
    context: &mut App,
) -> Result<(), String> {
    if let Some(selection) = appearance {
        set_selection(selection, context);
    }

    let Some(requested_name) = theme_name else {
        return Ok(());
    };

    let Some(canonical_name) = context
        .global::<ThemeCatalog>()
        .resolve_case_insensitive(requested_name)
        .map(|(name, _)| name.clone())
    else {
        return Err(format!("unknown theme '{requested_name}'"));
    };

    match appearance {
        Some(ThemeSelection::Light) => {
            assign(ThemeMode::Light, &canonical_name, context);
        }
        Some(ThemeSelection::Dark) => {
            assign(ThemeMode::Dark, &canonical_name, context);
        }
        Some(ThemeSelection::Auto) | None => {
            assign(ThemeMode::Light, &canonical_name, context);
            assign(ThemeMode::Dark, &canonical_name, context);
        }
    }
    Ok(())
}

fn refresh_theme(context: &mut App) {
    let preferences = context.global::<ThemePreferences>();
    let mode = preferences.effective_mode();
    let name = match mode {
        ThemeMode::Light => &preferences.light,
        ThemeMode::Dark => &preferences.dark,
    };
    let Some(config) = context
        .global::<ThemeCatalog>()
        .resolve(name)
        .and_then(|(_, variants)| variants.for_slot(mode))
        .cloned()
    else {
        return;
    };
    let theme = Theme::global(context);
    let active = match theme.mode {
        ThemeMode::Light => &theme.light_theme,
        ThemeMode::Dark => &theme.dark_theme,
    };
    if !Rc::ptr_eq(active, &config) {
        apply_theme(&config, context);
    }
}

pub(crate) fn snapshot(context: &App) -> ThemeSettingsSnapshot {
    let preferences = context.global::<ThemePreferences>();
    ThemeSettingsSnapshot {
        selection: preferences.selection,
        system_mode: preferences.system_mode,
        mode: preferences.effective_mode(),
        light: preferences.light.clone(),
        dark: preferences.dark.clone(),
        available: context.global::<ThemeCatalog>().choices(),
    }
}

fn apply_theme(config: &Rc<ThemeConfig>, context: &mut App) {
    let registry = ThemeRegistry::global(context);
    let default = Rc::clone(match config.mode {
        ThemeMode::Light => registry.default_light_theme(),
        ThemeMode::Dark => registry.default_dark_theme(),
    });
    Theme::update(context, |theme| {
        // Kit applies optional fields on top of the current theme. Start with the
        // destination defaults so a sparse file doesn't inherit the previous theme.
        let defaults = Theme::default();
        theme.font_family = defaults.font_family;
        theme.font_size = defaults.font_size;
        theme.mono_font_family = defaults.mono_font_family;
        theme.mono_font_size = defaults.mono_font_size;
        theme.radius = defaults.radius;
        theme.radius_lg = defaults.radius_lg;
        theme.window_radius = defaults.window_radius;
        theme.shadow = defaults.shadow;
        theme.highlight_theme = defaults.highlight_theme;
        theme.apply_config(&default);
        if !Rc::ptr_eq(config, &default) {
            theme.apply_config(config);
        }
    });
}

struct ThemeSettingsDraft {
    selection: ThemeSelection,
    light: SharedString,
    dark: SharedString,
}

impl ThemeSettingsDraft {
    fn from_snapshot(snapshot: &ThemeSettingsSnapshot) -> Self {
        Self {
            selection: snapshot.selection,
            light: snapshot.light.clone(),
            dark: snapshot.dark.clone(),
        }
    }

    fn matches(&self, snapshot: &ThemeSettingsSnapshot) -> bool {
        self.selection == snapshot.selection
            && self.light == snapshot.light
            && self.dark == snapshot.dark
    }
}

/// Opens the modal settings dialog for choosing appearance mode and light/dark themes.
pub(crate) fn open_settings_dialog(
    app: WeakEntity<RichmarkApp>,
    initial_snapshot: ThemeSettingsSnapshot,
    window: &mut Window,
    context: &mut App,
) {
    if window.has_active_dialog(context) {
        return;
    }

    let draft = context.new(|_| ThemeSettingsDraft::from_snapshot(&initial_snapshot));

    window.open_dialog(context, move |dialog, _window, context| {
        let Some(app_entity) = app.upgrade() else {
            return dialog;
        };
        let snapshot = app_entity.read(context).query(ThemeSettings, context);
        let current = draft.read(context);
        let has_changes = !current.matches(&snapshot);
        let selected_mode = current.selection;
        let selected_light = current.light.clone();
        let selected_dark = current.dark.clone();

        let selection_index = match selected_mode {
            ThemeSelection::Auto => 0,
            ThemeSelection::Light => 1,
            ThemeSelection::Dark => 2,
        };
        let mode_description: Option<SharedString> = match selected_mode {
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
            theme_options_for_slot(&snapshot.available, ThemeMode::Light, &selected_light);
        let dark_options =
            theme_options_for_slot(&snapshot.available, ThemeMode::Dark, &selected_dark);

        let selection_draft = draft.clone();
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
                selection_draft.update(application, |draft, _context| {
                    draft.selection = selection;
                });
                window.refresh();
            })
            .child(Tab::new().label("Auto"))
            .child(Tab::new().label("Light"))
            .child(Tab::new().label("Dark"));

        let light_picker = render_theme_picker(
            "theme-light-picker",
            ThemeMode::Light,
            selected_light,
            light_options,
            draft.clone(),
        );
        let dark_picker = render_theme_picker(
            "theme-dark-picker",
            ThemeMode::Dark,
            selected_dark,
            dark_options,
            draft.clone(),
        );

        let apply_app = app.clone();
        let apply_draft_entity = draft.clone();
        let save_app = app.clone();
        let save_draft_entity = draft.clone();

        let muted_foreground = context.theme().muted_foreground;

        dialog
            .title("Settings")
            .w(px(480.0))
            .centered()
            .overlay_closable(false)
            .child(
                GroupBox::new()
                    .outline()
                    .title("Appearance")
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
                    )),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("settings-apply")
                            .outline()
                            .label("Apply")
                            .disabled(!has_changes)
                            .on_click(move |_, window, application| {
                                apply_draft(&apply_app, &apply_draft_entity, window, application);
                                window.refresh();
                            }),
                    )
                    .child(
                        Button::new("settings-save")
                            .primary()
                            .label("Save")
                            .on_click(move |_, window, application| {
                                apply_draft(&save_app, &save_draft_entity, window, application);
                                window.close_dialog(application);
                            }),
                    ),
            )
    });
}

fn apply_draft(
    app: &WeakEntity<RichmarkApp>,
    draft: &Entity<ThemeSettingsDraft>,
    window: &mut Window,
    application: &mut App,
) {
    let Some(entity) = app.upgrade() else {
        return;
    };
    let (selection, light, dark) = {
        let draft = draft.read(application);
        (
            draft.selection,
            draft.light.to_string(),
            draft.dark.to_string(),
        )
    };
    entity.update(application, |app, context| {
        app.dispatch_command_in_window(
            AppCommand::AssignTheme {
                mode: ThemeMode::Light,
                name: light,
            },
            window,
            context,
        );
        app.dispatch_command_in_window(
            AppCommand::AssignTheme {
                mode: ThemeMode::Dark,
                name: dark,
            },
            window,
            context,
        );
        app.dispatch_command_in_window(AppCommand::SetThemeSelection(selection), window, context);
    });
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
    draft: Entity<ThemeSettingsDraft>,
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
                let option_name = option.clone();
                let draft = draft.clone();
                menu.item(
                    PopupMenuItem::new(option.clone())
                        .checked(checked)
                        .on_click(move |_, window, application| {
                            draft.update(application, |draft, _context| match mode {
                                ThemeMode::Light => draft.light = option_name.clone(),
                                ThemeMode::Dark => draft.dark = option_name.clone(),
                            });
                            window.refresh();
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
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(label_column)
        .child(div().flex_shrink_0().child(control))
        .into_any_element()
}
