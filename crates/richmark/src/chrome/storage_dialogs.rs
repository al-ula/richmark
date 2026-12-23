//! Modal dialogs for storage-specific flows: permanent deletion confirmation, cross-folder
//! Move, saving untitled Web tabs into `WebStorage`, and clearing browser storage.

use crate::RichmarkApp;
use crate::app::commands::AppCommand;
use crate::storage::VfsPath;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _};
use gpui_kit::{
    App, AppContext as _, Entity, Focusable as _, FontWeight, ParentElement as _, Pixels,
    SharedString, Styled as _, Subscription, WeakEntity, Window, div, px,
};

struct InputDialogState {
    input: Entity<InputState>,
    _subscription: Subscription,
}

const DIALOG_WIDTH: Pixels = px(420.0);

/// Opens a confirmation dialog before permanently deleting an entry on backends without OS Trash.
pub fn open_delete_confirm_dialog(
    app: WeakEntity<RichmarkApp>,
    path: VfsPath,
    is_directory: bool,
    window: &mut Window,
    context: &mut App,
) {
    if window.has_active_dialog(context) {
        return;
    }

    let kind_label = if is_directory { "folder" } else { "file" };
    let prompt = SharedString::from(format!(
        "Permanently delete {kind_label} {}?",
        path.display_or_root()
    ));

    window.open_dialog(context, move |dialog, _window, context| {
        let theme = context.theme();
        let confirm_app = app.clone();
        let confirm_path = path.clone();

        dialog
            .title("Delete")
            .w(DIALOG_WIDTH)
            .centered()
            .overlay_closable(true)
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.foreground)
                    .child(prompt.clone()),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("storage-delete-confirm")
                            .danger()
                            .small()
                            .icon(IconName::Trash)
                            .label("Delete")
                            .on_click(move |_, window, application| {
                                window.close_dialog(application);
                                if let Some(app_entity) = confirm_app.upgrade() {
                                    app_entity.update(application, |app, context| {
                                        app.dispatch_user_command_in_window(
                                            AppCommand::DeleteDirectoryEntry(confirm_path.clone()),
                                            window,
                                            context,
                                        );
                                    });
                                }
                            }),
                    )
                    .child(
                        Button::new("storage-delete-cancel")
                            .secondary()
                            .small()
                            .label("Cancel")
                            .on_click(move |_, window, application| {
                                window.close_dialog(application);
                            }),
                    ),
            )
    });
}

/// Opens a dialog prompting for a destination folder when moving `from` across directories.
pub fn open_move_entry_dialog(
    app: WeakEntity<RichmarkApp>,
    from: VfsPath,
    known_directories: Vec<VfsPath>,
    window: &mut Window,
    context: &mut App,
) {
    if window.has_active_dialog(context) {
        return;
    }

    let initial_parent = from
        .parent()
        .map(|parent| parent.as_str().to_owned())
        .unwrap_or_default();
    let input = context.new(|input_context| {
        InputState::new(window, input_context)
            .placeholder("Folder path (leave empty for root)")
            .default_value(initial_parent)
    });
    let focus = input.read(context).focus_handle(context);
    window.focus(&focus, context);

    let submit_app = app.clone();
    let submit_from = from.clone();
    let state = context.new(|state_context| {
        let subscription = state_context.subscribe_in(
            &input,
            window,
            move |_state: &mut InputDialogState, input, event, window, context| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let raw = input.read(context).value().to_string();
                    let Ok(dest_parent) = VfsPath::parse_user_input(&raw) else {
                        return;
                    };
                    window.close_dialog(context);
                    if let Some(app_entity) = submit_app.upgrade() {
                        app_entity.update(context, |app, app_context| {
                            app.dispatch_user_command_in_window(
                                AppCommand::MoveDirectoryEntry {
                                    from: submit_from.clone(),
                                    to_parent: dest_parent,
                                },
                                window,
                                app_context,
                            );
                        });
                    }
                }
            },
        );
        InputDialogState {
            input: input.clone(),
            _subscription: subscription,
        }
    });

    let quick_dirs: Vec<VfsPath> = known_directories
        .into_iter()
        .filter(|dir| !dir.is_within(&from))
        .take(12)
        .collect();
    let heading = SharedString::from(format!("Move {}", from.display_or_root()));

    window.open_dialog(context, move |dialog, _window, context| {
        let theme = context.theme();
        let confirm_app = app.clone();
        let confirm_from = from.clone();
        let input = state.read(context).input.clone();
        let confirm_input = input.clone();

        let mut quick_row = div().flex().flex_wrap().gap_1().pt_2();
        for (idx, dir) in quick_dirs.iter().enumerate() {
            let label = if dir.is_root() {
                SharedString::from("/")
            } else {
                SharedString::from(dir.as_str().to_owned())
            };
            let fill_input = input.clone();
            let fill_value = dir.as_str().to_owned();
            quick_row = quick_row.child(
                Button::new(("move-dir-chip", idx))
                    .outline()
                    .xsmall()
                    .label(label)
                    .on_click(move |_, window, application| {
                        fill_input.update(application, |state, cx| {
                            state.set_value(fill_value.clone(), window, cx);
                        });
                    }),
            );
        }

        dialog
            .title("Move")
            .w(DIALOG_WIDTH)
            .centered()
            .overlay_closable(true)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.foreground)
                            .child(heading.clone()),
                    )
                    .child(Input::new(&input).small())
                    .child(quick_row),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("storage-move-confirm")
                            .primary()
                            .small()
                            .icon(IconName::Folder)
                            .label("Move")
                            .on_click(move |_, window, application| {
                                let raw = confirm_input.read(application).value().to_string();
                                let dest_parent = match VfsPath::parse_user_input(&raw) {
                                    Ok(path) => path,
                                    Err(error) => {
                                        if let Some(app_entity) = confirm_app.upgrade() {
                                            app_entity.update(application, |app, context| {
                                                app.report_error(error.to_string(), context);
                                            });
                                        }
                                        return;
                                    }
                                };
                                window.close_dialog(application);
                                if let Some(app_entity) = confirm_app.upgrade() {
                                    app_entity.update(application, |app, context| {
                                        app.dispatch_user_command_in_window(
                                            AppCommand::MoveDirectoryEntry {
                                                from: confirm_from.clone(),
                                                to_parent: dest_parent,
                                            },
                                            window,
                                            context,
                                        );
                                    });
                                }
                            }),
                    )
                    .child(
                        Button::new("storage-move-cancel")
                            .secondary()
                            .small()
                            .label("Cancel")
                            .on_click(move |_, window, application| {
                                window.close_dialog(application);
                            }),
                    ),
            )
    });
}

