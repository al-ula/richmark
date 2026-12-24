//! Commands and read-only queries for the Richmark app shell.

use super::keymap::{KeymapSnapshot, init_keymap};
use super::persistence::KeymapConfig;
use super::presentation::{DocumentLayoutMode, PageSizePreset, PresentationSettings};
use crate::RichmarkApp;
use crate::book::BacklinkEntry;
use crate::document_tab::{DocumentStats, OutlineHeading, StatusMetric};
use crate::frontmatter::{FrontmatterCardView, FrontmatterDisplayMode};
use crate::storage::{StorageCapabilities, StorageLocation, StorageUsage, VfsPath};
use gpui_kit::component::ThemeMode;
use gpui_kit::{App, SharedString};
use gpui_rich::gpui::view::{ExtensionRequest, ViewQuery};
use gpui_rich::model::command::RichCommand;
use gpui_rich::model::extensions::syntax::SyntaxHighlightStatusQuery;
use gpui_rich::model::style::{Edges, TextAlign};
use std::path::PathBuf;

/// GPUI key context active across the Richmark application shell.
pub const RICHMARK_KEY_CONTEXT: &str = "Richmark";

gpui_kit::actions!(
    richmark,
    [
        NewTab,
        OpenFile,
        CloseTab,
        Save,
        SaveAs,
        RefreshDirectory,
        ToggleSourceMode,
        ToggleSidebar,
        OpenSettings,
        OpenKeymap,
        OpenCommandLauncher,
    ]
);
#[cfg(not(target_family = "wasm"))]
gpui_kit::actions!(richmark, [OpenFolder, Quit]);
#[cfg(target_family = "wasm")]
gpui_kit::actions!(richmark, [ExportDocument]);

/// Registers default Richmark and `gpui-rich` keybindings.
pub fn register_keybindings(context: &mut App) {
    init_keymap(KeymapConfig::default(), context);
}

/// Which panel is active inside the collapsible sidebar.
#[cfg_attr(not(target_family = "wasm"), derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SidebarPanel {
    /// Active document's heading outline.
    #[default]
    Outline,
    /// App-level open directory tree.
    Files,
}

/// Startup behavior when launching a primary Richmark session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LaunchBehavior {
    /// Reopen tabs, open directory, and recovery snapshots from the previous session.
    #[default]
    RestoreSession,
    /// Start with a blank document without restoring the previous session.
    NewDocument,
    /// Start with zero tabs without restoring the previous session.
    EmptyWindow,
}

/// Window decoration style requested on Linux desktops.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowDecorationsMode {
    /// Use native server-side window decorations when the desktop supports them.
    Server,
    /// Render client-side window decorations inside Richmark's title bar.
    #[default]
    Client,
}

#[cfg(target_os = "linux")]
impl WindowDecorationsMode {
    /// Converts this preference into GPUI's window decoration hint.
    pub const fn to_gpui(self) -> gpui_kit::WindowDecorations {
        match self {
            Self::Server => gpui_kit::WindowDecorations::Server,
            Self::Client => gpui_kit::WindowDecorations::Client,
        }
    }
}

