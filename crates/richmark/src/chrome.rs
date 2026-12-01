//! Application chrome rendering: title bar, auto-hiding tab strip, sidebar, and footer status bar.

use crate::RichmarkApp;
#[cfg(not(target_family = "wasm"))]
use crate::app_commands::SaveAs;
use crate::app_commands::{
    ActiveDocumentStats, ActiveExternalChangePending, ActiveOutlineHeadings, ActiveTabIndex,
    ActiveWindowTitle, AppCommand, FooterVisible, HardBreakMarkersVisible, Save, SidebarOpen,
    SoftBreaksVisible, SourceRevealed,
};
use gpui_kit::WeakEntity;
use gpui_kit::assets::{IconName, icon_assets};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::separator::Separator;
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, TitleBar};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, div, px,
};
use gpui_rich::gpui::view::{Copy, Cut, Paste, Redo, SelectAll, Undo};

// Static SVG icons embedded directly for both native desktop and WebAssembly builds.
icon_assets!(
    pub RichmarkIcons,
    [
        Check,
        ChevronDown,
        ChevronRight,
        Close,
        Code,
        FilePlus,
        FolderOpen,
        Menu,
        PanelLeft,
        PanelLeftClose,
        PanelLeftOpen,
        RefreshCw,
        TriangleAlert,
        Upload,
        WindowClose,
        WindowMaximize,
        WindowMinimize,
        WindowRestore,
        X,
    ]
);

