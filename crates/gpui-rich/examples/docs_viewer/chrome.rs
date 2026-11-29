use super::DocsViewerApp;
use super::documents::DocumentPreset;
use super::units::DisplayUnit;
use gpui_kit::{
    ClipboardItem, Context, Div, FontWeight as GpuiFontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, SharedString, Stateful, StatefulInteractiveElement, Styled, Window,
    div, px,
};
use gpui_rich::gpui::overlay::{
    OverlayAnchor, OverlayDismissPolicy, OverlayId, OverlayPlacement, OverlaySpec, OverlayZLayer,
};
use gpui_rich::gpui::shaper::resolve_font_family;
use gpui_rich::gpui::view::{ToolbarState, ViewState};
use gpui_rich::model::block::{ListKind, NumberStyle};
use gpui_rich::model::command::MarkKind;
use gpui_rich::model::query::{ExportDocument, SelectionState};
use gpui_rich::model::selection::SelectionValue;
use gpui_rich::model::style::{Edges, PaperSpec, RgbaColor, SharedStr, TextAlign};
use gpui_rich::prelude::*;

const SELECTION_BUBBLE_OVERLAY_ID: &str = "docs_viewer.selection_bubble";

pub fn sync_selection_bubble_overlay(
    view: &mut RichDocumentView,
    cx: &mut Context<RichDocumentView>,
) {
    let overlay_id = OverlayId::new(SELECTION_BUBBLE_OVERLAY_ID);
    let show = view.policy().editing.enabled
        && matches!(
            &view.query(SelectionState).selection,
            Some(DocumentSelection::Text { anchor, focus, .. }) if anchor != focus
        );
    if !show {
        view.remove_overlay(&overlay_id, cx);
        return;
    }

    let spec = OverlaySpec::new(
        overlay_id,
        OverlayAnchor::Selection,
        |context, _window, _cx| {
            let theme = context.theme;
            let hover_bg = theme.ui.control_hover_background;
            let build_button = |id: &'static str, label: &'static str, command: RichCommand| {
                let view = context.view.clone();
                div()
                    .id(id)
                    .px(px(7.0))
                    .py(px(3.0))
                    .rounded(px(theme.ui.control_radius))
                    .text_size(px(theme.ui.text_sm))
                    .font_weight(GpuiFontWeight::SEMIBOLD)
                    .text_color(theme.canvas.text)
                    .cursor_pointer()
                    .hover(move |style| style.bg(hover_bg))
                    .on_mouse_down(MouseButton::Left, move |_, _window, cx| {
                        cx.stop_propagation();
                        let command = command.clone();
                        view.update(cx, |this, cx| {
                            this.dispatch_command(command, cx);
                        });
                    })
                    .child(label)
            };

            div()
                .px(px(5.0))
                .py(px(4.0))
                .font_family(theme.ui.font_family.clone())
                .rounded(px(theme.ui.popover_radius))
                .bg(theme.ui.popover_background)
                .border_1()
                .border_color(theme.ui.popover_border)
                .shadow(theme.ui.popover_shadow.clone())
                .flex()
                .items_center()
                .gap(px(2.0))
                .child(build_button(
                    "bubble-bold",
                    "B",
                    RichCommand::ToggleMark(MarkKind::Bold),
                ))
                .child(build_button(
                    "bubble-italic",
                    "I",
                    RichCommand::ToggleMark(MarkKind::Italic),
                ))
                .child(build_button(
                    "bubble-underline",
                    "U",
                    RichCommand::ToggleMark(MarkKind::Underline),
                ))
                .child(build_button(
                    "bubble-code",
                    "</>",
                    RichCommand::ToggleMark(MarkKind::InlineCode),
                ))
                .child(build_button(
                    "bubble-highlight",
                    "Highlight",
                    RichCommand::SetInlineStyle(
                        InlineStyle::default().with_background(RgbaColor::rgb(254, 240, 138)),
                    ),
                ))
                .into_any_element()
        },
    )
    .with_placement(OverlayPlacement::above_center())
    .with_z_layer(OverlayZLayer::Interactive)
    .with_dismiss_policy(OverlayDismissPolicy::selection_toolbar());

    view.set_overlay(spec, cx);
}