/// A change requested by an app control or host integration.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub enum AppCommand {
    /// Show raw Markdown when true and projected Markdown when false.
    SetSourceRevealed(bool),
    /// Lock or unlock editing for the active document tab.
    SetReadOnly(bool),
    /// Display soft breaks as line breaks instead of spaces in Rich mode.
    SetSoftBreaksVisible(bool),
    /// Show a marker at Markdown hard line breaks in Rich mode.
    SetHardBreakMarkersVisible(bool),
    /// Enable or disable collapsible heading chevrons in Rich mode.
    SetCollapsibleHeadings(bool),
    /// Configure how YAML/TOML frontmatter is displayed in Rich mode.
    SetFrontmatterDisplay(FrontmatterDisplayMode),
    /// Configure the default body view (`Fields` or `Source`) for expanded frontmatter cards.
    SetFrontmatterView(FrontmatterCardView),
    /// Configure whether a primary launch restores the previous session or opens a blank document.
    SetLaunchBehavior(LaunchBehavior),
    /// Configure whether launching with a file or folder skips restoring the previous session.
    SetLaunchTargetsOverrideSession(bool),
    /// Open a fresh empty document tab and make it active.
    NewTab,
    /// Open a document with `title`, optional filesystem `path`, and exact UTF-8 `source` in a new tab.
    OpenDocument {
        /// Display title or file name for the opened tab.
        title: String,
        /// Exact UTF-8 source text.
        source: String,
        /// Optional filesystem path watched for external changes on native targets.
        #[serde(default)]
        path: Option<PathBuf>,
    },
    /// Open a tab displaying an unsupported-binary-file notice for `title` and optional `path`.
    OpenBinaryNotice {
        /// Display title or file name for the opened tab.
        title: String,
        /// Optional filesystem path offered to "Open in Default App" on native targets.
        #[serde(default)]
        path: Option<PathBuf>,
    },
    /// Launch the operating system's default application for `path`.
    #[cfg(not(target_family = "wasm"))]
    OpenInDefaultApp(PathBuf),
    /// Save the active document to its associated storage location, or prompt for a target path.
    SaveDocument,
    /// Choose a new location or path for the active document and save it there.
    SaveDocumentAs,
    /// Download the active Markdown document to the user's machine (WebAssembly export).
    ExportDocument,
    /// Clear all files and folders stored in the singular browser `WebStorage` VFS.
    ClearWebStorage,
    /// Apply an externally detected disk change to the tab with `tab_id`.
    ExternalFileChanged {
        /// Identifier of the affected tab.
        tab_id: u64,
        /// Latest UTF-8 Markdown text read from disk.
        source: String,
    },
    /// Reload the tab matching `tab_id` from disk, discarding local unsaved edits.
    ReloadFromDisk(u64),
    /// Dismiss the external change warning ribbon for the tab matching `tab_id`.
    DismissExternalChange(u64),
    /// Activate the document tab at the given zero-based index.
    SelectTab(usize),
    /// Close the document tab matching the given tab identifier, prompting if it has unsaved edits.
    CloseTab(u64),
    /// Immediately close the document tab matching the given tab identifier without prompting.
    ForceCloseTab(u64),
    /// Request closing the window, prompting if any tabs have unsaved edits.
    RequestCloseWindow,
    /// Discard all unsaved edits and close the window without prompting.
    DiscardAndCloseWindow,
    /// Save the listed tabs sequentially and then close the target tab or window.
    SaveAndClose {
        /// Ordered tab identifiers to save before closing.
        save_tab_ids: Vec<u64>,
        /// Optional tab identifier to close after saving finishes.
        #[serde(default)]
        close_tab_id: Option<u64>,
        /// When true, close the window after saving finishes.
        #[serde(default)]
        close_window: bool,
    },
    /// Promote a preview tab to a permanent tab.
    PromotePreviewTab(u64),
    /// Show or hide the collapsible document sidebar.
    SetSidebarOpen(bool),
    /// Switch the active sidebar panel while remembering the selection across toggles.
    SetSidebarPanel(SidebarPanel),
    /// Open a directory at the app level without modifying open document tabs.
    OpenDirectory(
        #[serde(deserialize_with = "deserialize_storage_location_compat")] StorageLocation,
    ),
    /// Close the app-level open directory while keeping all open document tabs intact.
    CloseDirectory,
    /// Refresh the open directory tree and book index from the active storage backend.
    RefreshDirectory,
    /// Expand or collapse a subdirectory inside the open directory tree.
    ToggleDirectoryEntry(VfsPath),
    /// Create a new empty file named `name` inside `parent` and open it in a permanent tab.
    CreateDirectoryFile { parent: VfsPath, name: String },
    /// Create a new subfolder named `name` inside `parent`.
    CreateDirectoryFolder { parent: VfsPath, name: String },
    /// Rename a file or folder at `path` to `new_name` within the same parent directory.
    RenameDirectoryEntry { path: VfsPath, new_name: String },
    /// Move a file or folder from `from` into destination folder `to_parent`.
    MoveDirectoryEntry { from: VfsPath, to_parent: VfsPath },
    /// Duplicate a file at `path` alongside the original using a non-colliding sibling name.
    DuplicateDirectoryEntry(VfsPath),
    /// Delete a file or folder using the active backend's delete mode (Trash on Native, permanent on VFS).
    #[serde(alias = "TrashDirectoryEntry")]
    DeleteDirectoryEntry(VfsPath),
    /// Reveal `path` in the operating system file manager (native only).
    #[cfg(not(target_family = "wasm"))]
    RevealInFileManager(PathBuf),
    /// Copy `path` (or its path relative to the open directory root) to the system clipboard.
    CopyPathToClipboard { path: VfsPath, relative: bool },
    /// Recursively expand subdirectories under `path`.
    ExpandAllDirectories(VfsPath),
    /// Collapse `path` (if a subdirectory) and all expanded descendants under it.
    CollapseAllDirectories(VfsPath),
    /// Open a relative entry inside the active directory into a tab (or focus it if already open).
    OpenEntry {
        /// Normalized relative path inside the active directory.
        path: VfsPath,
        /// When true, open or reuse a preview tab; when false, open or promote a permanent tab.
        preview: bool,
    },
    /// Open a standalone native filesystem path into a tab (or focus it if already open).
    #[cfg(not(target_family = "wasm"))]
    OpenFilePath {
        /// Filesystem path to open.
        path: PathBuf,
        /// When true, open or reuse a preview tab; when false, open or promote a permanent tab.
        preview: bool,
    },
    /// Show or hide the footer status bar.
    SetFooterVisible(bool),
    /// Show the tab bar even when only one document tab is open.
    SetAlwaysShowTabBar(bool),
    /// Select server-side or client-side window decorations on Linux.
    SetWindowDecorations(WindowDecorationsMode),
    /// Select the document metric shown in the footer status bar.
    SetStatusMetric(StatusMetric),
    /// Cycle the document metric shown in the footer status bar.
    CycleStatusMetric,
    /// Move the active editor cursor to a UTF-8 byte offset in the source buffer.
    JumpToOffset(usize),
    /// Activate a hyperlink target (resolving `#heading` anchors or opening external URLs).
    ActivateLink(String),
    /// Import gpui-kit theme-set JSON without assigning it. Existing mode/name pairs are kept.
    ImportThemeJson(String),
    /// Ensure the native themes directory exists and open it in the system file manager.
    #[cfg(not(target_family = "wasm"))]
    OpenThemeDirectory,
    /// Assign a theme name to one appearance slot without changing the selection policy.
    AssignTheme { mode: ThemeMode, name: String },
    /// Follow system appearance, or always use the light or dark slot.
    SetThemeSelection(ThemeSelection),
    /// Set the Rich-mode horizontal/pagination layout mode.
    SetLayoutMode(DocumentLayoutMode),
    /// Set the paper size preset used in continuous and paged paper modes.
    SetPageSize(PageSizePreset),
    /// Set document margins in typographic points for Rich mode.
    SetMargins(Edges),
    /// Set paragraph line-height multiplier for Rich mode.
    SetLineSpacing(f32),
    /// Set spacing after paragraphs in typographic points for Rich mode.
    SetParagraphSpacing(f32),
    /// Set default paragraph alignment for Rich mode.
    SetParagraphAlign(TextAlign),
    /// Set paragraph font size in typographic points for Rich mode.
    SetParagraphFontSize(f32),
    /// Set a single heading level's font size (`level` in `1..=6`) in typographic points.
    SetHeadingFontSize { level: u8, size_pt: f32 },
    /// Set the Rich-mode editor font family (`None` restores the system default).
    SetEditorFontFamily(Option<String>),
    /// Set the application chrome UI font family (`None` restores the theme default).
    SetUiFontFamily(Option<String>),
    /// Set the application chrome UI font size in logical pixels (`None` restores the theme default).
    SetUiFontSize(Option<f32>),
    /// Reset all user-editable settings back to their default values.
    ResetSettings,
    /// Override keystroke bindings for `action_id` (empty list unbinds the action).
    SetKeybinding {
        action_id: String,
        keys: Vec<String>,
    },
    /// Reset a single action's keybinding back to its platform default.
    ResetKeybinding(String),
    /// Reset all user keymap overrides back to platform defaults.
    ResetKeymap,
    /// Ensure `keymap.json` exists and open it in the system default application.
    #[cfg(not(target_family = "wasm"))]
    OpenKeymapFile,
    /// Create a missing book note inside the open directory root and open it in a permanent tab.
    CreateBookNote {
        path: VfsPath,
        relative_path: String,
    },
    /// Jump to the previous recorded link navigation location.
    NavigateBack,
    /// Jump to the next recorded link navigation location.
    NavigateForward,
    /// Run an editor command through the active editor's normal user dispatch path.
    Editor(RichCommand),
}