/// Renders the title bar with document shortcuts, a centered title, and the app menu.
pub fn render_title_bar(app: &RichmarkApp, context: &mut Context<RichmarkApp>) -> AnyElement {
    let theme = context.theme();
    let sidebar_open = app.query(SidebarOpen, context);
    let source_revealed = app.query(SourceRevealed, context).unwrap_or(false);
    let soft_breaks_visible = app.query(SoftBreaksVisible, context);
    let hard_break_markers_visible = app.query(HardBreakMarkersVisible, context);
    let footer_visible = app.query(FooterVisible, context);
    let window_title = app.query(ActiveWindowTitle, context);
    let active_tab_id = app.active_tab_id();
    let app_focus = app.focus_handle();
    let editor_focus = app
        .editor(context)
        .map(|editor| editor.focus_handle.clone());
    let app_entity = context.entity().downgrade();
    let file_app = app_entity.clone();

    let sidebar_icon = if sidebar_open {
        IconName::PanelLeftClose
    } else {
        IconName::PanelLeftOpen
    };

    div()
        .relative()
        .w_full()
        .child(
            TitleBar::new()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .on_mouse_down(MouseButton::Left, |_event, _window, application| {
                            application.stop_propagation();
                        })
                        .on_mouse_up(MouseButton::Left, |_event, _window, application| {
                            application.stop_propagation();
                        })
                        .child(
                            Button::new("toggle-sidebar")
                                .ghost()
                                .small()
                                .icon(sidebar_icon)
                                .when(sidebar_open, |button| {
                                    button
                                        .bg(theme.secondary)
                                        .text_color(theme.secondary_foreground)
                                })
                                .tooltip(if sidebar_open {
                                    "Hide sidebar"
                                } else {
                                    "Show sidebar"
                                })
                                .on_click(context.listener(
                                    move |this, _event, _window, context| {
                                        this.dispatch_command(
                                            AppCommand::SetSidebarOpen(!sidebar_open),
                                            context,
                                        );
                                    },
                                )),
                        )
                        .child({
                            #[cfg(target_family = "wasm")]
                            let (open_icon, open_label, open_tooltip) =
                                (IconName::Upload, "Upload", "Upload document");
                            #[cfg(not(target_family = "wasm"))]
                            let (open_icon, open_label, open_tooltip) =
                                (IconName::FolderOpen, "Open", "Open document");

                            Button::new("open-document")
                                .ghost()
                                .small()
                                .icon(open_icon)
                                .label(open_label)
                                .tooltip(open_tooltip)
                                .on_click(context.listener(|this, _event, window, context| {
                                    this.prompt_open_document(window, context);
                                }))
                        })
                        .child(
                            Button::new("new-document")
                                .ghost()
                                .small()
                                .icon(IconName::FilePlus)
                                .label("New")
                                .tooltip("New document")
                                .on_click(context.listener(|this, _event, window, context| {
                                    this.dispatch_command_in_window(
                                        AppCommand::NewTab,
                                        window,
                                        context,
                                    );
                                })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .pr(px(8.0))
                        .on_mouse_down(MouseButton::Left, |_event, _window, application| {
                            application.stop_propagation();
                        })
                        .on_mouse_up(MouseButton::Left, |_event, _window, application| {
                            application.stop_propagation();
                        })
                        .child(
                            Button::new("app-menu")
                                .ghost()
                                .small()
                                .icon(IconName::Menu)
                                .tooltip("Menu")
                                .dropdown_menu_with_anchor(
                                    Anchor::TopRight,
                                    move |menu, window, context| {
                                        let file_app = file_app.clone();
                                        let file_focus = app_focus.clone();
                                        let view_app = app_entity.clone();
                                        let settings_app = app_entity.clone();
                                        let menu = menu.submenu(
                                            "File",
                                            window,
                                            context,
                                            move |menu, _, _| {
                                                #[cfg(target_family = "wasm")]
                                                let (open_label, save_label) =
                                                    ("Upload…", "Download");
                                                #[cfg(not(target_family = "wasm"))]
                                                let (open_label, save_label) = ("Open…", "Save");

                                                let open_app = file_app.clone();
                                                let menu = menu
                                                    .action_context(file_focus.clone())
                                                    .item(command_item(
                                                        "New Document",
                                                        &file_app,
                                                        || AppCommand::NewTab,
                                                    ))
                                                    .item(PopupMenuItem::new(open_label).on_click(
                                                        move |_, window, application| {
                                                            if let Some(entity) = open_app.upgrade()
                                                            {
                                                                entity.update(
                                                                    application,
                                                                    |app, context| {
                                                                        app.prompt_open_document(
                                                                            window, context,
                                                                        );
                                                                    },
                                                                );
                                                            }
                                                        },
                                                    ))
                                                    .separator()
                                                    .item(
                                                        PopupMenuItem::new(save_label)
                                                            .action(Box::new(Save)),
                                                    );
                                                #[cfg(not(target_family = "wasm"))]
                                                let menu = menu.item(
                                                    PopupMenuItem::new("Save As…")
                                                        .action(Box::new(SaveAs)),
                                                );
                                                menu.separator().item(match active_tab_id {
                                                    Some(tab_id) => command_item(
                                                        "Close Tab",
                                                        &file_app,
                                                        move || AppCommand::CloseTab(tab_id),
                                                    ),
                                                    None => PopupMenuItem::new("Close Tab")
                                                        .disabled(true),
                                                })
                                            },
                                        );
                                        let menu = if let Some(focus) = editor_focus.clone() {
                                            menu.submenu(
                                                "Edit",
                                                window,
                                                context,
                                                move |menu, _, _| {
                                                    menu.action_context(focus.clone())
                                                        .item(
                                                            PopupMenuItem::new("Undo")
                                                                .action(Box::new(Undo)),
                                                        )
                                                        .item(
                                                            PopupMenuItem::new("Redo")
                                                                .action(Box::new(Redo)),
                                                        )
                                                        .separator()
                                                        .item(
                                                            PopupMenuItem::new("Cut")
                                                                .action(Box::new(Cut)),
                                                        )
                                                        .item(
                                                            PopupMenuItem::new("Copy")
                                                                .action(Box::new(Copy)),
                                                        )
                                                        .item(
                                                            PopupMenuItem::new("Paste")
                                                                .action(Box::new(Paste)),
                                                        )
                                                        .separator()
                                                        .item(
                                                            PopupMenuItem::new("Select All")
                                                                .action(Box::new(SelectAll)),
                                                        )
                                                },
                                            )
                                        } else {
                                            menu.item(PopupMenuItem::new("Edit").disabled(true))
                                        };
                                        menu.submenu("View", window, context, move |menu, _, _| {
                                            menu.item(
                                                command_item("Source Mode", &view_app, move || {
                                                    AppCommand::SetSourceRevealed(!source_revealed)
                                                })
                                                .checked(source_revealed),
                                            )
                                            .item(
                                                command_item(
                                                    "Show Soft Breaks in Rich Mode",
                                                    &view_app,
                                                    move || {
                                                        AppCommand::SetSoftBreaksVisible(
                                                            !soft_breaks_visible,
                                                        )
                                                    },
                                                )
                                                .checked(soft_breaks_visible),
                                            )
                                            .item(
                                                command_item(
                                                    "Show Hard Break Markers in Rich Mode",
                                                    &view_app,
                                                    move || {
                                                        AppCommand::SetHardBreakMarkersVisible(
                                                            !hard_break_markers_visible,
                                                        )
                                                    },
                                                )
                                                .checked(hard_break_markers_visible),
                                            )
                                            .separator()
                                            .item(
                                                command_item("Sidebar", &view_app, move || {
                                                    AppCommand::SetSidebarOpen(!sidebar_open)
                                                })
                                                .checked(sidebar_open),
                                            )
                                            .item(
                                                command_item("Footer Bar", &view_app, move || {
                                                    AppCommand::SetFooterVisible(!footer_visible)
                                                })
                                                .checked(footer_visible),
                                            )
                                        })
                                        .separator()
                                        .item(
                                            PopupMenuItem::new("Settings…").on_click(
                                                move |_, window, application| {
                                                    if let Some(entity) = settings_app.upgrade() {
                                                        entity.update(
                                                            application,
                                                            |app, context| {
                                                                app.open_settings(window, context);
                                                            },
                                                        );
                                                    }
                                                },
                                            ),
                                        )
                                    },
                                ),
                        ),
                ),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .px(px(220.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.foreground)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(window_title),
                ),
        )
        .into_any_element()
}

fn command_item(
    label: &'static str,
    app: &WeakEntity<RichmarkApp>,
    command: impl Fn() -> AppCommand + 'static,
) -> PopupMenuItem {
    let app = app.clone();
    PopupMenuItem::new(label).on_click(move |_, window, application| {
        if let Some(entity) = app.upgrade() {
            entity.update(application, |app, context| {
                app.dispatch_command_in_window(command(), window, context);
            });
        }
    })
}

/// Renders the auto-hiding document tab strip when more than one tab is open.
pub fn render_tab_bar(app: &RichmarkApp, context: &mut Context<RichmarkApp>) -> Option<AnyElement> {
    if app.tabs().len() <= 1 {
        return None;
    }

    let theme = context.theme();
    let active_index = app.query(ActiveTabIndex, context);

    let tabs: Vec<Tab> = app
        .tabs()
        .iter()
        .map(|tab| {
            let tab_id = tab.id();
            let label = tab.display_title(context);
            Tab::new().label(label).suffix(
                div()
                    .pl_1()
                    .on_mouse_down(MouseButton::Left, |_event, _window, application| {
                        application.stop_propagation();
                    })
                    .child(
                        Button::new(("close-tab", tab_id))
                            .ghost()
                            .xsmall()
                            .icon(IconName::X)
                            .on_click(context.listener(move |this, _event, window, context| {
                                this.dispatch_command_in_window(
                                    AppCommand::CloseTab(tab_id),
                                    window,
                                    context,
                                );
                            })),
                    ),
            )
        })
        .collect();

    Some(
        div()
            .w_full()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.background)
            .px_2()
            .py_1()
            .child(
                TabBar::new("document-tabs")
                    .segmented()
                    .small()
                    .max_width(px(200.0))
                    .track_scroll(app.tab_scroll_handle())
                    .selected_index(active_index)
                    .on_click(context.listener(|this, index: &usize, window, context| {
                        this.dispatch_command_in_window(
                            AppCommand::SelectTab(*index),
                            window,
                            context,
                        );
                    }))
                    .children(tabs),
            )
            .into_any_element(),
    )
}