fn toolbar_button(
    id: &'static str,
    label: impl Into<SharedString>,
    active: bool,
    theme: &RichTheme,
) -> Stateful<Div> {
    let background = if active {
        theme.ui.control_active_background
    } else {
        theme.ui.control_background
    };
    let hover_background = if active {
        theme.ui.control_active_background
    } else {
        theme.ui.control_hover_background
    };
    let border = if active {
        theme.ui.control_active_border
    } else {
        theme.ui.control_border
    };
    let foreground = if active {
        theme.ui.control_active_foreground
    } else {
        theme.canvas.text
    };

    div()
        .id(id)
        .px(px(9.0))
        .py(px(4.0))
        .rounded(px(theme.ui.control_radius))
        .bg(background)
        .border_1()
        .border_color(border)
        .hover(move |style| style.bg(hover_background))
        .text_color(foreground)
        .text_size(px(theme.ui.text_sm))
        .font_weight(if active {
            GpuiFontWeight::MEDIUM
        } else {
            GpuiFontWeight::NORMAL
        })
        .cursor_pointer()
        .child(label.into())
}

fn segmented_group(theme: &RichTheme) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .p(px(2.0))
        .rounded(px(theme.ui.control_radius + 2.0))
        .bg(theme.ui.card_background)
        .border_1()
        .border_color(theme.ui.card_border)
}

fn segment_button(
    id: &'static str,
    label: impl Into<SharedString>,
    active: bool,
    theme: &RichTheme,
) -> Stateful<Div> {
    let active_bg = theme.ui.control_active_background;
    let hover_bg = theme.ui.control_hover_background;
    let foreground = if active {
        theme.ui.control_active_foreground
    } else {
        theme.ui.control_foreground
    };

    let mut button = div()
        .id(id)
        .px(px(8.0))
        .py(px(3.0))
        .rounded(px(theme.ui.control_radius))
        .text_size(px(theme.ui.text_sm))
        .text_color(foreground)
        .font_weight(if active {
            GpuiFontWeight::MEDIUM
        } else {
            GpuiFontWeight::NORMAL
        })
        .cursor_pointer()
        .child(label.into());

    if active {
        button = button.bg(active_bg);
    } else {
        button = button.hover(move |style| style.bg(hover_bg));
    }

    button
}

fn divider(theme: &RichTheme) -> Div {
    div()
        .w(px(1.0))
        .h(px(16.0))
        .bg(theme.ui.separator)
        .mx(px(2.0))
}