/// A typed read of the current app or editor state.
pub trait AppQuery {
    /// Value returned by this query.
    type Output;

    /// Reads the current value without changing state.
    fn execute(self, app: &RichmarkApp, context: &App) -> Self::Output;
}

/// Whether the active editor shows raw Markdown, or `None` if there is no source buffer.
pub struct SourceRevealed;

impl AppQuery for SourceRevealed {
    type Output = Option<bool>;

    fn execute(self, app: &RichmarkApp, context: &App) -> Self::Output {
        app.editor(context)
            .and_then(|editor| editor.source_syntax_revealed())
    }
}

/// Whether Rich mode displays soft breaks as line breaks.
pub struct SoftBreaksVisible;

impl AppQuery for SoftBreaksVisible {
    type Output = bool;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.soft_breaks_visible()
    }
}

/// Whether Rich mode shows hard line break markers.
pub struct HardBreakMarkersVisible;

impl AppQuery for HardBreakMarkersVisible {
    type Output = bool;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.hard_break_markers_visible()
    }
}

/// Whether headings can be collapsed in Rich mode.
pub struct CollapsibleHeadings;

impl AppQuery for CollapsibleHeadings {
    type Output = bool;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.collapsible_headings()
    }
}

/// How YAML/TOML frontmatter is displayed in Rich mode.
pub struct ActiveFrontmatterDisplay;

