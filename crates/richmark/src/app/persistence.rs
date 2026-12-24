//! Persistent application settings, session state, imported themes, and crash recovery.
//!
//! Native targets store JSON files atomically under the OS config and state directories.
//! WebAssembly targets store settings, imported themes, and open workspace tab contents
//! in `window.localStorage`.

#[cfg(not(target_family = "wasm"))]
mod native;
mod session;
#[cfg(target_family = "wasm")]
mod web;
#[cfg(not(target_family = "wasm"))]
mod worker;

use super::commands::{LaunchBehavior, SidebarPanel, ThemeSelection, WindowDecorationsMode};
use super::presentation::PresentationSettings;
use crate::document_tab::StatusMetric;
use crate::frontmatter::{FrontmatterCardView, FrontmatterDisplayMode};
use crate::storage::{DocumentLocation, StorageLocation, VfsPath};
use gpui_kit::{Bounds, Point, Size, WindowBounds, px};
#[cfg(not(target_family = "wasm"))]
pub use native::SessionLock;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[cfg(not(target_family = "wasm"))]
use std::collections::HashSet;
use std::path::PathBuf;

/// Current JSON schema version for persisted Richmark files.
pub const SCHEMA_VERSION: u32 = 1;

/// Maximum number of recent files or recent directories retained in `state.json`.
pub const MAX_RECENT_ITEMS: usize = 20;

const MIN_WINDOW_WIDTH: f32 = 320.0;
const MIN_WINDOW_HEIGHT: f32 = 240.0;

/// User-editable application preferences stored in `settings.json` (or `localStorage` on web).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// Schema version for forward compatibility.
    pub version: u32,
    /// Light, dark, or system-following theme selection policy.
    pub theme_selection: ThemeSelection,
    /// Assigned theme name for the light appearance slot.
    pub light_theme: Option<String>,
    /// Assigned theme name for the dark appearance slot.
    pub dark_theme: Option<String>,
    /// Whether the bottom status bar is visible.
    pub footer_visible: bool,
    /// Whether the tab bar remains visible when only one tab is open.
    pub always_show_tab_bar: bool,
    /// Window decoration preference (server-side or client-side) on Linux.
    pub window_decorations: WindowDecorationsMode,
    /// Whether soft line breaks display as visible line breaks in Rich mode.
    pub soft_breaks_visible: bool,
    /// Whether Markdown hard line break markers display in Rich mode.
    pub hard_break_markers_visible: bool,
    /// Whether headings can be collapsed in Rich mode.
    pub collapsible_headings: bool,
    /// How YAML/TOML frontmatter is displayed in Rich mode.
    pub frontmatter_display: FrontmatterDisplayMode,
    /// Default body view for expanded frontmatter cards.
    pub frontmatter_view: FrontmatterCardView,
    /// Active document metric shown in the footer status bar.
    pub status_metric: StatusMetric,
    /// Startup behavior when launching a primary session.
    pub launch_behavior: LaunchBehavior,
    /// Whether launching with a file or folder skips restoring the previous session.
    pub launch_targets_override_session: bool,
    /// Document layout, margins, typography, and font preferences.
    pub presentation: PresentationSettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            version: SCHEMA_VERSION,
            theme_selection: ThemeSelection::Auto,
            light_theme: None,
            dark_theme: None,
            footer_visible: true,
            always_show_tab_bar: false,
            window_decorations: WindowDecorationsMode::default(),
            soft_breaks_visible: false,
            hard_break_markers_visible: false,
            collapsible_headings: true,
            frontmatter_display: FrontmatterDisplayMode::default(),
            frontmatter_view: FrontmatterCardView::default(),
            status_metric: StatusMetric::default(),
            launch_behavior: LaunchBehavior::default(),
            launch_targets_override_session: true,
            presentation: PresentationSettings::default(),
        }
    }
}

/// User keybinding overrides stored in `keymap.json` (or `localStorage` on web).
///
/// Keys are stable action identifiers (such as `"richmark::ToggleSidebar"` or
/// `"rich_document::ToggleBold"`). Each entry maps to the active keystroke chords
/// for that action, where an empty list explicitly unbinds the action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeymapConfig {
    /// Schema version for forward compatibility.
    pub version: u32,
    /// Sparse per-action keystroke overrides.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub bindings: BTreeMap<String, Vec<String>>,
}

