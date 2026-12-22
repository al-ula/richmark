//! Visibility and feature customization for Richmark's built-in application chrome.

use crate::app::commands::SidebarPanel;
use serde::{Deserialize, Serialize};

/// Visibility configuration for the application title bar and its controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct TitleBarUi {
    pub visible: bool,
    pub sidebar_toggle: bool,
    pub app_menu: bool,
    pub save_button: bool,
    pub title: bool,
}

impl Default for TitleBarUi {
    fn default() -> Self {
        Self {
            visible: true,
            sidebar_toggle: true,
            app_menu: true,
            save_button: true,
            title: true,
        }
    }
}

/// Availability of the collapsible sidebar and its panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct SidebarUi {
    pub enabled: bool,
    pub files: bool,
    pub outline: bool,
}

impl Default for SidebarUi {
    fn default() -> Self {
        Self {
            enabled: true,
            files: true,
            outline: true,
        }
    }
}

impl SidebarUi {
    /// Returns true when the sidebar is enabled and at least one panel is available.
    pub fn is_available(self) -> bool {
        self.enabled && (self.files || self.outline)
    }

    /// Returns true when `panel` can be shown in the sidebar.
    pub fn allows_panel(self, panel: SidebarPanel) -> bool {
        self.enabled
            && match panel {
                SidebarPanel::Files => self.files,
                SidebarPanel::Outline => self.outline,
            }
    }

    /// Returns the preferred available panel when the active panel is disallowed.
    pub fn fallback_panel(self) -> Option<SidebarPanel> {
        if !self.enabled {
            return None;
        }
        if self.outline {
            Some(SidebarPanel::Outline)
        } else if self.files {
            Some(SidebarPanel::Files)
        } else {
            None
        }
    }

    /// Resolves `current` to an enabled panel, if the sidebar is available.
    pub fn resolve_panel(self, current: SidebarPanel) -> Option<SidebarPanel> {
        if self.allows_panel(current) {
            Some(current)
        } else {
            self.fallback_panel()
        }
    }

    /// Returns true when both sidebar panels are available and the switcher header is needed.
    pub fn has_multiple_panels(self) -> bool {
        self.enabled && self.files && self.outline
    }
}

/// Visibility policy for the document tab bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TabBarMode {
    /// Show the tab bar when multiple tabs are open or `always_show_tab_bar` is enabled.
    #[default]
    Auto,
    /// Always show the tab bar when at least one tab is open.
    Always,
    /// Never show the tab bar.
    Hidden,
}

/// Visibility configuration for the footer status bar and its indicators.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct FooterUi {
    pub visible: bool,
    pub source_toggle: bool,
    pub cursor_position: bool,
    pub status_metric: bool,
    pub encoding: bool,
    pub zoom: bool,
}

impl Default for FooterUi {
    fn default() -> Self {
        Self {
            visible: true,
            source_toggle: true,
            cursor_position: true,
            status_metric: true,
            encoding: true,
            zoom: true,
        }
    }
}

/// Availability of modal application dialogs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct DialogsUi {
    pub settings: bool,
    pub keymap: bool,
    pub command_palette: bool,
}

impl Default for DialogsUi {
    fn default() -> Self {
        Self {
            settings: true,
            keymap: true,
            command_palette: true,
        }
    }
}

/// Resolved visibility and feature configuration for Richmark's built-in chrome.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct UiOptions {
    pub title_bar: TitleBarUi,
    pub sidebar: SidebarUi,
    pub tab_bar: TabBarMode,
    pub footer: FooterUi,
    pub dialogs: DialogsUi,
    pub context_menu: bool,
}

impl Default for UiOptions {
    fn default() -> Self {
        Self {
            title_bar: TitleBarUi::default(),
            sidebar: SidebarUi::default(),
            tab_bar: TabBarMode::default(),
            footer: FooterUi::default(),
            dialogs: DialogsUi::default(),
            context_menu: true,
        }
    }
}

