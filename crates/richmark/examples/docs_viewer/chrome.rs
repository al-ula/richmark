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
        HorizontalLayout::Fill | HorizontalLayout::Paged(_) => None,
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
                    let paper_spec = this.last_paper_spec;
                    this.document_view.update(cx, |view, cx| {
                        if let Some(currently_revealed) = view.source_syntax_revealed() {
                            let next_revealed = !currently_revealed;
                            view.reveal_source(next_revealed, cx);
                            let mut metrics = view.chrome_metrics();
                            metrics.decoration_gutter_pt = if next_revealed { 40.0 } else { 0.0 };
                            let style_override = if next_revealed {
                                view.dispatch_programmatic_command(
                                    RichCommand::SetMargins(gpui_rich::model::style::Edges::new(
                                        16.0, 20.0, 20.0, 48.0,
                                    )),
                                    cx,
                                );
                                ConfigChange::Set(
                                    StyleSheet::empty().with_style(
                                        gpui_rich::model::style::NamedStyle {
                                            id: gpui_rich::model::style::StyleId::NORMAL,
                                            name: "Source".into(),
                                            text: InlineStyle::default()
                                                .with_font_family("monospace")
                                                .with_font_size(10.0),
                                            space_before_pt: 0.0,
                                            space_after_pt: 0.0,
                                            line_height:
                                                gpui_rich::model::style::LineHeight::Multiplier(
                                                    1.5,
                                                ),
                                            align: None,
                                        },
                                    ),
                                )
                            } else {
                                view.dispatch_programmatic_command(
                                    RichCommand::SetMargins(paper_spec.margins_pt),
                                    cx,
                                );
                                ConfigChange::Clear
                            };
                            view.configure(
                                ViewConfigPatch::new()
                                    .with_style_override(style_override)
                                    .with_chrome_metrics(ConfigChange::Set(metrics)),
                                cx,
                            );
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

mod format_bar;
pub use format_bar::render_format_bar;

mod font_menu;
pub use font_menu::render_font_menu;

mod margin_menu;
pub use margin_menu::render_margin_menu;
