//! Individual setting control renderers for the Settings dialog.

use super::catalog::{SettingId, SettingsSnapshot, dispatch_setting};
use super::widgets::{
    format_pt, render_font_picker, render_margin_preset_picker, render_stepper,
    render_theme_picker, theme_options_for_slot,
};
use crate::RichmarkApp;
#[cfg(target_os = "linux")]
use crate::app::commands::WindowDecorationsMode;
use crate::app::commands::{AppCommand, LaunchBehavior, ThemeSelection};
use crate::app::presentation::{
    DEFAULT_UI_FONT_SIZE_PX, DocumentLayoutMode, MAX_HEADING_FONT_SIZE_PT, MAX_LINE_SPACING,
    MAX_PARAGRAPH_FONT_SIZE_PT, MAX_PARAGRAPH_SPACING_PT, MAX_UI_FONT_SIZE_PX,
    MIN_HEADING_FONT_SIZE_PT, MIN_LINE_SPACING, MIN_PARAGRAPH_FONT_SIZE_PT,
    MIN_PARAGRAPH_SPACING_PT, MIN_UI_FONT_SIZE_PX, PageSizePreset,
};
use crate::document_tab::StatusMetric;
use crate::frontmatter::{FrontmatterCardView, FrontmatterDisplayMode};
#[cfg(target_family = "wasm")]
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::label::Label;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{Sizable as _, ThemeMode};
use gpui_kit::{AnyElement, App, IntoElement, SharedString, Styled as _, WeakEntity, Window};
use gpui_rich::model::style::TextAlign;

