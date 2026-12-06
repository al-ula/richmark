//! Application chrome rendering: title bar, app menu, settings dialog, tab strip, sidebar, and status bar.

mod close_confirm;
mod command_launcher;
mod keymap;
mod menu;
mod panes;
mod settings;
mod sidebar;

pub use self::close_confirm::{
    UnsavedDocumentEntry, open_multi_close_dialog, open_single_close_dialog,
};
pub use self::command_launcher::open_command_launcher;
pub use self::keymap::open_keymap_dialog;
use self::menu::render_app_menu;
#[cfg(not(target_family = "wasm"))]
use self::menu::{append_open_recent_menu, command_item};
pub use self::panes::{
    render_binary_notice, render_external_change_ribbon, render_footer_bar, render_tab_bar,
};
pub use self::settings::open_settings_dialog;
pub use self::sidebar::render_sidebar;
use crate::RichmarkApp;
use crate::app::commands::{ActiveTabIsReadOnly, ActiveWindowTitle, AppCommand, SidebarOpen};
#[cfg(not(target_family = "wasm"))]
use crate::app::commands::{OpenDirectoryPath, RecentDirectories, RecentFiles};
#[cfg(not(target_family = "wasm"))]
use gpui_kit::Anchor;
use gpui_kit::assets::{IconName, icon_assets};
use gpui_kit::component::button::{Button, ButtonVariants as _};
#[cfg(not(target_family = "wasm"))]
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, TitleBar};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Styled as _, div, px,
};

// Static SVG icons embedded directly for both native desktop and WebAssembly builds.
icon_assets!(
    pub RichmarkIcons,
    [
        Check,
        ChevronDown,
        ChevronLeft,
        ChevronRight,
        Close,
        Code,
        File,
        FilePlus,
        Folder,
        FolderOpen,
        Hash,
        Lock,
        Menu,
        Minus,
        Monitor,
        Moon,
        Palette,
        PanelLeft,
        PanelLeftClose,
        PanelLeftOpen,
        Plus,
        Redo2,
        RefreshCw,
        Save,
        Search,
        Settings,
        Sun,
        Trash,
        TriangleAlert,
        Undo2,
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
    let app_menu = render_app_menu(app, context);
    let theme = context.theme();
    let sidebar_open = app.query(SidebarOpen, context);
    let active_read_only = app.query(ActiveTabIsReadOnly, context);
    let window_title = app.query(ActiveWindowTitle, context);
    #[cfg(not(target_family = "wasm"))]
    let open_options_app = context.entity().downgrade();
    #[cfg(not(target_family = "wasm"))]
    let has_open_directory = app.query(OpenDirectoryPath, context).is_some();
    #[cfg(not(target_family = "wasm"))]
    let recent_files = app.query(RecentFiles, context);
    #[cfg(not(target_family = "wasm"))]
    let recent_directories = app.query(RecentDirectories, context);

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
                                                move |menu, window, context| {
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
                                                    let menu = menu
                                                        .item(
                                                            PopupMenuItem::new("Open File…")
                                                                .on_click(
                                                                    move |_,
                                                                          window,
                                                                          application| {
                                                                        if let Some(entity) =
                                                                            file_target.upgrade()
                                                                        {
                                                                            entity.update(
                                                                                application,
                                                                                |app, context| {
                                                                                    app.prompt_open_document(
                                                                                        window,
                                                                                        context,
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
                                                                    move |_,
                                                                          window,
                                                                          application| {
                                                                        if let Some(entity) =
                                                                            folder_target.upgrade()
                                                                        {
                                                                            entity.update(
                                                                                application,
                                                                                |app, context| {
                                                                                    app.prompt_open_directory(
                                                                                        window,
                                                                                        context,
                                                                                    );
                                                                                },
                                                                            );
                                                                        }
                                                                    },
                                                                ),
                                                        );
                                                    append_open_recent_menu(
                                                        menu,
                                                        &open_options_app,
                                                        recent_files.clone(),
                                                        recent_directories.clone(),
                                                        window,
                                                        context,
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
                        .child(app_menu),
                ),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .gap_1()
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
                )
                .when(active_read_only, |bar| {
                    bar.child(
                        div()
                            .on_mouse_down(MouseButton::Left, |_, _, application| {
                                application.stop_propagation();
                            })
                            .child(
                                Button::new("title-read-only")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Lock)
                                    .label("Read-only")
                                    .tooltip("Click to unlock for editing")
                                    .on_click(context.listener(|this, _, _, context| {
                                        this.dispatch_command(
                                            AppCommand::SetReadOnly(false),
                                            context,
                                        );
                                    })),
                            ),
                    )
                }),
        )
        .into_any_element()
}
