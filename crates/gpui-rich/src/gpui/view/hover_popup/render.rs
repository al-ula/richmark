use super::*;
use crate::gpui::icons::{
    IconPainter, icon_canvas, paint_arrow_down_icon, paint_copy_icon, paint_edit_icon,
    paint_external_link_icon, paint_magnifying_glass, paint_return_up_icon, paint_trash_icon,
    paint_unlink_icon,
};
use gpui_kit::StatefulInteractiveElement as _;

fn hover_icon_button(
    id: &'static str,
    painter: IconPainter,
    danger: bool,
    theme: &RichTheme,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let ui = &theme.ui;
    let fg = ui.control_foreground;
    let hover_bg = if danger {
        ui.danger_background
    } else {
        ui.control_hover_background
    };
    let hover_fg = if danger {
        ui.danger_foreground
    } else {
        ui.control_foreground
    };
    div()
        .id(id)
        .w(px(24.0))
        .h(px(24.0))
        .rounded(px((ui.control_radius - 1.0).max(3.0)))
        .text_color(fg)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |style| style.bg(hover_bg).text_color(hover_fg))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_event, window, cx| on_click(window, cx))
        .child(icon_canvas(13.0, painter))
        .into_any_element()
}

pub(super) fn build_image_action_bar(
    block_id: BlockId,
    object_id: InlineObjectId,
    has_edit_handler: bool,
    view: Entity<RichDocumentView>,
    theme: &RichTheme,
) -> AnyElement {
    let ui = &theme.ui;
    let mut bar = div()
        .id("rich-image-action-bar")
        .p(px(3.0))
        .bg(ui.popover_background)
        .border_1()
        .border_color(ui.popover_border)
        .rounded(px(ui.popover_radius))
        .shadow(ui.popover_shadow.clone())
        .font_family(ui.font_family.clone())
        .flex()
        .items_center()
        .gap(px(2.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

    if has_edit_handler {
        let edit_view = view.clone();
        bar = bar.child(hover_icon_button(
            "img-action-edit",
            paint_edit_icon,
            false,
            theme,
            move |_window, cx| {
                edit_view.update(cx, |this, cx| {
                    let info = this
                        .document
                        .find_block(block_id)
                        .and_then(|block| block.kind.inline_content())
                        .and_then(|inline| inline.object_by_id(object_id))
                        .and_then(|entry| match &entry.object {
                            InlineObject::Image { asset_id, alt, .. } => Some(ImageEditRequest {
                                block_id,
                                object_id,
                                source: asset_id.as_str().to_owned(),
                                alt: alt.clone(),
                            }),
                            _ => None,
                        });
                    this.dismiss_image_action_bar(cx);
                    if let (Some(request), Some(handler)) =
                        (info, this.hover_popup.image_edit_handler.clone())
                    {
                        handler(&request, this, cx);
                    }
                });
            },
        ));
    }

    let zoom_view = view.clone();
    bar = bar.child(hover_icon_button(
        "img-action-zoom",
        paint_magnifying_glass,
        false,
        theme,
        move |_window, cx| {
            zoom_view.update(cx, |this, cx| {
                this.dismiss_image_action_bar(cx);
                this.open_image_zoom_overlay(block_id, object_id, cx);
            });
        },
    ));

    let del_view = view;
    bar = bar.child(hover_icon_button(
        "img-action-delete",
        paint_trash_icon,
        true,
        theme,
        move |_window, cx| {
            del_view.update(cx, |this, cx| {
                this.dispatch_command(
                    RichCommand::DeleteInlineObject {
                        block_id,
                        object_id,
                    },
                    cx,
                );
            });
        },
    ));

    bar.into_any_element()
}

pub(super) fn build_horizontal_rule_action_pill(
    block_id: BlockId,
    view: Entity<RichDocumentView>,
    theme: &RichTheme,
) -> AnyElement {
    let ui = &theme.ui;
    div()
        .id(("rich-hr-action-pill", block_id.0))
        .p(px(3.0))
        .bg(ui.popover_background)
        .border_1()
        .border_color(ui.popover_border)
        .rounded(px(ui.popover_radius))
        .shadow(ui.popover_shadow.clone())
        .flex()
        .items_center()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(hover_icon_button(
            "hr-action-delete",
            paint_trash_icon,
            true,
            theme,
            move |_window, cx| {
                view.update(cx, |this, cx| {
                    this.dispatch_command(RichCommand::DeleteBlock { block_id }, cx);
                });
            },
        ))
        .into_any_element()
}

pub(super) fn build_default_hover_popup(
    context: &HoverPopupContext<'_>,
    editing_enabled: bool,
    has_link_edit_handler: bool,
) -> AnyElement {
    let theme = context.theme;
    let viewport_width = f32::from(context.viewport_bounds.size.width);
    let max_width = (viewport_width - 16.0).clamp(1.0, DEFAULT_HOVER_POPUP_MAX_WIDTH_PX);
    let pad_x = (theme.ui.spacing_sm * 0.9).max(6.0);
    let pad_y = (theme.ui.spacing_xs * 1.1).max(4.0);

    match context.target {
        HoverPopupTarget::Link {
            block_id,
            range,
            target,
        } => {
            let block_id = *block_id;
            let range = range.clone();
            let href = target.href.clone();
            let view = context.view.clone();

            let open_href = href.clone();
            let open_view = view.clone();
            let copy_href = href.clone();

            let mut actions = div()
                .flex()
                .items_center()
                .gap(px(2.0))
                .flex_shrink_0()
                .child(hover_icon_button(
                    "hover-link-open",
                    paint_external_link_icon,
                    false,
                    theme,
                    move |_window, cx| {
                        let url = open_href.clone();
                        open_view.update(cx, |this, cx| {
                            this.dismiss_hover_popup(cx);
                            this.dispatch_command(RichCommand::OpenLink(url), cx);
                        });
                    },
                ))
                .child(hover_icon_button(
                    "hover-link-copy",
                    paint_copy_icon,
                    false,
                    theme,
                    move |_window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy_href.clone()));
                    },
                ));

            if editing_enabled && has_link_edit_handler {
                let edit_view = view.clone();
                let edit_range = range.clone();
                let edit_target = target.clone();
                actions = actions.child(hover_icon_button(
                    "hover-link-edit",
                    paint_edit_icon,
                    false,
                    theme,
                    move |_window, cx| {
                        let range = edit_range.clone();
                        let target = edit_target.clone();
                        edit_view.update(cx, |this, cx| {
                            let label = this
                                .document
                                .find_block(block_id)
                                .and_then(|block| block.kind.inline_content())
                                .and_then(|inline| inline.text.get(range.clone()))
                                .unwrap_or("")
                                .to_owned();
                            this.dismiss_hover_popup(cx);
                            if let Some(handler) = this.hover_popup.link_edit_handler.clone() {
                                handler(
                                    &LinkEditRequest {
                                        block_id,
                                        range,
                                        text: label,
                                        target,
                                    },
                                    this,
                                    cx,
                                );
                            }
                        });
                    },
                ));
            }

            if editing_enabled {
                let unlink_view = view;
                let unlink_range = range;
                actions = actions.child(hover_icon_button(
                    "hover-link-unlink",
                    paint_unlink_icon,
                    true,
                    theme,
                    move |_window, cx| {
                        let range = unlink_range.clone();
                        unlink_view.update(cx, |this, cx| {
                            this.dispatch_command(
                                RichCommand::UpdateLinkRange {
                                    block_id,
                                    range,
                                    text: None,
                                    target: None,
                                },
                                cx,
                            );
                        });
                    },
                ));
            }

            div()
                .id("rich-hover-popup-link")
                .max_w(px(max_width))
                .px(px(pad_x))
                .py(px(pad_y))
                .font_family(theme.ui.font_family.clone())
                .rounded(px(theme.ui.popover_radius))
                .bg(theme.ui.popover_background)
                .border_1()
                .border_color(theme.ui.popover_border)
                .shadow(theme.ui.popover_shadow.clone())
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .min_w(px(0.0))
                        .flex_1()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(theme.ui.text_xs))
                        .text_color(theme.canvas.muted_text)
                        .child(href),
                )
                .child(actions)
                .into_any_element()
        }
        HoverPopupTarget::FootnoteRef {
            anchor_id,
            number,
            preview,
            ..
        } => {
            let anchor_id = *anchor_id;
            let jump_view = context.view.clone();
            let text = if preview.is_empty() {
                format!("Footnote {number}")
            } else {
                format!("{number}. {preview}")
            };
            div()
                .id("rich-hover-popup-footnote")
                .max_w(px(max_width))
                .px(px(pad_x))
                .py(px(pad_y))
                .font_family(theme.ui.font_family.clone())
                .rounded(px(theme.ui.popover_radius))
                .bg(theme.ui.popover_background)
                .border_1()
                .border_color(theme.ui.popover_border)
                .shadow(theme.ui.popover_shadow.clone())
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .min_w(px(0.0))
                        .flex_1()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(theme.ui.text_xs))
                        .text_color(theme.canvas.text)
                        .child(text),
                )
                .child(hover_icon_button(
                    "hover-fn-jump",
                    paint_arrow_down_icon,
                    false,
                    theme,
                    move |_window, cx| {
                        jump_view.update(cx, |this, cx| {
                            this.dismiss_hover_popup(cx);
                            this.dispatch_command(
                                RichCommand::Anchor(
                                    crate::model::anchors::AnchorCommand::RevealFootnote {
                                        id: anchor_id,
                                    },
                                ),
                                cx,
                            );
                        });
                    },
                ))
                .into_any_element()
        }
        HoverPopupTarget::FootnoteBody { anchor_id, .. } => {
            let anchor_id = *anchor_id;
            let jump_view = context.view.clone();
            let mut pill = div()
                .id("rich-hover-popup-footnote-body")
                .p(px(3.0))
                .rounded(px(theme.ui.popover_radius))
                .bg(theme.ui.popover_background)
                .border_1()
                .border_color(theme.ui.popover_border)
                .shadow(theme.ui.popover_shadow.clone())
                .flex()
                .items_center()
                .gap(px(2.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(hover_icon_button(
                    "hover-fn-back",
                    paint_return_up_icon,
                    false,
                    theme,
                    move |_window, cx| {
                        jump_view.update(cx, |this, cx| {
                            this.dismiss_hover_popup(cx);
                            this.dispatch_command(
                                RichCommand::Anchor(
                                    crate::model::anchors::AnchorCommand::RevealFootnoteReference {
                                        id: anchor_id,
                                    },
                                ),
                                cx,
                            );
                        });
                    },
                ));
            if editing_enabled {
                let del_view = context.view.clone();
                pill = pill.child(hover_icon_button(
                    "hover-fn-delete",
                    paint_trash_icon,
                    true,
                    theme,
                    move |_window, cx| {
                        del_view.update(cx, |this, cx| {
                            this.dismiss_hover_popup(cx);
                            this.dispatch_command(
                                RichCommand::Anchor(
                                    crate::model::anchors::AnchorCommand::RemoveFootnote {
                                        id: anchor_id,
                                    },
                                ),
                                cx,
                            );
                        });
                    },
                ));
            }
            pill.into_any_element()
        }
    }
}