/// Renders the collapsible document outline sidebar when open.
pub fn render_sidebar(app: &RichmarkApp, context: &mut Context<RichmarkApp>) -> Option<AnyElement> {
    if !app.query(SidebarOpen, context) {
        return None;
    }

    let theme = context.theme();
    let headings = app.query(ActiveOutlineHeadings, context);
    let cursor_offset = app.active_cursor_byte_offset(context);
    let active_heading_index = headings
        .iter()
        .rposition(|heading| heading.line_offset <= cursor_offset);

    let items: Vec<AnyElement> = if headings.is_empty() {
        vec![
            div()
                .flex_shrink_0()
                .px_2()
                .py_1()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("No headings yet")
                .into_any_element(),
        ]
    } else {
        headings
            .into_iter()
            .enumerate()
            .map(|(index, heading)| {
                let is_active = active_heading_index == Some(index);
                let indent = px(8.0 + f32::from(heading.level.saturating_sub(1)) * 12.0);
                let target_offset = heading.content_offset;

                div()
                    .id(("outline-heading", index))
                    .flex_shrink_0()
                    .w_full()
                    .pl(indent)
                    .pr_2()
                    .py_1()
                    .rounded(theme.radius)
                    .text_xs()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .when(is_active, |row| {
                        row.bg(theme.secondary)
                            .text_color(theme.secondary_foreground)
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .when(!is_active, |row| {
                        row.text_color(theme.muted_foreground)
                            .hover(|style| style.bg(theme.secondary).text_color(theme.foreground))
                    })
                    .on_click(context.listener(move |this, _event, window, context| {
                        this.dispatch_command_in_window(
                            AppCommand::JumpToOffset(target_offset),
                            window,
                            context,
                        );
                    }))
                    .child(heading.text)
                    .into_any_element()
            })
            .collect()
    };

    Some(
        div()
            .w(px(210.0))
            .h_full()
            .min_h_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex_shrink_0()
                    .px_4()
                    .pt_3()
                    .pb_2()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.muted_foreground)
                    .child("Outline"),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_2()
                    .pb_2()
                    .overflow_y_scrollbar()
                    .id("outline-list")
                    .children(items),
            )
            .into_any_element(),
    )
}

