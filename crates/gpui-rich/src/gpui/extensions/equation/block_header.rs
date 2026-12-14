use super::*;
use crate::gpui::icons::{
    IconPainter, block_icon_size, icon_canvas, paint_check_icon, paint_copy_icon, paint_edit_icon,
    paint_trash_icon,
};
use crate::gpui::overlay::zoom_viewer::build_media_trigger_button;

fn trigger_copy_equation(
    block_id: BlockId,
    source: &str,
    state: &Rc<RefCell<EquationRuntimeState>>,
    parent_view: &WeakEntity<RichDocumentView>,
    cx: &mut App,
) {
    cx.write_to_clipboard(ClipboardItem::new_string(source.to_owned()));
    let state_weak = Rc::downgrade(state);
    let parent_weak = parent_view.clone();
    let reset_task = cx.spawn(async move |async_app: &mut AsyncApp| {
        async_app
            .background_executor()
            .timer(COPY_FEEDBACK_DURATION)
            .await;
        async_app.update(|cx| {
            if let Some(state_rc) = state_weak.upgrade() {
                let mut runtime = state_rc.borrow_mut();
                if runtime.copied_block == Some(block_id) {
                    runtime.copied_block = None;
                    runtime.copy_reset_task = None;
                }
            }
            if let Some(view) = parent_weak.upgrade() {
                view.update(cx, |_view, cx| cx.notify());
            }
        });
    });
    {
        let mut runtime = state.borrow_mut();
        runtime.copied_block = Some(block_id);
        runtime.copy_reset_task = Some(reset_task);
    }
    if let Some(view) = parent_view.upgrade() {
        view.update(cx, |_view, cx| cx.notify());
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_rendered_hover_menu(
    block_id: BlockId,
    source: &str,
    copied: bool,
    policy: InteractionPolicy,
    zoom: f32,
    theme: &RichTheme,
    state: Rc<RefCell<EquationRuntimeState>>,
    parent_view: WeakEntity<RichDocumentView>,
) -> AnyElement {
    let inset = pt_to_px(BLOCK_HEADER_INSET_PT, zoom).max(4.0);
    let neutral_hover = (
        theme.ui.control_hover_background,
        theme.ui.popover_border,
        theme.canvas.text,
    );
    let danger_hover = (
        theme.ui.danger_background,
        theme.ui.danger_border,
        theme.ui.danger_foreground,
    );
    let mut row = div()
        .absolute()
        .top(px(inset))
        .right(px(inset))
        .flex()
        .items_center()
        .gap(px(pt_to_px(4.0, zoom)));

    if policy.editing.enabled {
        let edit_parent = parent_view.clone();
        row = row.child(build_media_trigger_button(
            ("equation-edit", block_id.0),
            paint_edit_icon,
            neutral_hover,
            zoom,
            theme,
            move |window, cx| {
                if let Some(view) = edit_parent.upgrade() {
                    view.update(cx, |view, cx| {
                        view.activate_hosted_block_menu(block_id, false, window, cx);
                        view.dispatch_extension_command(
                            SetEquationViewMode {
                                block_id,
                                mode: EquationViewMode::Edit,
                            },
                            cx,
                        );
                    });
                }
            },
        ));
    }

    if policy.can_copy_code() {
        let copy_source = source.to_owned();
        let copy_state = Rc::clone(&state);
        let copy_parent = parent_view.clone();
        let painter: IconPainter = if copied {
            paint_check_icon
        } else {
            paint_copy_icon
        };
        let copy_hover = if copied {
            (
                theme.ui.control_active_background,
                theme.ui.control_active_border,
                theme.ui.control_active_foreground,
            )
        } else {
            neutral_hover
        };
        row = row.child(build_media_trigger_button(
            ("equation-rendered-copy", block_id.0),
            painter,
            copy_hover,
            zoom,
            theme,
            move |_window, cx| {
                trigger_copy_equation(block_id, &copy_source, &copy_state, &copy_parent, cx);
            },
        ));
    }

    if policy.editing.enabled {
        let delete_state = Rc::clone(&state);
        let delete_parent = parent_view;
        row = row.child(build_media_trigger_button(
            ("equation-rendered-delete", block_id.0),
            paint_trash_icon,
            danger_hover,
            zoom,
            theme,
            move |_window, cx| {
                {
                    let mut runtime = delete_state.borrow_mut();
                    if runtime.hovered_block == Some(block_id) {
                        runtime.hovered_block = None;
                    }
                }
                if let Some(view) = delete_parent.upgrade() {
                    view.update(cx, |view, cx| {
                        view.dispatch_command(RichCommand::DeleteBlock { block_id }, cx);
                    });
                }
            },
        ));
    }

    row.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn style_header_pill(
    id: (&'static str, u64),
    zoom: f32,
    radius_pt: f32,
    background: Hsla,
    hover_background: Hsla,
    border: Hsla,
    foreground: Hsla,
    selected: bool,
) -> gpui_kit::base::Button {
    gpui_kit::base::Button::new(id)
        .focusable(false)
        .selected(selected)
        .h(px(pt_to_px(BLOCK_HEADER_CONTROL_HEIGHT_PT, zoom)))
        .px(px(pt_to_px(6.5, zoom)))
        .rounded(px(pt_to_px(radius_pt, zoom)))
        .border_1()
        .border_color(border)
        .bg(background)
        .text_size(px(pt_to_px(8.0, zoom)))
        .text_color(foreground)
        .cursor_pointer()
        .hover(move |style| style.bg(hover_background))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_block_edit_header(
    block_id: BlockId,
    source: &str,
    copied: bool,
    editing_enabled: bool,
    zoom: f32,
    theme: &RichTheme,
    state: Rc<RefCell<EquationRuntimeState>>,
    parent_view: WeakEntity<RichDocumentView>,
) -> AnyElement {
    let header_h = pt_to_px(BLOCK_HEADER_HEIGHT_PT, zoom);
    let pad_left = pt_to_px(BLOCK_PAD_X_PT, zoom);
    let pad_right = pt_to_px(BLOCK_HEADER_INSET_PT, zoom);

    let copy_source = source.to_owned();
    let copy_state = Rc::clone(&state);
    let copy_parent = parent_view.clone();
    let control_size = pt_to_px(BLOCK_HEADER_CONTROL_HEIGHT_PT, zoom);
    let icon_size = block_icon_size(control_size);
    let (copy_bg, copy_hover_bg, copy_border, copy_fg) = if copied {
        (
            theme.ui.control_active_background,
            theme.ui.control_active_background,
            theme.ui.control_active_border,
            theme.ui.control_active_foreground,
        )
    } else {
        (
            theme.ui.control_background,
            theme.ui.control_hover_background,
            theme.ui.control_border,
            theme.ui.control_foreground,
        )
    };
    let copy_painter: IconPainter = if copied {
        paint_check_icon
    } else {
        paint_copy_icon
    };
    let copy_button = style_header_pill(
        ("equation-copy", block_id.0),
        zoom,
        theme.ui.control_radius,
        copy_bg,
        copy_hover_bg,
        copy_border,
        copy_fg,
        copied,
    )
    .w(px(control_size))
    .px(px(0.0))
    .flex()
    .items_center()
    .justify_center()
    .on_click(move |_event, _window, cx| {
        trigger_copy_equation(block_id, &copy_source, &copy_state, &copy_parent, cx);
    })
    .child(icon_canvas(icon_size, copy_painter));

    let delete_button = editing_enabled.then(|| {
        let delete_parent = parent_view.clone();
        let danger_bg = theme.ui.danger_background;
        let danger_border = theme.ui.danger_border;
        let danger_fg = theme.ui.danger_foreground;
        style_header_pill(
            ("equation-delete", block_id.0),
            zoom,
            theme.ui.control_radius,
            theme.ui.control_background,
            danger_bg,
            theme.ui.control_border,
            theme.ui.control_foreground,
            false,
        )
        .w(px(control_size))
        .px(px(0.0))
        .flex()
        .items_center()
        .justify_center()
        .hover(move |style| {
            style
                .bg(danger_bg)
                .border_color(danger_border)
                .text_color(danger_fg)
        })
        .on_click(move |_event, _window, cx| {
            if let Some(view) = delete_parent.upgrade() {
                view.update(cx, |view, cx| {
                    view.dispatch_command(RichCommand::DeleteBlock { block_id }, cx);
                });
            }
        })
        .child(icon_canvas(icon_size, paint_trash_icon))
    });

    let done_parent = parent_view;
    let done_button = style_header_pill(
        ("equation-done", block_id.0),
        zoom,
        theme.ui.control_radius,
        theme.ui.primary_background,
        theme.ui.primary_hover_background,
        theme.ui.primary_background,
        theme.ui.primary_foreground,
        false,
    )
    .on_click(move |_event, window, cx| {
        if let Some(view) = done_parent.upgrade() {
            view.update(cx, |view, cx| {
                view.clear_pinned_menu(cx);
                view.dispatch_extension_command(
                    SetEquationViewMode {
                        block_id,
                        mode: EquationViewMode::Rendered,
                    },
                    cx,
                );
                window.focus(&view.focus_handle, cx);
            });
        }
    })
    .child("Done");

    let mut actions = div()
        .flex()
        .items_center()
        .gap(px(pt_to_px(5.0, zoom)))
        .child(copy_button);
    if let Some(delete_button) = delete_button {
        actions = actions.child(delete_button);
    }
    actions = actions.child(done_button);

    div()
        .w_full()
        .h(px(header_h))
        .pl(px(pad_left))
        .pr(px(pad_right))
        .flex()
        .items_center()
        .justify_between()
        .border_b_1()
        .border_color(theme.ui.separator)
        .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
            cx.stop_propagation();
        })
        .child(
            div()
                .text_size(px(pt_to_px(8.5, zoom)))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.canvas.muted_text)
                .child("Equation"),
        )
        .child(actions)
        .into_any_element()
}

pub(super) fn escape_html(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(character),
        }
    }
    escaped
}