impl Default for KeymapConfig {
    fn default() -> Self {
        Self {
            version: SCHEMA_VERSION,
            bindings: BTreeMap::new(),
        }
    }
}

/// Window presentation mode saved in `state.json`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowMode {
    #[default]
    Windowed,
    Maximized,
    Fullscreen,
}

/// Persisted window geometry and presentation mode.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub mode: WindowMode,
}

impl WindowState {
    /// Extracts serializable geometry from GPUI's [`WindowBounds`].
    pub fn from_window_bounds(bounds: WindowBounds) -> Self {
        let (mode, rect) = match bounds {
            WindowBounds::Windowed(rect) => (WindowMode::Windowed, rect),
            WindowBounds::Maximized(rect) => (WindowMode::Maximized, rect),
            WindowBounds::Fullscreen(rect) => (WindowMode::Fullscreen, rect),
        };
        Self {
            x: f32::from(rect.origin.x),
            y: f32::from(rect.origin.y),
            width: f32::from(rect.size.width),
            height: f32::from(rect.size.height),
            mode,
        }
    }

    /// Converts persisted geometry back into GPUI's [`WindowBounds`] if dimensions are valid.
    pub fn to_window_bounds(self) -> Option<WindowBounds> {
        if !self.x.is_finite()
            || !self.y.is_finite()
            || !self.width.is_finite()
            || !self.height.is_finite()
            || self.width < MIN_WINDOW_WIDTH
            || self.height < MIN_WINDOW_HEIGHT
        {
            return None;
        }
        let rect = Bounds::new(
            Point::new(px(self.x), px(self.y)),
            Size::new(px(self.width), px(self.height)),
        );
        Some(match self.mode {
            WindowMode::Windowed => WindowBounds::Windowed(rect),
            WindowMode::Maximized => WindowBounds::Maximized(rect),
            WindowMode::Fullscreen => WindowBounds::Fullscreen(rect),
        })
    }
}

/// Persisted collapsible sidebar visibility and active panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SidebarState {
    pub open: bool,
    pub panel: SidebarPanel,
}

/// Persisted open directory location and expanded subdirectories.
///
/// Deserializes both the unified `{ location, expanded }` schema and the legacy desktop
/// `{ root, expanded }` format transparently.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DirectoryState {
    pub location: StorageLocation,
    #[serde(default)]
    pub expanded: Vec<VfsPath>,
}

impl<'de> Deserialize<'de> for DirectoryState {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum CompatDirectoryState {
            Unified {
                location: StorageLocation,
                #[serde(default)]
                expanded: Vec<VfsPath>,
            },
            LegacyNative {
                root: PathBuf,
                #[serde(default)]
                expanded: Vec<PathBuf>,
            },
        }

        match CompatDirectoryState::deserialize(deserializer)? {
            CompatDirectoryState::Unified { location, expanded } => Ok(Self { location, expanded }),
            CompatDirectoryState::LegacyNative { root, expanded } => {
                let expanded_vfs = expanded
                    .into_iter()
                    .filter_map(|path| {
                        let stripped = path.strip_prefix(&root).ok()?;
                        VfsPath::from_relative_os_path(stripped)
                            .ok()
                            .filter(|vfs| !vfs.is_root())
                    })
                    .collect();
                Ok(Self {
                    location: StorageLocation::Native { path: root },
                    expanded: expanded_vfs,
                })
            }
        }
    }
}

/// Persisted native desktop tab reference.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedTab {
    pub path: Option<PathBuf>,
    pub title: Option<String>,
    pub is_preview: bool,
    pub source_revealed: bool,
    pub recovery_id: Option<String>,
}

/// Persisted WebAssembly workspace tab.
///
/// Tabs backed by `WebStorage` omit `source` and `saved_source` when clean so document contents
/// are not duplicated against `localStorage`'s quota.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WebWorkspaceTab {
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<DocumentLocation>,
    pub dirty: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub saved_source: String,
    pub is_untitled: bool,
    pub is_preview: bool,
    pub source_revealed: bool,
    pub read_only: bool,
    pub is_binary: bool,
}

