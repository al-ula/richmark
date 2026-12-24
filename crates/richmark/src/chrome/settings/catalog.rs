//! Declarative catalog and per-item search index for the Settings dialog.

use super::controls::{dispatch_setting_command, render_setting_control};
use super::widgets::render_custom_margins_strip;
use crate::RichmarkApp;
#[cfg(not(target_family = "wasm"))]
use crate::app::commands::LaunchTargetsOverrideSession;
use crate::app::commands::{
    ActiveDirectoryLocation, ActiveFrontmatterDisplay, ActiveFrontmatterView, ActiveLaunchBehavior,
    ActivePresentationSettings, ActiveStatusMetric, ActiveStorageUsage, AlwaysShowTabBar,
    AppCommand, CollapsibleHeadings, FooterVisible, HardBreakMarkersVisible, LaunchBehavior,
    SoftBreaksVisible, ThemeSelection, ThemeSettings, ThemeSettingsSnapshot,
};
#[cfg(target_os = "linux")]
use crate::app::commands::{ActiveWindowDecorations, WindowDecorationsMode};
use crate::app::persistence::AppSettings;
use crate::app::presentation::{DocumentLayoutMode, PresentationSettings};
use crate::document_tab::StatusMetric;
use crate::frontmatter::{FrontmatterCardView, FrontmatterDisplayMode};
use crate::storage::{StorageLocation, StorageUsage};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::label::Label;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, ThemeMode};
use gpui_kit::{
    AnyElement, App, FontWeight, IntoElement, ParentElement as _, SharedString, Styled as _,
    WeakEntity, Window, div, px,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SettingsCategory {
    General,
    #[default]
    Appearance,
    Editor,
}

impl SettingsCategory {
    pub(super) const ALL: [Self; 3] = [Self::General, Self::Appearance, Self::Editor];

    pub(super) const fn index(self) -> usize {
        match self {
            Self::General => 0,
            Self::Appearance => 1,
            Self::Editor => 2,
        }
    }

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Editor => "Editor",
        }
    }

    pub(super) const fn sections(self) -> &'static [SettingsSection] {
        match self {
            Self::General => &[SettingsSection::Startup, SettingsSection::Storage],
            Self::Appearance => &[SettingsSection::Theme, SettingsSection::Interface],
            Self::Editor => &[
                SettingsSection::PageLayout,
                SettingsSection::Typography,
                SettingsSection::Headings,
                SettingsSection::LineBreaks,
                SettingsSection::Structure,
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SettingsSection {
    Startup,
    Storage,
    Theme,
    Interface,
    PageLayout,
    Typography,
    Headings,
    LineBreaks,
    Structure,
}

impl SettingsSection {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Startup => "Startup",
            Self::Storage => "Storage",
            Self::Theme => "Theme",
            Self::Interface => "Interface",
            Self::PageLayout => "Page & Layout",
            Self::Typography => "Typography",
            Self::Headings => "Heading Sizes",
            Self::LineBreaks => "Line Breaks",
            Self::Structure => "Structure",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SettingId {
    LaunchBehavior,
    #[cfg(not(target_family = "wasm"))]
    LaunchTargetsOverrideSession,
    ActiveStorage,
    #[cfg(target_family = "wasm")]
    ClearWebStorage,
    ThemeMode,
    LightTheme,
    DarkTheme,
    #[cfg(not(target_family = "wasm"))]
    ThemeDirectory,
    StatusBar,
    StatusBarMetric,
    AlwaysShowTabBar,
    #[cfg(target_os = "linux")]
    WindowDecorations,
    UiFontFamily,
    UiFontSize,
    LayoutMode,
    PageSize,
    Margins,
    EditorFontFamily,
    ParagraphFontSize,
    LineSpacing,
    ParagraphSpacing,
    ParagraphAlign,
    HeadingSize(u8),
    SoftBreaks,
    HardBreakMarkers,
    CollapsibleHeadings,
    FrontmatterDisplay,
    FrontmatterView,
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
        id: SettingId::LaunchBehavior,
        category: SettingsCategory::General,
        section: SettingsSection::Startup,
        title: "On launch",
        keywords: "startup launch restore session last tabs open new blank document empty window",
    },
    #[cfg(not(target_family = "wasm"))]
    SettingItem {
        id: SettingId::LaunchTargetsOverrideSession,
        category: SettingsCategory::General,
        section: SettingsSection::Startup,
        title: "Replace session on file or folder launch",
        keywords: "startup launch cli os file folder path override replace persisted session tabs directory",
    },
    SettingItem {
        id: SettingId::ActiveStorage,
        category: SettingsCategory::General,
        section: SettingsSection::Storage,
        title: "Active storage",
        keywords: "storage folder directory workspace browser localstorage usage quota files",
    },
    #[cfg(target_family = "wasm")]
    SettingItem {
        id: SettingId::ClearWebStorage,
        category: SettingsCategory::General,
        section: SettingsSection::Storage,
        title: "Clear browser storage",
        keywords: "storage clear reset delete wipe browser localstorage files",
    },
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
        id: SettingId::AlwaysShowTabBar,
        category: SettingsCategory::Appearance,
        section: SettingsSection::Interface,
        title: "Always show tab bar",
        keywords: "tab bar strip single tab persist hide auto visibility",
    },
    #[cfg(target_os = "linux")]
    SettingItem {
        id: SettingId::WindowDecorations,
        category: SettingsCategory::Appearance,
        section: SettingsSection::Interface,
        title: "Window decorations",
        keywords: "window decorations title bar ssd csd server client native system border",
    },
    SettingItem {
        id: SettingId::UiFontFamily,
        category: SettingsCategory::Appearance,
        section: SettingsSection::Interface,
        title: "UI font",
        keywords: "interface chrome font family typeface sans",
    },
    SettingItem {
        id: SettingId::UiFontSize,
        category: SettingsCategory::Appearance,
        section: SettingsSection::Interface,
        title: "UI font size",
        keywords: "interface chrome font size scale px",
    },
    SettingItem {
        id: SettingId::LayoutMode,
        category: SettingsCategory::Editor,
        section: SettingsSection::PageLayout,
        title: "Layout mode",
        keywords: "fill paper continuous paged print mode page view",
    },
    SettingItem {
        id: SettingId::PageSize,
        category: SettingsCategory::Editor,
        section: SettingsSection::PageLayout,
        title: "Page size",
        keywords: "paper sheet letter a4 legal print width height",
    },
    SettingItem {
        id: SettingId::Margins,
        category: SettingsCategory::Editor,
        section: SettingsSection::PageLayout,
        title: "Margins",
        keywords: "page margin padding inset narrow moderate normal wide custom",
    },
    SettingItem {
        id: SettingId::EditorFontFamily,
        category: SettingsCategory::Editor,
        section: SettingsSection::Typography,
        title: "Editor font",
        keywords: "document text font family typeface serif sans",
    },
    SettingItem {
        id: SettingId::ParagraphFontSize,
        category: SettingsCategory::Editor,
        section: SettingsSection::Typography,
        title: "Paragraph size",
        keywords: "body text font size pt",
    },
    SettingItem {
        id: SettingId::LineSpacing,
        category: SettingsCategory::Editor,
        section: SettingsSection::Typography,
        title: "Line spacing",
        keywords: "line height leading multiplier",
    },
    SettingItem {
        id: SettingId::ParagraphSpacing,
        category: SettingsCategory::Editor,
        section: SettingsSection::Typography,
        title: "Paragraph spacing",
        keywords: "paragraph gap space after margin bottom",
    },
    SettingItem {
        id: SettingId::ParagraphAlign,
        category: SettingsCategory::Editor,
        section: SettingsSection::Typography,
        title: "Paragraph alignment",
        keywords: "align text left center right justify",
    },
    SettingItem {
        id: SettingId::HeadingSize(1),
        category: SettingsCategory::Editor,
        section: SettingsSection::Headings,
        title: "Heading 1",
        keywords: "h1 header title font size",
    },
    SettingItem {
        id: SettingId::HeadingSize(2),
        category: SettingsCategory::Editor,
        section: SettingsSection::Headings,
        title: "Heading 2",
        keywords: "h2 header font size",
    },
    SettingItem {
        id: SettingId::HeadingSize(3),
        category: SettingsCategory::Editor,
        section: SettingsSection::Headings,
        title: "Heading 3",
        keywords: "h3 header font size",
    },
    SettingItem {
        id: SettingId::HeadingSize(4),
        category: SettingsCategory::Editor,
        section: SettingsSection::Headings,
        title: "Heading 4",
        keywords: "h4 header font size",
    },
    SettingItem {
        id: SettingId::HeadingSize(5),
        category: SettingsCategory::Editor,
        section: SettingsSection::Headings,
        title: "Heading 5",
        keywords: "h5 header font size",
    },
    SettingItem {
        id: SettingId::HeadingSize(6),
        category: SettingsCategory::Editor,
        section: SettingsSection::Headings,
        title: "Heading 6",
        keywords: "h6 header font size",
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
    SettingItem {
        id: SettingId::FrontmatterDisplay,
        category: SettingsCategory::Editor,
        section: SettingsSection::Structure,
        title: "Frontmatter",
        keywords: "frontmatter yaml toml properties metadata header card expanded collapsed hidden",
    },
    SettingItem {
        id: SettingId::FrontmatterView,
        category: SettingsCategory::Editor,
        section: SettingsSection::Structure,
        title: "Frontmatter view",
        keywords: "frontmatter yaml toml properties fields source editor default view",
    },
];

pub(super) struct SettingsSnapshot {
    pub(super) launch_behavior: LaunchBehavior,
    #[cfg(not(target_family = "wasm"))]
    pub(super) launch_targets_override_session: bool,
    pub(super) directory_location: Option<StorageLocation>,
    pub(super) storage_usage: Option<StorageUsage>,
    pub(super) theme: ThemeSettingsSnapshot,
    pub(super) footer_visible: bool,
    pub(super) always_show_tab_bar: bool,
    #[cfg(target_os = "linux")]
    pub(super) window_decorations: WindowDecorationsMode,
    pub(super) status_metric: StatusMetric,
    pub(super) soft_breaks_visible: bool,
    pub(super) hard_break_markers_visible: bool,
    pub(super) collapsible_headings: bool,
    pub(super) frontmatter_display: FrontmatterDisplayMode,
    pub(super) frontmatter_view: FrontmatterCardView,
    pub(super) presentation: PresentationSettings,
}

impl SettingsSnapshot {
    pub(super) fn read(app: &RichmarkApp, context: &App) -> Self {
        Self {
            launch_behavior: app.query(ActiveLaunchBehavior, context),
            #[cfg(not(target_family = "wasm"))]
            launch_targets_override_session: app.query(LaunchTargetsOverrideSession, context),
            directory_location: app.query(ActiveDirectoryLocation, context),
            storage_usage: app.query(ActiveStorageUsage, context),
            theme: app.query(ThemeSettings, context),
            footer_visible: app.query(FooterVisible, context),
            always_show_tab_bar: app.query(AlwaysShowTabBar, context),
            #[cfg(target_os = "linux")]
            window_decorations: app.query(ActiveWindowDecorations, context),
            status_metric: app.query(ActiveStatusMetric, context),
            soft_breaks_visible: app.query(SoftBreaksVisible, context),
            hard_break_markers_visible: app.query(HardBreakMarkersVisible, context),
            collapsible_headings: app.query(CollapsibleHeadings, context),
            frontmatter_display: app.query(ActiveFrontmatterDisplay, context),
            frontmatter_view: app.query(ActiveFrontmatterView, context),
            presentation: app.query(ActivePresentationSettings, context),
        }
    }

    pub(super) fn is_modified(&self, id: SettingId) -> bool {
        let defaults = AppSettings::default();
        let dp = &defaults.presentation;
        let p = &self.presentation;
        match id {
            SettingId::LaunchBehavior => self.launch_behavior != defaults.launch_behavior,
            #[cfg(not(target_family = "wasm"))]
            SettingId::LaunchTargetsOverrideSession => {
                self.launch_targets_override_session != defaults.launch_targets_override_session
            }
            SettingId::ActiveStorage => false,
            #[cfg(target_family = "wasm")]
            SettingId::ClearWebStorage => false,
            SettingId::ThemeMode => self.theme.selection != defaults.theme_selection,
            SettingId::LightTheme => self.theme.light != self.theme.default_light,
            SettingId::DarkTheme => self.theme.dark != self.theme.default_dark,
            #[cfg(not(target_family = "wasm"))]
            SettingId::ThemeDirectory => false,
            SettingId::StatusBar => self.footer_visible != defaults.footer_visible,
            SettingId::StatusBarMetric => self.status_metric != defaults.status_metric,
            SettingId::AlwaysShowTabBar => self.always_show_tab_bar != defaults.always_show_tab_bar,
            #[cfg(target_os = "linux")]
            SettingId::WindowDecorations => self.window_decorations != defaults.window_decorations,
            SettingId::UiFontFamily => p.ui_font_family != dp.ui_font_family,
            SettingId::UiFontSize => p.ui_font_size_px != dp.ui_font_size_px,
            SettingId::LayoutMode => p.layout_mode != dp.layout_mode,
            SettingId::PageSize => p.page_size != dp.page_size,
            SettingId::Margins => p.margins_pt != dp.margins_pt,
            SettingId::EditorFontFamily => p.editor_font_family != dp.editor_font_family,
            SettingId::ParagraphFontSize => {
                (p.paragraph_font_size_pt - dp.paragraph_font_size_pt).abs() > 0.01
            }
            SettingId::LineSpacing => (p.line_spacing - dp.line_spacing).abs() > 0.005,
            SettingId::ParagraphSpacing => {
                (p.paragraph_spacing_pt - dp.paragraph_spacing_pt).abs() > 0.01
            }
            SettingId::ParagraphAlign => p.paragraph_align != dp.paragraph_align,
            SettingId::HeadingSize(level) => {
                let idx = usize::from(level.saturating_sub(1));
                (p.heading_sizes_pt[idx] - dp.heading_sizes_pt[idx]).abs() > 0.01
            }
            SettingId::SoftBreaks => self.soft_breaks_visible != defaults.soft_breaks_visible,
            SettingId::HardBreakMarkers => {
                self.hard_break_markers_visible != defaults.hard_break_markers_visible
            }
            SettingId::CollapsibleHeadings => {
                self.collapsible_headings != defaults.collapsible_headings
            }
            SettingId::FrontmatterDisplay => {
                self.frontmatter_display != defaults.frontmatter_display
            }
            SettingId::FrontmatterView => self.frontmatter_view != defaults.frontmatter_view,
        }
    }

    pub(super) fn has_any_modification(&self) -> bool {
        SETTING_ITEMS.iter().any(|item| self.is_modified(item.id))
    }

    pub(super) fn reset_command(&self, id: SettingId) -> Option<AppCommand> {
        let defaults = AppSettings::default();
        let dp = defaults.presentation;
        match id {
            SettingId::LaunchBehavior => {
                Some(AppCommand::SetLaunchBehavior(defaults.launch_behavior))
            }
            #[cfg(not(target_family = "wasm"))]
            SettingId::LaunchTargetsOverrideSession => {
                Some(AppCommand::SetLaunchTargetsOverrideSession(
                    defaults.launch_targets_override_session,
                ))
            }
            SettingId::ActiveStorage => None,
            #[cfg(target_family = "wasm")]
            SettingId::ClearWebStorage => None,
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
            SettingId::AlwaysShowTabBar => Some(AppCommand::SetAlwaysShowTabBar(
                defaults.always_show_tab_bar,
            )),
            #[cfg(target_os = "linux")]
            SettingId::WindowDecorations => Some(AppCommand::SetWindowDecorations(
                defaults.window_decorations,
            )),
            SettingId::UiFontFamily => Some(AppCommand::SetUiFontFamily(dp.ui_font_family)),
            SettingId::UiFontSize => Some(AppCommand::SetUiFontSize(dp.ui_font_size_px)),
            SettingId::LayoutMode => Some(AppCommand::SetLayoutMode(dp.layout_mode)),
            SettingId::PageSize => Some(AppCommand::SetPageSize(dp.page_size)),
            SettingId::Margins => Some(AppCommand::SetMargins(dp.margins_pt)),
            SettingId::EditorFontFamily => {
                Some(AppCommand::SetEditorFontFamily(dp.editor_font_family))
            }
            SettingId::ParagraphFontSize => {
                Some(AppCommand::SetParagraphFontSize(dp.paragraph_font_size_pt))
            }
            SettingId::LineSpacing => Some(AppCommand::SetLineSpacing(dp.line_spacing)),
            SettingId::ParagraphSpacing => {
                Some(AppCommand::SetParagraphSpacing(dp.paragraph_spacing_pt))
            }
            SettingId::ParagraphAlign => Some(AppCommand::SetParagraphAlign(dp.paragraph_align)),
            SettingId::HeadingSize(level) => Some(AppCommand::SetHeadingFontSize {
                level,
                size_pt: dp.heading_sizes_pt[usize::from(level.saturating_sub(1))],
            }),
            SettingId::SoftBreaks => Some(AppCommand::SetSoftBreaksVisible(
                defaults.soft_breaks_visible,
            )),
            SettingId::HardBreakMarkers => Some(AppCommand::SetHardBreakMarkersVisible(
                defaults.hard_break_markers_visible,
            )),
            SettingId::CollapsibleHeadings => Some(AppCommand::SetCollapsibleHeadings(
                defaults.collapsible_headings,
            )),
            SettingId::FrontmatterDisplay => Some(AppCommand::SetFrontmatterDisplay(
                defaults.frontmatter_display,
            )),
            SettingId::FrontmatterView => {
                Some(AppCommand::SetFrontmatterView(defaults.frontmatter_view))
            }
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

pub(super) fn setting_is_visible(
    item: &SettingItem,
    snapshot: &SettingsSnapshot,
    policy: &crate::options::SessionPolicy,
) -> bool {
    if let Some(command) = snapshot.reset_command(item.id) {
        return policy.allows_user_command(&command);
    }
    match item.id {
        #[cfg(target_family = "wasm")]
        SettingId::ClearWebStorage => policy.allows_user_command(&AppCommand::ClearWebStorage),
        #[cfg(not(target_family = "wasm"))]
        SettingId::ThemeDirectory => policy.allows_user_command(&AppCommand::OpenThemeDirectory),
        _ => true,
    }
}

pub(super) fn render_setting_item_row(
    item: &SettingItem,
    snapshot: &SettingsSnapshot,
    available_fonts: &[SharedString],
    app: &WeakEntity<RichmarkApp>,
    context: &App,
) -> AnyElement {
    let muted_foreground = context.theme().muted_foreground;
    let subtitle = item_subtitle(item.id, snapshot);
    let control = render_setting_control(item.id, snapshot, available_fonts, app);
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

    let top_row = div()
        .w_full()
        .min_h(px(44.0))
        .px(px(14.0))
        .py(px(8.0))
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(label_column)
        .child(div().flex_shrink_0().child(control));

    if item.id == SettingId::Margins {
        div()
            .w_full()
            .flex()
            .flex_col()
            .child(top_row)
            .child(render_custom_margins_strip(
                snapshot.presentation.margins_pt,
                app,
                context,
            ))
            .into_any_element()
    } else {
        top_row.into_any_element()
    }
}

fn item_subtitle(id: SettingId, snapshot: &SettingsSnapshot) -> Option<SharedString> {
    match id {
        SettingId::ActiveStorage => Some(format_active_storage_subtitle(snapshot).into()),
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
        #[cfg(not(target_family = "wasm"))]
        SettingId::LaunchTargetsOverrideSession
            if snapshot.launch_behavior != LaunchBehavior::RestoreSession =>
        {
            Some("Applies when restoring session".into())
        }
        SettingId::PageSize if snapshot.presentation.layout_mode == DocumentLayoutMode::Fill => {
            Some("Applies in Paper and Paged modes".into())
        }
        SettingId::FrontmatterView
            if snapshot.frontmatter_display == FrontmatterDisplayMode::Hidden =>
        {
            Some("Applies when frontmatter is shown".into())
        }
        _ => None,
    }
}

fn format_active_storage_subtitle(snapshot: &SettingsSnapshot) -> String {
    match &snapshot.directory_location {
        Some(StorageLocation::Native { path }) => path.display().to_string(),
        Some(StorageLocation::WebStorage) => match &snapshot.storage_usage {
            Some(usage) => {
                let file_word = if usage.file_count == 1 {
                    "file"
                } else {
                    "files"
                };
                match usage.quota_bytes {
                    Some(quota) => format!(
                        "{} {file_word}, {} / {}",
                        usage.file_count,
                        format_bytes(usage.used_bytes),
                        format_bytes(quota)
                    ),
                    None => format!(
                        "{} {file_word}, {}",
                        usage.file_count,
                        format_bytes(usage.used_bytes)
                    ),
                }
            }
            None => "Browser Storage".to_owned(),
        },
        Some(StorageLocation::Memory { id }) => format!("Memory ({id})"),
        Some(StorageLocation::Host { id }) => id.clone(),
        None => "No folder open".to_owned(),
    }
}

fn format_bytes(bytes: usize) -> String {
    const KILOBYTE: f64 = 1024.0;
    const MEGABYTE: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= MEGABYTE {
        format!("{:.1} MB", bytes as f64 / MEGABYTE)
    } else if bytes as f64 >= KILOBYTE {
        format!("{:.1} KB", bytes as f64 / KILOBYTE)
    } else {
        format!("{bytes} B")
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
            app.dispatch_user_command_in_window(command, window, context);
        });
        window.refresh();
    }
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

        let paged_matched: Vec<SettingId> = SETTING_ITEMS
            .iter()
            .filter(|item| matches_item(item, "paged"))
            .map(|item| item.id)
            .collect();
        assert_eq!(paged_matched, vec![SettingId::LayoutMode]);

        let launch_matched: Vec<SettingId> = SETTING_ITEMS
            .iter()
            .filter(|item| matches_item(item, "blank document"))
            .map(|item| item.id)
            .collect();
        assert_eq!(launch_matched, vec![SettingId::LaunchBehavior]);

        #[cfg(not(target_family = "wasm"))]
        {
            let override_matched: Vec<SettingId> = SETTING_ITEMS
                .iter()
                .filter(|item| matches_item(item, "cli override"))
                .map(|item| item.id)
                .collect();
            assert_eq!(
                override_matched,
                vec![SettingId::LaunchTargetsOverrideSession]
            );
        }
    }
}
