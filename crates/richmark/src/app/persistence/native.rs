//! Native desktop filesystem persistence using atomic writes under OS config and state dirs.

use super::{
    AppSettings, AppState, KeymapConfig, RecoverySnapshot, SCHEMA_VERSION, sanitize_theme_filename,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::collections::HashSet;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

const APP_DIR_NAME: &str = "richmark";
const SETTINGS_FILE: &str = "settings.json";
const KEYMAP_FILE: &str = "keymap.json";
const STATE_FILE: &str = "state.json";
const SESSION_LOCK_FILE: &str = "session.lock";
const THEMES_DIR: &str = "themes";
const RECOVERY_DIR: &str = "recovery";

const CONFIG_DIR_ENV: &str = "RICHMARK_CONFIG_DIR";
const STATE_DIR_ENV: &str = "RICHMARK_STATE_DIR";

#[derive(Clone, Debug)]
struct PersistenceDirs {
    config: PathBuf,
    state: PathBuf,
}

impl PersistenceDirs {
    fn resolve() -> Option<Self> {
        let config = std::env::var_os(CONFIG_DIR_ENV)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| dirs::config_dir().map(|dir| dir.join(APP_DIR_NAME)))?;
        let state = std::env::var_os(STATE_DIR_ENV)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                dirs::state_dir()
                    .or_else(dirs::data_local_dir)
                    .map(|dir| dir.join(APP_DIR_NAME))
            })?;
        Some(Self { config, state })
    }

    fn settings_path(&self) -> PathBuf {
        self.config.join(SETTINGS_FILE)
    }

    fn keymap_path(&self) -> PathBuf {
        self.config.join(KEYMAP_FILE)
    }

    fn themes_dir(&self) -> PathBuf {
        self.config.join(THEMES_DIR)
    }

    fn state_path(&self) -> PathBuf {
        self.state.join(STATE_FILE)
    }

    fn session_lock_path(&self) -> PathBuf {
        self.state.join(SESSION_LOCK_FILE)
    }

    fn recovery_dir(&self) -> PathBuf {
        self.state.join(RECOVERY_DIR)
    }

    fn recovery_path(&self, id: &str) -> PathBuf {
        self.recovery_dir().join(format!("{id}.json"))
    }
}

/// Exclusive OS file lock held by the primary desktop process that owns `state.json` and `recovery/`.
pub struct SessionLock {
    _file: fs::File,
}

impl std::fmt::Debug for SessionLock {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SessionLock(..)")
    }
}

pub(super) fn try_acquire_session_lock() -> Option<SessionLock> {
    let dirs = PersistenceDirs::resolve()?;
    try_acquire_session_lock_in(&dirs)
}

fn try_acquire_session_lock_in(dirs: &PersistenceDirs) -> Option<SessionLock> {
    if let Err(error) = fs::create_dir_all(&dirs.state) {
        eprintln!(
            "richmark: failed to create state directory {}: {error}",
            dirs.state.display()
        );
        return None;
    }
    let path = dirs.session_lock_path();
    let file = match fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&path)
    {
        Ok(file) => file,
        Err(error) => {
            eprintln!(
                "richmark: failed to open session lock {}: {error}",
                path.display()
            );
            return None;
        }
    };
    match file.try_lock() {
        Ok(()) => Some(SessionLock { _file: file }),
        Err(fs::TryLockError::WouldBlock) => None,
        Err(fs::TryLockError::Error(error)) => {
            eprintln!(
                "richmark: failed to lock session file {}: {error}",
                path.display()
            );
            None
        }
    }
}

pub(super) fn load_settings() -> AppSettings {
    let Some(dirs) = PersistenceDirs::resolve() else {
        return AppSettings::default();
    };
    load_settings_from(&dirs)
}

pub(super) fn save_settings(settings: &AppSettings) {
    let Some(dirs) = PersistenceDirs::resolve() else {
        return;
    };
    save_settings_to(&dirs, settings);
}

pub(super) fn load_keymap() -> KeymapConfig {
    let Some(dirs) = PersistenceDirs::resolve() else {
        return KeymapConfig::default();
    };
    load_keymap_from(&dirs)
}

pub(super) fn save_keymap(keymap: &KeymapConfig) {
    let Some(dirs) = PersistenceDirs::resolve() else {
        return;
    };
    save_keymap_to(&dirs, keymap);
}

pub(super) fn ensure_keymap_file(keymap: &KeymapConfig) -> std::io::Result<PathBuf> {
    let dirs = PersistenceDirs::resolve().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "could not resolve richmark config directory",
        )
    })?;
    let path = dirs.keymap_path();
    if !path.exists() {
        write_json_atomic(&path, keymap)?;
    }
    Ok(path)
}

