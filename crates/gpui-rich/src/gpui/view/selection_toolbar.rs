//! Floating selection formatting bubble toolbar anchored above non-collapsed text selections.

mod turn_into;

use self::turn_into::build_turn_into_dropdown;
use super::*;
use crate::gpui::icons::{IconPainter, icon_canvas, paint_clear_format_icon, paint_link_icon};
use crate::gpui::overlay::{
    OverlayAnchor, OverlayDismissPolicy, OverlayId, OverlayOffscreenBehavior, OverlayPlacement,
    OverlayRenderContext, OverlaySpec, OverlayZLayer, SELECTION_TOOLBAR_OVERLAY_ID,
};
use crate::model::block::{ListKind, NumberStyle};
use crate::model::command::MarkKind;
use crate::model::query::{FormattingSnapshot, FormattingState};
use crate::model::selection::SelectionValue;
use gpui_kit::{FontWeight, StatefulInteractiveElement as _};
use std::rc::Rc;

/// Host callback invoked when the selection toolbar's Link button is clicked.
pub type SelectionLinkHandler = Rc<dyn Fn(&mut RichDocumentView, &mut Context<RichDocumentView>)>;

type ToolbarClickHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Configuration for the built-in selection formatting bubble toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionToolbarConfig {
    pub enabled: bool,
}

impl Default for SelectionToolbarConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TurnIntoSubmenu {
    Heading,
    List,
}

#[derive(Default)]
pub(crate) struct SelectionToolbarState {
    pub(crate) config: SelectionToolbarConfig,
    pub(crate) turn_into_open: bool,
    pub(crate) turn_into_submenu: Option<TurnIntoSubmenu>,
    pub(crate) on_link_click: Option<SelectionLinkHandler>,
}

impl RichDocumentView {
    /// Configures whether the built-in selection formatting toolbar is enabled.
    pub fn set_selection_toolbar_config(
        &mut self,
        config: SelectionToolbarConfig,
        cx: &mut Context<Self>,
    ) {
        self.selection_toolbar.config = config;
        self.sync_selection_toolbar(cx);
    }

    /// Registers a host callback invoked when the selection toolbar's Link button is clicked.
    pub fn set_selection_toolbar_link_handler(&mut self, handler: Option<SelectionLinkHandler>) {
        self.selection_toolbar.on_link_click = handler;
    }

    /// Dismisses the floating selection toolbar if currently visible.
    pub(crate) fn dismiss_selection_toolbar(&mut self, cx: &mut Context<Self>) {
        self.selection_toolbar.turn_into_open = false;
        self.selection_toolbar.turn_into_submenu = None;
        if self
            .overlays
            .remove(&OverlayId::from(SELECTION_TOOLBAR_OVERLAY_ID))
        {
            cx.notify();
        }
    }

