//! Occupancy-aware edits for rectangular table selections and explicitly targeted table regions.
use crate::model::block::{
    BlockId, BlockKind, BlockNode, CellVAlign, ColumnSpec, Document, TableBlock, TableCell,
    TableRow,
};
use crate::model::clipboard::{
    ClipboardBlock, ClipboardFragment, ClipboardTable, ClipboardTableCell, ClipboardTableRow,
};
use crate::model::inline::InlineContent;
use crate::model::selection::{Affinity, DocumentSelection, PathSegment};
use crate::model::style::{BlockStyle, RgbaColor, TextAlign};
use crate::model::transaction::{Step, Transaction};
use serde::{Deserialize, Serialize};
use std::ops::{Range, RangeInclusive};

/// Identifies which table (and optional row, column, or cell range) a [`GridCommand`] targets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TableTarget {
    /// Resolve the target from the active [`DocumentSelection`].
    #[default]
    Selection,
    /// Target an entire table block.
    Table { table_id: BlockId },
    /// Target a half-open row range `start..end` on `table_id`.
    Rows {
        table_id: BlockId,
        start: usize,
        end: usize,
    },
    /// Target a half-open visual column range `start..end` on `table_id`.
    Columns {
        table_id: BlockId,
        start: usize,
        end: usize,
    },
    /// Target a rectangular visual cell region `(anchor_row, anchor_col)..=(focus_row, focus_col)`.
    Cells {
        table_id: BlockId,
        anchor: (usize, usize),
        focus: (usize, usize),
    },
}

impl TableTarget {
    /// Targets the entire table identified by `table_id`.
    pub const fn table(table_id: BlockId) -> Self {
        Self::Table { table_id }
    }

    /// Targets a single row `row` on `table_id`.
    pub const fn row(table_id: BlockId, row: usize) -> Self {
        Self::Rows {
            table_id,
            start: row,
            end: row.saturating_add(1),
        }
    }

    /// Targets the half-open row range `start..end` on `table_id`.
    pub const fn rows(table_id: BlockId, start: usize, end: usize) -> Self {
        Self::Rows {
            table_id,
            start,
            end,
        }
    }

    /// Targets a single visual column `col` on `table_id`.
    pub const fn column(table_id: BlockId, col: usize) -> Self {
        Self::Columns {
            table_id,
            start: col,
            end: col.saturating_add(1),
        }
    }

    /// Targets the half-open visual column range `start..end` on `table_id`.
    pub const fn columns(table_id: BlockId, start: usize, end: usize) -> Self {
        Self::Columns {
            table_id,
            start,
            end,
        }
    }

    /// Targets a single visual cell `(row, col)` on `table_id`.
    pub const fn cell(table_id: BlockId, row: usize, col: usize) -> Self {
        Self::Cells {
            table_id,
            anchor: (row, col),
            focus: (row, col),
        }
    }

    /// Targets the inclusive visual cell rectangle between `anchor` and `focus` on `table_id`.
    pub const fn cells(table_id: BlockId, anchor: (usize, usize), focus: (usize, usize)) -> Self {
        Self::Cells {
            table_id,
            anchor,
            focus,
        }
    }

    /// Returns the explicit table block ID, or `None` for [`Self::Selection`].
    pub const fn table_id(&self) -> Option<BlockId> {
        match *self {
            Self::Selection => None,
            Self::Table { table_id }
            | Self::Rows { table_id, .. }
            | Self::Columns { table_id, .. }
            | Self::Cells { table_id, .. } => Some(table_id),
        }
    }
}

