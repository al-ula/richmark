use super::*;

pub fn render_font_menu(
    app: &DocsViewerApp,
    active_font_selection: &Option<SelectionValue<SharedStr>>,
    theme: &RichTheme,
    window: &Window,
    cx: &mut Context<DocsViewerApp>,
) -> Stateful<Div> {
    let menu_bg = theme.ui.popover_background;
    let hover_bg = theme.ui.item_hover_background;
    let selected_bg = theme.ui.item_selected_background;
    let selected_text = theme.ui.item_selected_foreground;
    let title_color = theme.canvas.text;

    let current_uniform = active_font_selection
        .as_ref()
        .and_then(|value| match value {
            SelectionValue::Uniform(name) => Some(name.as_ref()),
            SelectionValue::Mixed => None,
        });

    let mut list = div()
        .id("font-picker-list")
        .flex()
        .flex_col()
        .max_h(px(320.0))
        .overflow_y_scroll()
        .p(px(4.0))
        .gap(px(2.0));

    let generic_entries: [(&str, &str); 3] = [
        ("Default (Sans)", ".SystemUIFont"),
        ("Serif", "serif"),
        ("Monospace", "monospace"),
    ];
    for (index, (label, value)) in generic_entries.into_iter().enumerate() {
        let is_selected = current_uniform.is_some_and(|active| {
            active.eq_ignore_ascii_case(value)
                || (value == ".SystemUIFont" && active.eq_ignore_ascii_case("sans-serif"))
        });
        let font_value = value.to_owned();
        let preview_family = resolve_font_family(value, window);
        list = list.child(
            div()
                .id(("font-generic", index))
                .flex_shrink_0()
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(theme.ui.control_radius))
                .bg(if is_selected { selected_bg } else { menu_bg })
                .hover(move |style| style.bg(if is_selected { selected_bg } else { hover_bg }))
                .text_color(if is_selected {
                    selected_text
                } else {
                    title_color
                })
                .text_size(px(theme.ui.text_sm))
                .font_family(preview_family)
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, window, cx| {
                        let focus_handle = this.document_view.read(cx).focus_handle.clone();
                        this.dispatch_command(
                            RichCommand::SetInlineStyle(
                                InlineStyle::default().with_font_family(font_value.clone()),
                            ),
                            cx,
                        );
                        this.font_menu_open = false;
                        window.focus(&focus_handle, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(label),
        );
    }

    list = list.child(
        div()
            .flex_shrink_0()
            .h(px(1.0))
            .w_full()
            .bg(theme.ui.separator)
            .my(px(3.0)),
    );

    for (index, font_name) in app.available_fonts.iter().enumerate() {
        let is_selected =
            current_uniform.is_some_and(|active| active.eq_ignore_ascii_case(font_name.as_ref()));
        let font_value = font_name.to_string();
        let preview_family = font_name.clone();
        let display_label = font_name.clone();
        list = list.child(
            div()
                .id(("font-installed", index))
                .flex_shrink_0()
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(theme.ui.control_radius))
                .bg(if is_selected { selected_bg } else { menu_bg })
                .hover(move |style| style.bg(if is_selected { selected_bg } else { hover_bg }))
                .text_color(if is_selected {
                    selected_text
                } else {
                    title_color
                })
                .text_size(px(theme.ui.text_sm))
                .font_family(preview_family)
                .overflow_hidden()
                .whitespace_nowrap()
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, window, cx| {
                        let focus_handle = this.document_view.read(cx).focus_handle.clone();
                        this.dispatch_command(
                            RichCommand::SetInlineStyle(
                                InlineStyle::default().with_font_family(font_value.clone()),
                            ),
                            cx,
                        );
                        this.font_menu_open = false;
                        window.focus(&focus_handle, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(display_label),
        );
    }

    let viewport_height = f32::from(window.viewport_size().height);
    let max_top = (viewport_height - 120.0).max(12.0);
    let menu_top = app.font_menu_top.clamp(12.0, max_top);

    div()
        .id("font-picker-backdrop")
        .occlude()
        .absolute()
        .top(px(0.0))
        .left(px(0.0))
        .size_full()
        .on_scroll(|_event, _window, cx| {
            cx.stop_propagation();
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _event, _window, cx| {
                this.font_menu_open = false;
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .child(
            div()
                .occlude()
                .absolute()
                .top(px(menu_top))
                .left(px(12.0))
                .w(px(240.0))
                .rounded(px(theme.ui.popover_radius))
                .bg(menu_bg)
                .border_1()
                .border_color(theme.ui.popover_border)
                .shadow(theme.ui.popover_shadow.clone())
                .on_scroll(|_event, _window, cx| {
                    cx.stop_propagation();
                })
                .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                    cx.stop_propagation();
                })
                .child(list),
        )
}
