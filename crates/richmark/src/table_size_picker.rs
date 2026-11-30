//! Reusable hybrid table size picker widget for GPUI.
//!
//! Combines a hoverable visual cell grid for fast size selection with numeric
//! row/column steppers, a header-row toggle, and an explicit insert action.
//! The widget is independent of [`gpui_rich`] so it can be embedded inside
//! caret overlays, toolbars, popovers, or modal dialogs.

use gpui_kit::base::{SpacingTokens, TextStyleToken, Theme as BaseTheme};
use gpui_kit::{
    App, BoxShadow, Div, Hsla, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Pixels, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div,
};
use std::rc::Rc;

/// Callback notified whenever the user adjusts the pending [`TableSizeSpec`].
pub type TableSizeChangeCallback = Rc<dyn Fn(TableSizeSpec, &mut Window, &mut App)>;

/// Callback notified when the user confirms a [`TableSizeSpec`] for insertion.
pub type TableSizeConfirmCallback = Rc<dyn Fn(TableSizeSpec, &mut Window, &mut App)>;

/// Selected dimensions and header configuration for a table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableSizeSpec {
    /// Number of rows in the table (at least 1).
    pub rows: usize,
    /// Number of columns in the table (at least 1).
    pub columns: usize,
    /// Whether the first row is styled as a table header.
    pub with_header: bool,
}

impl Default for TableSizeSpec {
    fn default() -> Self {
        Self {
            rows: 3,
            columns: 3,
            with_header: true,
        }
    }
}

impl TableSizeSpec {
    /// Creates a [`TableSizeSpec`], clamping `rows` and `columns` to at least `1`.
    pub const fn new(rows: usize, columns: usize, with_header: bool) -> Self {
        let clamped_rows = if rows == 0 { 1 } else { rows };
        let clamped_columns = if columns == 0 { 1 } else { columns };
        Self {
            rows: clamped_rows,
            columns: clamped_columns,
            with_header,
        }
    }
}

/// Parses shorthand table dimensions such as `"4x5"`, `"4×5"`, `"table4x5"`, or `"table-4x5"`.
///
/// Returns `None` when the text does not describe two positive integers separated by
/// `x`, `X`, `×`, or `*`.
pub fn parse_table_dimensions(query: &str) -> Option<(usize, usize)> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }

    let lower = trimmed.to_ascii_lowercase();
    let candidate = lower
        .strip_prefix("table")
        .or_else(|| lower.strip_prefix("grid"))
        .map(|remainder| remainder.trim_start_matches([' ', '-', ':', '_']))
        .unwrap_or(lower.as_str());

    if candidate.is_empty() {
        return None;
    }

    let separator_index = candidate.find(['x', '×', '*'])?;
    let separator_char = candidate.get(separator_index..)?.chars().next()?;
    let rows_part = candidate.get(..separator_index)?.trim();
    let columns_part = candidate
        .get(separator_index + separator_char.len_utf8()..)?
        .trim();

    if rows_part.is_empty() || columns_part.is_empty() {
        return None;
    }
    if !rows_part.bytes().all(|byte| byte.is_ascii_digit())
        || !columns_part.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }

    let rows = rows_part.parse::<usize>().ok()?;
    let columns = columns_part.parse::<usize>().ok()?;
    if rows == 0 || columns == 0 {
        return None;
    }

    Some((rows, columns))
}

/// Layout and range configuration for [`TableSizePicker`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableSizePickerConfig {
    /// Number of rows displayed in the interactive visual grid.
    pub grid_rows: usize,
    /// Number of columns displayed in the interactive visual grid.
    pub grid_columns: usize,
    /// Maximum number of rows selectable via keyboard or steppers.
    pub max_rows: usize,
    /// Maximum number of columns selectable via keyboard or steppers.
    pub max_columns: usize,
    /// Displays the interactive header-row toggle when `true`.
    pub show_header_toggle: bool,
    /// Displays the numeric row/column stepper controls when `true`.
    pub show_steppers: bool,
}

