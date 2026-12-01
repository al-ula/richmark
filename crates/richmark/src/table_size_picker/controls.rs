use crate::table_size_picker::{
    TableSizeChangeCallback, TableSizeConfirmCallback, TableSizePickerConfig,
    TableSizePickerPalette, TableSizeSpec,
};
use gpui_kit::{
    App, Div, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};
use std::rc::Rc;

/// Renders a hoverable visual grid alongside optional row/column steppers, a
/// header-row toggle, and a primary confirmation button. Callers supply state
/// and callbacks via builder methods so the component can be embedded in any
/// GPUI view or anchored overlay.
pub struct TableSizePicker {
    id_prefix: SharedString,
    selection: TableSizeSpec,
    config: TableSizePickerConfig,
    palette: TableSizePickerPalette,
    title: SharedString,
    shortcut_hint: Option<SharedString>,
    on_change: Option<TableSizeChangeCallback>,
    on_confirm: Option<TableSizeConfirmCallback>,
}

impl TableSizePicker {
    /// Creates a new [`TableSizePicker`] using `id_prefix` to namespace element IDs.
    pub fn new(
        id_prefix: impl Into<SharedString>,
        selection: TableSizeSpec,
        palette: TableSizePickerPalette,
    ) -> Self {
        let config = TableSizePickerConfig::default();
        Self {
            id_prefix: id_prefix.into(),
            selection: config.clamp(selection),
            config,
            palette,
            title: SharedString::from("Insert Table"),
            shortcut_hint: None,
            on_change: None,
            on_confirm: None,
        }
    }

    /// Applies layout and bound configuration, clamping the current selection to match.
    pub fn with_config(mut self, config: TableSizePickerConfig) -> Self {
        self.config = config;
        self.selection = config.clamp(self.selection);
        self
    }

