use super::*;
use richmark::markdown::codec::MarkdownCodec;

pub fn render_format_bar(
    app: &DocsViewerApp,
    theme: &RichTheme,
    cx: &mut Context<DocsViewerApp>,
) -> (Div, Option<SelectionValue<SharedStr>>) {
    let toolbar_state = app.document_view.read(cx).query(ToolbarState);
    let formatting = &toolbar_state.formatting;
    let unit = app.display_unit;

    let bold_active = formatting.is_mark_active(MarkKind::Bold);
    let italic_active = formatting.is_mark_active(MarkKind::Italic);
    let underline_active = formatting.is_mark_active(MarkKind::Underline);
    let strike_active = formatting.is_mark_active(MarkKind::Strikethrough);
    let code_active = formatting.is_mark_active(MarkKind::InlineCode);
    let font_family = formatting.font_family.clone();
    let font_size_pt = formatting.font_size_pt;
    let heading_level = formatting.heading_level;
    let list_kind = formatting.active_list_kind;
    let text_align = formatting.text_align;

    let font_label = match &font_family {
        Some(SelectionValue::Uniform(name)) => {
            let display = match name.as_ref() {
                ".SystemUIFont" | "sans-serif" => "Default (Sans)",
                "serif" => "Serif",
                "monospace" => "Monospace",
                other => other,
            };
            format!("{display} ▾")
        }
        Some(SelectionValue::Mixed) => "Mixed ▾".to_owned(),
        None => "Font ▾".to_owned(),
    };

    let size_label = match font_size_pt {
        Some(SelectionValue::Uniform(pt)) => unit.format_value(pt),
        Some(SelectionValue::Mixed) => "Mixed".to_owned(),
        None => "--".to_owned(),
    };
    let font_step_pt = unit.font_size_step_pt();
    let uniform_heading = heading_level.and_then(SelectionValue::uniform);
    let uniform_align = text_align.and_then(SelectionValue::uniform);

    let mut format_bar = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(5.0))
        .px(px(12.0))
        .py(px(6.0))
        .bg(theme.ui.card_background)
        .border_b_1()
        .border_color(theme.ui.separator)
        .child(
            toolbar_button("fmt-font-picker", font_label, app.font_menu_open, theme)
                .min_w(px(116.0))
                .max_w(px(176.0))
                .overflow_hidden()
                .whitespace_nowrap()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &gpui_kit::MouseDownEvent, _window, cx| {
                        this.font_menu_open = !this.font_menu_open;
                        if this.font_menu_open {
                            this.margin_menu_open = false;
                            this.font_menu_top = f32::from(event.position.y) + 18.0;
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }),
                ),
        )
        .child(divider(theme))
        .child(
            toolbar_button("fmt-size-dec", "A-", false, theme).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    this.dispatch_command(RichCommand::AdjustFontSize(-font_step_pt), cx);
                }),
            ),
        )
        .child(
            div()
                .text_size(px(theme.ui.text_xs))
                .text_color(theme.canvas.muted_text)
                .px(px(4.0))
                .child(size_label),
        )
        .child(
            toolbar_button("fmt-size-inc", "A+", false, theme).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    this.dispatch_command(RichCommand::AdjustFontSize(font_step_pt), cx);
                }),
            ),
        )
        .child(divider(theme))
        .child(
            toolbar_button("fmt-bold", "B", bold_active, theme).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.dispatch_command(RichCommand::ToggleMark(MarkKind::Bold), cx);
                }),
            ),
        )
        .child(
            toolbar_button("fmt-italic", "I", italic_active, theme).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.dispatch_command(RichCommand::ToggleMark(MarkKind::Italic), cx);
                }),
            ),
        )
        .child(
            toolbar_button("fmt-underline", "U", underline_active, theme).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.dispatch_command(RichCommand::ToggleMark(MarkKind::Underline), cx);
                }),
            ),
        )
        .child(
            toolbar_button("fmt-strike", "S", strike_active, theme).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.dispatch_command(RichCommand::ToggleMark(MarkKind::Strikethrough), cx);
                }),
            ),
        )
        .child(
            toolbar_button("fmt-code", "</>", code_active, theme).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.dispatch_command(RichCommand::ToggleMark(MarkKind::InlineCode), cx);
                }),
            ),
        )
        .child(divider(theme))
        .child(
            toolbar_button("fmt-p", "P", uniform_heading == Some(None), theme).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.dispatch_command(RichCommand::SetHeading(None), cx);
                }),
            ),
        )
        .child(
            toolbar_button("fmt-h1", "H1", uniform_heading == Some(Some(1)), theme).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.dispatch_command(RichCommand::SetHeading(Some(1)), cx);
                }),
            ),
        )
        .child(
            toolbar_button("fmt-h2", "H2", uniform_heading == Some(Some(2)), theme).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.dispatch_command(RichCommand::SetHeading(Some(2)), cx);
                }),
            ),
        )
        .child(divider(theme))
        .child(
            toolbar_button(
                "fmt-bullet",
                "Bullet",
                list_kind == Some(ListKind::Bullet),
                theme,
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.dispatch_command(RichCommand::ToggleList(ListKind::Bullet), cx);
                }),
            ),
        )
        .child(
            toolbar_button(
                "fmt-ordered",
                "1.",
                matches!(list_kind, Some(ListKind::Ordered(_))),
                theme,
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.dispatch_command(
                        RichCommand::ToggleList(ListKind::Ordered(NumberStyle::Decimal)),
                        cx,
                    );
                }),
            ),
        )
        .child(
            toolbar_button(
                "fmt-check",
                "Task",
                list_kind == Some(ListKind::Checklist),
                theme,
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.dispatch_command(RichCommand::ToggleList(ListKind::Checklist), cx);
                }),
            ),
        )
        .child(divider(theme))
        .child(
            toolbar_button(
                "fmt-align-l",
                "Left",
                uniform_align == Some(TextAlign::Left),
                theme,
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.dispatch_command(RichCommand::SetTextAlign(TextAlign::Left), cx);
                }),
            ),
        )
        .child(
            toolbar_button(
                "fmt-align-c",
                "Center",
                uniform_align == Some(TextAlign::Center),
                theme,
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.dispatch_command(RichCommand::SetTextAlign(TextAlign::Center), cx);
                }),
            ),
        )
        .child(
            toolbar_button(
                "fmt-align-r",
                "Right",
                uniform_align == Some(TextAlign::Right),
                theme,
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.dispatch_command(RichCommand::SetTextAlign(TextAlign::Right), cx);
                }),
            ),
        )
        .child(divider(theme))
        .child(
            toolbar_button("fmt-clear", "Clear", false, theme).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.dispatch_command(RichCommand::ClearFormatting, cx);
                }),
            ),
        )
        .child(
            toolbar_button("fmt-export-md", "Copy MD", false, theme).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    let exported = this
                        .document_view
                        .read(cx)
                        .query(ExportDocument(&MarkdownCodec));
                    match exported {
                        Ok(markdown) => {
                            cx.write_to_clipboard(ClipboardItem::new_string(
                                markdown.into_string(),
                            ));
                            this.status_message =
                                SharedString::from("Exported Markdown to clipboard");
                        }
                        Err(error) => {
                            this.status_message = format!("Export failed: {error}").into();
                        }
                    }
                    cx.notify();
                }),
            ),
        );

    if let Some(table_context) = toolbar_state.table {
        format_bar = format_bar
            .child(divider(theme))
            .child(
                toolbar_button("tbl-add-row", "+Row", false, theme).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, _window, cx| {
                        this.dispatch_command(RichCommand::InsertTableRow { after: true }, cx);
                    }),
                ),
            )
            .child(
                toolbar_button("tbl-del-row", "-Row", false, theme).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, _window, cx| {
                        this.dispatch_command(RichCommand::DeleteTableRow, cx);
                    }),
                ),
            )
            .child(
                toolbar_button("tbl-add-col", "+Col", false, theme).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, _window, cx| {
                        this.dispatch_command(RichCommand::InsertTableColumn { after: true }, cx);
                    }),
                ),
            )
            .child(
                toolbar_button("tbl-del-col", "-Col", false, theme).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, _window, cx| {
                        this.dispatch_command(RichCommand::DeleteTableColumn, cx);
                    }),
                ),
            )
            .child(
                toolbar_button("tbl-merge", "Merge", table_context.can_merge, theme).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, _window, cx| {
                        this.dispatch_command(RichCommand::MergeTableCells, cx);
                    }),
                ),
            )
            .child(
                toolbar_button("tbl-split", "Split", table_context.can_split, theme).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, _window, cx| {
                        this.dispatch_command(RichCommand::SplitTableCell, cx);
                    }),
                ),
            );
    }

    (format_bar, font_family)
}
