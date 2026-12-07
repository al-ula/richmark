use super::*;

pub(super) fn build_turn_into_dropdown(
    formatting: &FormattingSnapshot,
    turn_into_submenu: Option<TurnIntoSubmenu>,
    view: Entity<RichDocumentView>,
    theme: &RichTheme,
) -> AnyElement {
    let ui = &theme.ui;
    let active_heading = match formatting.heading_level {
        Some(SelectionValue::Uniform(Some(level))) => Some(level),
        _ => None,
    };
    let active_list = formatting.active_list_kind;
    let in_quote = formatting.in_blockquote == Some(SelectionValue::Uniform(true));
    let is_paragraph = active_heading.is_none() && active_list.is_none() && !in_quote;

    let turn_item = |id: &'static str,
                     badge_text: &'static str,
                     label: &'static str,
                     checked: bool,
                     command: RichCommand| {
        let hover_bg = ui.item_hover_background;
        let muted = theme.canvas.muted_text;
        let accent = ui.control_active_foreground;
        let item_view = view.clone();
        let hover_view = view.clone();
        div()
            .id(id)
            .px(px(7.0))
            .py(px(4.0))
            .rounded(px((ui.control_radius - 1.0).max(3.0)))
            .text_size(px(ui.text_sm))
            .text_color(ui.control_foreground)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_hover(move |hovered: &bool, _window, cx| {
                if *hovered {
                    hover_view.update(cx, |this, cx| {
                        if this.selection_toolbar.turn_into_submenu.is_some() {
                            this.selection_toolbar.turn_into_submenu = None;
                            this.sync_selection_toolbar(cx);
                        }
                    });
                }
            })
            .on_click(move |_event, _window, cx| {
                let cmd = command.clone();
                item_view.update(cx, |this, cx| {
                    this.selection_toolbar.turn_into_open = false;
                    this.selection_toolbar.turn_into_submenu = None;
                    this.dispatch_command(cmd, cx);
                    this.sync_selection_toolbar(cx);
                });
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w(px(18.0))
                            .text_size(px(ui.text_xs))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(muted)
                            .child(badge_text),
                    )
                    .child(label),
            )
            .child(
                div()
                    .text_size(px(ui.text_xs))
                    .text_color(accent)
                    .child(if checked { "✓" } else { "" }),
            )
    };

    let sub_trigger = |id: &'static str,
                       badge_text: &'static str,
                       label: &'static str,
                       submenu: TurnIntoSubmenu| {
        let is_open = turn_into_submenu == Some(submenu);
        let hover_bg = ui.item_hover_background;
        let bg = if is_open {
            hover_bg
        } else {
            gpui_kit::transparent_black()
        };
        let muted = theme.canvas.muted_text;
        let hover_view = view.clone();
        let click_view = view.clone();
        div()
            .id(id)
            .px(px(7.0))
            .py(px(4.0))
            .rounded(px((ui.control_radius - 1.0).max(3.0)))
            .bg(bg)
            .text_size(px(ui.text_sm))
            .text_color(ui.control_foreground)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_hover(move |hovered: &bool, _window, cx| {
                if *hovered {
                    hover_view.update(cx, |this, cx| {
                        if this.selection_toolbar.turn_into_submenu != Some(submenu) {
                            this.selection_toolbar.turn_into_submenu = Some(submenu);
                            this.sync_selection_toolbar(cx);
                        }
                    });
                }
            })
            .on_click(move |_event, _window, cx| {
                click_view.update(cx, |this, cx| {
                    this.selection_toolbar.turn_into_submenu = Some(submenu);
                    this.sync_selection_toolbar(cx);
                });
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w(px(18.0))
                            .text_size(px(ui.text_xs))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(muted)
                            .child(badge_text),
                    )
                    .child(label),
            )
            .child(div().text_size(px(ui.text_xs)).text_color(muted).child("▸"))
    };

    let sub_leaf = |id: &'static str,
                    badge_text: &'static str,
                    label: &'static str,
                    checked: bool,
                    command: RichCommand| {
        let hover_bg = ui.item_hover_background;
        let muted = theme.canvas.muted_text;
        let accent = ui.control_active_foreground;
        let item_view = view.clone();
        div()
            .id(id)
            .px(px(7.0))
            .py(px(4.0))
            .rounded(px((ui.control_radius - 1.0).max(3.0)))
            .text_size(px(ui.text_sm))
            .text_color(ui.control_foreground)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_event, _window, cx| {
                let cmd = command.clone();
                item_view.update(cx, |this, cx| {
                    this.selection_toolbar.turn_into_open = false;
                    this.selection_toolbar.turn_into_submenu = None;
                    this.dispatch_command(cmd, cx);
                    this.sync_selection_toolbar(cx);
                });
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w(px(18.0))
                            .text_size(px(ui.text_xs))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(muted)
                            .child(badge_text),
                    )
                    .child(label),
            )
            .child(
                div()
                    .text_size(px(ui.text_xs))
                    .text_color(accent)
                    .child(if checked { "✓" } else { "" }),
            )
    };

    let dropdown = div()
        .id("sel-turn-into-menu")
        .w(px(156.0))
        .p(px(4.0))
        .bg(ui.popover_background)
        .border_1()
        .border_color(ui.popover_border)
        .rounded(px(ui.popover_radius))
        .shadow(ui.popover_shadow.clone())
        .font_family(ui.font_family.clone())
        .flex()
        .flex_col()
        .gap(px(1.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(turn_item(
            "sel-to-p",
            "P",
            "Paragraph",
            is_paragraph,
            RichCommand::SetHeading(None),
        ))
        .child(sub_trigger(
            "sel-sub-heading",
            "H",
            "Heading",
            TurnIntoSubmenu::Heading,
        ))
        .child(sub_trigger(
            "sel-sub-list",
            "•",
            "List",
            TurnIntoSubmenu::List,
        ))
        .child(div().h(px(1.0)).my(px(2.0)).bg(ui.separator))
        .child(turn_item(
            "sel-to-quote",
            "“",
            "Blockquote",
            in_quote,
            RichCommand::ToggleBlockquote,
        ))
        .child(turn_item(
            "sel-to-code",
            "{}",
            "Code Block",
            false,
            RichCommand::ToggleCodeBlock,
        ));

    let submenu_panel = turn_into_submenu.map(|submenu| {
        let base = div()
            .id("sel-turn-into-submenu")
            .w(px(152.0))
            .p(px(4.0))
            .bg(ui.popover_background)
            .border_1()
            .border_color(ui.popover_border)
            .rounded(px(ui.popover_radius))
            .shadow(ui.popover_shadow.clone())
            .font_family(ui.font_family.clone())
            .flex()
            .flex_col()
            .gap(px(1.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        match submenu {
            TurnIntoSubmenu::Heading => base
                .child(sub_leaf(
                    "sel-to-h1",
                    "H1",
                    "Heading 1",
                    active_heading == Some(1),
                    RichCommand::SetHeading(Some(1)),
                ))
                .child(sub_leaf(
                    "sel-to-h2",
                    "H2",
                    "Heading 2",
                    active_heading == Some(2),
                    RichCommand::SetHeading(Some(2)),
                ))
                .child(sub_leaf(
                    "sel-to-h3",
                    "H3",
                    "Heading 3",
                    active_heading == Some(3),
                    RichCommand::SetHeading(Some(3)),
                ))
                .child(sub_leaf(
                    "sel-to-h4",
                    "H4",
                    "Heading 4",
                    active_heading == Some(4),
                    RichCommand::SetHeading(Some(4)),
                ))
                .child(sub_leaf(
                    "sel-to-h5",
                    "H5",
                    "Heading 5",
                    active_heading == Some(5),
                    RichCommand::SetHeading(Some(5)),
                ))
                .child(sub_leaf(
                    "sel-to-h6",
                    "H6",
                    "Heading 6",
                    active_heading == Some(6),
                    RichCommand::SetHeading(Some(6)),
                )),
            TurnIntoSubmenu::List => base
                .child(sub_leaf(
                    "sel-to-ul",
                    "•",
                    "Bullet List",
                    active_list == Some(ListKind::Bullet),
                    RichCommand::ToggleList(ListKind::Bullet),
                ))
                .child(sub_leaf(
                    "sel-to-ol",
                    "1.",
                    "Ordered List",
                    matches!(active_list, Some(ListKind::Ordered(_))),
                    RichCommand::ToggleList(ListKind::Ordered(NumberStyle::Decimal)),
                ))
                .child(sub_leaf(
                    "sel-to-todo",
                    "☑",
                    "Checklist",
                    active_list == Some(ListKind::Checklist),
                    RichCommand::ToggleList(ListKind::Checklist),
                )),
        }
    });

    let mut menu_row = div().relative().child(dropdown);
    if let Some(sub) = submenu_panel {
        menu_row = menu_row.child(div().absolute().top(px(0.0)).left(px(160.0)).child(sub));
    }
    menu_row.into_any_element()
}
