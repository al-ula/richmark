//! WebAssembly `localStorage` persistence for settings, imported themes, and open workspace tabs.

use super::{AppSettings, AppState, KeymapConfig, SCHEMA_VERSION};
use serde::Serialize;
use serde::de::DeserializeOwned;
use web_sys::Storage;

const SETTINGS_KEY: &str = "richmark.v1.settings";
const KEYMAP_KEY: &str = "richmark.v1.keymap";
const STATE_KEY: &str = "richmark.v1.state";
const THEMES_KEY: &str = "richmark.v1.themes";

fn local_storage() -> Option<Storage> {
    let window = web_sys::window()?;
    match window.local_storage() {
        Ok(storage) => storage,
        Err(error) => {
            log::warn!("richmark: localStorage is unavailable: {error:?}");
            None
        }
    }
}

fn read_json<T: DeserializeOwned>(key: &str) -> Option<T> {
    let storage = local_storage()?;
    let raw = match storage.get_item(key) {
        Ok(Some(raw)) => raw,
        Ok(None) => return None,
        Err(error) => {
            log::warn!("richmark: failed to read localStorage key '{key}': {error:?}");
            return None;
        }
    };
    match serde_json::from_str(&raw) {
        Ok(value) => Some(value),
        Err(error) => {
            log::warn!("richmark: failed to parse localStorage key '{key}': {error}");
            None
        }
    }
}

fn write_json<T: Serialize>(key: &str, value: &T) {
    let Some(storage) = local_storage() else {
        return;
    };
    let json = match serde_json::to_string(value) {
        Ok(json) => json,
        Err(error) => {
            log::warn!("richmark: failed to serialize localStorage key '{key}': {error}");
            return;
        }
    };
    if let Err(error) = storage.set_item(key, &json) {
        log::warn!("richmark: failed to write localStorage key '{key}': {error:?}");
    }
}

pub(super) fn load_settings() -> AppSettings {
    let Some(settings) = read_json::<AppSettings>(SETTINGS_KEY) else {
        return AppSettings::default();
    };
    if settings.version != SCHEMA_VERSION {
        log::warn!(
            "richmark: ignoring settings with unsupported schema version {}",
            settings.version
        );
        return AppSettings::default();
    }
    settings
}

pub(super) fn save_settings(settings: &AppSettings) {
    write_json(SETTINGS_KEY, settings);
}

pub(super) fn load_keymap() -> KeymapConfig {
    let Some(keymap) = read_json::<KeymapConfig>(KEYMAP_KEY) else {
        return KeymapConfig::default();
    };
    if keymap.version != SCHEMA_VERSION {
        log::warn!(
            "richmark: ignoring keymap with unsupported schema version {}",
            keymap.version
        );
        return KeymapConfig::default();
    }
    keymap
}

pub(super) fn save_keymap(keymap: &KeymapConfig) {
    write_json(KEYMAP_KEY, keymap);
}

pub(super) fn load_state() -> AppState {
    let Some(state) = read_json::<AppState>(STATE_KEY) else {
        return AppState::default();
    };
    if state.version != SCHEMA_VERSION {
        log::warn!(
            "richmark: ignoring state with unsupported schema version {}",
            state.version
        );
        return AppState::default();
    }
    state
}

pub(super) fn save_state(state: &AppState) {
    write_json(STATE_KEY, state);
}

pub(super) fn load_imported_themes() -> Vec<String> {
    read_json::<Vec<String>>(THEMES_KEY).unwrap_or_default()
}

pub(super) fn save_imported_theme(json: &str) {
    let mut themes = load_imported_themes();
    if themes.iter().any(|existing| existing == json) {
        return;
    }
    themes.push(json.to_owned());
    write_json(THEMES_KEY, &themes);
}
