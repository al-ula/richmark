use super::super::paragraphs::split_table_row_ranges;
use super::super::tables::{
    find_markdown_table_containing, table_column_at_offset, table_pipe_positions,
};
use gpui_rich::model::edit::{GridCommand, TableTarget};
use gpui_rich::model::source::{SourceBuffer, SourceEdit};
use gpui_rich::model::style::TextAlign;

pub(super) fn plan_markdown_grid_edit(
    source: &SourceBuffer,
    target_line: usize,
    selection_start: usize,
    command: &GridCommand,
) -> Option<Vec<SourceEdit>> {
    let (table_start, table_end, col_count) = find_markdown_table_containing(source, target_line)?;
    match command {
        GridCommand::InsertRow { target, after } => {
            let header_range = source.lines().get(table_start)?;
            let header_text = source.text().get(header_range.clone())?;
            let indent = &header_text[..header_text.len() - header_text.trim_start().len()];
            let mut row_text = String::from(indent);
            row_text.push('|');
            for _ in 0..col_count {
                row_text.push_str("  |");
            }
            let line_break = source.line_break_at(table_start);
            let visual_row = match *target {
                TableTarget::Rows { start, end, .. } => {
                    if *after {
                        end.saturating_sub(1)
                    } else {
                        start
                    }
                }
                TableTarget::Cells { anchor, focus, .. } => {
                    if *after {
                        anchor.0.max(focus.0)
                    } else {
                        anchor.0.min(focus.0)
                    }
                }
                _ => {
                    if target_line <= table_start + 1 {
                        0
                    } else {
                        target_line - table_start - 1
                    }
                }
            };
            let insert_line = if visual_row == 0 {
                table_start + 2
            } else {
                let row_line = table_start + 1 + visual_row;
                if *after {
                    (row_line + 1).max(table_start + 2)
                } else {
                    row_line.max(table_start + 2)
                }
            };
            if insert_line < table_end {
                let offset = source.lines().get(insert_line)?.start;
                Some(vec![SourceEdit {
                    range: offset..offset,
                    text: format!("{row_text}{line_break}"),
                }])
            } else {
                let last_end = source.lines().get(table_end - 1)?.end;
                Some(vec![SourceEdit {
                    range: last_end..last_end,
                    text: format!("{line_break}{row_text}"),
                }])
            }
        }
        GridCommand::DeleteRows { target } => {
            let visual_row = match *target {
                TableTarget::Rows { start, .. } => start,
                TableTarget::Cells { anchor, focus, .. } => anchor.0.min(focus.0),
                _ => {
                    if target_line <= table_start + 1 {
                        return None;
                    }
                    target_line - table_start - 1
                }
            };
            if visual_row == 0 {
                return None;
            }
            let row_line = table_start + 1 + visual_row;
            if row_line < table_start + 2 || row_line >= table_end {
                return None;
            }
            let line_range = source.lines().get(row_line)?.clone();
            let delete_range = if let Some(next) = source.lines().get(row_line + 1) {
                line_range.start..next.start
            } else if let Some(prev) = row_line
                .checked_sub(1)
                .and_then(|prev| source.lines().get(prev))
            {
                prev.end..line_range.end
            } else {
                line_range
            };
            Some(vec![SourceEdit {
                range: delete_range,
                text: String::new(),
            }])
        }
        GridCommand::InsertColumn { target, after } => {
            let col_index = match *target {
                TableTarget::Columns { start, end, .. } => {
                    if *after {
                        end.saturating_sub(1)
                    } else {
                        start
                    }
                }
                TableTarget::Cells { anchor, focus, .. } => {
                    if *after {
                        anchor.1.max(focus.1)
                    } else {
                        anchor.1.min(focus.1)
                    }
                }
                _ => table_column_at_offset(source, target_line, selection_start),
            }
            .min(col_count.saturating_sub(1));
            let insert_col = if *after { col_index + 1 } else { col_index };
            let mut edits = Vec::new();
            for line_index in table_start..table_end {
                let line_range = source.lines().get(line_index)?;
                let line_text = source.text().get(line_range.clone())?;
                let pipes = table_pipe_positions(line_text, line_range.start);
                let is_sep = line_index == table_start + 1;
                let cell_snippet = if is_sep { " --- |" } else { "  |" };
                let insert_at = if let Some(&pipe_offset) = pipes.get(insert_col) {
                    pipe_offset + 1
                } else {
                    line_range.end
                };
                let text = if pipes.get(insert_col).is_some() || line_text.trim_end().ends_with('|')
                {
                    cell_snippet.to_owned()
                } else {
                    format!(" |{cell_snippet}")
                };
                edits.push(SourceEdit {
                    range: insert_at..insert_at,
                    text,
                });
            }
            Some(edits)
        }
        GridCommand::DeleteColumns { target } => {
            if col_count <= 1 {
                return None;
            }
            let col_index = match *target {
                TableTarget::Columns { start, .. } => start,
                TableTarget::Cells { anchor, focus, .. } => anchor.1.min(focus.1),
                _ => table_column_at_offset(source, target_line, selection_start),
            }
            .min(col_count - 1);
            let mut edits = Vec::new();
            for line_index in table_start..table_end {
                let line_range = source.lines().get(line_index)?;
                let line_text = source.text().get(line_range.clone())?;
                let pipes = table_pipe_positions(line_text, line_range.start);
                if let (Some(&left), Some(&right)) =
                    (pipes.get(col_index), pipes.get(col_index + 1))
                {
                    edits.push(SourceEdit {
                        range: left + 1..right + 1,
                        text: String::new(),
                    });
                }
            }
            (!edits.is_empty()).then_some(edits)
        }
        GridCommand::SetColumnAlign { target, align } => {
            let col_index = match *target {
                TableTarget::Columns { start, .. } => start,
                TableTarget::Cells { anchor, focus, .. } => anchor.1.min(focus.1),
                _ => table_column_at_offset(source, target_line, selection_start),
            }
            .min(col_count.saturating_sub(1));
            let sep_line = table_start + 1;
            let sep_range = source.lines().get(sep_line)?;
            let sep_text = source.text().get(sep_range.clone())?;
            let sep_cells = split_table_row_ranges(sep_text, sep_range.start);
            let target_cell = sep_cells.get(col_index)?.clone();
            let marker = match align {
                TextAlign::Center => ":---:",
                TextAlign::Right => "---:",
                TextAlign::Left | TextAlign::Justify => "---",
            };
            Some(vec![SourceEdit {
                range: target_cell,
                text: marker.to_owned(),
            }])
        }
        GridCommand::DeleteTable { .. } => {
            let start = source.lines().get(table_start)?.start;
            let end = if let Some(next_line) = source.lines().get(table_end) {
                next_line.start
            } else if let Some(prev_line) = table_start
                .checked_sub(1)
                .and_then(|prev| source.lines().get(prev))
            {
                let last_end = source.lines().get(table_end - 1)?.end;
                return Some(vec![SourceEdit {
                    range: prev_line.end..last_end,
                    text: String::new(),
                }]);
            } else {
                source.lines().get(table_end - 1)?.end
            };
            Some(vec![SourceEdit {
                range: start..end,
                text: String::new(),
            }])
        }
        _ => None,
    }
}
