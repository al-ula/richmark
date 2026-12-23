//! Modal confirmation dialogs shown when closing modified documents.

use crate::RichmarkApp;
use crate::app::commands::AppCommand;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _};
use gpui_kit::{
    App, AppContext as _, FontWeight, InteractiveElement as _, MouseButton, ParentElement as _,
    Pixels, SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div,
    px,
};
use std::collections::HashSet;

const SINGLE_DIALOG_WIDTH: Pixels = px(440.0);
const MULTI_DIALOG_WIDTH: Pixels = px(540.0);
const ROW_HEIGHT: Pixels = px(34.0);
const TWO_ROW_LIST_HEIGHT: Pixels = px(68.0);
const LOCATION_COLUMN_WIDTH: Pixels = px(160.0);

/// Display metadata for a single modified document in a close confirmation dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnsavedDocumentEntry {
    /// Tab identifier of the modified document.
    pub tab_id: u64,
    /// Display title (including snippet for untitled drafts).
    pub title: SharedString,
    /// Display location (path or `"Unsaved"`).
    pub location: SharedString,
}

struct MultiCloseDialogState {
    entries: Vec<UnsavedDocumentEntry>,
    selected_tab_ids: HashSet<u64>,
}

/// Opens the single-document close confirmation dialog.
pub fn open_single_close_dialog(
    app: WeakEntity<RichmarkApp>,
    entry: UnsavedDocumentEntry,
    close_window: bool,
    window: &mut Window,
    context: &mut App,
) {
    if window.has_active_dialog(context) {
        return;
    }

    let tab_id = entry.tab_id;
    let prompt_title = SharedString::from(format!("\"{}\" has been modified.", entry.title));
    let app_for_save = app.clone();
    let app_for_discard = app;

    window.open_dialog(context, move |dialog, _window, context| {
        let theme = context.theme();
        let save_app = app_for_save.clone();
        let discard_app = app_for_discard.clone();

        dialog
            .title("Close Document")
            .w(SINGLE_DIALOG_WIDTH)
            .centered()
            .overlay_closable(true)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.foreground)
                            .child(prompt_title.clone()),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child("Save your changes before closing?"),
                    ),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("close-confirm-save")
                            .primary()
                            .small()
                            .icon(IconName::Save)
                            .label("Save")
                            .on_click(move |_, window, application| {
                                window.close_dialog(application);
                                if let Some(app_entity) = save_app.upgrade() {
                                    app_entity.update(application, |app, context| {
                                        app.dispatch_user_command_in_window(
                                            AppCommand::SaveAndClose {
                                                save_tab_ids: vec![tab_id],
                                                close_tab_id: (!close_window).then_some(tab_id),
                                                close_window,
                                            },
                                            window,
                                            context,
                                        );
                                    });
                                }
                            }),
                    )
                    .child(
                        Button::new("close-confirm-discard")
                            .danger()
                            .outline()
                            .small()
                            .icon(IconName::Trash)
                            .label("Discard")
                            .on_click(move |_, window, application| {
                                window.close_dialog(application);
                                if let Some(app_entity) = discard_app.upgrade() {
                                    app_entity.update(application, |app, context| {
                                        let command = if close_window {
                                            AppCommand::DiscardAndCloseWindow
                                        } else {
                                            AppCommand::ForceCloseTab(tab_id)
                                        };
                                        app.dispatch_user_command_in_window(
                                            command, window, context,
                                        );
                                    });
                                }
                            }),
                    )
                    .child(
                        Button::new("close-confirm-cancel")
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

/// Opens the multi-document close confirmation dialog with a 2-row scrollable list.
pub fn open_multi_close_dialog(
    app: WeakEntity<RichmarkApp>,
    entries: Vec<UnsavedDocumentEntry>,
    window: &mut Window,
    context: &mut App,
) {
    if entries.is_empty() || window.has_active_dialog(context) {
        return;
    }

    let selected_tab_ids = entries.iter().map(|entry| entry.tab_id).collect();
    let state = context.new(|_| MultiCloseDialogState {
        entries,
        selected_tab_ids,
    });

    window.open_dialog(context, move |dialog, _window, context| {
        let theme = context.theme();
        let snapshot = state.read(context);
        let total_count = snapshot.entries.len();
        let selected_count = snapshot.selected_tab_ids.len();
        let rows: Vec<(UnsavedDocumentEntry, bool)> = snapshot
            .entries
            .iter()
            .map(|entry| {
                (
                    entry.clone(),
                    snapshot.selected_tab_ids.contains(&entry.tab_id),
                )
            })
            .collect();

        let save_label = if selected_count == total_count {
            SharedString::from("Save All")
        } else if selected_count > 0 {
            SharedString::from(format!("Save ({selected_count})"))
        } else {
            SharedString::from("Save")
        };

        let header = div()
            .w_full()
            .flex()
            .items_center()
            .px_2p5()
            .py_1p5()
            .bg(theme.muted)
            .border_b_1()
            .border_color(theme.border)
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.muted_foreground)
            .child(div().flex_1().min_w_0().child("Document"))
            .child(
                div()
                    .w(LOCATION_COLUMN_WIDTH)
                    .flex_shrink_0()
                    .child("Location"),
            );

        let mut list_body = div()
            .id("close-confirm-doc-list")
            .w_full()
            .max_h(TWO_ROW_LIST_HEIGHT)
            .overflow_y_scrollbar()
            .bg(theme.background);

        for (index, (entry, is_checked)) in rows.into_iter().enumerate() {
            let tab_id = entry.tab_id;
            let row_state = state.clone();
            let checkbox_state = state.clone();
            let is_last = index + 1 == total_count;

            let mut row = div()
                .id(("close-confirm-row", tab_id))
                .w_full()
                .h(ROW_HEIGHT)
                .px_2p5()
                .flex()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .hover(|style| style.bg(theme.accent))
                .on_click(move |_, window, application| {
                    row_state.update(application, |state, _context| {
                        toggle_selection(&mut state.selected_tab_ids, tab_id);
                    });
                    window.refresh();
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .on_mouse_down(MouseButton::Left, |_, _, application| {
                                    application.stop_propagation();
                                })
                                .child(
                                    Checkbox::new(("close-confirm-check", tab_id))
                                        .small()
                                        .checked(is_checked)
                                        .on_click(move |_, window, application| {
                                            checkbox_state.update(
                                                application,
                                                |state, _context| {
                                                    toggle_selection(
                                                        &mut state.selected_tab_ids,
                                                        tab_id,
                                                    );
                                                },
                                            );
                                            window.refresh();
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.foreground)
                                .child(entry.title),
                        ),
                )
                .child(
                    div()
                        .w(LOCATION_COLUMN_WIDTH)
                        .flex_shrink_0()
                        .truncate()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(entry.location),
                );

            if !is_last {
                row = row.border_b_1().border_color(theme.border);
            }

            list_body = list_body.child(row);
        }

        let table_box = div()
            .w_full()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .overflow_hidden()
            .child(header)
            .child(list_body);

        let save_app = app.clone();
        let save_state = state.clone();
        let discard_app = app.clone();

        dialog
            .title("Save Documents")
            .w(MULTI_DIALOG_WIDTH)
            .centered()
            .overlay_closable(true)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child("Select the modified documents to save before closing."),
                    )
                    .child(table_box),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("close-confirm-save-all")
                            .primary()
                            .small()
                            .icon(IconName::Save)
                            .label(save_label)
                            .disabled(selected_count == 0)
                            .on_click(move |_, window, application| {
                                let save_tab_ids: Vec<u64> = {
                                    let dialog_state = save_state.read(application);
                                    dialog_state
                                        .entries
                                        .iter()
                                        .filter(|entry| {
                                            dialog_state.selected_tab_ids.contains(&entry.tab_id)
                                        })
                                        .map(|entry| entry.tab_id)
                                        .collect()
                                };
                                window.close_dialog(application);
                                if let Some(app_entity) = save_app.upgrade() {
                                    app_entity.update(application, |app, context| {
                                        app.dispatch_user_command_in_window(
                                            AppCommand::SaveAndClose {
                                                save_tab_ids,
                                                close_tab_id: None,
                                                close_window: true,
                                            },
                                            window,
                                            context,
                                        );
                                    });
                                }
                            }),
                    )
                    .child(
                        Button::new("close-confirm-discard-all")
                            .danger()
                            .outline()
                            .small()
                            .icon(IconName::Trash)
                            .label("Discard All")
                            .on_click(move |_, window, application| {
                                window.close_dialog(application);
                                if let Some(app_entity) = discard_app.upgrade() {
                                    app_entity.update(application, |app, context| {
                                        app.dispatch_user_command_in_window(
                                            AppCommand::DiscardAndCloseWindow,
                                            window,
                                            context,
                                        );
                                    });
                                }
                            }),
                    )
                    .child(
                        Button::new("close-confirm-cancel-all")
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

fn toggle_selection(selected_tab_ids: &mut HashSet<u64>, tab_id: u64) {
    if !selected_tab_ids.remove(&tab_id) {
        selected_tab_ids.insert(tab_id);
    }
}