/// Renders the warning ribbon above the footer when the active document changed on disk
/// while local unsaved edits exist.
pub fn render_external_change_ribbon(
    app: &RichmarkApp,
    context: &mut Context<RichmarkApp>,
) -> Option<AnyElement> {
    if !app.query(ActiveExternalChangePending, context) {
        return None;
    }

    let tab_id = app.active_tab_id()?;
    let theme = context.theme();

    Some(
        StatusBar::new()
            .bg(theme.warning.opacity(0.12))
            .border_color(theme.warning.opacity(0.35))
            .text_color(theme.foreground)
            .left(
                Icon::new(IconName::TriangleAlert)
                    .small()
                    .text_color(theme.warning),
            )
            .left("File changed on disk while you have unsaved edits.")
            .right(
                Button::new("external-change-reload")
                    .warning()
                    .xsmall()
                    .icon(IconName::RefreshCw)
                    .label("Reload")
                    .tooltip("Discard local edits and reload from disk")
                    .on_click(context.listener(move |this, _event, window, context| {
                        this.dispatch_command_in_window(
                            AppCommand::ReloadFromDisk(tab_id),
                            window,
                            context,
                        );
                    })),
            )
            .right(
                Button::new("external-change-keep")
                    .ghost()
                    .xsmall()
                    .label("Keep changes")
                    .tooltip("Dismiss warning and keep local edits")
                    .on_click(context.listener(move |this, _event, _window, context| {
                        this.dispatch_command(AppCommand::DismissExternalChange(tab_id), context);
                    })),
            )
            .into_any_element(),
    )
}

/// Renders the compact footer status bar when visible.
pub fn render_footer_bar(
    app: &RichmarkApp,
    context: &mut Context<RichmarkApp>,
) -> Option<AnyElement> {
    if !app.query(FooterVisible, context) {
        return None;
    }

    let theme = context.theme();
    let source_revealed = app.query(SourceRevealed, context).unwrap_or(false);
    let stats = app.query(ActiveDocumentStats, context);
    let metric_label = app.status_metric().format(stats);
    let cursor_label = format!("Ln {}, Col {}", stats.line, stats.column);

    Some(
        StatusBar::new()
            .left(
                Button::new("footer-toggle-source")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Code)
                    .label(if source_revealed { "Source" } else { "Rich" })
                    .when(source_revealed, |button| {
                        button
                            .bg(theme.secondary)
                            .text_color(theme.secondary_foreground)
                    })
                    .on_click(context.listener(move |this, _event, _window, context| {
                        this.dispatch_command(
                            AppCommand::SetSourceRevealed(!source_revealed),
                            context,
                        );
                    })),
            )
            .left(Separator::vertical().h(px(12.0)))
            .left(cursor_label)
            .right(
                Button::new("footer-stats")
                    .ghost()
                    .xsmall()
                    .label(metric_label)
                    .tooltip("Click to switch metric")
                    .on_click(context.listener(|this, _event, _window, context| {
                        this.dispatch_command(AppCommand::CycleStatusMetric, context);
                    })),
            )
            .right(Separator::vertical().h(px(12.0)))
            .right("UTF-8")
            .into_any_element(),
    )
}
