//! Application chrome rendering: title bar, auto-hiding tab strip, sidebar, and footer status bar.

mod panes;
mod sidebar;

pub use self::panes::{render_binary_notice, render_external_change_ribbon, render_footer_bar};
pub use self::sidebar::render_sidebar;
use crate::RichmarkApp;
use crate::app::commands::{
    ActiveTabIndex, ActiveWindowTitle, AppCommand, FooterVisible, HardBreakMarkersVisible, Save,
    SidebarOpen, SoftBreaksVisible, SourceRevealed,
};
#[cfg(not(target_family = "wasm"))]
use crate::app::commands::{OpenDirectoryPath, SaveAs};
use gpui_kit::WeakEntity;
use gpui_kit::assets::{IconName, icon_assets};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, TitleBar};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, ClickEvent, Context, FontWeight, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Styled as _, div, px,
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
        File,
        FilePlus,
        Folder,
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
    let source_revealed = app.query(SourceRevealed, context);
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
    #[cfg(not(target_family = "wasm"))]
    let open_options_app = app_entity.clone();
    #[cfg(not(target_family = "wasm"))]
    let has_open_directory = app.query(OpenDirectoryPath, context).is_some();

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
                            {
                                Button::new("open-document")
                                    .ghost()
                                    .small()
                                    .icon(IconName::Upload)
                                    .label("Upload")
                                    .tooltip("Upload document")
                                    .on_click(context.listener(|this, _event, window, context| {
                                        this.prompt_open_document(window, context);
                                    }))
                                    .into_any_element()
                            }
                            #[cfg(not(target_family = "wasm"))]
                            {
                                let open_options_app = open_options_app.clone();
                                div()
                                    .flex()
                                    .items_center()
                                    .child(
                                        Button::new("open-document")
                                            .ghost()
                                            .small()
                                            .icon(IconName::FolderOpen)
                                            .label("Open")
                                            .tooltip("Open file or folder")
                                            .on_click(context.listener(
                                                |this, _event, window, context| {
                                                    this.prompt_open_path(window, context);
                                                },
                                            )),
                                    )
                                    .child(
                                        Button::new("open-options")
                                            .ghost()
                                            .small()
                                            .icon(IconName::ChevronDown)
                                            .tooltip("Open options")
                                            .dropdown_menu_with_anchor(
                                                Anchor::TopLeft,
                                                move |menu, _window, _context| {
                                                    let file_target = open_options_app.clone();
                                                    let folder_target = open_options_app.clone();
                                                    let close_item = if has_open_directory {
                                                        command_item(
                                                            "Close Folder",
                                                            &open_options_app,
                                                            || AppCommand::CloseDirectory,
                                                        )
                                                    } else {
                                                        PopupMenuItem::new("Close Folder")
                                                            .disabled(true)
                                                    };
                                                    menu.item(
                                                        PopupMenuItem::new("Open File…").on_click(
                                                            move |_, window, application| {
                                                                if let Some(entity) =
                                                                    file_target.upgrade()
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
                                                        ),
                                                    )
                                                    .item(
                                                        PopupMenuItem::new("Open Folder…")
                                                            .on_click(
                                                                move |_, window, application| {
                                                                    if let Some(entity) =
                                                                        folder_target.upgrade()
                                                                    {
                                                                        entity.update(
                                                                            application,
                                                                            |app, context| {
                                                                                app.prompt_open_directory(
                                                                                    window, context,
                                                                                );
                                                                            },
                                                                        );
                                                                    }
                                                                },
                                                            ),
                                                    )
                                                    .separator()
                                                    .item(close_item)
                                                },
                                            ),
                                    )
                                    .into_any_element()
                            }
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
                                                let (open_label, save_label) =
                                                    ("Open File…", "Save");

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
                                                    ));
                                                #[cfg(not(target_family = "wasm"))]
                                                let menu = {
                                                    let open_folder_app = file_app.clone();
                                                    let close_folder_item = if has_open_directory {
                                                        command_item(
                                                            "Close Folder",
                                                            &file_app,
                                                            || AppCommand::CloseDirectory,
                                                        )
                                                    } else {
                                                        PopupMenuItem::new("Close Folder")
                                                            .disabled(true)
                                                    };
                                                    menu.item(
                                                        PopupMenuItem::new("Open Folder…")
                                                            .on_click(
                                                                move |_, window, application| {
                                                                    if let Some(entity) =
                                                                        open_folder_app.upgrade()
                                                                    {
                                                                        entity.update(
                                                                            application,
                                                                            |app, context| {
                                                                                app.prompt_open_directory(
                                                                                    window, context,
                                                                                );
                                                                            },
                                                                        );
                                                                    }
                                                                },
                                                            ),
                                                    )
                                                    .item(close_folder_item)
                                                };
                                                let menu = menu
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
                                            let source_mode_item = match source_revealed {
                                                Some(revealed) => command_item(
                                                    "Source Mode",
                                                    &view_app,
                                                    move || {
                                                        AppCommand::SetSourceRevealed(!revealed)
                                                    },
                                                )
                                                .checked(revealed),
                                                None => PopupMenuItem::new("Source Mode")
                                                    .disabled(true),
                                            };
                                            menu.item(source_mode_item)
                                            .item(
                                                command_item("Soft Breaks", &view_app, move || {
                                                    AppCommand::SetSoftBreaksVisible(
                                                        !soft_breaks_visible,
                                                    )
                                                })
                                                .checked(soft_breaks_visible),
                                            )
                                            .item(
                                                command_item(
                                                    "Hard Break Markers",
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
            let is_preview = tab.is_preview(context);
            Tab::new()
                .label(label)
                .when(is_preview, |tab_item| tab_item.italic())
                .when(is_preview, |tab_item| {
                    tab_item.on_click(context.listener(
                        move |this, event: &ClickEvent, window, context| {
                            if event.click_count() >= 2 {
                                this.dispatch_command_in_window(
                                    AppCommand::PromotePreviewTab(tab_id),
                                    window,
                                    context,
                                );
                            }
                        },
                    ))
                })
                .suffix(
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
                                .tooltip("Close tab")
                                .on_click(context.listener(
                                    move |this, _event, window, context| {
                                        this.dispatch_command_in_window(
                                            AppCommand::CloseTab(tab_id),
                                            window,
                                            context,
                                        );
                                    },
                                )),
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
