//! Application hamburger menu and shared recent-items submenu builder.

#[cfg(target_family = "wasm")]
use crate::app::commands::ExportDocument;
use crate::app::commands::{
    ActiveDirectoryCapabilities, ActiveFrontmatterDisplay, ActivePresentationSettings,
    ActiveTabIsBinary, ActiveTabIsReadOnly, AlwaysShowTabBar, AppCommand, CloseTab,
    CollapsibleHeadings, FooterVisible, NewTab, OpenCommandLauncher, OpenFile, OpenKeymap,
    OpenSettings, Save, SaveAs, SidebarOpen, SourceRevealed, ToggleSidebar, ToggleSourceMode,
};
#[cfg(not(target_family = "wasm"))]
use crate::app::commands::{OpenFolder, Quit, RecentDirectories, RecentFiles};
use crate::app::presentation::{DocumentLayoutMode, PageSizePreset};
use crate::frontmatter::FrontmatterDisplayMode;
#[cfg(not(target_family = "wasm"))]
use crate::storage::StorageLocation;
use crate::storage::StorageMultiplicity;
use crate::{RichmarkApp, TabBarMode};
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
#[cfg(not(target_family = "wasm"))]
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Anchor, AnyElement, Context, IntoElement, WeakEntity};
#[cfg(not(target_family = "wasm"))]
use gpui_kit::{App, Menu, MenuItem, OsAction, SharedString, SystemMenuType, Window, px};
use gpui_rich::gpui::view::{Copy, Cut, Paste, Redo, SelectAll, Undo};
#[cfg(not(target_family = "wasm"))]
use std::path::{Path, PathBuf};