impl Default for TableSizePickerConfig {
    fn default() -> Self {
        Self {
            grid_rows: 6,
            grid_columns: 8,
            max_rows: 20,
            max_columns: 12,
            show_header_toggle: true,
            show_steppers: true,
        }
    }
}

impl TableSizePickerConfig {
    /// Creates a default [`TableSizePickerConfig`].
    pub const fn new() -> Self {
        Self {
            grid_rows: 6,
            grid_columns: 8,
            max_rows: 20,
            max_columns: 12,
            show_header_toggle: true,
            show_steppers: true,
        }
    }

    /// Sets the visible visual grid dimensions, ensuring upper bounds cover the grid.
    pub const fn with_grid_size(mut self, rows: usize, columns: usize) -> Self {
        let clamped_rows = if rows == 0 { 1 } else { rows };
        let clamped_columns = if columns == 0 { 1 } else { columns };
        self.grid_rows = clamped_rows;
        self.grid_columns = clamped_columns;
        if self.max_rows < clamped_rows {
            self.max_rows = clamped_rows;
        }
        if self.max_columns < clamped_columns {
            self.max_columns = clamped_columns;
        }
        self
    }

    /// Sets the maximum selectable row and column counts.
    pub const fn with_max_size(mut self, max_rows: usize, max_columns: usize) -> Self {
        self.max_rows = if max_rows == 0 { 1 } else { max_rows };
        self.max_columns = if max_columns == 0 { 1 } else { max_columns };
        self
    }

    /// Enables or disables the header-row toggle control.
    pub const fn with_header_toggle(mut self, show: bool) -> Self {
        self.show_header_toggle = show;
        self
    }

    /// Enables or disables the numeric stepper controls.
    pub const fn with_steppers(mut self, show: bool) -> Self {
        self.show_steppers = show;
        self
    }

    /// Returns the effective maximum row count (at least 1).
    pub const fn effective_max_rows(&self) -> usize {
        if self.max_rows == 0 { 1 } else { self.max_rows }
    }

    /// Returns the effective maximum column count (at least 1).
    pub const fn effective_max_columns(&self) -> usize {
        if self.max_columns == 0 {
            1
        } else {
            self.max_columns
        }
    }

    /// Returns the effective visible grid row count clamped within valid bounds.
    pub const fn effective_grid_rows(&self) -> usize {
        let max_rows = self.effective_max_rows();
        let grid_rows = if self.grid_rows == 0 {
            1
        } else {
            self.grid_rows
        };
        if grid_rows > max_rows {
            max_rows
        } else {
            grid_rows
        }
    }

    /// Returns the effective visible grid column count clamped within valid bounds.
    pub const fn effective_grid_columns(&self) -> usize {
        let max_columns = self.effective_max_columns();
        let grid_columns = if self.grid_columns == 0 {
            1
        } else {
            self.grid_columns
        };
        if grid_columns > max_columns {
            max_columns
        } else {
            grid_columns
        }
    }

    /// Clamps `selection` to the valid bounds enforced by this configuration.
    pub const fn clamp(&self, selection: TableSizeSpec) -> TableSizeSpec {
        let max_rows = self.effective_max_rows();
        let max_columns = self.effective_max_columns();
        let rows = if selection.rows == 0 {
            1
        } else if selection.rows > max_rows {
            max_rows
        } else {
            selection.rows
        };
        let columns = if selection.columns == 0 {
            1
        } else if selection.columns > max_columns {
            max_columns
        } else {
            selection.columns
        };
        TableSizeSpec {
            rows,
            columns,
            with_header: selection.with_header,
        }
    }
}

/// Framework-independent mutable state backing a [`TableSizePicker`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableSizePickerState {
    config: TableSizePickerConfig,
    selection: TableSizeSpec,
}

impl Default for TableSizePickerState {
    fn default() -> Self {
        Self::new(TableSizePickerConfig::default())
    }
}

