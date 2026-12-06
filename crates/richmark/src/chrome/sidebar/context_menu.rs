//! Right-click context menu builders for files, folders, and the open directory root.

use crate::RichmarkApp;
use crate::app::commands::AppCommand;
use crate::directory_tree::DirectoryEntryKind;
use gpui_kit::WeakEntity;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use std::path::PathBuf;

pub(super) fn build_file_context_menu(
    menu: PopupMenu,
    path: PathBuf,
    parent: PathBuf,
    app_entity: WeakEntity<RichmarkApp>,
) -> PopupMenu {
    let open_path = path.clone();
    let new_file_parent = parent.clone();
    let new_folder_parent = parent;
    let rename_path = path.clone();
    let duplicate_path = path.clone();
    let trash_path = path.clone();
    let copy_path = path.clone();
    let copy_rel_path = path.clone();
    let reveal_path = path.clone();
    let default_app_path = path;

    let new_file_app = app_entity.clone();
    let new_folder_app = app_entity.clone();
    let rename_app = app_entity.clone();

    menu.item(command_item("Open in New Tab", &app_entity, move || {
        AppCommand::OpenFilePath {
            path: open_path.clone(),
            preview: false,
        }
    }))
    .separator()
    .item(
        PopupMenuItem::new("New File").on_click(move |_, window, application| {
            if let Some(entity) = new_file_app.upgrade() {
                entity.update(application, |app, context| {
                    app.begin_new_directory_file(new_file_parent.clone(), window, context);
                });
            }
        }),
    )
    .item(
        PopupMenuItem::new("New Folder").on_click(move |_, window, application| {
            if let Some(entity) = new_folder_app.upgrade() {
                entity.update(application, |app, context| {
                    app.begin_new_directory_folder(new_folder_parent.clone(), window, context);
                });
            }
        }),
    )
    .separator()
    .item(
        PopupMenuItem::new("Rename").on_click(move |_, window, application| {
            if let Some(entity) = rename_app.upgrade() {
                entity.update(application, |app, context| {
                    app.begin_rename_directory_entry(
                        rename_path.clone(),
                        DirectoryEntryKind::File,
                        window,
                        context,
                    );
                });
            }
        }),
    )
    .item(command_item("Duplicate", &app_entity, move || {
        AppCommand::DuplicateDirectoryEntry(duplicate_path.clone())
    }))
    .item(command_item("Trash", &app_entity, move || {
        AppCommand::TrashDirectoryEntry(trash_path.clone())
    }))
    .separator()
    .item(command_item("Copy Path", &app_entity, move || {
        AppCommand::CopyPathToClipboard {
            path: copy_path.clone(),
            relative: false,
        }
    }))
    .item(command_item("Copy Relative Path", &app_entity, move || {
        AppCommand::CopyPathToClipboard {
            path: copy_rel_path.clone(),
            relative: true,
        }
    }))
    .item(command_item(
        "Reveal in File Manager",
        &app_entity,
        move || AppCommand::RevealInFileManager(reveal_path.clone()),
    ))
    .item(command_item(
        "Open in Default App",
        &app_entity,
        move || AppCommand::OpenInDefaultApp(default_app_path.clone()),
    ))
}