/// Renders the top-right application hamburger menu button and its dropdown tree.
pub(super) fn render_app_menu(app: &RichmarkApp, context: &mut Context<RichmarkApp>) -> AnyElement {
    let sidebar_open = app.query(SidebarOpen, context);
    let source_revealed = app.query(SourceRevealed, context);
    let collapsible_headings = app.query(CollapsibleHeadings, context);
    let frontmatter_display = app.query(ActiveFrontmatterDisplay, context);
    let footer_visible = app.query(FooterVisible, context);
    let always_show_tab_bar = app.query(AlwaysShowTabBar, context);
    let presentation = app.query(ActivePresentationSettings, context);
    let layout_mode = presentation.layout_mode;
    let page_size = presentation.page_size;
    let active_is_binary = app.query(ActiveTabIsBinary, context);
    let active_read_only = app.query(ActiveTabIsReadOnly, context);
    let active_tab_id = app.active_tab_id();
    let can_edit_document = active_tab_id.is_some() && !active_is_binary;
    let app_focus = app.focus_handle();
    let editor_focus = app
        .editor(context)
        .map(|editor| editor.focus_handle.clone());
    let app_entity = context.entity().downgrade();
    let policy = app.policy.clone();
    let directory_capabilities = app.query(ActiveDirectoryCapabilities, context);
    #[cfg(not(target_family = "wasm"))]
    let recent_files = app.query(RecentFiles, context);
    #[cfg(not(target_family = "wasm"))]
    let recent_directories = app.query(RecentDirectories, context);

    Button::new("app-menu")
        .ghost()
        .small()
        .icon(IconName::Menu)
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, context| {
            let file_app = app_entity.clone();
            let file_focus = app_focus.clone();
            let file_policy = policy.clone();
            let edit_policy = policy.clone();
            let view_policy = policy.clone();
            let show_command_palette = policy.allows_command_palette();
            let show_settings = policy.allows_settings_dialog();
            let show_keymap = policy.allows_keymap_dialog();
            let show_dialog_section = show_command_palette || show_settings || show_keymap;
            let view_app = app_entity.clone();
            let view_focus = app_focus.clone();
            #[cfg(not(target_family = "wasm"))]
            let recent_files = recent_files.clone();
            #[cfg(not(target_family = "wasm"))]
            let recent_directories = recent_directories.clone();

            let menu = menu.action_context(app_focus.clone()).submenu(
                "File",
                window,
                context,
                move |menu, window, context| {
                    #[cfg(target_family = "wasm")]
                    let _ = (window, context);
                    #[cfg(target_family = "wasm")]
                    let open_label = "Import File…";
                    #[cfg(not(target_family = "wasm"))]
                    let open_label = "Open File…";

                    let menu = menu
                        .action_context(file_focus.clone())
                        .when(
                            file_policy.allows_user_command(&AppCommand::NewTab),
                            |menu| {
                                menu.item(PopupMenuItem::new("New Tab").action(Box::new(NewTab)))
                            },
                        )
                        .when(file_policy.allows_local_open(), |menu| {
                            menu.item(PopupMenuItem::new(open_label).action(Box::new(OpenFile)))
                        });

                    #[cfg(not(target_family = "wasm"))]
                    let menu = menu
                        .when(file_policy.allows_open_folder(), |menu| {
                            menu.item(
                                PopupMenuItem::new("Open Folder…").action(Box::new(OpenFolder)),
                            )
                        })
                        .when(
                            file_policy.book.is_none()
                                && (file_policy.allows_user_command_id("richmark.open_file_path")
                                    || file_policy
                                        .allows_user_command_id("richmark.open_directory")),
                            |menu| {
                                append_open_recent_menu(
                                    menu,
                                    &file_app,
                                    recent_files.clone(),
                                    recent_directories.clone(),
                                    window,
                                    context,
                                )
                            },
                        );

                    let menu = menu
                        .when(
                            file_policy.allows_user_command(&AppCommand::SaveDocument),
                            |menu| {
                                menu.item(
                                    PopupMenuItem::new("Save").action(Box::new(Save)).disabled(
                                        !can_edit_document
                                            || (file_policy.book.is_some() && active_read_only),
                                    ),
                                )
                            },
                        )
                        .when(
                            file_policy.allows_user_command(&AppCommand::SaveDocumentAs),
                            |menu| {
                                menu.item(
                                    PopupMenuItem::new("Save As…")
                                        .action(Box::new(SaveAs))
                                        .disabled(!can_edit_document),
                                )
                            },
                        );

                    #[cfg(target_family = "wasm")]
                    let menu = menu.when(
                        file_policy.allows_user_command(&AppCommand::ExportDocument),
                        |menu| {
                            menu.item(
                                PopupMenuItem::new("Download Markdown…")
                                    .action(Box::new(ExportDocument))
                                    .disabled(!can_edit_document),
                            )
                        },
                    );

                    let read_only_item = if !can_edit_document {
                        PopupMenuItem::new("Read-Only").disabled(true)
                    } else {
                        command_item("Read-Only", &file_app, move || {
                            AppCommand::SetReadOnly(!active_read_only)
                        })
                        .checked(active_read_only)
                    };

                    let show_close_tab = file_policy.allows_user_command(&AppCommand::CloseTab(0));
                    let show_close_folder = !directory_capabilities.is_some_and(|capabilities| {
                        capabilities.multiplicity == StorageMultiplicity::Singular
                    }) && file_policy
                        .allows_user_command(&AppCommand::CloseDirectory);

                    let menu = menu
                        .when(
                            file_policy
                                .allows_user_command(&AppCommand::SetReadOnly(!active_read_only)),
                            |menu| menu.separator().item(read_only_item),
                        )
                        .when(show_close_tab || show_close_folder, |menu| menu.separator())
                        .when(show_close_tab, |menu| {
                            menu.item(
                                PopupMenuItem::new("Close Tab")
                                    .action(Box::new(CloseTab))
                                    .disabled(active_tab_id.is_none()),
                            )
                        });

                    if !show_close_folder {
                        menu
                    } else if directory_capabilities.is_some() {
                        menu.item(command_item("Close Folder", &file_app, || {
                            AppCommand::CloseDirectory
                        }))
                    } else {
                        menu.item(PopupMenuItem::new("Close Folder").disabled(true))
                    }
                },
            );

            let menu = if let Some(focus) = editor_focus.clone() {
                menu.submenu("Edit", window, context, move |menu, _, _| {
                    let can_undo = !active_read_only
                        && edit_policy.allows_user_command_id("rich.history.undo");
                    let can_redo = !active_read_only
                        && edit_policy.allows_user_command_id("rich.history.redo");
                    let can_copy = edit_policy.allows_user_command_id("rich.clipboard.copy");
                    let can_cut = !active_read_only
                        && can_copy
                        && edit_policy.allows_user_command_id("rich.edit.delete");
                    let can_paste = !active_read_only
                        && (edit_policy.allows_user_command_id("rich.clipboard.paste_text")
                            || edit_policy.allows_user_command_id("rich.clipboard.paste_html"));
                    let can_select_all =
                        edit_policy.allows_user_command_id("rich.selection.select_all");
                    menu.action_context(focus.clone())
                        .item(
                            PopupMenuItem::new("Undo")
                                .action(Box::new(Undo))
                                .disabled(!can_undo),
                        )
                        .item(
                            PopupMenuItem::new("Redo")
                                .action(Box::new(Redo))
                                .disabled(!can_redo),
                        )
                        .separator()
                        .item(
                            PopupMenuItem::new("Cut")
                                .action(Box::new(Cut))
                                .disabled(!can_cut),
                        )
                        .item(
                            PopupMenuItem::new("Copy")
                                .action(Box::new(Copy))
                                .disabled(!can_copy),
                        )
                        .item(
                            PopupMenuItem::new("Paste")
                                .action(Box::new(Paste))
                                .disabled(!can_paste),
                        )
                        .separator()
                        .item(
                            PopupMenuItem::new("Select All")
                                .action(Box::new(SelectAll))
                                .disabled(!can_select_all),
                        )
                })
            } else {
                menu.item(PopupMenuItem::new("Edit").disabled(true))
            };

            menu.submenu("View", window, context, move |menu, window, context| {
                let source_mode_item = match source_revealed {
                    Some(revealed) => PopupMenuItem::new("Source Mode")
                        .action(Box::new(ToggleSourceMode))
                        .checked(revealed),
                    None => PopupMenuItem::new("Source Mode").disabled(true),
                };
                let layout_app = view_app.clone();
                let can_set_layout = view_policy
                    .allows_user_command(&AppCommand::SetLayoutMode(DocumentLayoutMode::Fill));
                let can_set_size =
                    view_policy.allows_user_command(&AppCommand::SetPageSize(PageSizePreset::A4));
                let can_toggle_source = view_policy.allows_user_command(
                    &AppCommand::SetSourceRevealed(!source_revealed.unwrap_or(false)),
                );
                let can_toggle_collapsible = view_policy.allows_user_command(
                    &AppCommand::SetCollapsibleHeadings(!collapsible_headings),
                );
                let can_set_frontmatter = view_policy
                    .allows_user_command(&AppCommand::SetFrontmatterDisplay(frontmatter_display));
                let can_toggle_sidebar = view_policy.ui.sidebar.is_available()
                    && view_policy.allows_user_command(&AppCommand::SetSidebarOpen(!sidebar_open));
                let can_toggle_footer =
                    view_policy.allows_user_command(&AppCommand::SetFooterVisible(!footer_visible));
                let can_toggle_tab_bar = view_policy
                    .allows_user_command(&AppCommand::SetAlwaysShowTabBar(!always_show_tab_bar));
                menu.action_context(view_focus.clone())
                    .when(can_toggle_source, |menu| menu.item(source_mode_item))
                    .submenu("Layout", window, context, move |menu, _, _| {
                        let is_fill = layout_mode == DocumentLayoutMode::Fill;
                        let menu = [
                            DocumentLayoutMode::Fill,
                            DocumentLayoutMode::PaperContinuous,
                            DocumentLayoutMode::PaperPaged,
                        ]
                        .into_iter()
                        .fold(menu, |menu, mode| {
                            menu.item(
                                command_item(mode.label(), &layout_app, move || {
                                    AppCommand::SetLayoutMode(mode)
                                })
                                .checked(layout_mode == mode)
                                .disabled(!can_set_layout),
                            )
                        })
                        .separator();
                        PageSizePreset::ALL.into_iter().fold(menu, |menu, preset| {
                            let item = if is_fill || !can_set_size {
                                PopupMenuItem::new(preset.label())
                                    .checked(page_size == preset)
                                    .disabled(true)
                            } else {
                                command_item(preset.label(), &layout_app, move || {
                                    AppCommand::SetPageSize(preset)
                                })
                                .checked(page_size == preset)
                            };
                            menu.item(item)
                        })
                    })
                    .item(
                        command_item("Collapsible Headings", &view_app, move || {
                            AppCommand::SetCollapsibleHeadings(!collapsible_headings)
                        })
                        .checked(collapsible_headings)
                        .disabled(!can_toggle_collapsible),
                    )
                    .submenu("Frontmatter", window, context, {
                        let frontmatter_app = view_app.clone();
                        move |menu, _, _| {
                            FrontmatterDisplayMode::ALL
                                .into_iter()
                                .fold(menu, |menu, mode| {
                                    menu.item(
                                        command_item(mode.label(), &frontmatter_app, move || {
                                            AppCommand::SetFrontmatterDisplay(mode)
                                        })
                                        .checked(frontmatter_display == mode)
                                        .disabled(!can_set_frontmatter),
                                    )
                                })
                        }
                    })
                    .when(
                        can_toggle_sidebar
                            || view_policy.ui.footer.visible
                            || view_policy.ui.tab_bar == TabBarMode::Auto,
                        |menu| {
                            menu.separator()
                                .when(can_toggle_sidebar, |menu| {
                                    menu.item(
                                        PopupMenuItem::new("Sidebar")
                                            .action(Box::new(ToggleSidebar))
                                            .checked(sidebar_open),
                                    )
                                })
                                .when(view_policy.ui.footer.visible, |menu| {
                                    menu.item(
                                        command_item("Status Bar", &view_app, move || {
                                            AppCommand::SetFooterVisible(!footer_visible)
                                        })
                                        .checked(footer_visible)
                                        .disabled(!can_toggle_footer),
                                    )
                                })
                                .when(view_policy.ui.tab_bar == TabBarMode::Auto, |menu| {
                                    menu.item(
                                        command_item("Always Show Tab Bar", &view_app, move || {
                                            AppCommand::SetAlwaysShowTabBar(!always_show_tab_bar)
                                        })
                                        .checked(always_show_tab_bar)
                                        .disabled(!can_toggle_tab_bar),
                                    )
                                })
                        },
                    )
            })
            .when(show_dialog_section, |menu| {
                menu.separator()
                    .when(show_command_palette, |menu| {
                        menu.item(
                            PopupMenuItem::new("Command Palette…")
                                .action(Box::new(OpenCommandLauncher)),
                        )
                    })
                    .when(show_settings, |menu| {
                        menu.item(PopupMenuItem::new("Settings…").action(Box::new(OpenSettings)))
                    })
                    .when(show_keymap, |menu| {
                        menu.item(PopupMenuItem::new("Keymap…").action(Box::new(OpenKeymap)))
                    })
            })
        })
        .into_any_element()
}

