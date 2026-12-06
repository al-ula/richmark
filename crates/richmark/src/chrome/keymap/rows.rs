//! Row rendering, filtering helpers, and inline keystroke recorder controls for the Keymap dialog.

use super::{KeymapDialogState, KeymapFilter};
use crate::RichmarkApp;
use crate::app::commands::AppCommand;
use crate::app::keymap::{KeymapEntrySnapshot, format_recorded_keystroke};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::label::Label;
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::{
    AnyElement, App, Entity, FocusHandle, FontWeight, InteractiveElement as _, IntoElement,
    KeyDownEvent, Keystroke, OperatingSystem, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, px,
};

pub(super) const KEYMAP_CATEGORIES: &[&str] = &[
    "Application",
    "Editing",
    "Formatting",
    "Navigation",
    "Tables",
];

pub(super) fn matches_entry(
    entry: &KeymapEntrySnapshot,
    filter: KeymapFilter,
    query: &str,
) -> bool {
    match filter {
        KeymapFilter::All => {}
        KeymapFilter::Modified if !entry.modified => return false,
        KeymapFilter::Conflicts if entry.conflict_with.is_empty() => return false,
        _ => {}
    }

    let trimmed = query.trim();
    if trimmed.is_empty() {
        return true;
    }

    let haystack = format!(
        "{} {} {} {} {} {}",
        entry.label,
        entry.action_id,
        entry.category,
        entry.section,
        entry.context_name,
        entry.keys.join(" ")
    )
    .to_lowercase();
    trimmed
        .split_whitespace()
        .all(|term| haystack.contains(&term.to_lowercase()))
}

pub(super) fn count_category_matches(
    entries: &[KeymapEntrySnapshot],
    category: &str,
    filter: KeymapFilter,
    query: &str,
) -> usize {
    entries
        .iter()
        .filter(|entry| entry.category == category && matches_entry(entry, filter, query))
        .count()
}

pub(super) fn sections_for_category(
    entries: &[KeymapEntrySnapshot],
    category: &str,
) -> Vec<&'static str> {
    let mut sections = Vec::new();
    for entry in entries {
        if entry.category == category && !sections.contains(&entry.section) {
            sections.push(entry.section);
        }
    }
    sections
}

