//! Modal confirmation dialog shown before creating a missing wikilink target note.

use crate::RichmarkApp;
use crate::app::commands::AppCommand;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _};
use gpui_kit::{
    App, FontWeight, ParentElement as _, Pixels, SharedString, Styled as _, WeakEntity, Window,
    div, px,
};
use std::path::PathBuf;

const DIALOG_WIDTH: Pixels = px(420.0);

/// Opens a confirmation dialog asking whether to create a missing note at `absolute_path`.
pub fn open_create_note_dialog(
    app: WeakEntity<RichmarkApp>,
    absolute_path: PathBuf,
    relative_path: String,
    window: &mut Window,
    context: &mut App,
) {
    if window.has_active_dialog(context) {
        return;
    }

    let prompt = SharedString::from(format!("Create {relative_path}?"));

    window.open_dialog(context, move |dialog, _window, context| {
        let theme = context.theme();
        let create_app = app.clone();
        let create_path = absolute_path.clone();
        let create_relative = relative_path.clone();

        dialog
            .title("Create Note")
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
                        Button::new("create-note-confirm")
                            .primary()
                            .small()
                            .icon(IconName::FilePlus)
                            .label("Create")
                            .on_click(move |_, window, application| {
                                window.close_dialog(application);
                                if let Some(app_entity) = create_app.upgrade() {
                                    app_entity.update(application, |app, context| {
                                        app.dispatch_command_in_window(
                                            AppCommand::CreateBookNote {
                                                path: create_path.clone(),
                                                relative_path: create_relative.clone(),
                                            },
                                            window,
                                            context,
                                        );
                                    });
                                }
                            }),
                    )
                    .child(
                        Button::new("create-note-cancel")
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
