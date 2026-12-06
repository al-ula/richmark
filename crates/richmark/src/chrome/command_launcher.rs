//! Modal command launcher built on `gpui-kit`'s `Command` palette component.

mod actions;
mod catalog;
mod subcommands;

use self::actions::{LauncherAction, execute_action};
use self::catalog::{LauncherPage, build_catalog};
use crate::RichmarkApp;
use crate::app::commands::RICHMARK_KEY_CONTEXT;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::command::{Command, CommandState};
use gpui_kit::component::label::Label;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _};
use gpui_kit::{
    App, AppContext as _, Entity, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Styled as _, WeakEntity, Window, div, px,
};
use std::rc::Rc;

const DIALOG_MAX_WIDTH: f32 = 540.0;
const DIALOG_MIN_WIDTH: f32 = 280.0;
const DIALOG_HORIZONTAL_MARGIN: f32 = 32.0;
const LIST_MAX_HEIGHT: f32 = 380.0;
const LIST_MIN_HEIGHT: f32 = 160.0;
const DIALOG_VERTICAL_CHROME_ALLOWANCE: f32 = 160.0;

struct LauncherDialogState {
    page: LauncherPage,
}

/// Opens the modal command launcher palette over the active window.
pub fn open_command_launcher(app: WeakEntity<RichmarkApp>, window: &mut Window, context: &mut App) {
    if window.has_active_dialog(context) {
        return;
    }

    let command_state = context.new(|state_context| CommandState::new(window, state_context));
    let dialog_state = context.new(|_| LauncherDialogState {
        page: LauncherPage::Root,
    });
    let focus_state = command_state.clone();

    window.open_dialog(context, move |dialog, window, context| {
        let Some(app_entity) = app.upgrade() else {
            return dialog;
        };

        let page = dialog_state.read(context).page;
        let query = command_state.read(context).query(context).to_string();
        let catalog = build_catalog(page, app_entity.read(context), &query, context);
        let actions: Rc<Vec<Vec<LauncherAction>>> = Rc::new(catalog.actions);
        let confirm_app = app.clone();
        let confirm_dialog_state = dialog_state.clone();
        let confirm_command_state = command_state.clone();

        let viewport_size = window.viewport_size();
        let dialog_width = (f32::from(viewport_size.width) - DIALOG_HORIZONTAL_MARGIN)
            .clamp(DIALOG_MIN_WIDTH, DIALOG_MAX_WIDTH);
        let list_max_height = (f32::from(viewport_size.height) - DIALOG_VERTICAL_CHROME_ALLOWANCE)
            .clamp(LIST_MIN_HEIGHT, LIST_MAX_HEIGHT);

        let placeholder = match page {
            LauncherPage::Root => "Type a command, theme, heading, or \"table 3x4\"…",
            LauncherPage::Subcommand(subcommand) => subcommand.placeholder(),
        };

        let mut palette = Command::new(&command_state)
            .bordered(false)
            .filterable(false)
            .placeholder(placeholder)
            .max_h(px(list_max_height))
            .on_query(|_, window, _| {
                window.refresh();
            })
            .empty(|_, _, cx| {
                div()
                    .w_full()
                    .py_6()
                    .flex()
                    .justify_center()
                    .child(
                        Label::new("No matching commands")
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .into_any_element()
            })
            .on_confirm(move |index_path, window, application| {
                let Some(action) = actions
                    .get(index_path.section)
                    .and_then(|group| group.get(index_path.row))
                    .cloned()
                else {
                    return;
                };

                if let LauncherAction::OpenSubcommand(subcommand) = action {
                    confirm_dialog_state.update(application, |state, _| {
                        state.page = LauncherPage::Subcommand(subcommand);
                    });
                    confirm_command_state.update(application, |state, state_context| {
                        state.set_query("", window, state_context);
                        state.focus(window, state_context);
                    });
                    window.refresh();
                    return;
                }

                window.close_dialog(application);
                execute_action(action, &confirm_app, window, application);
            });

        if let LauncherPage::Subcommand(subcommand) = page {
            let back_dialog_state = dialog_state.clone();
            let back_command_state = command_state.clone();
            let title = subcommand.title();
            palette = palette.header(move |_, _, cx| {
                let back_dialog_state = back_dialog_state.clone();
                let back_command_state = back_command_state.clone();
                let theme = cx.theme();
                div()
                    .w_full()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .bg(theme.muted)
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("launcher-back")
                            .ghost()
                            .xsmall()
                            .icon(IconName::ChevronLeft)
                            .label("Commands")
                            .on_click(move |_, window, application| {
                                pop_to_root(
                                    &back_dialog_state,
                                    &back_command_state,
                                    window,
                                    application,
                                );
                            }),
                    )
                    .child(
                        Label::new(title)
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.foreground),
                    )
            });
        }

        for (index, group) in catalog.groups.into_iter().enumerate() {
            if index > 0 {
                palette = palette.separator();
            }
            palette = palette.group(group);
        }

        let cancel_dialog_state = dialog_state.clone();
        let cancel_command_state = command_state.clone();
        let backspace_dialog_state = dialog_state.clone();
        let backspace_command_state = command_state.clone();
        let radius = context.theme().radius;

        dialog
            .p_0()
            .close_button(false)
            .w(px(dialog_width))
            .centered()
            .overlay_closable(true)
            .on_cancel(move |_, window, application| {
                if cancel_dialog_state.read(application).page != LauncherPage::Root {
                    pop_to_root(
                        &cancel_dialog_state,
                        &cancel_command_state,
                        window,
                        application,
                    );
                    false
                } else {
                    true
                }
            })
            .child(
                div()
                    .key_context(RICHMARK_KEY_CONTEXT)
                    .on_key_down(move |event: &KeyDownEvent, window, application| {
                        if event.keystroke.key == "backspace"
                            && backspace_dialog_state.read(application).page != LauncherPage::Root
                            && backspace_command_state
                                .read(application)
                                .query(application)
                                .is_empty()
                        {
                            pop_to_root(
                                &backspace_dialog_state,
                                &backspace_command_state,
                                window,
                                application,
                            );
                        }
                    })
                    .w_full()
                    .rounded(radius)
                    .overflow_hidden()
                    .child(palette),
            )
    });

    // Focus the search field after open_dialog installs the dialog layer's focus scope.
    window.defer(context, move |window, application| {
        focus_state.update(application, |state, state_context| {
            state.focus(window, state_context);
        });
    });
}

fn pop_to_root(
    dialog_state: &Entity<LauncherDialogState>,
    command_state: &Entity<CommandState>,
    window: &mut Window,
    application: &mut App,
) {
    dialog_state.update(application, |state, _| {
        state.page = LauncherPage::Root;
    });
    command_state.update(application, |state, state_context| {
        state.set_query("", window, state_context);
        state.focus(window, state_context);
    });
    window.refresh();
}
