//! Resolves gpui-kit theme files independently from the active light and dark assignments.

#[cfg(not(target_family = "wasm"))]
mod watcher;

#[cfg(not(target_family = "wasm"))]
pub(crate) use self::watcher::{ThemeDirectoryWatcher, spawn_theme_watch_task};
use super::commands::{ThemeChoice, ThemeSelection, ThemeSettingsSnapshot};
use gpui_kit::component::{Theme, ThemeConfig, ThemeMode, ThemeRegistry, ThemeSet};
use gpui_kit::{App, Global, SharedString, WindowAppearance};
use gpui_rich::model::command::CommandOutcome;
use std::collections::HashMap;
use std::rc::Rc;

// Kit's registry is keyed by name alone. Keep variant families here so its
// registry observer cannot replace our active palette with a different variant.
#[derive(Default)]
struct ThemeCatalog {
    #[cfg(not(target_family = "wasm"))]
    bundled: Vec<Rc<ThemeConfig>>,
    by_name: HashMap<SharedString, ThemeVariants>,
    #[cfg(not(target_family = "wasm"))]
    last_directory_payloads: Vec<String>,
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
    fn insert_bundled(&mut self, config: Rc<ThemeConfig>) -> bool {
        #[cfg(not(target_family = "wasm"))]
        {
            if self.insert(Rc::clone(&config)) {
                self.bundled.push(config);
                true
            } else {
                false
            }
        }
        #[cfg(target_family = "wasm")]
        {
            self.insert(config)
        }
    }

    fn import_bundled(&mut self, themes: ThemeSet) -> bool {
        let mut inserted = false;
        for config in themes.themes {
            inserted |= self.insert_bundled(Rc::new(config));
        }
        inserted
    }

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