    /// Overrides the header title shown at the top-left of the picker card.
    pub fn with_title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = title.into();
        self
    }

    /// Sets an optional keyboard shortcut hint shown in the footer.
    pub fn with_shortcut_hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.shortcut_hint = Some(hint.into());
        self
    }

    /// Registers a callback invoked whenever the pending [`TableSizeSpec`] changes.
    pub fn on_change(
        mut self,
        callback: impl Fn(TableSizeSpec, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Registers a callback invoked when the user confirms a [`TableSizeSpec`].
    pub fn on_confirm(
        mut self,
        callback: impl Fn(TableSizeSpec, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_confirm = Some(Rc::new(callback));
        self
    }

    fn render_grid(&self) -> impl IntoElement {
        let grid_rows = self.config.effective_grid_rows();
        let grid_columns = self.config.effective_grid_columns();
        let selection = self.selection;
        let palette = &self.palette;

        let mut grid = div().flex().flex_col().gap(palette.spacing.xs);
        for row_index in 1..=grid_rows {
            let mut row = div().flex().items_center().gap(palette.spacing.xs);
            for column_index in 1..=grid_columns {
                let is_selected = row_index <= selection.rows && column_index <= selection.columns;
                let is_header_cell = is_selected && selection.with_header && row_index == 1;

                let background = if is_header_cell {
                    palette.cell_header_selected_background
                } else if is_selected {
                    palette.cell_selected_background
                } else {
                    palette.cell_background
                };
                let border_color = if is_selected {
                    palette.cell_selected_border
                } else {
                    palette.cell_border
                };

                let cell_id = SharedString::from(format!(
                    "{}-cell-{}-{}",
                    self.id_prefix, row_index, column_index
                ));
                let target_spec = TableSizeSpec {
                    rows: row_index,
                    columns: column_index,
                    with_header: selection.with_header,
                };

                let mut cell = div()
                    .id(cell_id)
                    .w(palette.spacing.xl)
                    .h(palette.spacing.lg)
                    .rounded(palette.cell_radius)
                    .border_1()
                    .border_color(border_color)
                    .bg(background)
                    .cursor_pointer();

                if let Some(on_change) = self.on_change.clone() {
                    cell = cell.on_hover(move |hovered, window, application| {
                        if *hovered && target_spec != selection {
                            on_change(target_spec, window, application);
                        }
                    });
                }

                if let Some(on_confirm) = self.on_confirm.clone() {
                    cell = cell.on_mouse_down(MouseButton::Left, move |_, window, application| {
                        application.stop_propagation();
                        on_confirm(target_spec, window, application);
                    });
                }

                row = row.child(cell);
            }
            grid = grid.child(row);
        }

        let exceeds_grid = selection.rows > grid_rows || selection.columns > grid_columns;
        let mut container = div().flex().flex_col().gap(palette.spacing.xs).child(grid);
        if exceeds_grid {
            container = container.child(div().text_color(palette.muted_text).child(format!(
                "Custom size exceeds {grid_rows}×{grid_columns} preview grid"
            )));
        }
        container
    }

    fn render_stepper(
        &self,
        label: &'static str,
        id_suffix: &'static str,
        value: usize,
        maximum: usize,
        decrement_spec: TableSizeSpec,
        increment_spec: TableSizeSpec,
    ) -> impl IntoElement {
        let palette = &self.palette;
        let hover_background = palette.control_hover_background;
        let can_decrement = value > 1;
        let can_increment = value < maximum;

        let decrement_id = SharedString::from(format!("{}-{}-dec", self.id_prefix, id_suffix));
        let increment_id = SharedString::from(format!("{}-{}-inc", self.id_prefix, id_suffix));

        let mut decrement_button = div()
            .id(decrement_id)
            .size(palette.spacing.xl)
            .rounded(palette.control_radius)
            .border_1()
            .border_color(palette.control_border)
            .bg(palette.control_background)
            .flex()
            .items_center()
            .justify_center()
            .text_size(palette.label.size)
            .line_height(palette.label.line_height)
            .font_weight(palette.label.weight)
            .text_color(if can_decrement {
                palette.text
            } else {
                palette.muted_text
            })
            .child("-");
        if can_decrement {
            decrement_button = decrement_button
                .cursor_pointer()
                .hover(move |style| style.bg(hover_background));
            if let Some(on_change) = self.on_change.clone() {
                decrement_button = decrement_button.on_mouse_down(
                    MouseButton::Left,
                    move |_, window, application| {
                        application.stop_propagation();
                        on_change(decrement_spec, window, application);
                    },
                );
            }
        } else {
            decrement_button =
                decrement_button.on_mouse_down(MouseButton::Left, |_, _, application| {
                    application.stop_propagation();
                });
        }

        let mut increment_button = div()
            .id(increment_id)
            .size(palette.spacing.xl)
            .rounded(palette.control_radius)
            .border_1()
            .border_color(palette.control_border)
            .bg(palette.control_background)
            .flex()
            .items_center()
            .justify_center()
            .text_size(palette.label.size)
            .line_height(palette.label.line_height)
            .font_weight(palette.label.weight)
            .text_color(if can_increment {
                palette.text
            } else {
                palette.muted_text
            })
            .child("+");
        if can_increment {
            increment_button = increment_button
                .cursor_pointer()
                .hover(move |style| style.bg(hover_background));
            if let Some(on_change) = self.on_change.clone() {
                increment_button = increment_button.on_mouse_down(
                    MouseButton::Left,
                    move |_, window, application| {
                        application.stop_propagation();
                        on_change(increment_spec, window, application);
                    },
                );
            }
        } else {
            increment_button =
                increment_button.on_mouse_down(MouseButton::Left, |_, _, application| {
                    application.stop_propagation();
                });
        }

        div()
            .flex()
            .items_center()
            .justify_between()
            .flex_1()
            .gap(palette.spacing.sm)
            .child(div().text_color(palette.muted_text).child(label))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(palette.spacing.xs)
                    .child(decrement_button)
                    .child(
                        div()
                            .min_w(palette.spacing.xl)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(palette.text)
                            .child(value.to_string()),
                    )
                    .child(increment_button),
            )
    }

    fn render_header_toggle(&self) -> impl IntoElement {
        let palette = &self.palette;
        let hover_background = palette.control_hover_background;
        let checked = self.selection.with_header;
        let toggled_spec = TableSizeSpec {
            with_header: !checked,
            ..self.selection
        };
        let toggle_id = SharedString::from(format!("{}-header-toggle", self.id_prefix));

        let checkbox = div()
            .size(palette.spacing.lg)
            .rounded(palette.cell_radius)
            .border_1()
            .border_color(if checked {
                palette.accent
            } else {
                palette.control_border
            })
            .bg(if checked {
                palette.accent
            } else {
                palette.control_background
            })
            .flex()
            .items_center()
            .justify_center()
            .text_color(palette.accent_foreground)
            .child(if checked { "✓" } else { "" });

        let mut row = div()
            .id(toggle_id)
            .flex()
            .items_center()
            .gap(palette.spacing.sm)
            .py(palette.spacing.xxs)
            .rounded(palette.control_radius)
            .hover(move |style| style.bg(hover_background))
            .cursor_pointer()
            .child(checkbox)
            .child(div().text_color(palette.text).child("Header row"));

        if let Some(on_change) = self.on_change.clone() {
            row = row.on_mouse_down(MouseButton::Left, move |_, window, application| {
                application.stop_propagation();
                on_change(toggled_spec, window, application);
            });
        }
        row
    }

    fn build_element(self) -> Div {
        let palette = &self.palette;
        let selection = self.selection;
        let max_rows = self.config.effective_max_rows();
        let max_columns = self.config.effective_max_columns();
        let primary_hover_background = palette.primary_hover_background;

        let size_badge = div()
            .px(palette.spacing.sm)
            .py(palette.spacing.xxs)
            .rounded(palette.control_radius)
            .bg(palette.cell_selected_background)
            .text_color(palette.cell_selected_foreground)
            .child(format!("{} × {}", selection.rows, selection.columns));

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(palette.spacing.sm)
            .child(
                div()
                    .text_size(palette.label.size)
                    .line_height(palette.label.line_height)
                    .font_weight(palette.label.weight)
                    .text_color(palette.text)
                    .child(self.title.clone()),
            )
            .child(size_badge);

        let mut card = div()
            .p(palette.spacing.sm)
            .rounded(palette.popover_radius)
            .bg(palette.surface)
            .border_1()
            .border_color(palette.border)
            .font_family(palette.font_family.clone())
            .text_size(palette.caption.size)
            .line_height(palette.caption.line_height)
            .font_weight(palette.caption.weight)
            .flex()
            .flex_col()
            .gap(palette.spacing.sm)
            .on_mouse_down(MouseButton::Left, |_, _, application| {
                application.stop_propagation();
            })
            .child(header)
            .child(self.render_grid());

        if self.config.show_steppers || self.config.show_header_toggle {
            let mut controls = div()
                .pt(palette.spacing.sm)
                .border_t_1()
                .border_color(palette.divider)
                .flex()
                .flex_col()
                .gap(palette.spacing.sm);

            if self.config.show_steppers {
                let fewer_rows = TableSizeSpec {
                    rows: selection.rows.saturating_sub(1).max(1),
                    ..selection
                };
                let more_rows = TableSizeSpec {
                    rows: selection.rows.saturating_add(1).min(max_rows),
                    ..selection
                };
                let fewer_columns = TableSizeSpec {
                    columns: selection.columns.saturating_sub(1).max(1),
                    ..selection
                };
                let more_columns = TableSizeSpec {
                    columns: selection.columns.saturating_add(1).min(max_columns),
                    ..selection
                };

                controls = controls.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(palette.spacing.md)
                        .child(self.render_stepper(
                            "Rows",
                            "rows",
                            selection.rows,
                            max_rows,
                            fewer_rows,
                            more_rows,
                        ))
                        .child(self.render_stepper(
                            "Cols",
                            "cols",
                            selection.columns,
                            max_columns,
                            fewer_columns,
                            more_columns,
                        )),
                );
            }

            if self.config.show_header_toggle {
                controls = controls.child(self.render_header_toggle());
            }

            card = card.child(controls);
        }

        let confirm_id = SharedString::from(format!("{}-confirm", self.id_prefix));
        let mut insert_button = div()
            .id(confirm_id)
            .px(palette.spacing.sm)
            .py(palette.spacing.xs)
            .rounded(palette.control_radius)
            .bg(palette.accent)
            .cursor_pointer()
            .hover(move |style| style.bg(primary_hover_background))
            .text_color(palette.accent_foreground)
            .child(format!("Insert {}×{}", selection.rows, selection.columns));

        if let Some(on_confirm) = self.on_confirm.clone() {
            insert_button =
                insert_button.on_mouse_down(MouseButton::Left, move |_, window, application| {
                    application.stop_propagation();
                    on_confirm(selection, window, application);
                });
        }

        let footer_hint = self.shortcut_hint.clone().unwrap_or_default();
        let footer = div()
            .pt(palette.spacing.sm)
            .border_t_1()
            .border_color(palette.divider)
            .flex()
            .items_center()
            .justify_between()
            .gap(palette.spacing.sm)
            .child(div().text_color(palette.muted_text).child(footer_hint))
            .child(insert_button);

        card.child(footer).shadow(self.palette.shadow)
    }
}

impl IntoElement for TableSizePicker {
    type Element = Div;

    fn into_element(self) -> Self::Element {
        self.build_element()
    }
}
