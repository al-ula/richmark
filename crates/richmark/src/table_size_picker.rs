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

#[path = "table_picker_controls.rs"]
mod table_picker_controls;

#[cfg(test)]
#[path = "table_picker_tests.rs"]
mod tests;