pub(super) fn load_state() -> AppState {
    let Some(dirs) = PersistenceDirs::resolve() else {
        return AppState::default();
    };
    load_state_from(&dirs)
}

pub(super) fn save_state(state: &AppState) {
    let Some(dirs) = PersistenceDirs::resolve() else {
        return;
    };
    save_state_to(&dirs, state);
}

pub(super) fn themes_dir() -> Option<PathBuf> {
    PersistenceDirs::resolve().map(|dirs| dirs.themes_dir())
}

pub(super) fn ensure_themes_dir() -> std::io::Result<PathBuf> {
    let dirs = PersistenceDirs::resolve().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "could not resolve richmark config directory",
        )
    })?;
    let themes_dir = dirs.themes_dir();
    fs::create_dir_all(&themes_dir)?;
    Ok(themes_dir)
}

pub(super) fn load_imported_themes() -> Vec<String> {
    let Some(dirs) = PersistenceDirs::resolve() else {
        return Vec::new();
    };
    load_imported_themes_from(&dirs)
}

pub(super) fn save_imported_theme(name_hint: &str, json: &str) {
    let Some(dirs) = PersistenceDirs::resolve() else {
        return;
    };
    save_imported_theme_to(&dirs, name_hint, json);
}

pub(super) fn load_recovery_snapshot(id: &str) -> Option<RecoverySnapshot> {
    let dirs = PersistenceDirs::resolve()?;
    load_recovery_snapshot_from(&dirs, id)
}

pub(super) fn save_recovery_snapshot(snapshot: &RecoverySnapshot) {
    let Some(dirs) = PersistenceDirs::resolve() else {
        return;
    };
    save_recovery_snapshot_to(&dirs, snapshot);
}

pub(super) fn remove_recovery_snapshot(id: &str) {
    let Some(dirs) = PersistenceDirs::resolve() else {
        return;
    };
    remove_recovery_snapshot_from(&dirs, id);
}

pub(super) fn prune_recovery_snapshots(active_ids: &HashSet<String>) {
    let Some(dirs) = PersistenceDirs::resolve() else {
        return;
    };
    prune_recovery_snapshots_in(&dirs, active_ids);
}

fn load_settings_from(dirs: &PersistenceDirs) -> AppSettings {
    let path = dirs.settings_path();
    let Some(settings) = read_json_file::<AppSettings>(&path) else {
        return AppSettings::default();
    };
    if settings.version != SCHEMA_VERSION {
        eprintln!(
            "richmark: unsupported settings schema version {} in {}",
            settings.version,
            path.display()
        );
        return AppSettings::default();
    }
    settings
}

fn save_settings_to(dirs: &PersistenceDirs, settings: &AppSettings) {
    if let Err(error) = write_json_atomic(&dirs.settings_path(), settings) {
        eprintln!("richmark: failed to save settings: {error}");
    }
}

fn load_keymap_from(dirs: &PersistenceDirs) -> KeymapConfig {
    let path = dirs.keymap_path();
    let Some(keymap) = read_json_file::<KeymapConfig>(&path) else {
        return KeymapConfig::default();
    };
    if keymap.version != SCHEMA_VERSION {
        eprintln!(
            "richmark: unsupported keymap schema version {} in {}",
            keymap.version,
            path.display()
        );
        return KeymapConfig::default();
    }
    keymap
}

fn save_keymap_to(dirs: &PersistenceDirs, keymap: &KeymapConfig) {
    if let Err(error) = write_json_atomic(&dirs.keymap_path(), keymap) {
        eprintln!("richmark: failed to save keymap: {error}");
    }
}

fn load_state_from(dirs: &PersistenceDirs) -> AppState {
    let path = dirs.state_path();
    let Some(state) = read_json_file::<AppState>(&path) else {
        return AppState::default();
    };
    if state.version != SCHEMA_VERSION {
        eprintln!(
            "richmark: unsupported state schema version {} in {}",
            state.version,
            path.display()
        );
        return AppState::default();
    }
    state
}

fn save_state_to(dirs: &PersistenceDirs, state: &AppState) {
    if let Err(error) = write_json_atomic(&dirs.state_path(), state) {
        eprintln!("richmark: failed to save state: {error}");
    }
}

fn load_imported_themes_from(dirs: &PersistenceDirs) -> Vec<String> {
    let themes_dir = dirs.themes_dir();
    let entries = match fs::read_dir(&themes_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            eprintln!(
                "richmark: failed to read themes directory {}: {error}",
                themes_dir.display()
            );
            return Vec::new();
        }
    };

    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| match entry {
            Ok(entry) => {
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) == Some("json") {
                    Some(path)
                } else {
                    None
                }
            }
            Err(error) => {
                eprintln!("richmark: failed to inspect theme directory entry: {error}");
                None
            }
        })
        .collect();
    paths.sort();

    let mut payloads = Vec::with_capacity(paths.len());
    for path in paths {
        match fs::read_to_string(&path) {
            Ok(content) => payloads.push(content),
            Err(error) => {
                eprintln!(
                    "richmark: failed to read imported theme {}: {error}",
                    path.display()
                );
            }
        }
    }
    payloads
}