impl TableSizePickerState {
    /// Creates picker state with `config` and the default [`TableSizeSpec`].
    pub const fn new(config: TableSizePickerConfig) -> Self {
        Self::with_selection(config, TableSizeSpec::new(3, 3, true))
    }

    /// Creates picker state with `config` and an initial `selection` clamped to valid bounds.
    pub const fn with_selection(config: TableSizePickerConfig, selection: TableSizeSpec) -> Self {
        Self {
            config,
            selection: config.clamp(selection),
        }
    }

    /// Returns the configuration governing this picker state.
    pub const fn config(&self) -> TableSizePickerConfig {
        self.config
    }

    /// Returns the currently selected [`TableSizeSpec`].
    pub const fn selection(&self) -> TableSizeSpec {
        self.selection
    }

    /// Replaces the entire selection, clamping dimensions to configured bounds.
    ///
    /// Returns `true` when the selection changed.
    pub fn set_selection(&mut self, selection: TableSizeSpec) -> bool {
        let clamped = self.config.clamp(selection);
        if clamped == self.selection {
            return false;
        }
        self.selection = clamped;
        true
    }

    /// Updates row and column counts while preserving the current header-row setting.
    ///
    /// Returns `true` when the selection changed.
    pub fn set_dimensions(&mut self, rows: usize, columns: usize) -> bool {
        self.set_selection(TableSizeSpec {
            rows,
            columns,
            with_header: self.selection.with_header,
        })
    }

    /// Adjusts the selected row count by `delta`, clamping within `1..=max_rows`.
    ///
    /// Returns `true` when the row count changed.
    pub fn adjust_rows(&mut self, delta: isize) -> bool {
        let next_rows =
            apply_bounded_delta(self.selection.rows, delta, self.config.effective_max_rows());
        self.set_dimensions(next_rows, self.selection.columns)
    }

    /// Adjusts the selected column count by `delta`, clamping within `1..=max_columns`.
    ///
    /// Returns `true` when the column count changed.
    pub fn adjust_columns(&mut self, delta: isize) -> bool {
        let next_columns = apply_bounded_delta(
            self.selection.columns,
            delta,
            self.config.effective_max_columns(),
        );
        self.set_dimensions(self.selection.rows, next_columns)
    }

    /// Toggles whether the first row is created as a header row.
    pub fn toggle_header(&mut self) {
        self.selection.with_header = !self.selection.with_header;
    }

    /// Resets the selection to `selection`, clamped to configured bounds.
    pub fn reset(&mut self, selection: TableSizeSpec) {
        self.selection = self.config.clamp(selection);
    }
}

fn apply_bounded_delta(current: usize, delta: isize, maximum: usize) -> usize {
    if delta >= 0 {
        current
            .saturating_add(delta.unsigned_abs())
            .clamp(1, maximum)
    } else {
        current
            .saturating_sub(delta.unsigned_abs())
            .clamp(1, maximum)
    }
}

/// Visual tokens for [`TableSizePicker`].
#[derive(Clone, Debug, PartialEq)]
pub struct TableSizePickerPalette {
    /// Card surface background color.
    pub surface: Hsla,
    /// Outer card border color.
    pub border: Hsla,
    /// Internal section divider color.
    pub divider: Hsla,
    /// Elevation shadows beneath the card.
    pub shadow: Vec<BoxShadow>,
    /// Primary label text color.
    pub text: Hsla,
    /// Secondary hint and caption text color.
    pub muted_text: Hsla,
    /// Primary accent fill used for active buttons and checked controls.
    pub accent: Hsla,
    /// Contrasting text/icon color rendered on top of `accent`.
    pub accent_foreground: Hsla,
    /// Unselected grid cell fill color.
    pub cell_background: Hsla,
    /// Unselected grid cell border color.
    pub cell_border: Hsla,
    /// Selected body grid cell fill color.
    pub cell_selected_background: Hsla,
    /// Selected grid cell border color.
    pub cell_selected_border: Hsla,
    /// Selected header-row grid cell fill color.
    pub cell_header_selected_background: Hsla,
    /// Foreground on the selection-size badge.
    pub cell_selected_foreground: Hsla,
    /// Stepper button background color.
    pub control_background: Hsla,
    /// Stepper button border color.
    pub control_border: Hsla,
    pub cell_radius: Pixels,
    pub control_radius: Pixels,
    pub popover_radius: Pixels,
    pub spacing: SpacingTokens,
    pub font_family: SharedString,
    pub caption: TextStyleToken,
    pub label: TextStyleToken,
    pub control_hover_background: Hsla,
    pub primary_hover_background: Hsla,
}

