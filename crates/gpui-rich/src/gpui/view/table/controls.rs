//! Hover-triggered table column toolbar (above column) and row pill handle / menu (right of row).

use super::super::*;
use crate::gpui::icons::{
    IconPainter, icon_canvas, paint_align_center_icon, paint_align_left_icon,
    paint_align_right_icon, paint_col_delete_icon, paint_col_insert_left_icon,
    paint_col_insert_right_icon, paint_dots_vertical_icon, paint_row_insert_above_icon,
    paint_row_insert_below_icon, paint_trash_icon,
};
use crate::gpui::overlay::{
    OverlayAlign, OverlayAnchor, OverlayDismissPolicy, OverlayId, OverlayOffscreenBehavior,
    OverlayPlacement, OverlayRenderContext, OverlaySide, OverlaySpec, OverlayZLayer,
    TABLE_COLUMN_TOOLBAR_OVERLAY_ID, TABLE_ROW_HANDLE_OVERLAY_ID, TABLE_ROW_MENU_OVERLAY_ID,
};
use crate::layout::flow::{TableColumnHeaderHit, TableRowHandleHit};
use crate::model::edit::{GridCommand, TableTarget};
use gpui_kit::StatefulInteractiveElement as _;

#[derive(Default)]
pub(crate) struct TableControlsState {
    pub(crate) hovered_column: Option<TableColumnHeaderHit>,
    pub(crate) column_toolbar_hovered: bool,
    pub(crate) hovered_row: Option<TableRowHandleHit>,
    pub(crate) row_handle_hovered: bool,
    pub(crate) active_row_menu: Option<TableRowHandleHit>,
}

impl RichDocumentView {
    /// Dismisses all table hover/menu overlays and clears hover tracking.
    pub(crate) fn dismiss_table_controls(&mut self, cx: &mut Context<Self>) {
        self.table_controls = TableControlsState::default();
        let removed_col = self
            .overlays
            .remove(&OverlayId::from(TABLE_COLUMN_TOOLBAR_OVERLAY_ID));
        let removed_row = self
            .overlays
            .remove(&OverlayId::from(TABLE_ROW_HANDLE_OVERLAY_ID));
        let removed_menu = self
            .overlays
            .remove(&OverlayId::from(TABLE_ROW_MENU_OVERLAY_ID));
        if removed_col || removed_row || removed_menu {
            cx.notify();
        }
    }

    pub(in super::super) fn update_table_hover_controls(
        &mut self,
        col_hit: Option<TableColumnHeaderHit>,
        row_hit: Option<TableRowHandleHit>,
        cx: &mut Context<Self>,
    ) {
        if !self.policy.editing.enabled
            || self.dragging
            || self.canvas_drag.is_some()
            || self.image_resize_drag.is_some()
            || self.table_column_drag.is_some()
            || self.completion.active_session.is_some()
        {
            self.dismiss_table_controls(cx);
            return;
        }

        // Column toolbar above the table
        if col_hit != self.table_controls.hovered_column {
            self.table_controls.hovered_column = col_hit;
            if let Some(hit) = col_hit {
                self.show_table_column_toolbar(hit.table_id, hit.col, cx);
            } else if !self.table_controls.column_toolbar_hovered
                && self
                    .overlays
                    .remove(&OverlayId::from(TABLE_COLUMN_TOOLBAR_OVERLAY_ID))
            {
                cx.notify();
            }
        }

        // Row pill handle right of the table
        if row_hit != self.table_controls.hovered_row {
            self.table_controls.hovered_row = row_hit;
            if let Some(hit) = row_hit {
                self.show_table_row_handle(hit.table_id, hit.row, cx);
            } else if !self.table_controls.row_handle_hovered
                && self.table_controls.active_row_menu.is_none()
                && self
                    .overlays
                    .remove(&OverlayId::from(TABLE_ROW_HANDLE_OVERLAY_ID))
            {
                cx.notify();
            }
        }
    }

