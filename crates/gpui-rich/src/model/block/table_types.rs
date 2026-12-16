use super::*;

/// Width sizing strategy for a column inside a [`TableBlock`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum ColumnSpec {
    FixedPt(f32),
    Ratio(f32),
    Auto,
}

/// Stroke width and color for borders rendered around a [`TableBlock`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TableBorderStyle {
    pub width_pt: f32,
    pub color: RgbaColor,
}

impl Default for TableBorderStyle {
    fn default() -> Self {
        Self {
            width_pt: 0.75,
            color: RgbaColor::rgb(0xd0, 0xd7, 0xde),
        }
    }
}

/// Vertical content alignment inside a [`TableCell`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CellVAlign {
    #[default]
    Top,
    Middle,
    Bottom,
}

/// A single cell inside a [`TableRow`], containing one or more child [`BlockNode`]s.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TableCell {
    pub id: BlockId,
    pub colspan: u16,
    pub rowspan: u16,
    pub background: Option<RgbaColor>,
    pub padding_pt: Edges,
    pub valign: CellVAlign,
    pub blocks: Vec<BlockNode>,
}

impl TableCell {
    pub fn simple(id: BlockId, blocks: Vec<BlockNode>) -> Self {
        Self {
            id,
            colspan: 1,
            rowspan: 1,
            background: None,
            padding_pt: Edges::xy(8.0, 6.0),
            valign: CellVAlign::Top,
            blocks,
        }
    }
}

/// A horizontal row of [`TableCell`]s inside a [`TableBlock`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TableRow {
    pub is_header: bool,
    pub cells: Vec<TableCell>,
}

/// Grid payload storing column specifications, rows, and border styling for a table.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TableBlock {
    pub columns: Vec<ColumnSpec>,
    /// Advisory semantics keyed by visual column; paste and typing are never rejected.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub column_kinds: BTreeMap<usize, PlaceholderKind>,
    pub rows: Vec<TableRow>,
    pub border_style: TableBorderStyle,
}

/// Visual grid placement for one cell inside a [`TableBlock`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableCellPlacement {
    pub row_index: usize,
    pub cell_index: usize,
    pub visual_col: usize,
    pub colspan: usize,
    pub rowspan: usize,
}

impl TableBlock {
    /// Returns the typed columns whose nonempty body cell does not match the expected chip kind.
    pub fn cell_column_mismatches(&self, row: usize, visual_col: usize) -> Vec<usize> {
        if self.column_kinds.is_empty() {
            return Vec::new();
        }
        let (_, placements, occupancy) = self.resolve_grid();
        let Some(placement) = occupancy
            .get(row)
            .and_then(|slots| slots.get(visual_col))
            .and_then(|slot| slot.and_then(|index| placements.get(index)))
        else {
            return Vec::new();
        };
        let row = &self.rows[placement.row_index];
        if row.is_header {
            return Vec::new();
        }
        let cell = &row.cells[placement.cell_index];
        let mut actual = None;
        let mut mixed = false;
        for block in &cell.blocks {
            let Some(content) = block.kind.inline_content() else {
                mixed = true;
                break;
            };
            if content.text.trim().is_empty() {
                continue;
            }
            let [entry] = content.objects.as_slice() else {
                mixed = true;
                break;
            };
            if content.text.trim() != "\u{fffc}" || actual.is_some() {
                mixed = true;
                break;
            }
            actual = match &entry.object {
                InlineObject::Custom { kind, data } if kind.as_ref() == PLACEHOLDER_KIND => {
                    data.as_json().ok().and_then(|json| {
                        json.get("kind")
                            .and_then(serde_json::Value::as_str)
                            .and_then(PlaceholderKind::from_name)
                    })
                }
                InlineObject::SmartChip {
                    kind: ChipKind::Date,
                    ..
                } => Some(PlaceholderKind::Date),
                InlineObject::SmartChip {
                    kind: ChipKind::Person,
                    ..
                } => Some(PlaceholderKind::Person),
                InlineObject::SmartChip {
                    kind: ChipKind::Document,
                    ..
                } => Some(PlaceholderKind::File),
                _ => None,
            };
            if actual.is_none() {
                mixed = true;
                break;
            }
        }
        if actual.is_none() && !mixed {
            return Vec::new();
        }
        self.column_kinds
            .range(placement.visual_col..placement.visual_col + placement.colspan)
            .filter_map(|(&column, &expected)| {
                (mixed || actual != Some(expected)).then_some(column)
            })
            .collect()
    }