impl AppQuery for ActiveFrontmatterDisplay {
    type Output = FrontmatterDisplayMode;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.frontmatter_display()
    }
}

/// Default body view for expanded frontmatter cards.
pub struct ActiveFrontmatterView;

impl AppQuery for ActiveFrontmatterView {
    type Output = FrontmatterCardView;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.frontmatter_view()
    }
}

/// Configured startup behavior for primary sessions.
pub struct ActiveLaunchBehavior;

impl AppQuery for ActiveLaunchBehavior {
    type Output = LaunchBehavior;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.launch_behavior()
    }
}

/// Whether launching with a file or folder overrides persisted session state.
pub struct LaunchTargetsOverrideSession;

impl AppQuery for LaunchTargetsOverrideSession {
    type Output = bool;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.launch_targets_override_session()
    }
}

/// Number of currently open document tabs.
pub struct TabCount;

impl AppQuery for TabCount {
    type Output = usize;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.tab_count()
    }
}

/// Zero-based index of the active document tab, or zero when there are no tabs.
pub struct ActiveTabIndex;

impl AppQuery for ActiveTabIndex {
    type Output = usize;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.active_tab_index()
    }
}

/// Window title for the active tab or the workspace when no tabs are open.
pub struct ActiveWindowTitle;

impl AppQuery for ActiveWindowTitle {
    type Output = SharedString;

    fn execute(self, app: &RichmarkApp, context: &App) -> Self::Output {
        app.active_window_title(context)
    }
}

/// Whether the collapsible document sidebar is currently open.
pub struct SidebarOpen;

impl AppQuery for SidebarOpen {
    type Output = bool;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.sidebar_open()
    }
}

/// Which sidebar panel is currently selected (persisted across sidebar toggles).
pub struct ActiveSidebarPanel;

impl AppQuery for ActiveSidebarPanel {
    type Output = SidebarPanel;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.sidebar_panel()
    }
}

/// Root location of the app-level open directory, if one is open.
pub struct ActiveDirectoryLocation;

impl AppQuery for ActiveDirectoryLocation {
    type Output = Option<StorageLocation>;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.open_directory().map(|dir| dir.location().clone())
    }
}

/// Capabilities of the currently mounted directory backend, if any.
pub struct ActiveDirectoryCapabilities;

impl AppQuery for ActiveDirectoryCapabilities {
    type Output = Option<StorageCapabilities>;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.open_directory().map(|dir| dir.capabilities())
    }
}

/// Cached storage usage summary for quota-aware backends such as `WebStorage`.
pub struct ActiveStorageUsage;