fn save_imported_theme_to(dirs: &PersistenceDirs, name_hint: &str, json: &str) {
    let themes_dir = dirs.themes_dir();
    let base_name = sanitize_theme_filename(name_hint);
    let mut target_path = themes_dir.join(format!("{base_name}.json"));
    let mut suffix = 2usize;
    while target_path.exists() {
        if let Ok(existing) = fs::read_to_string(&target_path)
            && existing == json
        {
            return;
        }
        target_path = themes_dir.join(format!("{base_name}-{suffix}.json"));
        suffix += 1;
    }

    if let Err(error) = write_bytes_atomic(&target_path, json.as_bytes()) {
        eprintln!(
            "richmark: failed to save imported theme {}: {error}",
            target_path.display()
        );
    }
}

fn load_recovery_snapshot_from(dirs: &PersistenceDirs, id: &str) -> Option<RecoverySnapshot> {
    if !is_safe_recovery_id(id) {
        return None;
    }
    let path = dirs.recovery_path(id);
    let snapshot = read_json_file::<RecoverySnapshot>(&path)?;
    if snapshot.version != SCHEMA_VERSION {
        return None;
    }
    Some(snapshot)
}

fn save_recovery_snapshot_to(dirs: &PersistenceDirs, snapshot: &RecoverySnapshot) {
    if !is_safe_recovery_id(&snapshot.id) {
        return;
    }
    if let Err(error) = write_json_atomic(&dirs.recovery_path(&snapshot.id), snapshot) {
        eprintln!(
            "richmark: failed to save recovery snapshot {}: {error}",
            snapshot.id
        );
    }
}

fn remove_recovery_snapshot_from(dirs: &PersistenceDirs, id: &str) {
    if !is_safe_recovery_id(id) {
        return;
    }
    let path = dirs.recovery_path(id);
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            eprintln!(
                "richmark: failed to remove recovery snapshot {}: {error}",
                path.display()
            );
        }
    }
}

fn prune_recovery_snapshots_in(dirs: &PersistenceDirs, active_ids: &HashSet<String>) {
    let recovery_dir = dirs.recovery_dir();
    let entries = match fs::read_dir(&recovery_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            eprintln!(
                "richmark: failed to scan recovery directory {}: {error}",
                recovery_dir.display()
            );
            return;
        }
    };

    for entry in entries {
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let keep = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| active_ids.contains(stem));
        if !keep && let Err(error) = fs::remove_file(&path) {
            eprintln!(
                "richmark: failed to prune stale recovery file {}: {error}",
                path.display()
            );
        }
    }
}

fn is_safe_recovery_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn read_json_file<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            eprintln!("richmark: failed to read {}: {error}", path.display());
            return None;
        }
    };
    match serde_json::from_str(&text) {
        Ok(value) => Some(value),
        Err(error) => {
            eprintln!("richmark: failed to parse {}: {error}", path.display());
            None
        }
    }
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let json = serde_json::to_vec_pretty(value)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
    write_bytes_atomic(path, &json)
}

fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let Some(parent) = path.parent() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("target path has no parent directory: {}", path.display()),
        ));
    };
    fs::create_dir_all(parent)?;
    let mut temp_file = NamedTempFile::new_in(parent)?;
    temp_file.write_all(bytes)?;
    temp_file.as_file().sync_all()?;
    temp_file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::commands::{
        LaunchBehavior, SidebarPanel, ThemeSelection, WindowDecorationsMode,
    };
    use crate::app::persistence::{DirectoryState, PersistedTab, SidebarState};
    use crate::document_tab::StatusMetric;
    use crate::storage::{StorageLocation, VfsPath};
    use tempfile::TempDir;

    fn temp_dirs() -> (TempDir, PersistenceDirs) {
        let root = TempDir::new().expect("create temp dir");
        let dirs = PersistenceDirs {
            config: root.path().join("config"),
            state: root.path().join("state"),
        };
        (root, dirs)
    }

    #[test]
    fn native_settings_and_state_round_trip() {
        let (_temp, dirs) = temp_dirs();
        let settings = AppSettings {
            version: SCHEMA_VERSION,
            theme_selection: ThemeSelection::Light,
            light_theme: Some("Solarized Light".to_owned()),
            dark_theme: Some("Gruvbox Dark".to_owned()),
            footer_visible: false,
            always_show_tab_bar: false,
            window_decorations: WindowDecorationsMode::Server,
            soft_breaks_visible: true,
            hard_break_markers_visible: false,
            collapsible_headings: false,
            frontmatter_display: crate::frontmatter::FrontmatterDisplayMode::Hidden,
            frontmatter_view: crate::frontmatter::FrontmatterCardView::Source,
            status_metric: StatusMetric::Characters,
            launch_behavior: LaunchBehavior::NewDocument,
            launch_targets_override_session: false,
            presentation: Default::default(),
        };
        save_settings_to(&dirs, &settings);
        assert_eq!(load_settings_from(&dirs), settings);

        let state = AppState {
            version: SCHEMA_VERSION,
            window: None,
            sidebar: SidebarState {
                open: true,
                panel: SidebarPanel::Files,
            },
            directory: Some(DirectoryState {
                location: StorageLocation::Native {
                    path: PathBuf::from("/tmp/workspace"),
                },
                expanded: vec![VfsPath::parse("docs").expect("valid vfs path")],
            }),
            tabs: vec![PersistedTab {
                path: Some(PathBuf::from("/tmp/workspace/README.md")),
                title: None,
                is_preview: false,
                source_revealed: true,
                recovery_id: Some("tab-1".to_owned()),
            }],
            workspace_tabs: Vec::new(),
            empty_workspace: false,
            active_tab_index: 0,
            recent_files: vec![PathBuf::from("/tmp/workspace/README.md")],
            recent_directories: vec![PathBuf::from("/tmp/workspace")],
        };
        save_state_to(&dirs, &state);
        assert_eq!(load_state_from(&dirs), state);

        let mut keymap = KeymapConfig::default();
        keymap.bindings.insert(
            "richmark::ToggleSidebar".to_owned(),
            vec!["ctrl-b".to_owned()],
        );
        keymap
            .bindings
            .insert("rich_document::ToggleInlineCode".to_owned(), Vec::new());
        save_keymap_to(&dirs, &keymap);
        assert!(dirs.keymap_path().exists());
        assert_eq!(load_keymap_from(&dirs), keymap);
    }

    #[test]
    fn native_corrupt_files_fall_back_to_defaults() {
        let (_temp, dirs) = temp_dirs();
        fs::create_dir_all(&dirs.config).expect("create config dir");
        fs::write(dirs.settings_path(), "{ not valid json").expect("write corrupt settings");
        assert_eq!(load_settings_from(&dirs), AppSettings::default());

        fs::write(dirs.keymap_path(), "{ not valid json").expect("write corrupt keymap");
        assert_eq!(load_keymap_from(&dirs), KeymapConfig::default());

        fs::create_dir_all(&dirs.state).expect("create state dir");
        fs::write(dirs.state_path(), "{\"version\": 999}").expect("write future state");
        assert_eq!(load_state_from(&dirs), AppState::default());
    }

    #[test]
    fn native_themes_and_recovery_lifecycle() {
        let (_temp, dirs) = temp_dirs();
        let theme_json = r#"{"name":"Custom","themes":[]}"#;
        save_imported_theme_to(&dirs, "Custom Theme", theme_json);
        save_imported_theme_to(&dirs, "Custom Theme", theme_json);
        let themes = load_imported_themes_from(&dirs);
        assert_eq!(themes, vec![theme_json.to_owned()]);

        let snapshot_a = RecoverySnapshot {
            version: SCHEMA_VERSION,
            id: "tab-a".to_owned(),
            path: None,
            title: "Untitled 1".to_owned(),
            source: "unsaved draft".to_owned(),
            is_untitled: true,
        };
        let snapshot_b = RecoverySnapshot {
            version: SCHEMA_VERSION,
            id: "tab-b".to_owned(),
            path: Some(PathBuf::from("/tmp/note.md")),
            title: "note.md".to_owned(),
            source: "edited note".to_owned(),
            is_untitled: false,
        };
        save_recovery_snapshot_to(&dirs, &snapshot_a);
        save_recovery_snapshot_to(&dirs, &snapshot_b);
        assert_eq!(
            load_recovery_snapshot_from(&dirs, "tab-a"),
            Some(snapshot_a)
        );

        let mut keep = HashSet::new();
        keep.insert("tab-b".to_owned());
        prune_recovery_snapshots_in(&dirs, &keep);
        assert!(load_recovery_snapshot_from(&dirs, "tab-a").is_none());
        assert!(load_recovery_snapshot_from(&dirs, "tab-b").is_some());

        remove_recovery_snapshot_from(&dirs, "tab-b");
        assert!(load_recovery_snapshot_from(&dirs, "tab-b").is_none());

        let first_lock = try_acquire_session_lock_in(&dirs);
        assert!(first_lock.is_some());
        assert!(try_acquire_session_lock_in(&dirs).is_none());
        drop(first_lock);
        assert!(try_acquire_session_lock_in(&dirs).is_some());
    }
}
