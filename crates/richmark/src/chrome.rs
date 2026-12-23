//! Application chrome rendering: title bar, app menu, settings dialog, tab strip, sidebar, and status bar.

mod close_confirm;
mod command_launcher;
mod create_note_confirm;
mod editor_context_menu;
mod keymap;
mod menu;
mod panes;
mod settings;
mod sidebar;
mod storage_dialogs;

pub use self::close_confirm::{
    UnsavedDocumentEntry, open_multi_close_dialog, open_single_close_dialog,
};
pub use self::command_launcher::open_command_launcher;
pub use self::create_note_confirm::open_create_note_dialog;
pub use self::editor_context_menu::build_editor_context_menu;
pub use self::keymap::open_keymap_dialog;
use self::menu::render_app_menu;
pub(crate) use self::panes::render_empty_workspace;
pub use self::panes::{
    render_binary_notice, render_external_change_ribbon, render_footer_bar, render_tab_bar,
};
pub use self::settings::open_settings_dialog;
pub use self::sidebar::render_sidebar;
#[cfg(target_family = "wasm")]
pub use self::storage_dialogs::{open_clear_web_storage_dialog, open_save_to_vfs_dialog};
pub use self::storage_dialogs::{open_delete_confirm_dialog, open_move_entry_dialog};
use crate::RichmarkApp;
use crate::app::commands::{
    ActiveTabCanSave, ActiveTabIsReadOnly, ActiveWindowTitle, AppCommand, SidebarOpen,
};
use gpui_kit::assets::{IconName, icon_assets};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, TitleBar};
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
        Copy,
        ExternalLink,
        Eye,
        EyeOff,
        File,
        FilePlus,
        Folder,
        FolderOpen,
        Hash,
        Link,
        Lock,
        Menu,
        Minus,
        Monitor,
        Moon,
        Palette,
        PanelLeft,
        PanelLeftClose,
        PanelLeftOpen,
        Pencil,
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
        Unlink,
        Upload,
        WindowClose,
        WindowMaximize,
        WindowMinimize,
        WindowRestore,
        X,
    ]
);

/// Renders the title bar with the app menu, sidebar toggle, and centered document title.
pub fn render_title_bar(
    app: &RichmarkApp,
    context: &mut Context<RichmarkApp>,
) -> Option<AnyElement> {
    let ui = app.policy.ui;
    if !ui.title_bar.visible {
        return None;
    }

    let show_sidebar_toggle = ui.title_bar.sidebar_toggle
        && ui.sidebar.is_available()
        && app
            .policy
            .allows_user_command_id("richmark.set_sidebar_open");
    let show_app_menu = ui.title_bar.app_menu;
    let show_save_button =
        ui.title_bar.save_button && app.policy.allows_user_command(&AppCommand::SaveDocument);
    let show_title = ui.title_bar.title;
    let can_unlock_read_only = app
        .policy
        .allows_user_command(&AppCommand::SetReadOnly(false));
    let app_menu = show_app_menu.then(|| render_app_menu(app, context));
    let theme = context.theme();
    let sidebar_open = app.query(SidebarOpen, context);
    let can_save = app.query(ActiveTabCanSave, context);
    let active_read_only = app.query(ActiveTabIsReadOnly, context);
    let window_title = app.query(ActiveWindowTitle, context);

    let sidebar_icon = if sidebar_open {
        IconName::PanelLeftClose
    } else {
        IconName::PanelLeftOpen
    };

    let close_app = context.entity().downgrade();

    Some(
        div()
            .relative()
            .w_full()
            .child(
                TitleBar::new()
                    .on_close_window(move |_, window, application| {
                        if let Some(entity) = close_app.upgrade() {
                            entity.update(application, |app, context| {
                                app.dispatch_user_command_in_window(
                                    AppCommand::RequestCloseWindow,
                                    window,
                                    context,
                                );
                            });
                        } else {
                            window.remove_window();
                        }
                    })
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
                            .when(show_sidebar_toggle, |row| {
                                row.child(
                                    Button::new("toggle-sidebar")
                                        .ghost()
                                        .small()
                                        .icon(sidebar_icon)
                                        .when(sidebar_open, |button| {
                                            button
                                                .bg(theme.secondary)
                                                .text_color(theme.secondary_foreground)
                                        })
                                        .on_click(context.listener(
                                            move |this, _event, _window, context| {
                                                this.dispatch_user_command(
                                                    AppCommand::SetSidebarOpen(!sidebar_open),
                                                    context,
                                                );
                                            },
                                        )),
                                )
                            })
                            .when_some(app_menu, |row, menu| row.child(menu))
                            .when(show_save_button, |row| {
                                row.child(
                                    Button::new("titlebar-save")
                                        .ghost()
                                        .small()
                                        .icon(IconName::Save)
                                        .disabled(!can_save)
                                        .on_click(context.listener(
                                            |this, _event, window, context| {
                                                this.dispatch_user_command_in_window(
                                                    AppCommand::SaveDocument,
                                                    window,
                                                    context,
                                                );
                                            },
                                        )),
                                )
                            }),
                    ),
            )
            .when(show_title, |bar| {
                bar.child(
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
                                            .disabled(!can_unlock_read_only)
                                            .when(can_unlock_read_only, |button| {
                                                button.tooltip("Unlock")
                                            })
                                            .on_click(context.listener(|this, _, _, context| {
                                                this.dispatch_user_command(
                                                    AppCommand::SetReadOnly(false),
                                                    context,
                                                );
                                            })),
                                    ),
                            )
                        }),
                )
            })
            .into_any_element(),
    )
}