/// Partial update for [`TitleBarUi`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct TitleBarUiFields {
    pub visible: Option<bool>,
    pub sidebar_toggle: Option<bool>,
    pub app_menu: Option<bool>,
    pub save_button: Option<bool>,
    pub title: Option<bool>,
}

/// Shorthand boolean or field-level patch for [`TitleBarUi`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum TitleBarUiPatch {
    Visible(bool),
    Fields(TitleBarUiFields),
}

/// Partial update for [`SidebarUi`] and live sidebar state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct SidebarUiFields {
    pub enabled: Option<bool>,
    pub files: Option<bool>,
    pub outline: Option<bool>,
    pub open: Option<bool>,
    pub panel: Option<SidebarPanel>,
}

/// Shorthand boolean or field-level patch for [`SidebarUi`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum SidebarUiPatch {
    Enabled(bool),
    Fields(SidebarUiFields),
}

/// Partial update for [`FooterUi`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct FooterUiFields {
    pub visible: Option<bool>,
    pub source_toggle: Option<bool>,
    pub cursor_position: Option<bool>,
    pub status_metric: Option<bool>,
    pub encoding: Option<bool>,
    pub zoom: Option<bool>,
}

/// Shorthand boolean or field-level patch for [`FooterUi`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum FooterUiPatch {
    Visible(bool),
    Fields(FooterUiFields),
}

/// Partial update for [`DialogsUi`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct DialogsUiFields {
    pub settings: Option<bool>,
    pub keymap: Option<bool>,
    pub command_palette: Option<bool>,
}

/// Shorthand boolean or field-level patch for [`DialogsUi`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum DialogsUiPatch {
    Enabled(bool),
    Fields(DialogsUiFields),
}

/// Partial startup or runtime update for [`UiOptions`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct UiPatch {
    pub title_bar: Option<TitleBarUiPatch>,
    pub sidebar: Option<SidebarUiPatch>,
    pub tab_bar: Option<TabBarMode>,
    pub footer: Option<FooterUiPatch>,
    pub dialogs: Option<DialogsUiPatch>,
    pub context_menu: Option<bool>,
}

/// Live UI state requested alongside a [`UiPatch`] (for example initial sidebar open state).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct UiStateUpdate {
    pub sidebar_open: Option<bool>,
    pub sidebar_panel: Option<SidebarPanel>,
    pub footer_visible: Option<bool>,
}