impl AppQuery for ActiveStorageUsage {
    type Output = Option<StorageUsage>;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.storage_usage()
    }
}

/// Whether the Save control should be enabled for the active document tab.
pub struct ActiveTabCanSave;

impl AppQuery for ActiveTabCanSave {
    type Output = bool;

    fn execute(self, app: &RichmarkApp, context: &App) -> Self::Output {
        app.active_tab().is_some_and(|tab| tab.can_save(context))
    }
}

/// Native OS root path of the app-level open directory, if a native folder is open.
#[cfg(not(target_family = "wasm"))]
pub struct OpenDirectoryPath;

#[cfg(not(target_family = "wasm"))]
impl AppQuery for OpenDirectoryPath {
    type Output = Option<PathBuf>;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.open_directory().and_then(|dir| {
            dir.location()
                .native_root()
                .map(std::path::Path::to_path_buf)
        })
    }
}

/// Whether the footer status bar is currently visible.
pub struct FooterVisible;

impl AppQuery for FooterVisible {
    type Output = bool;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.footer_visible()
    }
}

/// Whether the tab bar remains visible when only one tab is open.
pub struct AlwaysShowTabBar;

impl AppQuery for AlwaysShowTabBar {
    type Output = bool;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.always_show_tab_bar()
    }
}

/// Active window decoration preference (server-side or client-side) on Linux.
pub struct ActiveWindowDecorations;

impl AppQuery for ActiveWindowDecorations {
    type Output = WindowDecorationsMode;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.window_decorations()
    }
}

/// Active chrome visibility and feature customization options.
pub struct ActiveUiOptions;

impl AppQuery for ActiveUiOptions {
    type Output = crate::UiOptions;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.ui_options()
    }
}

/// Command identifiers currently disabled for user-initiated actions.
pub struct ActiveDisabledCommands;

impl AppQuery for ActiveDisabledCommands {
    type Output = Vec<String>;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.disabled_commands()
    }
}

/// Document metric currently shown in the footer status bar.
pub struct ActiveStatusMetric;

impl AppQuery for ActiveStatusMetric {
    type Output = StatusMetric;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.status_metric()
    }
}

/// Recently opened or saved file paths on native targets.
#[cfg(not(target_family = "wasm"))]
pub struct RecentFiles;

#[cfg(not(target_family = "wasm"))]
impl AppQuery for RecentFiles {
    type Output = Vec<PathBuf>;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.recent_files().to_vec()
    }
}

/// Recently opened directory paths on native targets.
#[cfg(not(target_family = "wasm"))]
pub struct RecentDirectories;

#[cfg(not(target_family = "wasm"))]
impl AppQuery for RecentDirectories {
    type Output = Vec<PathBuf>;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.recent_directories().to_vec()
    }
}

/// Live cursor and size statistics for the active document.
pub struct ActiveDocumentStats;

impl AppQuery for ActiveDocumentStats {
    type Output = DocumentStats;

    fn execute(self, app: &RichmarkApp, context: &App) -> Self::Output {
        app.active_document_stats(context)
    }
}

/// Extracted Markdown headings for the active document's navigation sidebar.
pub struct ActiveOutlineHeadings;

impl AppQuery for ActiveOutlineHeadings {
    type Output = Vec<OutlineHeading>;

    fn execute(self, app: &RichmarkApp, context: &App) -> Self::Output {
        app.active_outline_headings(context)
    }
}

/// Whether the active tab represents an unsupported binary file.
pub struct ActiveTabIsBinary;

impl AppQuery for ActiveTabIsBinary {
    type Output = bool;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.active_tab_is_binary()
    }
}

/// Whether the active tab is currently locked in read-only mode.
pub struct ActiveTabIsReadOnly;

impl AppQuery for ActiveTabIsReadOnly {
    type Output = bool;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.active_tab_is_read_only()
    }
}

/// Whether the active document tab has an unresolved external disk change.
pub struct ActiveExternalChangePending;

impl AppQuery for ActiveExternalChangePending {
    type Output = bool;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.active_external_change_pending()
    }
}

/// The selection policy, effective appearance slot, assignments, and available themes.
pub struct ThemeSettings;

impl AppQuery for ThemeSettings {
    type Output = ThemeSettingsSnapshot;

