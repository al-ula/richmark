//! Resolves gpui-kit theme files independently from the active light and dark assignments.

#[cfg(not(target_family = "wasm"))]
use super::commands::AppCommand;
use super::commands::{ThemeChoice, ThemeSelection, ThemeSettingsSnapshot};
#[cfg(not(target_family = "wasm"))]
use crate::RichmarkApp;
use gpui_kit::component::{Theme, ThemeConfig, ThemeMode, ThemeRegistry, ThemeSet};
#[cfg(not(target_family = "wasm"))]
use gpui_kit::component::{WindowExt as _, notification::Notification};
use gpui_kit::{App, Global, SharedString, WindowAppearance};
#[cfg(not(target_family = "wasm"))]
use gpui_kit::{AppContext as _, Context, Window};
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

#[cfg(not(target_family = "wasm"))]
impl RichmarkApp {
    /// Opens a native file dialog to import a gpui-kit theme-set JSON file.
    pub fn prompt_import_theme(&mut self, window: &mut Window, context: &mut Context<Self>) {
        let receiver = context.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import theme JSON".into()),
        });
        let window_handle = window.window_handle();
        context
            .spawn(async move |weak_app, async_app| {
                let selection = match receiver.await {
                    Ok(Ok(Some(paths))) => paths,
                    Ok(Ok(None)) => return,
                    Ok(Err(error)) => {
                        eprintln!("richmark: theme import dialog failed: {error}");
                        return;
                    }
                    Err(error) => {
                        eprintln!("richmark: theme import dialog cancelled unexpectedly: {error}");
                        return;
                    }
                };
                let Some(path) = selection.into_iter().next() else {
                    return;
                };
                let read_result = async_app
                    .background_executor()
                    .spawn(async move { std::fs::read_to_string(&path) })
                    .await;
                let update_result =
                    async_app.update_window(window_handle, |_root, window, application| {
                        match read_result {
                            Ok(json) => {
                                if let Some(entity) = weak_app.upgrade() {
                                    let outcome = entity.update(application, |app, context| {
                                        app.dispatch_command_in_window(
                                            AppCommand::ImportThemeJson(json),
                                            window,
                                            context,
                                        )
                                    });
                                    if outcome == CommandOutcome::RejectedByPolicy {
                                        window.push_notification(
                                            Notification::error("Invalid theme JSON file."),
                                            application,
                                        );
                                    }
                                    window.refresh();
                                }
                            }
                            Err(error) => {
                                eprintln!("richmark: failed to read theme file: {error}");
                                window.push_notification(
                                    Notification::error("Could not read the selected theme file."),
                                    application,
                                );
                            }
                        }
                    });
                if let Err(error) = update_result {
                    eprintln!("richmark: failed to apply imported theme: {error}");
                }
            })
            .detach();
    }
}