/// Opens a modal dialog prompting for a relative path inside the active VFS (used on Web when
/// saving an untitled tab or invoking Save As).
#[cfg(target_family = "wasm")]
pub fn open_save_to_vfs_dialog(
    app: WeakEntity<RichmarkApp>,
    tab_id: u64,
    initial_path: String,
    window: &mut Window,
    context: &mut App,
) {
    if window.has_active_dialog(context) {
        return;
    }

    let input = context.new(|input_context| {
        InputState::new(window, input_context)
            .placeholder("notes/untitled.md")
            .default_value(initial_path)
    });
    let focus = input.read(context).focus_handle(context);
    window.focus(&focus, context);

    let submit_app = app.clone();
    let state = context.new(|state_context| {
        let subscription = state_context.subscribe_in(
            &input,
            window,
            move |_state: &mut InputDialogState, input, event, window, context| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let raw = input.read(context).value().to_string();
                    window.close_dialog(context);
                    if let Some(app_entity) = submit_app.upgrade() {
                        app_entity.update(context, |app, app_context| {
                            app.save_tab_to_vfs_path(tab_id, raw, app_context);
                        });
                    }
                }
            },
        );
        InputDialogState {
            input: input.clone(),
            _subscription: subscription,
        }
    });

    window.open_dialog(context, move |dialog, _window, context| {
        let theme = context.theme();
        let save_app = app.clone();
        let input = state.read(context).input.clone();
        let save_input = input.clone();
        let cancel_app = app.clone();

        dialog
            .title("Save to Browser Storage")
            .w(DIALOG_WIDTH)
            .centered()
            .overlay_closable(true)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.foreground)
                            .child("File path"),
                    )
                    .child(Input::new(&input).small()),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("vfs-save-confirm")
                            .primary()
                            .small()
                            .icon(IconName::Save)
                            .label("Save")
                            .on_click(move |_, window, application| {
                                let raw = save_input.read(application).value().to_string();
                                window.close_dialog(application);
                                if let Some(app_entity) = save_app.upgrade() {
                                    app_entity.update(application, |app, context| {
                                        app.save_tab_to_vfs_path(tab_id, raw, context);
                                    });
                                }
                            }),
                    )
                    .child(
                        Button::new("vfs-save-cancel")
                            .secondary()
                            .small()
                            .label("Cancel")
                            .on_click(move |_, window, application| {
                                window.close_dialog(application);
                                if let Some(app_entity) = cancel_app.upgrade() {
                                    app_entity.update(application, |app, _| {
                                        app.abort_pending_close();
                                    });
                                }
                            }),
                    ),
            )
    });
}

/// Opens a confirmation dialog before clearing all files in singular browser `WebStorage`.
#[cfg(target_family = "wasm")]
pub fn open_clear_web_storage_dialog(
    app: WeakEntity<RichmarkApp>,
    window: &mut Window,
    context: &mut App,
) {
    if window.has_active_dialog(context) {
        return;
    }

    window.open_dialog(context, move |dialog, _window, context| {
        let theme = context.theme();
        let clear_app = app.clone();

        dialog
            .title("Clear Browser Storage")
            .w(DIALOG_WIDTH)
            .centered()
            .overlay_closable(true)
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.foreground)
                    .child("Permanently remove all files and folders stored in Browser Storage?"),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("clear-web-storage-confirm")
                            .danger()
                            .small()
                            .icon(IconName::Trash)
                            .label("Clear")
                            .on_click(move |_, window, application| {
                                window.close_dialog(application);
                                if let Some(app_entity) = clear_app.upgrade() {
                                    app_entity.update(application, |app, context| {
                                        app.dispatch_user_command_in_window(
                                            AppCommand::ClearWebStorage,
                                            window,
                                            context,
                                        );
                                    });
                                }
                            }),
                    )
                    .child(
                        Button::new("clear-web-storage-cancel")
                            .secondary()
                            .small()
                            .label("Cancel")
                            .on_click(move |_, window, application| {
                                window.close_dialog(application);
                            }),
                    ),
            )
    });
}