/// Appends an `Open Recent` submenu (or disabled placeholder when empty) to `menu`.
#[cfg(not(target_family = "wasm"))]
pub(super) fn append_open_recent_menu(
    menu: PopupMenu,
    app: &WeakEntity<RichmarkApp>,
    recent_files: Vec<PathBuf>,
    recent_directories: Vec<PathBuf>,
    window: &mut Window,
    context: &mut Context<PopupMenu>,
) -> PopupMenu {
    if recent_files.is_empty() && recent_directories.is_empty() {
        return menu.item(PopupMenuItem::new("Open Recent").disabled(true));
    }

    let app = app.clone();
    menu.submenu("Open Recent", window, context, move |mut menu, _, _| {
        let has_files = !recent_files.is_empty();
        let has_directories = !recent_directories.is_empty();

        for path in &recent_files {
            let label = recent_file_label(path);
            let target_path = path.clone();
            let target_app = app.clone();
            menu = menu.item(
                PopupMenuItem::new(label).on_click(move |_, window, application| {
                    if let Some(entity) = target_app.upgrade() {
                        entity.update(application, |app, context| {
                            app.dispatch_user_command_in_window(
                                AppCommand::OpenFilePath {
                                    path: target_path.clone(),
                                    preview: false,
                                },
                                window,
                                context,
                            );
                        });
                    }
                }),
            );
        }

        if has_files && has_directories {
            menu = menu.separator();
        }

        for path in &recent_directories {
            let label = recent_directory_label(path);
            let target_path = path.clone();
            let target_app = app.clone();
            menu = menu.item(
                PopupMenuItem::new(label).on_click(move |_, window, application| {
                    if let Some(entity) = target_app.upgrade() {
                        entity.update(application, |app, context| {
                            app.dispatch_user_command_in_window(
                                AppCommand::OpenDirectory(StorageLocation::Native {
                                    path: target_path.clone(),
                                }),
                                window,
                                context,
                            );
                        });
                    }
                }),
            );
        }

        menu.max_h(px(320.0)).scrollable(true)
    })
}