pub(super) fn dispatch_keymap_command(
    app: &WeakEntity<RichmarkApp>,
    command: AppCommand,
    window: &mut Window,
    application: &mut App,
) {
    if let Some(entity) = app.upgrade() {
        entity.update(application, |app, context| {
            app.dispatch_command_in_window(command, window, context);
        });
        window.refresh();
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_keymap_entry_row(
    entry: &KeymapEntrySnapshot,
    is_recording: bool,
    captured_chord: Option<&str>,
    recorder_focus: &FocusHandle,
    state: &Entity<KeymapDialogState>,
    app: &WeakEntity<RichmarkApp>,
    context: &App,
) -> AnyElement {
    let theme = context.theme();
    let muted_foreground = theme.muted_foreground;
    let danger_color = theme.danger;
    let ring_color = theme.ring;
    let border_color = theme.border;
    let background = theme.background;
    let popover = theme.popover;
    let accent_bg = theme.accent;
    let accent_fg = theme.accent_foreground;
    let radius = theme.radius;

    let mut title_row = div().flex().items_center().gap_1().child(
        Label::new(entry.label)
            .text_sm()
            .font_weight(FontWeight::MEDIUM),
    );

    if entry.modified {
        let reset_app = app.clone();
        let reset_state = state.clone();
        let action_id = entry.action_id.to_owned();
        let reset_id = SharedString::from(format!("keymap-reset-{}", entry.action_id));
        title_row = title_row.child(
            Button::new(reset_id)
                .ghost()
                .xsmall()
                .icon(IconName::Undo2)
                .tooltip("Reset to default")
                .on_click(move |_, window, application| {
                    reset_state.update(application, |dialog_state, _| {
                        if dialog_state.recording_action.as_deref() == Some(action_id.as_str()) {
                            dialog_state.recording_action = None;
                            dialog_state.captured_chord = None;
                        }
                    });
                    dispatch_keymap_command(
                        &reset_app,
                        AppCommand::ResetKeybinding(action_id.clone()),
                        window,
                        application,
                    );
                }),
        );
    }

    let mut label_column = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(title_row);

    if !entry.conflict_with.is_empty() {
        let conflict_text: SharedString =
            format!("Conflicts with {}", entry.conflict_with.join(", ")).into();
        label_column =
            label_column.child(Label::new(conflict_text).text_xs().text_color(danger_color));
    }

    let os = context.platform_info().os;
    let control = if is_recording {
        render_recorder_controls(
            entry.action_id,
            captured_chord,
            recorder_focus,
            state,
            app,
            os,
            ring_color,
            background,
            muted_foreground,
            radius,
        )
    } else {
        render_display_controls(
            entry,
            recorder_focus,
            state,
            app,
            os,
            border_color,
            popover,
            accent_bg,
            accent_fg,
            muted_foreground,
            radius,
        )
    };

    div()
        .w_full()
        .min_h(px(44.0))
        .px(px(14.0))
        .py(px(8.0))
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(label_column)
        .child(div().flex_shrink_0().child(control))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_recorder_controls(
    action_id: &'static str,
    captured_chord: Option<&str>,
    recorder_focus: &FocusHandle,
    state: &Entity<KeymapDialogState>,
    app: &WeakEntity<RichmarkApp>,
    os: OperatingSystem,
    ring_color: gpui_kit::Hsla,
    background: gpui_kit::Hsla,
    muted_foreground: gpui_kit::Hsla,
    radius: gpui_kit::Pixels,
) -> AnyElement {
    let key_state = state.clone();
    let key_app = app.clone();
    let key_action_id = action_id.to_owned();
    let capture_id = SharedString::from(format!("keymap-recorder-{action_id}"));

    let capture_pill = div()
        .id(capture_id)
        .track_focus(recorder_focus)
        .min_w(px(124.0))
        .h(px(26.0))
        .px(px(8.0))
        .rounded(radius)
        .border_1()
        .border_color(ring_color)
        .bg(background)
        .flex()
        .items_center()
        .justify_center()
        .gap_1()
        .on_key_down(move |event: &KeyDownEvent, window, application| {
            application.stop_propagation();
            let key = event.keystroke.key.as_str();
            let no_mods = !event.keystroke.modifiers.control
                && !event.keystroke.modifiers.alt
                && !event.keystroke.modifiers.shift
                && !event.keystroke.modifiers.platform;
            if key == "escape" && no_mods {
                key_state.update(application, |dialog_state, _| {
                    dialog_state.recording_action = None;
                    dialog_state.captured_chord = None;
                });
                window.refresh();
                return;
            }
            if key == "enter" && no_mods {
                let pending = key_state.read(application).captured_chord.clone();
                if let Some(chord) = pending {
                    key_state.update(application, |dialog_state, _| {
                        dialog_state.recording_action = None;
                        dialog_state.captured_chord = None;
                    });
                    dispatch_keymap_command(
                        &key_app,
                        AppCommand::SetKeybinding {
                            action_id: key_action_id.clone(),
                            keys: vec![chord],
                        },
                        window,
                        application,
                    );
                }
                return;
            }
            if let Some(formatted) = format_recorded_keystroke(&event.keystroke, os) {
                key_state.update(application, |dialog_state, _| {
                    dialog_state.captured_chord = Some(formatted);
                });
                window.refresh();
            }
        })
        .child(if let Some(chord) = captured_chord {
            render_chord_kbds(chord, os)
        } else {
            Label::new("Press keys…")
                .text_xs()
                .text_color(muted_foreground)
                .into_any_element()
        });

    let mut row = div().flex().items_center().gap_1().child(capture_pill);

    if let Some(chord) = captured_chord {
        let save_state = state.clone();
        let save_app = app.clone();
        let save_action_id = action_id.to_owned();
        let save_chord = chord.to_owned();
        let save_id = SharedString::from(format!("keymap-save-{action_id}"));
        row = row.child(
            Button::new(save_id)
                .primary()
                .xsmall()
                .label("Save")
                .on_click(move |_, window, application| {
                    save_state.update(application, |dialog_state, _| {
                        dialog_state.recording_action = None;
                        dialog_state.captured_chord = None;
                    });
                    dispatch_keymap_command(
                        &save_app,
                        AppCommand::SetKeybinding {
                            action_id: save_action_id.clone(),
                            keys: vec![save_chord.clone()],
                        },
                        window,
                        application,
                    );
                }),
        );
    }

    let cancel_state = state.clone();
    let cancel_id = SharedString::from(format!("keymap-cancel-{action_id}"));
    row.child(
        Button::new(cancel_id)
            .ghost()
            .xsmall()
            .label("Cancel")
            .on_click(move |_, window, application| {
                cancel_state.update(application, |dialog_state, _| {
                    dialog_state.recording_action = None;
                    dialog_state.captured_chord = None;
                });
                window.refresh();
            }),
    )
    .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_display_controls(
    entry: &KeymapEntrySnapshot,
    recorder_focus: &FocusHandle,
    state: &Entity<KeymapDialogState>,
    app: &WeakEntity<RichmarkApp>,
    os: OperatingSystem,
    border_color: gpui_kit::Hsla,
    popover: gpui_kit::Hsla,
    accent_bg: gpui_kit::Hsla,
    accent_fg: gpui_kit::Hsla,
    muted_foreground: gpui_kit::Hsla,
    radius: gpui_kit::Pixels,
) -> AnyElement {
    let record_state = state.clone();
    let record_focus = recorder_focus.clone();
    let record_action = entry.action_id.to_owned();
    let pill_id = SharedString::from(format!("keymap-bind-{}", entry.action_id));

    let mut binding_pill = div()
        .id(pill_id)
        .min_h(px(26.0))
        .px(px(8.0))
        .py(px(2.0))
        .rounded(radius)
        .border_1()
        .border_color(border_color)
        .bg(popover)
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_1()
        .hover(move |style| style.bg(accent_bg).text_color(accent_fg))
        .on_click(move |_, window, application| {
            record_state.update(application, |dialog_state, _| {
                dialog_state.recording_action = Some(record_action.clone());
                dialog_state.captured_chord = None;
            });
            window.focus(&record_focus, application);
            window.refresh();
        });

    if entry.keys.is_empty() {
        binding_pill =
            binding_pill.child(Label::new("Unbound").text_xs().text_color(muted_foreground));
    } else {
        for (index, chord) in entry.keys.iter().enumerate() {
            if index > 0 {
                binding_pill =
                    binding_pill.child(Label::new(",").text_xs().text_color(muted_foreground));
            }
            binding_pill = binding_pill.child(render_chord_kbds(chord, os));
        }
    }

    let mut row = div().flex().items_center().gap_1().child(binding_pill);

    if !entry.keys.is_empty() {
        let clear_app = app.clone();
        let clear_action_id = entry.action_id.to_owned();
        let clear_id = SharedString::from(format!("keymap-clear-{}", entry.action_id));
        row = row.child(
            Button::new(clear_id)
                .ghost()
                .xsmall()
                .icon(IconName::X)
                .tooltip("Unbind")
                .on_click(move |_, window, application| {
                    dispatch_keymap_command(
                        &clear_app,
                        AppCommand::SetKeybinding {
                            action_id: clear_action_id.clone(),
                            keys: Vec::new(),
                        },
                        window,
                        application,
                    );
                }),
        );
    }

    row.into_any_element()
}

fn render_chord_kbds(chord: &str, os: OperatingSystem) -> AnyElement {
    let mut row = div().flex().items_center().gap(px(4.0));
    for token in chord.split_whitespace() {
        if let Ok(stroke) = Keystroke::parse_with_os(token, os) {
            row = row.child(Kbd::new(stroke));
        } else {
            row = row.child(Label::new(token.to_owned()).text_xs());
        }
    }
    row.into_any_element()
}