pub(super) fn render_setting_control(
    id: SettingId,
    snapshot: &SettingsSnapshot,
    available_fonts: &[SharedString],
    app: &WeakEntity<RichmarkApp>,
) -> AnyElement {
    match id {
        SettingId::LaunchBehavior => {
            let selected_index = match snapshot.launch_behavior {
                LaunchBehavior::RestoreSession => 0,
                LaunchBehavior::NewDocument => 1,
                LaunchBehavior::EmptyWindow => 2,
            };
            let target_app = app.clone();
            TabBar::new("settings-launch-behavior")
                .segmented()
                .small()
                .selected_index(selected_index)
                .on_click(move |index: &usize, window, application| {
                    let behavior = match index {
                        1 => LaunchBehavior::NewDocument,
                        2 => LaunchBehavior::EmptyWindow,
                        _ => LaunchBehavior::RestoreSession,
                    };
                    dispatch_setting(
                        &target_app,
                        AppCommand::SetLaunchBehavior(behavior),
                        window,
                        application,
                    );
                })
                .child(Tab::new().label("Restore session"))
                .child(Tab::new().label("New document"))
                .child(Tab::new().label("Empty window"))
                .into_any_element()
        }
        #[cfg(not(target_family = "wasm"))]
        SettingId::LaunchTargetsOverrideSession => {
            let target_app = app.clone();
            Switch::new("settings-launch-targets-override-session")
                .small()
                .checked(snapshot.launch_targets_override_session)
                .on_change(move |checked: &bool, window, application| {
                    dispatch_setting(
                        &target_app,
                        AppCommand::SetLaunchTargetsOverrideSession(*checked),
                        window,
                        application,
                    );
                })
                .into_any_element()
        }
        SettingId::ActiveStorage => {
            let kind_label = snapshot
                .directory_location
                .as_ref()
                .map(|location| location.kind().label())
                .unwrap_or("None");
            Label::new(kind_label).text_xs().into_any_element()
        }
        #[cfg(target_family = "wasm")]
        SettingId::ClearWebStorage => {
            let target_app = app.clone();
            Button::new("settings-clear-web-storage")
                .outline()
                .small()
                .label("Clear…")
                .on_click(move |_, window, application| {
                    window.close_dialog(application);
                    crate::chrome::open_clear_web_storage_dialog(
                        target_app.clone(),
                        window,
                        application,
                    );
                })
                .into_any_element()
        }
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
        SettingId::AlwaysShowTabBar => {
            let target_app = app.clone();
            Switch::new("settings-always-show-tab-bar")
                .small()
                .checked(snapshot.always_show_tab_bar)
                .on_change(move |checked: &bool, window, application| {
                    dispatch_setting(
                        &target_app,
                        AppCommand::SetAlwaysShowTabBar(*checked),
                        window,
                        application,
                    );
                })
                .into_any_element()
        }
        #[cfg(target_os = "linux")]
        SettingId::WindowDecorations => {
            let selected_index = match snapshot.window_decorations {
                WindowDecorationsMode::Server => 0,
                WindowDecorationsMode::Client => 1,
            };
            let target_app = app.clone();
            TabBar::new("settings-window-decorations")
                .segmented()
                .small()
                .selected_index(selected_index)
                .on_click(move |index: &usize, window, application| {
                    let mode = match index {
                        1 => WindowDecorationsMode::Client,
                        _ => WindowDecorationsMode::Server,
                    };
                    dispatch_setting(
                        &target_app,
                        AppCommand::SetWindowDecorations(mode),
                        window,
                        application,
                    );
                })
                .child(Tab::new().label("System (SSD)"))
                .child(Tab::new().label("Client (CSD)"))
                .into_any_element()
        }
        SettingId::UiFontFamily => render_font_picker(
            "settings-ui-font-family",
            snapshot.presentation.ui_font_family.as_deref(),
            available_fonts,
            app.clone(),
            AppCommand::SetUiFontFamily,
        ),
        SettingId::UiFontSize => {
            let current = snapshot
                .presentation
                .ui_font_size_px
                .unwrap_or(DEFAULT_UI_FONT_SIZE_PX);
            render_stepper(
                "settings-ui-font-size",
                format!("{:.0} px", current),
                current <= MIN_UI_FONT_SIZE_PX + 0.01,
                current >= MAX_UI_FONT_SIZE_PX - 0.01,
                {
                    let target_app = app.clone();
                    move |window, application| {
                        let next = (current - 1.0).max(MIN_UI_FONT_SIZE_PX);
                        dispatch_setting(
                            &target_app,
                            AppCommand::SetUiFontSize(Some(next)),
                            window,
                            application,
                        );
                    }
                },
                {
                    let target_app = app.clone();
                    move |window, application| {
                        let next = (current + 1.0).min(MAX_UI_FONT_SIZE_PX);
                        dispatch_setting(
                            &target_app,
                            AppCommand::SetUiFontSize(Some(next)),
                            window,
                            application,
                        );
                    }
                },
            )
        }
        SettingId::LayoutMode => {
            let selected_index = match snapshot.presentation.layout_mode {
                DocumentLayoutMode::Fill => 0,
                DocumentLayoutMode::PaperContinuous => 1,
                DocumentLayoutMode::PaperPaged => 2,
            };
            let target_app = app.clone();
            TabBar::new("settings-layout-mode")
                .segmented()
                .small()
                .selected_index(selected_index)
                .on_click(move |index: &usize, window, application| {
                    let mode = match index {
                        0 => DocumentLayoutMode::Fill,
                        2 => DocumentLayoutMode::PaperPaged,
                        _ => DocumentLayoutMode::PaperContinuous,
                    };
                    dispatch_setting(
                        &target_app,
                        AppCommand::SetLayoutMode(mode),
                        window,
                        application,
                    );
                })
                .child(Tab::new().label("Fill"))
                .child(Tab::new().label("Paper"))
                .child(Tab::new().label("Paged"))
                .into_any_element()
        }
        SettingId::PageSize => {
            let selected_index = match snapshot.presentation.page_size {
                PageSizePreset::Letter => 0,
                PageSizePreset::A4 => 1,
                PageSizePreset::Legal => 2,
            };
            let target_app = app.clone();
            TabBar::new("settings-page-size")
                .segmented()
                .small()
                .selected_index(selected_index)
                .on_click(move |index: &usize, window, application| {
                    let size = match index {
                        1 => PageSizePreset::A4,
                        2 => PageSizePreset::Legal,
                        _ => PageSizePreset::Letter,
                    };
                    dispatch_setting(
                        &target_app,
                        AppCommand::SetPageSize(size),
                        window,
                        application,
                    );
                })
                .child(Tab::new().label("Letter"))
                .child(Tab::new().label("A4"))
                .child(Tab::new().label("Legal"))
                .into_any_element()
        }
        SettingId::Margins => {
            render_margin_preset_picker(snapshot.presentation.margins_pt, app.clone())
        }
        SettingId::EditorFontFamily => render_font_picker(
            "settings-editor-font-family",
            snapshot.presentation.editor_font_family.as_deref(),
            available_fonts,
            app.clone(),
            AppCommand::SetEditorFontFamily,
        ),
        SettingId::ParagraphFontSize => {
            let current = snapshot.presentation.paragraph_font_size_pt;
            render_stepper(
                "settings-paragraph-font-size",
                format_pt(current),
                current <= MIN_PARAGRAPH_FONT_SIZE_PT + 0.01,
                current >= MAX_PARAGRAPH_FONT_SIZE_PT - 0.01,
                {
                    let target_app = app.clone();
                    move |window, application| {
                        let next = ((current - 0.5) * 2.0).round() / 2.0;
                        dispatch_setting(
                            &target_app,
                            AppCommand::SetParagraphFontSize(next.max(MIN_PARAGRAPH_FONT_SIZE_PT)),
                            window,
                            application,
                        );
                    }
                },
                {
                    let target_app = app.clone();
                    move |window, application| {
                        let next = ((current + 0.5) * 2.0).round() / 2.0;
                        dispatch_setting(
                            &target_app,
                            AppCommand::SetParagraphFontSize(next.min(MAX_PARAGRAPH_FONT_SIZE_PT)),
                            window,
                            application,
                        );
                    }
                },
            )
        }
        SettingId::LineSpacing => {
            let current = snapshot.presentation.line_spacing;
            render_stepper(
                "settings-line-spacing",
                format!("{:.2}×", current),
                current <= MIN_LINE_SPACING + 0.005,
                current >= MAX_LINE_SPACING - 0.005,
                {
                    let target_app = app.clone();
                    move |window, application| {
                        let next = ((current - 0.05) * 100.0).round() / 100.0;
                        dispatch_setting(
                            &target_app,
                            AppCommand::SetLineSpacing(next.max(MIN_LINE_SPACING)),
                            window,
                            application,
                        );
                    }
                },
                {
                    let target_app = app.clone();
                    move |window, application| {
                        let next = ((current + 0.05) * 100.0).round() / 100.0;
                        dispatch_setting(
                            &target_app,
                            AppCommand::SetLineSpacing(next.min(MAX_LINE_SPACING)),
                            window,
                            application,
                        );
                    }
                },
            )
        }
        SettingId::ParagraphSpacing => {
            let current = snapshot.presentation.paragraph_spacing_pt;
            render_stepper(
                "settings-paragraph-spacing",
                format_pt(current),
                current <= MIN_PARAGRAPH_SPACING_PT + 0.01,
                current >= MAX_PARAGRAPH_SPACING_PT - 0.01,
                {
                    let target_app = app.clone();
                    move |window, application| {
                        let next = (current - 2.0).max(MIN_PARAGRAPH_SPACING_PT);
                        dispatch_setting(
                            &target_app,
                            AppCommand::SetParagraphSpacing(next),
                            window,
                            application,
                        );
                    }
                },
                {
                    let target_app = app.clone();
                    move |window, application| {
                        let next = (current + 2.0).min(MAX_PARAGRAPH_SPACING_PT);
                        dispatch_setting(
                            &target_app,
                            AppCommand::SetParagraphSpacing(next),
                            window,
                            application,
                        );
                    }
                },
            )
        }
        SettingId::ParagraphAlign => {
            let selected_index = match snapshot.presentation.paragraph_align {
                TextAlign::Left => 0,
                TextAlign::Center => 1,
                TextAlign::Right => 2,
                TextAlign::Justify => 3,
            };
            let target_app = app.clone();
            TabBar::new("settings-paragraph-align")
                .segmented()
                .small()
                .selected_index(selected_index)
                .on_click(move |index: &usize, window, application| {
                    let align = match index {
                        1 => TextAlign::Center,
                        2 => TextAlign::Right,
                        3 => TextAlign::Justify,
                        _ => TextAlign::Left,
                    };
                    dispatch_setting(
                        &target_app,
                        AppCommand::SetParagraphAlign(align),
                        window,
                        application,
                    );
                })
                .child(Tab::new().label("Left"))
                .child(Tab::new().label("Center"))
                .child(Tab::new().label("Right"))
                .child(Tab::new().label("Justify"))
                .into_any_element()
        }
        SettingId::HeadingSize(level) => {
            let current = snapshot.presentation.heading_sizes_pt[usize::from(level - 1)];
            let id = SharedString::from(format!("settings-heading-{level}-size"));
            render_stepper(
                id,
                format_pt(current),
                current <= MIN_HEADING_FONT_SIZE_PT + 0.01,
                current >= MAX_HEADING_FONT_SIZE_PT - 0.01,
                {
                    let target_app = app.clone();
                    move |window, application| {
                        let next = ((current - 0.5) * 2.0).round() / 2.0;
                        dispatch_setting(
                            &target_app,
                            AppCommand::SetHeadingFontSize {
                                level,
                                size_pt: next.max(MIN_HEADING_FONT_SIZE_PT),
                            },
                            window,
                            application,
                        );
                    }
                },
                {
                    let target_app = app.clone();
                    move |window, application| {
                        let next = ((current + 0.5) * 2.0).round() / 2.0;
                        dispatch_setting(
                            &target_app,
                            AppCommand::SetHeadingFontSize {
                                level,
                                size_pt: next.min(MAX_HEADING_FONT_SIZE_PT),
                            },
                            window,
                            application,
                        );
                    }
                },
            )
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
        SettingId::FrontmatterDisplay => {
            let selected_index = match snapshot.frontmatter_display {
                FrontmatterDisplayMode::Expanded => 0,
                FrontmatterDisplayMode::Collapsed => 1,
                FrontmatterDisplayMode::Hidden => 2,
            };
            let target_app = app.clone();
            TabBar::new("settings-frontmatter-display")
                .segmented()
                .small()
                .selected_index(selected_index)
                .on_click(move |index: &usize, window, application| {
                    let display = match index {
                        1 => FrontmatterDisplayMode::Collapsed,
                        2 => FrontmatterDisplayMode::Hidden,
                        _ => FrontmatterDisplayMode::Expanded,
                    };
                    dispatch_setting(
                        &target_app,
                        AppCommand::SetFrontmatterDisplay(display),
                        window,
                        application,
                    );
                })
                .child(Tab::new().label("Expanded"))
                .child(Tab::new().label("Collapsed"))
                .child(Tab::new().label("Hidden"))
                .into_any_element()
        }
        SettingId::FrontmatterView => {
            let selected_index = match snapshot.frontmatter_view {
                FrontmatterCardView::Fields => 0,
                FrontmatterCardView::Source => 1,
            };
            let target_app = app.clone();
            TabBar::new("settings-frontmatter-view")
                .segmented()
                .small()
                .selected_index(selected_index)
                .on_click(move |index: &usize, window, application| {
                    let card_view = match index {
                        1 => FrontmatterCardView::Source,
                        _ => FrontmatterCardView::Fields,
                    };
                    dispatch_setting(
                        &target_app,
                        AppCommand::SetFrontmatterView(card_view),
                        window,
                        application,
                    );
                })
                .child(Tab::new().label("Fields"))
                .child(Tab::new().label("Source"))
                .into_any_element()
        }
    }
}

/// Dispatches a cloned reset `AppCommand` from a setting row's inline reset button.
pub(super) fn dispatch_setting_command(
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
        AppCommand::SetAlwaysShowTabBar(visible) => AppCommand::SetAlwaysShowTabBar(*visible),
        AppCommand::SetWindowDecorations(mode) => AppCommand::SetWindowDecorations(*mode),
        AppCommand::SetStatusMetric(metric) => AppCommand::SetStatusMetric(*metric),
        AppCommand::SetSoftBreaksVisible(visible) => AppCommand::SetSoftBreaksVisible(*visible),
        AppCommand::SetHardBreakMarkersVisible(visible) => {
            AppCommand::SetHardBreakMarkersVisible(*visible)
        }
        AppCommand::SetCollapsibleHeadings(enabled) => AppCommand::SetCollapsibleHeadings(*enabled),
        AppCommand::SetFrontmatterDisplay(display) => AppCommand::SetFrontmatterDisplay(*display),
        AppCommand::SetFrontmatterView(card_view) => AppCommand::SetFrontmatterView(*card_view),
        AppCommand::SetLaunchBehavior(behavior) => AppCommand::SetLaunchBehavior(*behavior),
        AppCommand::SetLaunchTargetsOverrideSession(override_session) => {
            AppCommand::SetLaunchTargetsOverrideSession(*override_session)
        }
        AppCommand::SetLayoutMode(mode) => AppCommand::SetLayoutMode(*mode),
        AppCommand::SetPageSize(size) => AppCommand::SetPageSize(*size),
        AppCommand::SetMargins(edges) => AppCommand::SetMargins(*edges),
        AppCommand::SetLineSpacing(spacing) => AppCommand::SetLineSpacing(*spacing),
        AppCommand::SetParagraphSpacing(spacing) => AppCommand::SetParagraphSpacing(*spacing),
        AppCommand::SetParagraphAlign(align) => AppCommand::SetParagraphAlign(*align),
        AppCommand::SetParagraphFontSize(size) => AppCommand::SetParagraphFontSize(*size),
        AppCommand::SetHeadingFontSize { level, size_pt } => AppCommand::SetHeadingFontSize {
            level: *level,
            size_pt: *size_pt,
        },
        AppCommand::SetEditorFontFamily(family) => AppCommand::SetEditorFontFamily(family.clone()),
        AppCommand::SetUiFontFamily(family) => AppCommand::SetUiFontFamily(family.clone()),
        AppCommand::SetUiFontSize(size) => AppCommand::SetUiFontSize(*size),
        _ => return,
    };
    dispatch_setting(app, cloned, window, application);
}