pub fn render_header_bar(
    app: &DocsViewerApp,
    theme: &RichTheme,
    cx: &mut Context<DocsViewerApp>,
) -> Div {
    let view_state = app.document_view.read(cx).query(ViewState);
    let zoom = view_state.zoom;
    let horizontal_layout = view_state.horizontal_layout;
    let active_margins = view_state.margins_pt;
    let debug_active = view_state.debug_overlay;
    let policy = view_state.policy;
    let reveal_source = app.document_view.read(cx).source_syntax_revealed();
    let is_fill = matches!(horizontal_layout, HorizontalLayout::Fill);
    let active_paper = match horizontal_layout {
        HorizontalLayout::Paper(spec) => Some(spec),
        HorizontalLayout::Fill => None,
    };

    let margins_button_label = format!(
        "Margins: {} ▾",
        DocsViewerApp::margin_preset_label(active_margins)
    );
    let zoom_label = format!("{}%", (zoom * 100.0).round() as i32);

    let mut preset_switcher = segmented_group(theme);
    for preset in DocumentPreset::ALL {
        let is_active = app.active_preset == preset;
        preset_switcher = preset_switcher.child(
            segment_button(preset.id(), preset.label(), is_active, theme).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    this.switch_preset(preset, cx);
                }),
            ),
        );
    }

    let mut header = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .px(px(12.0))
        .py(px(7.0))
        .bg(theme.canvas.surface_background)
        .border_b_1()
        .border_color(theme.ui.separator)
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(GpuiFontWeight::SEMIBOLD)
                .text_color(theme.canvas.text)
                .mr(px(4.0))
                .child("gpui-rich"),
        )
        .child(preset_switcher);

    if let Some(revealed) = reveal_source {
        header = header.child(
            toolbar_button(
                "toggle-source-syntax",
                if revealed {
                    "Hide Syntax"
                } else {
                    "Show Syntax"
                },
                revealed,
                theme,
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.document_view.update(cx, |view, cx| {
                        if let Some(currently_revealed) = view.source_syntax_revealed() {
                            view.reveal_source(!currently_revealed, cx);
                        }
                    });
                    cx.notify();
                }),
            ),
        );
    }

    let layout_switcher = segmented_group(theme)
        .child(
            segment_button("mode-paper", "Paper", !is_fill, theme).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    let spec = this.last_paper_spec;
                    this.dispatch_command(
                        RichCommand::SetHorizontalLayout(HorizontalLayout::Paper(spec)),
                        cx,
                    );
                }),
            ),
        )
        .child(
            segment_button("mode-fill", "Fill", is_fill, theme).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.dispatch_command(
                        RichCommand::SetHorizontalLayout(HorizontalLayout::Fill),
                        cx,
                    );
                }),
            ),
        );

    header = header.child(divider(theme)).child(layout_switcher);

    if let Some(paper_spec) = active_paper {
        let current_paper_margins = paper_spec.margins_pt;
        let width_presets = [
            ("paper-narrow", "Narrow", PaperSpec::NARROW),
            ("paper-letter", "Letter", PaperSpec::LETTER),
            ("paper-wide", "Wide", PaperSpec::WIDE),
        ];
        let mut width_group = segmented_group(theme);
        for (id, label, preset) in width_presets {
            let active = (paper_spec.width_pt - preset.width_pt).abs() < 0.5;
            width_group =
                width_group.child(segment_button(id, label, active, theme).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, _window, cx| {
                        let next_spec = preset
                            .with_margins(current_paper_margins)
                            .with_desk_margin(paper_spec.desk_margin_pt)
                            .with_min_height(paper_spec.min_height);
                        this.last_paper_spec = next_spec;
                        this.dispatch_command(
                            RichCommand::SetHorizontalLayout(HorizontalLayout::Paper(next_spec)),
                            cx,
                        );
                    }),
                ));
        }
        header = header.child(width_group);
    }

    header = header
        .child(
            toolbar_button(
                "margins-picker",
                margins_button_label,
                app.margin_menu_open,
                theme,
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui_kit::MouseDownEvent, _window, cx| {
                    this.margin_menu_open = !this.margin_menu_open;
                    if this.margin_menu_open {
                        this.font_menu_open = false;
                        this.margin_menu_anchor = (
                            f32::from(event.position.x),
                            f32::from(event.position.y) + 18.0,
                        );
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            ),
        )
        .child(divider(theme))
        .child(
            segmented_group(theme)
                .child(segment_button("zoom-out", "-", false, theme).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, _window, cx| {
                        this.dispatch_command(RichCommand::AdjustZoom(-0.1), cx);
                    }),
                ))
                .child(
                    segment_button("zoom-reset", zoom_label, false, theme).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event, _window, cx| {
                            this.dispatch_command(RichCommand::ResetZoom, cx);
                        }),
                    ),
                )
                .child(segment_button("zoom-in", "+", false, theme).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, _window, cx| {
                        this.dispatch_command(RichCommand::AdjustZoom(0.1), cx);
                    }),
                )),
        )
        .child(divider(theme))
        .child(
            segmented_group(theme)
                .child(
                    segment_button(
                        "policy-viewer",
                        "Viewer",
                        policy == InteractionPolicy::viewer(),
                        theme,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event, _window, cx| {
                            this.set_policy(InteractionPolicy::viewer(), "Viewer", cx);
                        }),
                    ),
                )
                .child(
                    segment_button(
                        "policy-editable",
                        "Editable",
                        policy == DocsViewerApp::editable_policy(),
                        theme,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event, _window, cx| {
                            this.set_policy(DocsViewerApp::editable_policy(), "Editable", cx);
                        }),
                    ),
                )
                .child(
                    segment_button(
                        "policy-preview",
                        "Preview",
                        policy == InteractionPolicy::static_preview(),
                        theme,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event, _window, cx| {
                            this.set_policy(
                                InteractionPolicy::static_preview(),
                                "Static Preview",
                                cx,
                            );
                        }),
                    ),
                ),
        )
        .child(div().flex_1())
        .child(
            div()
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(theme.ui.pill_radius))
                .bg(theme.ui.card_background)
                .border_1()
                .border_color(theme.ui.card_border)
                .text_size(px(theme.ui.text_xs))
                .text_color(theme.canvas.muted_text)
                .child(app.status_message.clone()),
        )
        .child(
            toolbar_button(
                "toggle-theme",
                if app.dark_mode { "Dark" } else { "Light" },
                app.dark_mode,
                theme,
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.toggle_theme(cx);
                }),
            ),
        )
        .child(
            toolbar_button("toggle-debug", "Debug", debug_active, theme).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.dispatch_command(RichCommand::ToggleDebugOverlay, cx);
                }),
            ),
        );

    header
}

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