pub(super) fn build_folder_context_menu(
    menu: PopupMenu,
    path: PathBuf,
    app_entity: WeakEntity<RichmarkApp>,
) -> PopupMenu {
    let new_file_parent = path.clone();
    let new_folder_parent = path.clone();
    let rename_path = path.clone();
    let trash_path = path.clone();
    let copy_path = path.clone();
    let copy_rel_path = path.clone();
    let reveal_path = path.clone();
    let expand_path = path.clone();
    let collapse_path = path;

    let new_file_app = app_entity.clone();
    let new_folder_app = app_entity.clone();
    let rename_app = app_entity.clone();

    menu.item(
        PopupMenuItem::new("New File").on_click(move |_, window, application| {
            if let Some(entity) = new_file_app.upgrade() {
                entity.update(application, |app, context| {
                    app.begin_new_directory_file(new_file_parent.clone(), window, context);
                });
            }
        }),
    )
    .item(
        PopupMenuItem::new("New Folder").on_click(move |_, window, application| {
            if let Some(entity) = new_folder_app.upgrade() {
                entity.update(application, |app, context| {
                    app.begin_new_directory_folder(new_folder_parent.clone(), window, context);
                });
            }
        }),
    )
    .separator()
    .item(
        PopupMenuItem::new("Rename").on_click(move |_, window, application| {
            if let Some(entity) = rename_app.upgrade() {
                entity.update(application, |app, context| {
                    app.begin_rename_directory_entry(
                        rename_path.clone(),
                        DirectoryEntryKind::Directory,
                        window,
                        context,
                    );
                });
            }
        }),
    )
    .item(command_item("Trash", &app_entity, move || {
        AppCommand::TrashDirectoryEntry(trash_path.clone())
    }))
    .separator()
    .item(command_item("Copy Path", &app_entity, move || {
        AppCommand::CopyPathToClipboard {
            path: copy_path.clone(),
            relative: false,
        }
    }))
    .item(command_item("Copy Relative Path", &app_entity, move || {
        AppCommand::CopyPathToClipboard {
            path: copy_rel_path.clone(),
            relative: true,
        }
    }))
    .item(command_item(
        "Reveal in File Manager",
        &app_entity,
        move || AppCommand::RevealInFileManager(reveal_path.clone()),
    ))
    .separator()
    .item(command_item("Expand All", &app_entity, move || {
        AppCommand::ExpandAllDirectories(expand_path.clone())
    }))
    .item(command_item("Collapse All", &app_entity, move || {
        AppCommand::CollapseAllDirectories(collapse_path.clone())
    }))
}

pub(super) fn build_root_context_menu(
    menu: PopupMenu,
    root_path: PathBuf,
    app_entity: WeakEntity<RichmarkApp>,
) -> PopupMenu {
    let new_file_parent = root_path.clone();
    let new_folder_parent = root_path.clone();
    let copy_path = root_path.clone();
    let reveal_path = root_path.clone();
    let expand_path = root_path.clone();
    let collapse_path = root_path;

    let new_file_app = app_entity.clone();
    let new_folder_app = app_entity.clone();

    menu.item(
        PopupMenuItem::new("New File").on_click(move |_, window, application| {
            if let Some(entity) = new_file_app.upgrade() {
                entity.update(application, |app, context| {
                    app.begin_new_directory_file(new_file_parent.clone(), window, context);
                });
            }
        }),
    )
    .item(
        PopupMenuItem::new("New Folder").on_click(move |_, window, application| {
            if let Some(entity) = new_folder_app.upgrade() {
                entity.update(application, |app, context| {
                    app.begin_new_directory_folder(new_folder_parent.clone(), window, context);
                });
            }
        }),
    )
    .separator()
    .item(command_item("Copy Path", &app_entity, move || {
        AppCommand::CopyPathToClipboard {
            path: copy_path.clone(),
            relative: false,
        }
    }))
    .item(command_item(
        "Reveal in File Manager",
        &app_entity,
        move || AppCommand::RevealInFileManager(reveal_path.clone()),
    ))
    .separator()
    .item(command_item("Expand All", &app_entity, move || {
        AppCommand::ExpandAllDirectories(expand_path.clone())
    }))
    .item(command_item("Collapse All", &app_entity, move || {
        AppCommand::CollapseAllDirectories(collapse_path.clone())
    }))
    .separator()
    .item(command_item("Refresh Folder", &app_entity, || {
        AppCommand::RefreshDirectory
    }))
    .item(command_item("Close Folder", &app_entity, || {
        AppCommand::CloseDirectory
    }))
}

fn command_item(
    label: &'static str,
    app_entity: &WeakEntity<RichmarkApp>,
    build_command: impl Fn() -> AppCommand + 'static,
) -> PopupMenuItem {
    let app_entity = app_entity.clone();
    PopupMenuItem::new(label).on_click(move |_, window, application| {
        if let Some(entity) = app_entity.upgrade() {
            entity.update(application, |app, context| {
                app.dispatch_command_in_window(build_command(), window, context);
            });
        }
    })
}