/// Occupancy-aware table grid editing commands dispatched via [`crate::model::command::RichCommand::Grid`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum GridCommand {
    ClearSelection,
    ClearCells {
        #[serde(default)]
        target: TableTarget,
    },
    PasteHtml {
        html: String,
    },
    PasteTsv {
        text: String,
    },
    InsertRow {
        #[serde(default)]
        target: TableTarget,
        after: bool,
    },
    DeleteRows {
        #[serde(default)]
        target: TableTarget,
    },
    InsertColumn {
        #[serde(default)]
        target: TableTarget,
        after: bool,
    },
    DeleteColumns {
        #[serde(default)]
        target: TableTarget,
    },
    DuplicateRows {
        #[serde(default)]
        target: TableTarget,
    },
    DuplicateColumns {
        #[serde(default)]
        target: TableTarget,
    },
    ToggleHeaderRow {
        #[serde(default)]
        target: TableTarget,
    },
    SetCellBackground {
        #[serde(default)]
        target: TableTarget,
        background: Option<RgbaColor>,
    },
    SetCellVAlign {
        #[serde(default)]
        target: TableTarget,
        valign: CellVAlign,
    },
    SetColumnAlign {
        #[serde(default)]
        target: TableTarget,
        align: TextAlign,
    },
    DeleteTable {
        #[serde(default)]
        target: TableTarget,
    },
    MoveRows {
        #[serde(default)]
        table_id: Option<BlockId>,
        start: usize,
        end: usize,
        to: usize,
    },
    MoveColumns {
        #[serde(default)]
        table_id: Option<BlockId>,
        start: usize,
        end: usize,
        to: usize,
    },
    SortRows {
        #[serde(default)]
        table_id: Option<BlockId>,
        start: usize,
        end: usize,
        column: usize,
        descending: bool,
    },
    Subdivide {
        #[serde(default)]
        target: TableTarget,
        rows: usize,
        columns: usize,
    },
    SetColumnKind {
        #[serde(default)]
        table_id: Option<BlockId>,
        column: usize,
        kind: Option<crate::model::components::PlaceholderKind>,
    },
    SelectRows {
        #[serde(default)]
        table_id: Option<BlockId>,
        start: usize,
        end: usize,
    },
    SelectColumns {
        #[serde(default)]
        table_id: Option<BlockId>,
        start: usize,
        end: usize,
    },
}

impl GridCommand {
    /// Returns the explicitly targeted table [`BlockId`], if this command specifies one.
    pub const fn explicit_table_id(&self) -> Option<BlockId> {
        match self {
            Self::ClearSelection | Self::PasteHtml { .. } | Self::PasteTsv { .. } => None,
            Self::ClearCells { target }
            | Self::InsertRow { target, .. }
            | Self::DeleteRows { target }
            | Self::InsertColumn { target, .. }
            | Self::DeleteColumns { target }
            | Self::DuplicateRows { target }
            | Self::DuplicateColumns { target }
            | Self::ToggleHeaderRow { target }
            | Self::SetCellBackground { target, .. }
            | Self::SetCellVAlign { target, .. }
            | Self::SetColumnAlign { target, .. }
            | Self::DeleteTable { target }
            | Self::Subdivide { target, .. } => target.table_id(),
            Self::MoveRows { table_id, .. }
            | Self::MoveColumns { table_id, .. }
            | Self::SortRows { table_id, .. }
            | Self::SetColumnKind { table_id, .. }
            | Self::SelectRows { table_id, .. }
            | Self::SelectColumns { table_id, .. } => *table_id,
        }
    }
}

impl GridCommand {
    pub fn command_id(&self) -> &'static str {
        match self {
            Self::ClearSelection => "rich.grid.clear",
            Self::ClearCells { .. } => "rich.grid.clear_cells",
            Self::PasteHtml { .. } => "rich.grid.paste_html",
            Self::PasteTsv { .. } => "rich.grid.paste_tsv",
            Self::InsertRow { .. } => "rich.grid.insert_row",
            Self::DeleteRows { .. } => "rich.grid.delete_rows",
            Self::InsertColumn { .. } => "rich.grid.insert_column",
            Self::DeleteColumns { .. } => "rich.grid.delete_columns",
            Self::DuplicateRows { .. } => "rich.grid.duplicate_rows",
            Self::DuplicateColumns { .. } => "rich.grid.duplicate_columns",
            Self::ToggleHeaderRow { .. } => "rich.grid.toggle_header_row",
            Self::SetCellBackground { .. } => "rich.grid.set_cell_background",
            Self::SetCellVAlign { .. } => "rich.grid.set_cell_valign",
            Self::MoveRows { .. } => "rich.grid.move_rows",
            Self::MoveColumns { .. } => "rich.grid.move_columns",
            Self::SortRows { .. } => "rich.grid.sort_rows",
            Self::Subdivide { .. } => "rich.grid.subdivide",
            Self::SetColumnKind { .. } => "rich.grid.set_column_kind",
            Self::SelectRows { .. } => "rich.grid.select_rows",
            Self::SelectColumns { .. } => "rich.grid.select_columns",
            Self::SetColumnAlign { .. } => "rich.grid.set_column_align",
            Self::DeleteTable { .. } => "rich.grid.delete_table",
        }
    }

    pub fn is_document_mutation(&self) -> bool {
        !matches!(self, Self::SelectRows { .. } | Self::SelectColumns { .. })
    }
}

