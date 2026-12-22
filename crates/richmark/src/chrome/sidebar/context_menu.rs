//! Capability-aware right-click context menu builders for files, folders, and the directory root.

use crate::app::commands::AppCommand;
use crate::chrome::{open_delete_confirm_dialog, open_move_entry_dialog};
use crate::directory_tree::DirectoryEntryKind;
use crate::storage::{DeleteCapability, StorageCapabilities, StorageMultiplicity, VfsPath};
use crate::{BookActions, RichmarkApp};
use gpui_kit::WeakEntity;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};

pub(super) fn build_file_context_menu(
    menu: PopupMenu,
    path: VfsPath,
    parent: VfsPath,
    capabilities: StorageCapabilities,
    book: Option<BookActions>,
    app_entity: WeakEntity<RichmarkApp>,
) -> PopupMenu {
    let open_path = path.clone();
    let new_file_parent = parent.clone();
    let new_folder_parent = parent;
    let rename_path = path.clone();
    let move_path = path.clone();
    let duplicate_path = path.clone();
    let delete_path = path.clone();
    let copy_path = path.clone();
    let copy_rel_path = path.clone();

    let new_file_app = app_entity.clone();
    let new_folder_app = app_entity.clone();
    let rename_app = app_entity.clone();
    let move_app = app_entity.clone();

    let mut menu = menu
        .item(command_item("Open in New Tab", &app_entity, move || {
            AppCommand::OpenEntry {
                path: open_path.clone(),
                preview: false,
            }
        }))
        .separator()
        .item(
            PopupMenuItem::new("New File")
                .disabled(book.is_some_and(|actions| !actions.create))
                .on_click(move |_, window, application| {
                    if let Some(entity) = new_file_app.upgrade() {
                        entity.update(application, |app, context| {
                            app.begin_new_directory_file(new_file_parent.clone(), window, context);
                        });
                    }
                }),
        )
        .item(
            PopupMenuItem::new("New Folder")
                .disabled(book.is_some_and(|actions| !actions.create))
                .on_click(move |_, window, application| {
                    if let Some(entity) = new_folder_app.upgrade() {
                        entity.update(application, |app, context| {
                            app.begin_new_directory_folder(
                                new_folder_parent.clone(),
                                window,
                                context,
                            );
                        });
                    }
                }),
        )
        .separator()
        .item(
            PopupMenuItem::new("Rename")
                .disabled(book.is_some_and(|actions| !actions.rename))
                .on_click(move |_, window, application| {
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
        .item(
            PopupMenuItem::new("Move to…")
                .disabled(book.is_some_and(|actions| !actions.move_entries))
                .on_click(move |_, window, application| {
                    if let Some(entity) = move_app.upgrade() {
                        let known_dirs = entity
                            .read(application)
                            .open_directory()
                            .map(|dir| dir.known_directories())
                            .unwrap_or_default();
                        open_move_entry_dialog(
                            move_app.clone(),
                            move_path.clone(),
                            known_dirs,
                            window,
                            application,
                        );
                    }
                }),
        )
        .item(
            command_item("Duplicate", &app_entity, move || {
                AppCommand::DuplicateDirectoryEntry(duplicate_path.clone())
            })
            .disabled(book.is_some_and(|actions| !actions.duplicate)),
        )
        .item(
            delete_item(delete_path, false, capabilities, &app_entity)
                .disabled(book.is_some_and(|actions| !actions.delete)),
        )
        .separator();

    if capabilities.supports_copy_absolute_path {
        menu = menu.item(command_item("Copy Path", &app_entity, move || {
            AppCommand::CopyPathToClipboard {
                path: copy_path.clone(),
                relative: false,
            }
        }));
    }
    menu = menu.item(command_item("Copy Relative Path", &app_entity, move || {
        AppCommand::CopyPathToClipboard {
            path: copy_rel_path.clone(),
            relative: true,
        }
    }));

    #[cfg(not(target_family = "wasm"))]
    if capabilities.supports_native_reveal {
        let reveal_app = app_entity.clone();
        let reveal_vfs = path.clone();
        menu = menu.item(PopupMenuItem::new("Reveal in File Manager").on_click(
            move |_, window, application| {
                if let Some(entity) = reveal_app.upgrade() {
                    entity.update(application, |app, context| {
                        if let Some(native_path) = app
                            .open_directory()
                            .and_then(|dir| dir.backend().native_path(&reveal_vfs))
                        {
                            app.dispatch_command_in_window(
                                AppCommand::RevealInFileManager(native_path),
                                window,
                                context,
                            );
                        }
                    });
                }
            },
        ));
    }

    #[cfg(not(target_family = "wasm"))]
    if capabilities.supports_open_in_default_app {
        let open_default_app = app_entity;
        let open_default_vfs = path;
        menu = menu.item(PopupMenuItem::new("Open in Default App").on_click(
            move |_, window, application| {
                if let Some(entity) = open_default_app.upgrade() {
                    entity.update(application, |app, context| {
                        if let Some(native_path) = app
                            .open_directory()
                            .and_then(|dir| dir.backend().native_path(&open_default_vfs))
                        {
                            app.dispatch_command_in_window(
                                AppCommand::OpenInDefaultApp(native_path),
                                window,
                                context,
                            );
                        }
                    });
                }
            },
        ));
    }

    menu
}

pub(super) fn build_folder_context_menu(
    menu: PopupMenu,
    path: VfsPath,
    capabilities: StorageCapabilities,
    book: Option<BookActions>,
    app_entity: WeakEntity<RichmarkApp>,
) -> PopupMenu {
    let new_file_parent = path.clone();
    let new_folder_parent = path.clone();
    let rename_path = path.clone();
    let move_path = path.clone();
    let delete_path = path.clone();
    let copy_path = path.clone();
    let copy_rel_path = path.clone();
    let expand_path = path.clone();
    let collapse_path = path.clone();

    let new_file_app = app_entity.clone();
    let new_folder_app = app_entity.clone();
    let rename_app = app_entity.clone();
    let move_app = app_entity.clone();

    let mut menu = menu
        .item(
            PopupMenuItem::new("New File")
                .disabled(book.is_some_and(|actions| !actions.create))
                .on_click(move |_, window, application| {
                    if let Some(entity) = new_file_app.upgrade() {
                        entity.update(application, |app, context| {
                            app.begin_new_directory_file(new_file_parent.clone(), window, context);
                        });
                    }
                }),
        )
        .item(
            PopupMenuItem::new("New Folder")
                .disabled(book.is_some_and(|actions| !actions.create))
                .on_click(move |_, window, application| {
                    if let Some(entity) = new_folder_app.upgrade() {
                        entity.update(application, |app, context| {
                            app.begin_new_directory_folder(
                                new_folder_parent.clone(),
                                window,
                                context,
                            );
                        });
                    }
                }),
        )
        .separator()
        .item(
            PopupMenuItem::new("Rename")
                .disabled(book.is_some_and(|actions| !actions.rename))
                .on_click(move |_, window, application| {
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
        .item(
            PopupMenuItem::new("Move to…")
                .disabled(book.is_some_and(|actions| !actions.move_entries))
                .on_click(move |_, window, application| {
                    if let Some(entity) = move_app.upgrade() {
                        let known_dirs = entity
                            .read(application)
                            .open_directory()
                            .map(|dir| dir.known_directories())
                            .unwrap_or_default();
                        open_move_entry_dialog(
                            move_app.clone(),
                            move_path.clone(),
                            known_dirs,
                            window,
                            application,
                        );
                    }
                }),
        )
        .item(
            delete_item(delete_path, true, capabilities, &app_entity)
                .disabled(book.is_some_and(|actions| !actions.delete)),
        )
        .separator();

    if capabilities.supports_copy_absolute_path {
        menu = menu.item(command_item("Copy Path", &app_entity, move || {
            AppCommand::CopyPathToClipboard {
                path: copy_path.clone(),
                relative: false,
            }
        }));
    }
    menu = menu.item(command_item("Copy Relative Path", &app_entity, move || {
        AppCommand::CopyPathToClipboard {
            path: copy_rel_path.clone(),
            relative: true,
        }
    }));

    #[cfg(not(target_family = "wasm"))]
    if capabilities.supports_native_reveal {
        let reveal_app = app_entity.clone();
        let reveal_vfs = path;
        menu = menu.item(PopupMenuItem::new("Reveal in File Manager").on_click(
            move |_, window, application| {
                if let Some(entity) = reveal_app.upgrade() {
                    entity.update(application, |app, context| {
                        if let Some(native_path) = app
                            .open_directory()
                            .and_then(|dir| dir.backend().native_path(&reveal_vfs))
                        {
                            app.dispatch_command_in_window(
                                AppCommand::RevealInFileManager(native_path),
                                window,
                                context,
                            );
                        }
                    });
                }
            },
        ));
    }

    menu.separator()
        .item(command_item("Expand All", &app_entity, move || {
            AppCommand::ExpandAllDirectories(expand_path.clone())
        }))
        .item(command_item("Collapse All", &app_entity, move || {
            AppCommand::CollapseAllDirectories(collapse_path.clone())
        }))
}

pub(super) fn build_root_context_menu(
    menu: PopupMenu,
    capabilities: StorageCapabilities,
    book: Option<BookActions>,
    app_entity: WeakEntity<RichmarkApp>,
) -> PopupMenu {
    let new_file_app = app_entity.clone();
    let new_folder_app = app_entity.clone();

    let mut menu = menu
        .item(
            PopupMenuItem::new("New File")
                .disabled(book.is_some_and(|actions| !actions.create))
                .on_click(move |_, window, application| {
                    if let Some(entity) = new_file_app.upgrade() {
                        entity.update(application, |app, context| {
                            app.begin_new_directory_file(VfsPath::root(), window, context);
                        });
                    }
                }),
        )
        .item(
            PopupMenuItem::new("New Folder")
                .disabled(book.is_some_and(|actions| !actions.create))
                .on_click(move |_, window, application| {
                    if let Some(entity) = new_folder_app.upgrade() {
                        entity.update(application, |app, context| {
                            app.begin_new_directory_folder(VfsPath::root(), window, context);
                        });
                    }
                }),
        );

    if capabilities.supports_copy_absolute_path || capabilities.supports_native_reveal {
        menu = menu.separator();
    }
    if capabilities.supports_copy_absolute_path {
        menu = menu.item(command_item("Copy Path", &app_entity, || {
            AppCommand::CopyPathToClipboard {
                path: VfsPath::root(),
                relative: false,
            }
        }));
    }
    #[cfg(not(target_family = "wasm"))]
    if capabilities.supports_native_reveal {
        let reveal_app = app_entity.clone();
        menu = menu.item(PopupMenuItem::new("Reveal in File Manager").on_click(
            move |_, window, application| {
                if let Some(entity) = reveal_app.upgrade() {
                    entity.update(application, |app, context| {
                        if let Some(native_path) = app
                            .open_directory()
                            .and_then(|dir| dir.backend().native_path(&VfsPath::root()))
                        {
                            app.dispatch_command_in_window(
                                AppCommand::RevealInFileManager(native_path),
                                window,
                                context,
                            );
                        }
                    });
                }
            },
        ));
    }

    menu = menu
        .separator()
        .item(command_item("Expand All", &app_entity, || {
            AppCommand::ExpandAllDirectories(VfsPath::root())
        }))
        .item(command_item("Collapse All", &app_entity, || {
            AppCommand::CollapseAllDirectories(VfsPath::root())
        }))
        .separator()
        .item(command_item("Refresh Folder", &app_entity, || {
            AppCommand::RefreshDirectory
        }));

    if book.is_none() && capabilities.multiplicity != StorageMultiplicity::Singular {
        menu = menu.item(command_item("Close Folder", &app_entity, || {
            AppCommand::CloseDirectory
        }));
    }
    menu
}

fn delete_item(
    path: VfsPath,
    is_directory: bool,
    capabilities: StorageCapabilities,
    app_entity: &WeakEntity<RichmarkApp>,
) -> PopupMenuItem {
    match capabilities.delete {
        DeleteCapability::Trash => command_item("Trash", app_entity, move || {
            AppCommand::DeleteDirectoryEntry(path.clone())
        }),
        DeleteCapability::Permanent => {
            let app_entity = app_entity.clone();
            PopupMenuItem::new("Delete").on_click(move |_, window, application| {
                open_delete_confirm_dialog(
                    app_entity.clone(),
                    path.clone(),
                    is_directory,
                    window,
                    application,
                );
            })
        }
    }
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