/// Machine-local session and window state stored in `state.json` (or `localStorage` on web).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppState {
    pub version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowState>,
    pub sidebar: SidebarState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub directory: Option<DirectoryState>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<PersistedTab>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub workspace_tabs: Vec<WebWorkspaceTab>,
    /// Distinguishes a workspace with zero tabs from older state without restorable documents.
    pub empty_workspace: bool,
    pub active_tab_index: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recent_files: Vec<PathBuf>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recent_directories: Vec<PathBuf>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            version: SCHEMA_VERSION,
            window: None,
            sidebar: SidebarState::default(),
            directory: None,
            tabs: Vec::new(),
            workspace_tabs: Vec::new(),
            empty_workspace: false,
            active_tab_index: 0,
            recent_files: Vec::new(),
            recent_directories: Vec::new(),
        }
    }
}

/// Unsaved buffer snapshot stored under `recovery/` on native targets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoverySnapshot {
    pub version: u32,
    pub id: String,
    pub path: Option<PathBuf>,
    pub title: String,
    pub source: String,
    pub is_untitled: bool,
}

/// Inserts `path` at the front of `list`, removing duplicates and capping at [`MAX_RECENT_ITEMS`].
pub fn record_recent_path(list: &mut Vec<PathBuf>, path: PathBuf) {
    list.retain(|existing| existing != &path);
    list.insert(0, path);
    list.truncate(MAX_RECENT_ITEMS);
}