    fn column_alignment(&self, table_id: BlockId, col: usize) -> TextAlign {
        let Some(table) = self
            .document
            .find_block(table_id)
            .and_then(|block| block.kind.table_block())
        else {
            return TextAlign::Left;
        };
        let (_, placements, _) = table.resolve_grid();
        for placement in placements {
            if placement.visual_col == col
                && let Some(align) = table
                    .rows
                    .get(placement.row_index)
                    .and_then(|row| row.cells.get(placement.cell_index))
                    .and_then(|cell| cell.blocks.first())
                    .and_then(|block| block.style.align)
            {
                return align;
            }
        }
        TextAlign::Left
    }

    fn show_table_column_toolbar(&mut self, table_id: BlockId, col: usize, cx: &mut Context<Self>) {
        let active_align = self.column_alignment(table_id, col);
        let spec = OverlaySpec::new(
            TABLE_COLUMN_TOOLBAR_OVERLAY_ID,
            OverlayAnchor::TableColumn { table_id, col },
            move |overlay: &OverlayRenderContext<'_>, _window: &mut Window, _cx: &mut App| {
                build_column_toolbar(
                    table_id,
                    col,
                    active_align,
                    overlay.view.clone(),
                    overlay.theme,
                )
            },
        )
        .with_placement(OverlayPlacement {
            preferred_side: OverlaySide::Above,
            align: OverlayAlign::Start,
            gap_px: 2.0,
            offscreen: OverlayOffscreenBehavior::Dismiss,
            ..OverlayPlacement::below_start()
        })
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

    fn show_table_row_handle(&mut self, table_id: BlockId, row: usize, cx: &mut Context<Self>) {
        let menu_open =
            self.table_controls.active_row_menu == Some(TableRowHandleHit { table_id, row });
        let spec = OverlaySpec::new(
            TABLE_ROW_HANDLE_OVERLAY_ID,
            OverlayAnchor::TableRow { table_id, row },
            move |overlay: &OverlayRenderContext<'_>, _window: &mut Window, _cx: &mut App| {
                build_row_pill_handle(
                    table_id,
                    row,
                    menu_open,
                    overlay.view.clone(),
                    overlay.theme,
                )
            },
        )
        .with_placement(OverlayPlacement {
            preferred_side: OverlaySide::Right,
            align: OverlayAlign::Center,
            gap_px: 4.0,
            offscreen: OverlayOffscreenBehavior::Dismiss,
            ..OverlayPlacement::below_start()
        })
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

    fn toggle_table_row_menu(&mut self, table_id: BlockId, row: usize, cx: &mut Context<Self>) {
        let target = TableRowHandleHit { table_id, row };
        if self.table_controls.active_row_menu == Some(target) {
            self.table_controls.active_row_menu = None;
            self.overlays
                .remove(&OverlayId::from(TABLE_ROW_MENU_OVERLAY_ID));
            self.show_table_row_handle(table_id, row, cx);
            cx.notify();
            return;
        }
        self.table_controls.active_row_menu = Some(target);
        self.show_table_row_handle(table_id, row, cx);
        let spec = OverlaySpec::new(
            TABLE_ROW_MENU_OVERLAY_ID,
            OverlayAnchor::TableRow { table_id, row },
            move |overlay: &OverlayRenderContext<'_>, _window: &mut Window, _cx: &mut App| {
                build_row_action_menu(table_id, row, overlay.view.clone(), overlay.theme)
            },
        )
        .with_placement(OverlayPlacement {
            preferred_side: OverlaySide::Right,
            align: OverlayAlign::Start,
            gap_px: 22.0,
            offscreen: OverlayOffscreenBehavior::Dismiss,
            ..OverlayPlacement::below_start()
        })
        .with_z_layer(OverlayZLayer::Menu)
        .with_dismiss_policy(OverlayDismissPolicy {
            on_outside_click: true,
            on_blur: true,
            on_scroll: true,
            on_selection_change: false,
            on_document_edit: true,
            hover_bridge: false,
        });
        self.set_overlay(spec, cx);
    }
}