    #[cfg(not(target_family = "wasm"))]
    fn reload_custom_payloads(&mut self, payloads: Vec<String>) -> bool {
        if self.last_directory_payloads == payloads {
            return false;
        }
        self.last_directory_payloads = payloads;
        self.by_name.clear();
        let bundled = self.bundled.clone();
        for config in bundled {
            self.insert(config);
        }
        let payloads = self.last_directory_payloads.clone();
        for json in &payloads {
            match serde_json::from_str::<ThemeSet>(json) {
                Ok(themes) => {
                    self.import(themes);
                }
                Err(error) => {
                    eprintln!("richmark: failed to load theme from directory: {error}");
                }
            }
        }
        true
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
    ui_font_family: Option<SharedString>,
    ui_font_size_px: Option<f32>,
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
    catalog.insert_bundled(Rc::clone(registry.default_light_theme()));
    catalog.insert_bundled(Rc::clone(registry.default_dark_theme()));
    let preferences = ThemePreferences {
        selection: ThemeSelection::Auto,
        system_mode: ThemeMode::Light,
        light: registry.default_light_theme().name.clone(),
        dark: registry.default_dark_theme().name.clone(),
        ui_font_family: None,
        ui_font_size_px: None,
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
                catalog.import_bundled(themes);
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
    #[cfg(not(target_family = "wasm"))]
    {
        let payloads = super::persistence::load_imported_themes();
        context
            .global_mut::<ThemeCatalog>()
            .reload_custom_payloads(payloads);
    }
    #[cfg(target_family = "wasm")]
    for json in super::persistence::load_imported_themes() {
        match serde_json::from_str::<ThemeSet>(&json) {
            Ok(themes) => {
                context.global_mut::<ThemeCatalog>().import(themes);
            }
            Err(error) => {
                log::warn!("richmark: failed to load persisted theme: {error}");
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

    let presentation = settings.presentation.clone().normalized();
    let preferences = context.global_mut::<ThemePreferences>();
    preferences.selection = settings.theme_selection;
    if let Some(light_name) = light_name {
        preferences.light = light_name;
    }
    if let Some(dark_name) = dark_name {
        preferences.dark = dark_name;
    }
    preferences.ui_font_family = presentation.ui_font_family.map(SharedString::from);
    preferences.ui_font_size_px = presentation.ui_font_size_px;
    refresh_theme(context);
}

pub(crate) fn set_ui_font_overrides(
    family: Option<String>,
    size_px: Option<f32>,
    context: &mut App,
) {
    let next_family = family.map(SharedString::from);
    let preferences = context.global_mut::<ThemePreferences>();
    if preferences.ui_font_family == next_family && preferences.ui_font_size_px == size_px {
        return;
    }
    preferences.ui_font_family = next_family;
    preferences.ui_font_size_px = size_px;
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

pub(crate) fn import(json: &str, persist: bool, context: &mut App) -> CommandOutcome {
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
        if persist {
            super::persistence::save_imported_theme(&name_hint, json);
        }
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

pub(crate) fn reset_to_defaults(context: &mut App) -> CommandOutcome {
    let registry = ThemeRegistry::global(context);
    let default_light = registry.default_light_theme().name.clone();
    let default_dark = registry.default_dark_theme().name.clone();
    let preferences = context.global_mut::<ThemePreferences>();
    if preferences.selection == ThemeSelection::Auto
        && preferences.light == default_light
        && preferences.dark == default_dark
    {
        return CommandOutcome::NoOp;
    }
    preferences.selection = ThemeSelection::Auto;
    preferences.light = default_light;
    preferences.dark = default_dark;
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

#[cfg(not(target_family = "wasm"))]
pub(crate) fn reload_directory_themes(context: &mut App) -> bool {
    let payloads = super::persistence::load_imported_themes();
    let changed = context
        .global_mut::<ThemeCatalog>()
        .reload_custom_payloads(payloads);
    if changed {
        refresh_theme(context);
    }
    changed
}

fn refresh_theme(context: &mut App) {
    let preferences = context.global::<ThemePreferences>();
    let mode = preferences.effective_mode();
    let name = match mode {
        ThemeMode::Light => &preferences.light,
        ThemeMode::Dark => &preferences.dark,
    };
    let config = context
        .global::<ThemeCatalog>()
        .resolve(name)
        .and_then(|(_, variants)| variants.for_slot(mode))
        .cloned()
        .unwrap_or_else(|| {
            let registry = ThemeRegistry::global(context);
            Rc::clone(match mode {
                ThemeMode::Light => registry.default_light_theme(),
                ThemeMode::Dark => registry.default_dark_theme(),
            })
        });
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
    let registry = ThemeRegistry::global(context);
    let default_light = registry.default_light_theme().name.clone();
    let default_dark = registry.default_dark_theme().name.clone();
    let preferences = context.global::<ThemePreferences>();
    ThemeSettingsSnapshot {
        selection: preferences.selection,
        system_mode: preferences.system_mode,
        mode: preferences.effective_mode(),
        light: preferences.light.clone(),
        dark: preferences.dark.clone(),
        default_light,
        default_dark,
        available: context.global::<ThemeCatalog>().choices(),
    }
}

fn apply_theme(config: &Rc<ThemeConfig>, context: &mut App) {
    let registry = ThemeRegistry::global(context);
    let default = Rc::clone(match config.mode {
        ThemeMode::Light => registry.default_light_theme(),
        ThemeMode::Dark => registry.default_dark_theme(),
    });
    let (ui_font_family, ui_font_size_px) = {
        let preferences = context.global::<ThemePreferences>();
        (
            preferences.ui_font_family.clone(),
            preferences.ui_font_size_px,
        )
    };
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
        if let Some(family) = ui_font_family {
            theme.font_family = family;
        }
        if let Some(size_px) = ui_font_size_px {
            theme.font_size = gpui_kit::px(size_px);
        }
    });
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;

    fn theme_set_json(name: &str, mode: &str) -> String {
        format!(r#"{{"name":"{name}","themes":[{{"name":"{name}","mode":"{mode}"}}]}}"#)
    }

    #[test]
    fn reload_custom_payloads_adds_and_removes_themes_while_keeping_bundled() {
        let mut catalog = ThemeCatalog::default();
        let bundled: ThemeSet =
            serde_json::from_str(&theme_set_json("Bundled Light", "light")).expect("bundled json");
        assert!(catalog.import_bundled(bundled));

        let custom_light = theme_set_json("Studio Light", "light");
        let custom_dark = theme_set_json("Studio Dark", "dark");
        assert!(catalog.reload_custom_payloads(vec![custom_light.clone(), custom_dark.clone()]));
        assert!(catalog.resolve("Bundled Light").is_some());
        assert!(catalog.resolve("Studio Light").is_some());
        assert!(catalog.resolve("Studio Dark").is_some());

        // Identical payloads do not trigger a redundant reload.
        assert!(!catalog.reload_custom_payloads(vec![custom_light.clone(), custom_dark]));

        // Removing a file removes its theme from the catalog while preserving bundled themes.
        assert!(catalog.reload_custom_payloads(vec![custom_light]));
        assert!(catalog.resolve("Bundled Light").is_some());
        assert!(catalog.resolve("Studio Light").is_some());
        assert!(catalog.resolve("Studio Dark").is_none());
    }
}