    /// Returns the number of visual grid columns spanned by this table.
    pub fn grid_col_count(&self) -> usize {
        let row_count = self.rows.len();
        let mut occupied: Vec<Vec<bool>> = Vec::with_capacity(row_count);
        let mut max_cols = self.columns.len();

        for (row_index, row) in self.rows.iter().enumerate() {
            if occupied.len() <= row_index {
                occupied.push(Vec::new());
            }
            let mut visual_col = 0usize;
            for cell in &row.cells {
                while occupied
                    .get(row_index)
                    .and_then(|slots| slots.get(visual_col))
                    .copied()
                    .unwrap_or(false)
                {
                    visual_col += 1;
                }
                let colspan = cell.colspan.max(1) as usize;
                let rowspan =
                    (cell.rowspan.max(1) as usize).min(row_count.saturating_sub(row_index));
                let end_col = visual_col + colspan;
                max_cols = max_cols.max(end_col);
                for span_row in row_index..(row_index + rowspan) {
                    while occupied.len() <= span_row {
                        occupied.push(Vec::new());
                    }
                    if occupied[span_row].len() < end_col {
                        occupied[span_row].resize(end_col, false);
                    }
                    for slot in &mut occupied[span_row][visual_col..end_col] {
                        *slot = true;
                    }
                }
                visual_col = end_col;
            }
        }
        max_cols.max(1)
    }

    /// Computes visual grid placements for every stored [`TableCell`] and an occupancy matrix
    /// mapping `(row, visual_col)` to the index into the returned placements vector.
    pub fn resolve_grid(&self) -> (usize, Vec<TableCellPlacement>, Vec<Vec<Option<usize>>>) {
        let row_count = self.rows.len();
        let mut max_cols = self.columns.len().max(1);
        let mut occupancy: Vec<Vec<Option<usize>>> =
            (0..row_count).map(|_| vec![None; max_cols]).collect();
        let mut placements = Vec::with_capacity(self.rows.iter().map(|row| row.cells.len()).sum());

        for (row_index, row) in self.rows.iter().enumerate() {
            let mut visual_col = 0usize;
            for (cell_index, cell) in row.cells.iter().enumerate() {
                while occupancy[row_index]
                    .get(visual_col)
                    .copied()
                    .flatten()
                    .is_some()
                {
                    visual_col += 1;
                }
                let colspan = cell.colspan.max(1) as usize;
                let rowspan = (cell.rowspan.max(1) as usize).min(row_count - row_index);
                let end_col = visual_col + colspan;
                if end_col > max_cols {
                    max_cols = end_col;
                }
                let placement_index = placements.len();
                placements.push(TableCellPlacement {
                    row_index,
                    cell_index,
                    visual_col,
                    colspan,
                    rowspan,
                });
                for row_slots in occupancy.iter_mut().skip(row_index).take(rowspan) {
                    if row_slots.len() < end_col {
                        row_slots.resize(end_col, None);
                    }
                    for slot in &mut row_slots[visual_col..end_col] {
                        *slot = Some(placement_index);
                    }
                }
                visual_col = end_col;
            }
        }

        for row_slots in &mut occupancy {
            if row_slots.len() < max_cols {
                row_slots.resize(max_cols, None);
            }
        }

        (max_cols, placements, occupancy)
    }

    /// Returns the [`TableCellPlacement`] for the stored `(row_index, cell_index)` cell.
    pub fn placement_for_stored_cell(
        &self,
        row_index: usize,
        cell_index: usize,
    ) -> Option<TableCellPlacement> {
        let (_, placements, _) = self.resolve_grid();
        placements.into_iter().find(|placement| {
            placement.row_index == row_index && placement.cell_index == cell_index
        })
    }
}