fn table_position(selection: &DocumentSelection) -> Option<(BlockId, (usize, usize), bool)> {
    match selection {
        DocumentSelection::TableCells {
            table_id,
            anchor_cell,
            focus_cell,
        } => Some((
            *table_id,
            (
                anchor_cell.0.min(focus_cell.0),
                anchor_cell.1.min(focus_cell.1),
            ),
            true,
        )),
        DocumentSelection::Text { focus, .. } => focus.path.iter().rev().find_map(|segment| {
            if let PathSegment::TableCell { table_id, row, col } = *segment {
                Some((table_id, (row, col), false))
            } else {
                None
            }
        }),
    }
}

fn resolve_table_id(
    explicit: Option<BlockId>,
    selection: Option<&DocumentSelection>,
) -> Option<BlockId> {
    explicit.or_else(|| selection.and_then(table_position).map(|(id, _, _)| id))
}

fn resolve_target_table_id(
    target: TableTarget,
    selection: Option<&DocumentSelection>,
) -> Option<BlockId> {
    resolve_table_id(target.table_id(), selection)
}

fn resolve_row_range(
    table: &TableBlock,
    table_id: BlockId,
    target: TableTarget,
    selection: Option<&DocumentSelection>,
) -> Option<Range<usize>> {
    let row_count = table.rows.len();
    if row_count == 0 {
        return None;
    }
    let range = match target {
        TableTarget::Selection => match selection? {
            DocumentSelection::TableCells {
                table_id: selected_table_id,
                anchor_cell,
                focus_cell,
            } if *selected_table_id == table_id => {
                anchor_cell.0.min(focus_cell.0)..(anchor_cell.0.max(focus_cell.0) + 1)
            }
            DocumentSelection::Text { .. } => {
                let (selected_table_id, (row, _), _) = table_position(selection?)?;
                if selected_table_id != table_id {
                    return None;
                }
                row..(row + 1)
            }
            _ => return None,
        },
        TableTarget::Table { .. } => 0..row_count,
        TableTarget::Rows { start, end, .. } => start..end,
        TableTarget::Cells { anchor, focus, .. } => {
            anchor.0.min(focus.0)..(anchor.0.max(focus.0) + 1)
        }
        TableTarget::Columns { .. } => return None,
    };
    (!range.is_empty() && range.end <= row_count).then_some(range)
}

fn resolve_column_range(
    table: &TableBlock,
    table_id: BlockId,
    target: TableTarget,
    selection: Option<&DocumentSelection>,
) -> Option<Range<usize>> {
    let col_count = table.grid_col_count();
    if col_count == 0 {
        return None;
    }
    let range = match target {
        TableTarget::Selection => match selection? {
            DocumentSelection::TableCells {
                table_id: selected_table_id,
                anchor_cell,
                focus_cell,
            } if *selected_table_id == table_id => {
                anchor_cell.1.min(focus_cell.1)..(anchor_cell.1.max(focus_cell.1) + 1)
            }
            DocumentSelection::Text { .. } => {
                let (selected_table_id, (row, cell_index), _) = table_position(selection?)?;
                if selected_table_id != table_id {
                    return None;
                }
                let placement = table.placement_for_stored_cell(row, cell_index)?;
                placement.visual_col..(placement.visual_col + 1)
            }
            _ => return None,
        },
        TableTarget::Table { .. } => 0..col_count,
        TableTarget::Columns { start, end, .. } => start..end,
        TableTarget::Cells { anchor, focus, .. } => {
            anchor.1.min(focus.1)..(anchor.1.max(focus.1) + 1)
        }
        TableTarget::Rows { .. } => return None,
    };
    (!range.is_empty() && range.end <= col_count).then_some(range)
}