    /// Synchronizes the floating selection bubble toolbar with the current selection and drag state.
    pub(crate) fn sync_selection_toolbar(&mut self, cx: &mut Context<Self>) {
        if !self.policy.editing.enabled
            || !self.selection_toolbar.config.enabled
            || self.dragging
            || self.ime_preedit.is_some()
            || self.completion.active_session.is_some()
            || self.canvas_drag.is_some()
            || self.image_resize_drag.is_some()
            || self.table_column_drag.is_some()
            || self.active_chip_popover.is_some()
        {
            self.dismiss_selection_toolbar(cx);
            return;
        }

        let Some(DocumentSelection::Text { anchor, focus, .. }) = self.selection.as_ref() else {
            self.dismiss_selection_toolbar(cx);
            return;
        };
        if anchor == focus {
            self.dismiss_selection_toolbar(cx);
            return;
        }
        let in_code_block = focus
            .leaf_block_id()
            .and_then(|id| self.document.find_block(id))
            .is_some_and(|block| block.kind.code_block_data().is_some());
        if in_code_block {
            self.dismiss_selection_toolbar(cx);
            return;
        }

        let formatting = self.query(FormattingState);
        let turn_into_open = self.selection_toolbar.turn_into_open;
        let turn_into_submenu = self.selection_toolbar.turn_into_submenu;
        let has_link_handler = self.selection_toolbar.on_link_click.is_some();

        let spec = OverlaySpec::new(
            SELECTION_TOOLBAR_OVERLAY_ID,
            OverlayAnchor::Selection,
            move |overlay: &OverlayRenderContext<'_>, _window: &mut Window, _cx: &mut App| {
                build_selection_toolbar(
                    &formatting,
                    turn_into_open,
                    turn_into_submenu,
                    has_link_handler,
                    overlay.view.clone(),
                    overlay.theme,
                )
            },
        )
        .with_placement(
            OverlayPlacement::above_center()
                .with_gap_px(6.0)
                .with_offscreen(OverlayOffscreenBehavior::Dismiss),
        )
        .with_z_layer(OverlayZLayer::Interactive)
        .with_dismiss_policy(OverlayDismissPolicy {
            on_outside_click: false,
            on_blur: true,
            on_scroll: true,
            on_selection_change: false,
            on_document_edit: false,
            hover_bridge: false,
        });
        self.set_overlay(spec, cx);
    }
}

fn active_block_badge(formatting: &FormattingSnapshot) -> &'static str {
    if let Some(SelectionValue::Uniform(Some(level))) = formatting.heading_level {
        return match level {
            1 => "H1",
            2 => "H2",
            3 => "H3",
            4 => "H4",
            5 => "H5",
            _ => "H6",
        };
    }
    if let Some(list_kind) = formatting.active_list_kind {
        return match list_kind {
            ListKind::Bullet => "•",
            ListKind::Ordered(_) => "1.",
            ListKind::Checklist => "☑",
        };
    }
    if formatting.in_blockquote == Some(SelectionValue::Uniform(true)) {
        return "“";
    }
    "P"
}