impl TableSizePickerPalette {
    /// Derives a [`TableSizePickerPalette`] from a `gpui-kit` [`BaseTheme`].
    pub fn from_gpui_theme(theme: &BaseTheme) -> Self {
        let colors = &theme.tokens.colors;
        let radius = &theme.tokens.radius;
        let typography = &theme.tokens.typography;
        Self {
            surface: colors.surface,
            border: colors.border,
            divider: colors.border,
            shadow: theme.tokens.shadow.md.clone(),
            text: colors.surface_foreground,
            muted_text: colors.muted_foreground,
            accent: colors.primary,
            accent_foreground: colors.primary_foreground,
            cell_background: colors.muted,
            cell_border: colors.border,
            cell_selected_background: colors.secondary,
            cell_selected_border: colors.ring,
            cell_header_selected_background: colors.ring.alpha(0.4),
            cell_selected_foreground: colors.secondary_foreground,
            control_background: colors.muted,
            control_border: colors.border,
            cell_radius: radius.sm,
            control_radius: radius.md,
            popover_radius: radius.lg,
            spacing: theme.tokens.spacing,
            font_family: typography.sans.clone(),
            caption: typography.xs,
            label: typography.sm,
            control_hover_background: colors.accent,
            primary_hover_background: colors.primary.opacity(0.88),
        }
    }
}

/// Reusable hybrid table size picker GPUI component.
///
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_clamps_dimensions_within_configured_bounds() {
        let config = TableSizePickerConfig::new()
            .with_grid_size(4, 5)
            .with_max_size(6, 7);
        let mut state =
            TableSizePickerState::with_selection(config, TableSizeSpec::new(0, 99, true));

        assert_eq!(state.selection(), TableSizeSpec::new(1, 7, true));

        assert!(!state.adjust_rows(-1));
        assert_eq!(state.selection().rows, 1);

        assert!(state.adjust_rows(10));
        assert_eq!(state.selection().rows, 6);

        assert!(!state.adjust_columns(1));
        assert_eq!(state.selection().columns, 7);

        assert!(state.adjust_columns(-3));
        assert_eq!(state.selection().columns, 4);

        state.toggle_header();
        assert!(!state.selection().with_header);
    }

    #[test]
    fn parse_table_dimensions_accepts_shorthand_and_rejects_invalid_input() {
        assert_eq!(parse_table_dimensions("4x5"), Some((4, 5)));
        assert_eq!(parse_table_dimensions("3×6"), Some((3, 6)));
        assert_eq!(parse_table_dimensions("table4x5"), Some((4, 5)));
        assert_eq!(parse_table_dimensions("table-2x8"), Some((2, 8)));
        assert_eq!(parse_table_dimensions("grid:3*4"), Some((3, 4)));

        assert_eq!(parse_table_dimensions("table"), None);
        assert_eq!(parse_table_dimensions("0x4"), None);
        assert_eq!(parse_table_dimensions("4x0"), None);
        assert_eq!(parse_table_dimensions("4x"), None);
        assert_eq!(parse_table_dimensions("x5"), None);
        assert_eq!(parse_table_dimensions("4x5x6"), None);
    }
}