/// Builds a filesystem-safe stem for a persisted theme JSON file.
pub fn sanitize_theme_filename(raw_name: &str) -> String {
    let mut sanitized = String::with_capacity(raw_name.len());
    let mut previous_dash = false;
    for character in raw_name.chars() {
        if character.is_ascii_alphanumeric() {
            sanitized.push(character.to_ascii_lowercase());
            previous_dash = false;
        } else if !previous_dash && !sanitized.is_empty() {
            sanitized.push('-');
            previous_dash = true;
        }
    }
    let trimmed = sanitized.trim_matches('-');
    if trimmed.is_empty() {
        "imported-theme".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Loads persisted imported themes and applies saved theme preferences to the app globals.
pub fn apply_persisted_themes_and_settings(settings: &AppSettings, context: &mut gpui_kit::App) {
    super::theme_settings::load_persisted_themes_and_settings(settings, context);
}

/// Loads persisted user settings, falling back to defaults when missing or invalid.
pub fn load_settings() -> AppSettings {
    #[cfg(not(target_family = "wasm"))]
    {
        native::load_settings()
    }
    #[cfg(target_family = "wasm")]
    {
        web::load_settings()
    }
}

/// Persists user settings to storage.
pub fn save_settings(settings: &AppSettings) {
    #[cfg(not(target_family = "wasm"))]
    {
        native::save_settings(settings);
    }
    #[cfg(target_family = "wasm")]
    {
        web::save_settings(settings);
    }
}

/// Loads persisted user keymap overrides, falling back to defaults when missing or invalid.
pub fn load_keymap() -> KeymapConfig {
    #[cfg(not(target_family = "wasm"))]
    {
        native::load_keymap()
    }
    #[cfg(target_family = "wasm")]
    {
        web::load_keymap()
    }
}

/// Persists user settings asynchronously on native targets or to `localStorage` on web.
pub fn save_settings_async(settings: AppSettings) {
    #[cfg(not(target_family = "wasm"))]
    {
        worker::enqueue_settings(settings);
    }
    #[cfg(target_family = "wasm")]
    {
        web::save_settings(&settings);
    }
}

/// Persists user keymap overrides asynchronously on native targets or to `localStorage` on web.
pub fn save_keymap_async(keymap: KeymapConfig) {
    #[cfg(not(target_family = "wasm"))]
    {
        worker::enqueue_keymap(keymap);
    }
    #[cfg(target_family = "wasm")]
    {
        web::save_keymap(&keymap);
    }
}

/// Persists user keymap overrides to `keymap.json` (or `localStorage` on web).
pub fn save_keymap(keymap: &KeymapConfig) {
    #[cfg(not(target_family = "wasm"))]
    {
        native::save_keymap(keymap);
    }
    #[cfg(target_family = "wasm")]
    {
        web::save_keymap(keymap);
    }
}

/// Ensures `keymap.json` exists under the native config directory and returns its path.
#[cfg(not(target_family = "wasm"))]
pub fn ensure_keymap_file(keymap: &KeymapConfig) -> std::io::Result<PathBuf> {
    native::ensure_keymap_file(keymap)
}

/// Loads persisted session state, falling back to defaults when missing or invalid.
pub fn load_state() -> AppState {
    #[cfg(not(target_family = "wasm"))]
    {
        native::load_state()
    }
    #[cfg(target_family = "wasm")]
    {
        web::load_state()
    }
}

/// Persists session state to storage.
pub fn save_state(state: &AppState) {
    #[cfg(not(target_family = "wasm"))]
    {
        native::save_state(state);
    }
    #[cfg(target_family = "wasm")]
    {
        web::save_state(state);
    }
}

/// Resolves the native themes directory path under the OS config directory.
#[cfg(not(target_family = "wasm"))]
pub fn themes_dir() -> Option<PathBuf> {
    native::themes_dir()
}

/// Ensures the native themes directory exists and returns its path.
#[cfg(not(target_family = "wasm"))]
pub fn ensure_themes_dir() -> std::io::Result<PathBuf> {
    native::ensure_themes_dir()
}

/// Loads all persisted user-imported theme JSON payloads.
pub fn load_imported_themes() -> Vec<String> {
    #[cfg(not(target_family = "wasm"))]
    {
        native::load_imported_themes()
    }
    #[cfg(target_family = "wasm")]
    {
        web::load_imported_themes()
    }
}

/// Persists a validated user-imported theme JSON payload.
pub fn save_imported_theme(name_hint: &str, json: &str) {
    #[cfg(not(target_family = "wasm"))]
    {
        native::save_imported_theme(name_hint, json);
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = name_hint;
        web::save_imported_theme(json);
    }
}

/// Loads a single crash-recovery snapshot by identifier on native targets.
#[cfg(not(target_family = "wasm"))]
pub fn load_recovery_snapshot(id: &str) -> Option<RecoverySnapshot> {
    native::load_recovery_snapshot(id)
}

/// Writes a crash-recovery snapshot atomically on native targets.
#[cfg(not(target_family = "wasm"))]
pub fn save_recovery_snapshot(snapshot: &RecoverySnapshot) {
    native::save_recovery_snapshot(snapshot);
}

/// Removes a crash-recovery snapshot when its tab is saved or closed.
#[cfg(not(target_family = "wasm"))]
pub fn remove_recovery_snapshot(id: &str) {
    native::remove_recovery_snapshot(id);
}

/// Deletes any stale recovery files whose IDs are not present in `active_ids`.
#[cfg(not(target_family = "wasm"))]
pub fn prune_recovery_snapshots(active_ids: &HashSet<String>) {
    native::prune_recovery_snapshots(active_ids);
}

/// Which parts of native persisted session state should be restored on startup.
#[cfg(not(target_family = "wasm"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) struct NativeRestorePlan {
    pub restore_session: bool,
    pub restore_directory: bool,
}

/// Resolves whether a native startup restores the previous session and open directory.
#[cfg(not(target_family = "wasm"))]
pub(in crate::app) fn resolve_native_restore_plan(
    launch_behavior: LaunchBehavior,
    launch_targets_override_session: bool,
    has_launch_files: bool,
    has_launch_directory: bool,
) -> NativeRestorePlan {
    let has_launch_targets = has_launch_files || has_launch_directory;
    let restore_session = launch_behavior == LaunchBehavior::RestoreSession
        && !(has_launch_targets && launch_targets_override_session);
    NativeRestorePlan {
        restore_session,
        restore_directory: restore_session && !has_launch_directory,
    }
}

/// Attempts to claim exclusive ownership of the persisted native desktop session.
///
/// Returns `None` when another live Richmark process already holds the lock.
#[cfg(not(target_family = "wasm"))]
pub fn try_acquire_session_lock() -> Option<SessionLock> {
    native::try_acquire_session_lock()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_defaults() {
        let defaults: AppSettings = serde_json::from_str("{}").expect("empty object defaults");
        assert_eq!(defaults, AppSettings::default());

        let custom = AppSettings {
            version: SCHEMA_VERSION,
            theme_selection: ThemeSelection::Dark,
            light_theme: Some("Solarized Light".to_owned()),
            dark_theme: Some("Catppuccin Mocha".to_owned()),
            footer_visible: false,
            always_show_tab_bar: true,
            window_decorations: WindowDecorationsMode::Client,
            soft_breaks_visible: true,
            hard_break_markers_visible: true,
            collapsible_headings: false,
            frontmatter_display: FrontmatterDisplayMode::Collapsed,
            frontmatter_view: FrontmatterCardView::Source,
            status_metric: StatusMetric::WordsAndCharacters,
            launch_behavior: LaunchBehavior::EmptyWindow,
            launch_targets_override_session: false,
            presentation: PresentationSettings::default(),
        };
        let encoded = serde_json::to_string(&custom).expect("serialize settings");
        let decoded: AppSettings = serde_json::from_str(&encoded).expect("deserialize settings");
        assert_eq!(decoded, custom);
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn native_restore_plan_respects_launch_target_override() {
        assert_eq!(
            resolve_native_restore_plan(LaunchBehavior::RestoreSession, true, false, false),
            NativeRestorePlan {
                restore_session: true,
                restore_directory: true,
            }
        );
        assert_eq!(
            resolve_native_restore_plan(LaunchBehavior::RestoreSession, true, true, false),
            NativeRestorePlan {
                restore_session: false,
                restore_directory: false,
            }
        );
        assert_eq!(
            resolve_native_restore_plan(LaunchBehavior::RestoreSession, true, false, true),
            NativeRestorePlan {
                restore_session: false,
                restore_directory: false,
            }
        );
        assert_eq!(
            resolve_native_restore_plan(LaunchBehavior::RestoreSession, false, true, false),
            NativeRestorePlan {
                restore_session: true,
                restore_directory: true,
            }
        );
        assert_eq!(
            resolve_native_restore_plan(LaunchBehavior::RestoreSession, false, false, true),
            NativeRestorePlan {
                restore_session: true,
                restore_directory: false,
            }
        );
        for behavior in [LaunchBehavior::NewDocument, LaunchBehavior::EmptyWindow] {
            assert_eq!(
                resolve_native_restore_plan(behavior, false, false, false),
                NativeRestorePlan {
                    restore_session: false,
                    restore_directory: false,
                }
            );
        }
    }

    #[test]
    fn state_and_window_bounds_validation() {
        let invalid = WindowState {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 80.0,
            mode: WindowMode::Windowed,
        };
        assert!(invalid.to_window_bounds().is_none());

        let valid = WindowState {
            x: 40.0,
            y: 50.0,
            width: 1200.0,
            height: 820.0,
            mode: WindowMode::Maximized,
        };
        let gpui_bounds = valid.to_window_bounds().expect("valid bounds");
        assert_eq!(WindowState::from_window_bounds(gpui_bounds), valid);
    }

    #[test]
    fn recent_path_deduplicates_and_caps() {
        let mut recent = Vec::new();
        for index in 0..(MAX_RECENT_ITEMS + 5) {
            record_recent_path(&mut recent, PathBuf::from(format!("/tmp/file-{index}.md")));
        }
        assert_eq!(recent.len(), MAX_RECENT_ITEMS);
        assert_eq!(
            recent.first(),
            Some(&PathBuf::from(format!(
                "/tmp/file-{}.md",
                MAX_RECENT_ITEMS + 4
            )))
        );

        let repeated = PathBuf::from(format!("/tmp/file-{}.md", MAX_RECENT_ITEMS));
        record_recent_path(&mut recent, repeated.clone());
        assert_eq!(recent.len(), MAX_RECENT_ITEMS);
        assert_eq!(recent.first(), Some(&repeated));
        assert_eq!(recent.iter().filter(|path| *path == &repeated).count(), 1);
    }

    #[test]
    fn sanitize_theme_filename_handles_symbols() {
        assert_eq!(
            sanitize_theme_filename("Catppuccin Mocha (Custom)!"),
            "catppuccin-mocha-custom"
        );
        assert_eq!(sanitize_theme_filename("   ///   "), "imported-theme");
    }
}