pub(super) fn command_item(
    label: &'static str,
    app: &WeakEntity<RichmarkApp>,
    command: impl Fn() -> AppCommand + 'static,
) -> PopupMenuItem {
    let app = app.clone();
    PopupMenuItem::new(label).on_click(move |_, window, application| {
        if let Some(entity) = app.upgrade() {
            entity.update(application, |app, context| {
                app.dispatch_user_command_in_window(command(), window, context);
            });
        }
    })
}

#[cfg(not(target_family = "wasm"))]
fn recent_file_label(path: &Path) -> SharedString {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| path.display().to_string())
        .into()
}

#[cfg(not(target_family = "wasm"))]
fn recent_directory_label(path: &Path) -> SharedString {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| path.display().to_string());
    format!("{name}/").into()
}

/// Registers Richmark's native application menu hierarchy with GPUI.
#[cfg(not(target_family = "wasm"))]
pub fn register_app_menus(context: &mut App) {
    context.on_action(|_: &Quit, application| application.quit());
    context.set_menus(vec![
        Menu {
            name: "Richmark".into(),
            items: vec![
                MenuItem::action("Settings…", OpenSettings),
                MenuItem::action("Keyboard Shortcuts…", OpenKeymap),
                MenuItem::separator(),
                MenuItem::os_submenu("Services", SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action("Quit Richmark", Quit),
            ],
            disabled: false,
        },
        Menu {
            name: "File".into(),
            items: vec![
                MenuItem::action("New Tab", NewTab),
                MenuItem::action("Open File…", OpenFile),
                MenuItem::action("Open Folder…", OpenFolder),
                MenuItem::separator(),
                MenuItem::action("Save", Save),
                MenuItem::action("Save As…", SaveAs),
                MenuItem::separator(),
                MenuItem::action("Close Tab", CloseTab),
            ],
            disabled: false,
        },
        Menu {
            name: "Edit".into(),
            items: vec![
                MenuItem::os_action("Undo", Undo, OsAction::Undo),
                MenuItem::os_action("Redo", Redo, OsAction::Redo),
                MenuItem::separator(),
                MenuItem::os_action("Cut", Cut, OsAction::Cut),
                MenuItem::os_action("Copy", Copy, OsAction::Copy),
                MenuItem::os_action("Paste", Paste, OsAction::Paste),
                MenuItem::separator(),
                MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
            ],
            disabled: false,
        },
        Menu {
            name: "View".into(),
            items: vec![
                MenuItem::action("Toggle Sidebar", ToggleSidebar),
                MenuItem::action("Toggle Source Mode", ToggleSourceMode),
                MenuItem::separator(),
                MenuItem::action("Command Palette…", OpenCommandLauncher),
            ],
            disabled: false,
        },
    ]);
}