    fn execute(self, _app: &RichmarkApp, context: &App) -> Self::Output {
        super::theme_settings::snapshot(context)
    }
}

/// All managed keybindings, active overrides, and detected conflicts.
pub struct KeymapSettings;

impl AppQuery for KeymapSettings {
    type Output = KeymapSnapshot;

    fn execute(self, _app: &RichmarkApp, context: &App) -> Self::Output {
        super::keymap::snapshot(context)
    }
}

/// Read-only app theme settings.
#[derive(Debug, serde::Serialize)]
pub struct ThemeSettingsSnapshot {
    pub selection: ThemeSelection,
    pub system_mode: ThemeMode,
    pub mode: ThemeMode,
    pub light: SharedString,
    pub dark: SharedString,
    pub default_light: SharedString,
    pub default_dark: SharedString,
    pub available: Vec<ThemeChoice>,
}

/// Which appearance slot to use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeSelection {
    #[default]
    Auto,
    Light,
    Dark,
}

/// A registered theme variant and its declared palette appearance.
#[derive(Debug, serde::Serialize)]
pub struct ThemeChoice {
    pub name: SharedString,
    pub mode: ThemeMode,
}

/// A transient background activity notice displayed in the footer status bar (such as syntax
/// grammar loading or future language server work).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusNotice {
    /// Concise status label displayed beside the footer spinner.
    pub label: SharedString,
}

/// Active background loading notice for the footer status bar, if any.
pub struct ActiveStatusNotice;

impl AppQuery for ActiveStatusNotice {
    type Output = Option<StatusNotice>;

    fn execute(self, app: &RichmarkApp, context: &App) -> Self::Output {
        let status = app.editor(context).and_then(|editor| {
            editor
                .query(ExtensionRequest(&SyntaxHighlightStatusQuery))
                .ok()
        })?;
        if status.warming_up {
            let label = if status.pending_languages.is_empty() {
                "Loading syntect…".into()
            } else {
                format!("Loading syntect ({})…", status.pending_languages.join(", ")).into()
            };
            Some(StatusNotice { label })
        } else if !status.pending_languages.is_empty() {
            Some(StatusNotice {
                label: format!("Highlighting {}…", status.pending_languages.join(", ")).into(),
            })
        } else if status.pending_source || status.pending_blocks > 0 {
            Some(StatusNotice {
                label: "Highlighting…".into(),
            })
        } else {
            None
        }
    }
}

/// Active document layout, margin, typography, and font presentation settings.
pub struct ActivePresentationSettings;

impl AppQuery for ActivePresentationSettings {
    type Output = PresentationSettings;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.presentation().clone()
    }
}

/// Incoming wikilinks targeting the active document from other notes in the open book.
pub struct ActiveBacklinks;

impl AppQuery for ActiveBacklinks {
    type Output = Vec<BacklinkEntry>;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.active_backlinks()
    }
}

/// Whether the app-level link navigation history can step backward.
pub struct CanNavigateBack;

impl AppQuery for CanNavigateBack {
    type Output = bool;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.navigation_history.can_go_back()
    }
}

/// Whether the app-level link navigation history can step forward.
pub struct CanNavigateForward;

impl AppQuery for CanNavigateForward {
    type Output = bool;

    fn execute(self, app: &RichmarkApp, _context: &App) -> Self::Output {
        app.navigation_history.can_go_forward()
    }
}

/// Forwards a typed query to the active editor without changing its result.
pub struct EditorQuery<Q>(pub Q);

impl<Q: ViewQuery> AppQuery for EditorQuery<Q> {
    type Output = Option<Q::Output>;

    fn execute(self, app: &RichmarkApp, context: &App) -> Self::Output {
        app.editor(context).map(|editor| editor.query(self.0))
    }
}

/// Deserializes either a structured [`StorageLocation`] or a legacy plain native path string.
pub(crate) fn deserialize_storage_location_compat<'de, D>(
    deserializer: D,
) -> Result<StorageLocation, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Compat {
        Location(StorageLocation),
        LegacyPath(PathBuf),
    }

    match <Compat as serde::Deserialize>::deserialize(deserializer)? {
        Compat::Location(location) => Ok(location),
        Compat::LegacyPath(path) => Ok(StorageLocation::Native { path }),
    }
}