fn build_icon_button(
    id: (&'static str, usize),
    painter: IconPainter,
    active: bool,
    danger: bool,
    theme: &RichTheme,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let ui = &theme.ui;
    let (bg, fg) = if active {
        (ui.control_active_background, ui.control_active_foreground)
    } else {
        (gpui_kit::transparent_black(), ui.control_foreground)
    };
    let hover_bg = if danger {
        ui.danger_background
    } else {
        ui.control_hover_background
    };
    let hover_fg = if danger {
        ui.danger_foreground
    } else if active {
        ui.control_active_foreground
    } else {
        ui.control_foreground
    };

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
        .hover(move |style| style.bg(hover_bg).text_color(hover_fg))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_event, window, cx| {
            on_click(window, cx);
        })
        .child(icon_canvas(14.0, painter))
        .into_any_element()
}

fn build_column_toolbar(
    table_id: BlockId,
    col: usize,
    active_align: TextAlign,
    view: Entity<RichDocumentView>,
    theme: &RichTheme,
) -> AnyElement {
    let ui = &theme.ui;
    let separator = ui.separator;
    let make_sep = move || {
        div()
            .w(px(1.0))
            .h(px(14.0))
            .mx(px(2.0))
            .bg(separator)
            .flex_shrink_0()
    };

    let dispatch_grid = |command: GridCommand, dismiss_after: bool| {
        let view = view.clone();
        move |_window: &mut Window, cx: &mut App| {
            let cmd = command.clone();
            view.update(cx, |this, cx| {
                this.dispatch_command(RichCommand::Grid(cmd), cx);
                if dismiss_after {
                    this.dismiss_table_controls(cx);
                } else {
                    this.show_table_column_toolbar(table_id, col, cx);
                }
            });
        }
    };

    let hover_view = view.clone();
    div()
        .id((
            "table-col-toolbar",
            table_id.0.wrapping_mul(64) + col as u64,
        ))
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
        .on_hover(move |hovered: &bool, _window, cx| {
            hover_view.update(cx, |this, cx| {
                this.table_controls.column_toolbar_hovered = *hovered;
                if !hovered
                    && this.table_controls.hovered_column.is_none()
                    && this
                        .overlays
                        .remove(&OverlayId::from(TABLE_COLUMN_TOOLBAR_OVERLAY_ID))
                {
                    cx.notify();
                }
            });
        })
        .child(build_icon_button(
            ("tbl-align-left", col),
            paint_align_left_icon,
            active_align == TextAlign::Left || active_align == TextAlign::Justify,
            false,
            theme,
            dispatch_grid(
                GridCommand::SetColumnAlign {
                    target: TableTarget::column(table_id, col),
                    align: TextAlign::Left,
                },
                false,
            ),
        ))
        .child(build_icon_button(
            ("tbl-align-center", col),
            paint_align_center_icon,
            active_align == TextAlign::Center,
            false,
            theme,
            dispatch_grid(
                GridCommand::SetColumnAlign {
                    target: TableTarget::column(table_id, col),
                    align: TextAlign::Center,
                },
                false,
            ),
        ))
        .child(build_icon_button(
            ("tbl-align-right", col),
            paint_align_right_icon,
            active_align == TextAlign::Right,
            false,
            theme,
            dispatch_grid(
                GridCommand::SetColumnAlign {
                    target: TableTarget::column(table_id, col),
                    align: TextAlign::Right,
                },
                false,
            ),
        ))
        .child(make_sep())
        .child(build_icon_button(
            ("tbl-col-ins-left", col),
            paint_col_insert_left_icon,
            false,
            false,
            theme,
            dispatch_grid(
                GridCommand::InsertColumn {
                    target: TableTarget::column(table_id, col),
                    after: false,
                },
                true,
            ),
        ))
        .child(build_icon_button(
            ("tbl-col-ins-right", col),
            paint_col_insert_right_icon,
            false,
            false,
            theme,
            dispatch_grid(
                GridCommand::InsertColumn {
                    target: TableTarget::column(table_id, col),
                    after: true,
                },
                true,
            ),
        ))
        .child(make_sep())
        .child(build_icon_button(
            ("tbl-col-del", col),
            paint_col_delete_icon,
            false,
            true,
            theme,
            dispatch_grid(
                GridCommand::DeleteColumns {
                    target: TableTarget::column(table_id, col),
                },
                true,
            ),
        ))
        .into_any_element()
}