fn build_selection_toolbar(
    formatting: &FormattingSnapshot,
    turn_into_open: bool,
    turn_into_submenu: Option<TurnIntoSubmenu>,
    has_link_handler: bool,
    view: Entity<RichDocumentView>,
    theme: &RichTheme,
) -> AnyElement {
    let ui = &theme.ui;
    let separator_color = ui.separator;
    let make_sep = move || {
        div()
            .w(px(1.0))
            .h(px(14.0))
            .mx(px(2.0))
            .bg(separator_color)
            .flex_shrink_0()
    };

    let mark_btn = |id: &'static str,
                    label: &'static str,
                    active: bool,
                    bold: bool,
                    italic: bool,
                    strike: bool,
                    mono: bool,
                    mark: MarkKind| {
        let (bg, fg) = if active {
            (ui.control_active_background, ui.control_active_foreground)
        } else {
            (gpui_kit::transparent_black(), ui.control_foreground)
        };
        let hover_bg = ui.control_hover_background;
        let item_view = view.clone();
        let mut button = div()
            .id(id)
            .w(px(26.0))
            .h(px(24.0))
            .rounded(px((ui.control_radius - 1.0).max(3.0)))
            .bg(bg)
            .text_color(fg)
            .text_size(px(ui.text_sm))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_event, _window, cx| {
                item_view.update(cx, |this, cx| {
                    this.dispatch_command(RichCommand::ToggleMark(mark), cx);
                    this.sync_selection_toolbar(cx);
                });
            });
        if bold {
            button = button.font_weight(FontWeight::BOLD);
        }
        if italic {
            button = button.italic();
        }
        if strike {
            button = button.line_through();
        }
        if mono {
            button = button
                .font_family(ui.mono_font_family.clone())
                .text_size(px(ui.text_xs));
        }
        button.child(label).into_any_element()
    };

    let icon_btn =
        |id: &'static str, painter: IconPainter, active: bool, on_click: ToolbarClickHandler| {
            let (bg, fg) = if active {
                (ui.control_active_background, ui.control_active_foreground)
            } else {
                (gpui_kit::transparent_black(), ui.control_foreground)
            };
            let hover_bg = ui.control_hover_background;
            div()
                .id(id)
                .w(px(26.0))
                .h(px(24.0))
                .rounded(px((ui.control_radius - 1.0).max(3.0)))
                .bg(bg)
                .text_color(fg)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |style| style.bg(hover_bg))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_event, window, cx| on_click(window, cx))
                .child(icon_canvas(14.0, painter))
                .into_any_element()
        };

    let toggle_turn_view = view.clone();
    let badge = active_block_badge(formatting);
    let turn_into_hover_bg = ui.control_hover_background;
    let turn_into_bg = if turn_into_open {
        ui.control_active_background
    } else {
        gpui_kit::transparent_black()
    };
    let turn_into_fg = if turn_into_open {
        ui.control_active_foreground
    } else {
        ui.control_foreground
    };

    let turn_into_button = div()
        .id("sel-turn-into")
        .h(px(24.0))
        .px(px(7.0))
        .rounded(px((ui.control_radius - 1.0).max(3.0)))
        .bg(turn_into_bg)
        .text_color(turn_into_fg)
        .text_size(px(ui.text_xs))
        .font_weight(FontWeight::SEMIBOLD)
        .flex()
        .items_center()
        .gap(px(3.0))
        .cursor_pointer()
        .hover(move |style| style.bg(turn_into_hover_bg))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_event, _window, cx| {
            toggle_turn_view.update(cx, |this, cx| {
                this.selection_toolbar.turn_into_open = !this.selection_toolbar.turn_into_open;
                if !this.selection_toolbar.turn_into_open {
                    this.selection_toolbar.turn_into_submenu = None;
                }
                this.sync_selection_toolbar(cx);
            });
        })
        .child(badge)
        .child("▾");

    let mut row = div()
        .id("rich-selection-toolbar")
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
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(turn_into_button)
        .child(make_sep())
        .child(mark_btn(
            "sel-bold",
            "B",
            formatting.is_mark_active(MarkKind::Bold),
            true,
            false,
            false,
            false,
            MarkKind::Bold,
        ))
        .child(mark_btn(
            "sel-italic",
            "I",
            formatting.is_mark_active(MarkKind::Italic),
            false,
            true,
            false,
            false,
            MarkKind::Italic,
        ))
        .child(mark_btn(
            "sel-strike",
            "S",
            formatting.is_mark_active(MarkKind::Strikethrough),
            false,
            false,
            true,
            false,
            MarkKind::Strikethrough,
        ))
        .child(mark_btn(
            "sel-code",
            "<>",
            formatting.is_mark_active(MarkKind::InlineCode),
            false,
            false,
            false,
            true,
            MarkKind::InlineCode,
        ))
        .child(make_sep());

    if has_link_handler {
        let link_view = view.clone();
        row = row.child(icon_btn(
            "sel-link",
            paint_link_icon,
            formatting.active_link.is_some(),
            Rc::new(move |_window, cx| {
                link_view.update(cx, |this, cx| {
                    this.dismiss_selection_toolbar(cx);
                    if let Some(handler) = this.selection_toolbar.on_link_click.clone() {
                        handler(this, cx);
                    }
                });
            }),
        ));
    }

    let clear_view = view.clone();
    row = row.child(icon_btn(
        "sel-clear-fmt",
        paint_clear_format_icon,
        false,
        Rc::new(move |_window, cx| {
            clear_view.update(cx, |this, cx| {
                this.dispatch_command(RichCommand::ClearFormatting, cx);
                this.sync_selection_toolbar(cx);
            });
        }),
    ));

    if !turn_into_open {
        return row.into_any_element();
    }

    let menu_row = build_turn_into_dropdown(formatting, turn_into_submenu, view, theme);

    div()
        .relative()
        .child(row)
        .child(div().absolute().top(px(34.0)).left(px(0.0)).child(menu_row))
        .into_any_element()
}