impl UiOptions {
    /// Applies `patch` in place and returns any requested live sidebar or footer state changes.
    pub(crate) fn apply_patch(&mut self, patch: UiPatch) -> UiStateUpdate {
        let mut state = UiStateUpdate::default();

        if let Some(title_bar) = patch.title_bar {
            match title_bar {
                TitleBarUiPatch::Visible(visible) => self.title_bar.visible = visible,
                TitleBarUiPatch::Fields(fields) => {
                    if let Some(visible) = fields.visible {
                        self.title_bar.visible = visible;
                    }
                    if let Some(sidebar_toggle) = fields.sidebar_toggle {
                        self.title_bar.sidebar_toggle = sidebar_toggle;
                    }
                    if let Some(app_menu) = fields.app_menu {
                        self.title_bar.app_menu = app_menu;
                    }
                    if let Some(save_button) = fields.save_button {
                        self.title_bar.save_button = save_button;
                    }
                    if let Some(title) = fields.title {
                        self.title_bar.title = title;
                    }
                }
            }
        }

        if let Some(sidebar) = patch.sidebar {
            match sidebar {
                SidebarUiPatch::Enabled(enabled) => self.sidebar.enabled = enabled,
                SidebarUiPatch::Fields(fields) => {
                    if let Some(enabled) = fields.enabled {
                        self.sidebar.enabled = enabled;
                    }
                    if let Some(files) = fields.files {
                        self.sidebar.files = files;
                    }
                    if let Some(outline) = fields.outline {
                        self.sidebar.outline = outline;
                    }
                    state.sidebar_open = fields.open;
                    state.sidebar_panel = fields.panel;
                }
            }
        }

        if let Some(tab_bar) = patch.tab_bar {
            self.tab_bar = tab_bar;
        }

        if let Some(footer) = patch.footer {
            match footer {
                FooterUiPatch::Visible(visible) => {
                    self.footer.visible = visible;
                    state.footer_visible = Some(visible);
                }
                FooterUiPatch::Fields(fields) => {
                    if let Some(visible) = fields.visible {
                        self.footer.visible = visible;
                        state.footer_visible = Some(visible);
                    }
                    if let Some(source_toggle) = fields.source_toggle {
                        self.footer.source_toggle = source_toggle;
                    }
                    if let Some(cursor_position) = fields.cursor_position {
                        self.footer.cursor_position = cursor_position;
                    }
                    if let Some(status_metric) = fields.status_metric {
                        self.footer.status_metric = status_metric;
                    }
                    if let Some(encoding) = fields.encoding {
                        self.footer.encoding = encoding;
                    }
                    if let Some(zoom) = fields.zoom {
                        self.footer.zoom = zoom;
                    }
                }
            }
        }

        if let Some(dialogs) = patch.dialogs {
            match dialogs {
                DialogsUiPatch::Enabled(enabled) => {
                    self.dialogs.settings = enabled;
                    self.dialogs.keymap = enabled;
                    self.dialogs.command_palette = enabled;
                }
                DialogsUiPatch::Fields(fields) => {
                    if let Some(settings) = fields.settings {
                        self.dialogs.settings = settings;
                    }
                    if let Some(keymap) = fields.keymap {
                        self.dialogs.keymap = keymap;
                    }
                    if let Some(command_palette) = fields.command_palette {
                        self.dialogs.command_palette = command_palette;
                    }
                }
            }
        }

        if let Some(context_menu) = patch.context_menu {
            self.context_menu = context_menu;
        }

        state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_patch_supports_shorthand_booleans_and_partial_objects() {
        let patch: UiPatch = serde_json::from_str(
            r#"{
                "titleBar": false,
                "sidebar": { "files": false, "open": true, "panel": "outline" },
                "tabBar": "hidden",
                "footer": { "encoding": false, "zoom": false },
                "dialogs": false,
                "contextMenu": false
            }"#,
        )
        .expect("valid ui patch json");

        let mut options = UiOptions::default();
        let state = options.apply_patch(patch);

        assert!(!options.title_bar.visible);
        assert!(options.title_bar.app_menu);
        assert!(options.sidebar.is_available());
        assert!(!options.sidebar.files);
        assert!(options.sidebar.outline);
        assert!(!options.sidebar.has_multiple_panels());
        assert_eq!(
            options.sidebar.resolve_panel(SidebarPanel::Files),
            Some(SidebarPanel::Outline)
        );
        assert_eq!(state.sidebar_open, Some(true));
        assert_eq!(state.sidebar_panel, Some(SidebarPanel::Outline));
        assert_eq!(options.tab_bar, TabBarMode::Hidden);
        assert!(options.footer.visible);
        assert!(!options.footer.encoding);
        assert!(!options.footer.zoom);
        assert!(options.footer.source_toggle);
        assert!(!options.dialogs.settings);
        assert!(!options.dialogs.keymap);
        assert!(!options.dialogs.command_palette);
        assert!(!options.context_menu);

        let restore: UiPatch = serde_json::from_str(
            r#"{
                "titleBar": true,
                "dialogs": { "commandPalette": true }
            }"#,
        )
        .expect("valid runtime patch");
        options.apply_patch(restore);
        assert!(options.title_bar.visible);
        assert!(!options.dialogs.settings);
        assert!(options.dialogs.command_palette);
    }

    #[test]
    fn ui_patch_rejects_unknown_fields() {
        let result = serde_json::from_str::<UiPatch>(r#"{ "titleBar": { "unknown": true } }"#);
        assert!(result.is_err());
    }
}