fn build_row_pill_handle(
    table_id: BlockId,
    row: usize,
    menu_open: bool,
    view: Entity<RichDocumentView>,
    theme: &RichTheme,
) -> AnyElement {
    let ui = &theme.ui;
    let bg = if menu_open {
        ui.control_hover_background
    } else {
        ui.popover_background
    };
    let border = if menu_open {
        ui.focus_ring
    } else {
        ui.popover_border
    };
    let hover_bg = ui.control_hover_background;
    let hover_border = ui.focus_ring;
    let hover_view = view.clone();
    let click_view = view;

    div()
        .id(("table-row-pill", table_id.0.wrapping_mul(1024) + row as u64))
        .w(px(14.0))
        .h(px(22.0))
        .rounded(px(5.0))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_color(ui.control_foreground)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |style| style.bg(hover_bg).border_color(hover_border))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_hover(move |hovered: &bool, _window, cx| {
            hover_view.update(cx, |this, cx| {
                this.table_controls.row_handle_hovered = *hovered;
                if !hovered
                    && this.table_controls.hovered_row.is_none()
                    && this.table_controls.active_row_menu.is_none()
                    && this
                        .overlays
                        .remove(&OverlayId::from(TABLE_ROW_HANDLE_OVERLAY_ID))
                {
                    cx.notify();
                }
            });
        })
        .on_click(move |_event, _window, cx| {
            click_view.update(cx, |this, cx| {
                this.toggle_table_row_menu(table_id, row, cx);
            });
        })
        .child(icon_canvas(12.0, paint_dots_vertical_icon))
        .into_any_element()
}

fn build_row_action_menu(
    table_id: BlockId,
    row: usize,
    view: Entity<RichDocumentView>,
    theme: &RichTheme,
) -> AnyElement {
    let ui = &theme.ui;
    let menu_item = |id: (&'static str, usize),
                     painter: IconPainter,
                     label: &'static str,
                     danger: bool,
                     command: GridCommand| {
        let fg = if danger {
            ui.danger_foreground
        } else {
            ui.control_foreground
        };
        let hover_bg = if danger {
            ui.danger_background
        } else {
            ui.item_hover_background
        };
        let item_view = view.clone();
        div()
            .id(id)
            .px(px(8.0))
            .py(px(5.0))
            .rounded(px((ui.control_radius - 1.0).max(3.0)))
            .text_size(px(ui.text_sm))
            .text_color(fg)
            .flex()
            .items_center()
            .gap(px(8.0))
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_event, _window, cx| {
                let cmd = command.clone();
                item_view.update(cx, |this, cx| {
                    this.dispatch_command(RichCommand::Grid(cmd), cx);
                    this.dismiss_table_controls(cx);
                });
            })
            .child(icon_canvas(14.0, painter))
            .child(label)
    };

    div()
        .id(("table-row-menu", table_id.0.wrapping_mul(1024) + row as u64))
        .w(px(172.0))
        .p(px(4.0))
        .bg(ui.popover_background)
        .border_1()
        .border_color(ui.popover_border)
        .rounded(px(ui.popover_radius))
        .shadow(ui.popover_shadow.clone())
        .font_family(ui.font_family.clone())
        .flex()
        .flex_col()
        .gap(px(2.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(menu_item(
            ("tbl-row-ins-above", row),
            paint_row_insert_above_icon,
            "Insert Row Above",
            false,
            GridCommand::InsertRow {
                target: TableTarget::row(table_id, row),
                after: false,
            },
        ))
        .child(menu_item(
            ("tbl-row-ins-below", row),
            paint_row_insert_below_icon,
            "Insert Row Below",
            false,
            GridCommand::InsertRow {
                target: TableTarget::row(table_id, row),
                after: true,
            },
        ))
        .child(div().h(px(1.0)).my(px(3.0)).bg(ui.separator))
        .child(menu_item(
            ("tbl-row-del", row),
            paint_trash_icon,
            "Remove Row",
            true,
            GridCommand::DeleteRows {
                target: TableTarget::row(table_id, row),
            },
        ))
        .into_any_element()
}