fn resolve_cell_rect(
    table: &TableBlock,
    table_id: BlockId,
    target: TableTarget,
    selection: Option<&DocumentSelection>,
) -> Option<(RangeInclusive<usize>, RangeInclusive<usize>)> {
    let row_count = table.rows.len();
    let col_count = table.grid_col_count();
    if row_count == 0 || col_count == 0 {
        return None;
    }
    let (rows, cols) = match target {
        TableTarget::Selection => match selection? {
            DocumentSelection::TableCells {
                table_id: selected_table_id,
                anchor_cell,
                focus_cell,
            } if *selected_table_id == table_id => (
                anchor_cell.0.min(focus_cell.0)..=anchor_cell.0.max(focus_cell.0),
                anchor_cell.1.min(focus_cell.1)..=anchor_cell.1.max(focus_cell.1),
            ),
            DocumentSelection::Text { .. } => {
                let (selected_table_id, (row, cell_index), _) = table_position(selection?)?;
                if selected_table_id != table_id {
                    return None;
                }
                let placement = table.placement_for_stored_cell(row, cell_index)?;
                (
                    placement.row_index..=placement.row_index,
                    placement.visual_col..=placement.visual_col,
                )
            }
            _ => return None,
        },
        TableTarget::Table { .. } => (0..=(row_count - 1), 0..=(col_count - 1)),
        TableTarget::Rows { start, end, .. } => {
            if start >= end || end > row_count {
                return None;
            }
            (start..=(end - 1), 0..=(col_count - 1))
        }
        TableTarget::Columns { start, end, .. } => {
            if start >= end || end > col_count {
                return None;
            }
            (0..=(row_count - 1), start..=(end - 1))
        }
        TableTarget::Cells { anchor, focus, .. } => (
            anchor.0.min(focus.0)..=anchor.0.max(focus.0),
            anchor.1.min(focus.1)..=anchor.1.max(focus.1),
        ),
    };
    (*rows.end() < row_count && *cols.end() < col_count).then_some((rows, cols))
}

fn resolve_single_visual_cell(
    table: &TableBlock,
    table_id: BlockId,
    target: TableTarget,
    selection: Option<&DocumentSelection>,
) -> Option<(usize, usize)> {
    match target {
        TableTarget::Selection => match selection? {
            DocumentSelection::TableCells {
                table_id: selected_table_id,
                anchor_cell,
                focus_cell,
            } if *selected_table_id == table_id && anchor_cell == focus_cell => Some(*anchor_cell),
            DocumentSelection::Text { .. } => {
                let (selected_table_id, (row, cell_index), _) = table_position(selection?)?;
                if selected_table_id != table_id {
                    return None;
                }
                let placement = table.placement_for_stored_cell(row, cell_index)?;
                Some((placement.row_index, placement.visual_col))
            }
            _ => None,
        },
        TableTarget::Cells { anchor, focus, .. } if anchor == focus => Some(anchor),
        _ => None,
    }
}

mod dispatch;

mod cell_properties;
use cell_properties::{
    clear_cell_rect, clear_cells, set_cell_background, set_cell_valign, text_length,
    toggle_header_rows,
};

mod copy_and_paste;
use copy_and_paste::{duplicate_columns, duplicate_rows, paste_cells, replace_cell, tsv_table};

mod reordering;
use reordering::{move_columns, move_rows, sort_rows};

mod subdivision;
use subdivision::subdivide;

#[cfg(test)]
mod tests;
