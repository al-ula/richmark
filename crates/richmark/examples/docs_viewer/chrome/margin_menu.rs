use super::*;

pub fn render_margin_menu(
    app: &DocsViewerApp,
    active_margins: Edges,
    theme: &RichTheme,
    window: &Window,
    cx: &mut Context<DocsViewerApp>,
) -> Stateful<Div> {
    let unit = app.display_unit;
    let menu_bg = theme.ui.popover_background;
    let hover_bg = theme.ui.item_hover_background;
    let selected_bg = theme.ui.item_selected_background;
    let selected_text = theme.ui.item_selected_foreground;
    let title_color = theme.canvas.text;
    let muted_color = theme.canvas.muted_text;
    let step_button_bg = theme.ui.control_background;
    let step_button_hover = theme.ui.control_hover_background;

    let mut unit_pills = div().flex().flex_row().items_center().gap(px(3.0));
    for (index, candidate) in DisplayUnit::ALL.into_iter().enumerate() {
        let is_active = candidate == unit;
        unit_pills = unit_pills.child(
            div()
                .id(("margin-unit-option", index))
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(theme.ui.control_radius))
                .bg(if is_active {
                    selected_bg
                } else {
                    step_button_bg
                })
                .border_1()
                .border_color(if is_active {
                    theme.ui.control_active_border
                } else {
                    theme.ui.control_border
                })
                .hover(move |style| {
                    style.bg(if is_active {
                        selected_bg
                    } else {
                        step_button_hover
                    })
                })
                .text_color(if is_active {
                    selected_text
                } else {
                    title_color
                })
                .text_size(px(theme.ui.text_xs))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, _window, cx| {
                        this.display_unit = candidate;
                        this.status_message = format!("Unit: {}", candidate.suffix()).into();
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(candidate.suffix()),
        );
    }

    let unit_row = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .px(px(6.0))
        .pb(px(4.0))
        .child(
            div()
                .text_size(px(theme.ui.text_xs))
                .font_weight(GpuiFontWeight::SEMIBOLD)
                .text_color(muted_color)
                .child("Display Unit"),
        )
        .child(unit_pills);

    let mut panel_content = div()
        .flex()
        .flex_col()
        .p(px(8.0))
        .gap(px(4.0))
        .child(unit_row)
        .child(div().h(px(1.0)).w_full().bg(theme.ui.separator).my(px(2.0)))
        .child(
            div()
                .text_size(px(theme.ui.text_xs))
                .font_weight(GpuiFontWeight::SEMIBOLD)
                .text_color(muted_color)
                .px(px(6.0))
                .pb(px(2.0))
                .child("Margin Presets"),
        );

    let presets: [(&str, String, Edges); 4] = [
        (
            "Narrow",
            unit.format_value(Edges::MARGINS_NARROW.left),
            Edges::MARGINS_NARROW,
        ),
        (
            "Moderate",
            unit.format_value(Edges::MARGINS_MODERATE.left),
            Edges::MARGINS_MODERATE,
        ),
        (
            "Normal",
            unit.format_value(Edges::MARGINS_NORMAL.left),
            Edges::MARGINS_NORMAL,
        ),
        (
            "Wide",
            format!(
                "{} / {}",
                unit.format_value(Edges::MARGINS_WIDE.left),
                unit.format_value(Edges::MARGINS_WIDE.top),
            ),
            Edges::MARGINS_WIDE,
        ),
    ];

    for (index, (name, detail, preset_edges)) in presets.into_iter().enumerate() {
        let is_selected = DocsViewerApp::edges_approx_eq(active_margins, preset_edges);
        panel_content = panel_content.child(
            div()
                .id(("margin-preset", index))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px(px(8.0))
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
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, _window, cx| {
                        this.apply_margins(preset_edges, cx);
                        this.margin_menu_open = false;
                        cx.stop_propagation();
                    }),
                )
                .child(name)
                .child(
                    div()
                        .text_size(px(theme.ui.text_xs))
                        .text_color(if is_selected {
                            selected_text
                        } else {
                            muted_color
                        })
                        .child(detail),
                ),
        );
    }

    let step_pt = unit.margin_step_pt();
    panel_content = panel_content
        .child(div().h(px(1.0)).w_full().bg(theme.ui.separator).my(px(4.0)))
        .child(
            div()
                .text_size(px(theme.ui.text_xs))
                .font_weight(GpuiFontWeight::SEMIBOLD)
                .text_color(muted_color)
                .px(px(6.0))
                .pb(px(2.0))
                .child(format!("Custom Edges ({} step)", unit.margin_step_label())),
        );

    let edge_rows: [(&str, f32, Edges, Edges); 4] = [
        (
            "Top",
            active_margins.top,
            Edges::new(
                active_margins.top - step_pt,
                active_margins.right,
                active_margins.bottom,
                active_margins.left,
            ),
            Edges::new(
                active_margins.top + step_pt,
                active_margins.right,
                active_margins.bottom,
                active_margins.left,
            ),
        ),
        (
            "Bottom",
            active_margins.bottom,
            Edges::new(
                active_margins.top,
                active_margins.right,
                active_margins.bottom - step_pt,
                active_margins.left,
            ),
            Edges::new(
                active_margins.top,
                active_margins.right,
                active_margins.bottom + step_pt,
                active_margins.left,
            ),
        ),
        (
            "Left",
            active_margins.left,
            Edges::new(
                active_margins.top,
                active_margins.right,
                active_margins.bottom,
                active_margins.left - step_pt,
            ),
            Edges::new(
                active_margins.top,
                active_margins.right,
                active_margins.bottom,
                active_margins.left + step_pt,
            ),
        ),
        (
            "Right",
            active_margins.right,
            Edges::new(
                active_margins.top,
                active_margins.right - step_pt,
                active_margins.bottom,
                active_margins.left,
            ),
            Edges::new(
                active_margins.top,
                active_margins.right + step_pt,
                active_margins.bottom,
                active_margins.left,
            ),
        ),
    ];

    for (index, (label, current_pt, decreased, increased)) in edge_rows.into_iter().enumerate() {
        panel_content = panel_content.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px(px(6.0))
                .py(px(3.0))
                .child(
                    div()
                        .text_size(px(theme.ui.text_sm))
                        .text_color(title_color)
                        .child(label),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id(("margin-edge-dec", index))
                                .px(px(8.0))
                                .py(px(2.0))
                                .rounded(px(theme.ui.control_radius))
                                .bg(step_button_bg)
                                .border_1()
                                .border_color(theme.ui.control_border)
                                .hover(move |style| style.bg(step_button_hover))
                                .text_color(title_color)
                                .text_size(px(theme.ui.text_sm))
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _event, _window, cx| {
                                        this.apply_margins(decreased, cx);
                                        cx.stop_propagation();
                                    }),
                                )
                                .child("-"),
                        )
                        .child(
                            div()
                                .w(px(54.0))
                                .text_size(px(theme.ui.text_xs))
                                .text_color(muted_color)
                                .child(unit.format_value(current_pt)),
                        )
                        .child(
                            div()
                                .id(("margin-edge-inc", index))
                                .px(px(8.0))
                                .py(px(2.0))
                                .rounded(px(theme.ui.control_radius))
                                .bg(step_button_bg)
                                .border_1()
                                .border_color(theme.ui.control_border)
                                .hover(move |style| style.bg(step_button_hover))
                                .text_color(title_color)
                                .text_size(px(theme.ui.text_sm))
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _event, _window, cx| {
                                        this.apply_margins(increased, cx);
                                        cx.stop_propagation();
                                    }),
                                )
                                .child("+"),
                        ),
                ),
        );
    }

    let viewport = window.viewport_size();
    let viewport_width = f32::from(viewport.width);
    let viewport_height = f32::from(viewport.height);
    let menu_width = 268.0;
    let max_left = (viewport_width - menu_width - 12.0).max(12.0);
    let max_top = (viewport_height - 160.0).max(12.0);
    let menu_left = (app.margin_menu_anchor.0 - menu_width * 0.5).clamp(12.0, max_left);
    let menu_top = app.margin_menu_anchor.1.clamp(12.0, max_top);

    div()
        .id("margin-picker-backdrop")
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
                this.margin_menu_open = false;
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .child(
            div()
                .occlude()
                .absolute()
                .top(px(menu_top))
                .left(px(menu_left))
                .w(px(menu_width))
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
                .child(panel_content),
        )
}
