//! Context-aware right-click menu with submenus for the active Richmark document editor.

use crate::pickers::footnote::OpenFootnotePicker;
use crate::pickers::media::{OpenImagePicker, OpenLinkPicker};
use crate::pickers::table::OpenTablePicker;
use crate::slash_commands::InsertCodeBlock;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{ClipboardItem, Context, Entity, Window};
use gpui_rich::gpui::view::{HitTargetKind, HitTestPoint, RichDocumentView};
use gpui_rich::model::block::{ListKind, NumberStyle};
use gpui_rich::model::command::{MarkKind, MoveDirection, MoveUnit, RichCommand};
use gpui_rich::model::edit::{GridCommand, TableTarget};
use gpui_rich::model::extensions::equation::InsertEquationBlock;
use gpui_rich::model::extensions::mermaid::{InsertFlowchartDiagram, InsertMermaidDiagram};
use gpui_rich::model::inline::InlineObject;
use gpui_rich::model::query::SelectionState;
use gpui_rich::model::selection::{DocumentSelection, PathSegment};
use gpui_rich::model::style::TextAlign;

/// Populates a compact, context-aware [`PopupMenu`] with submenus for right-clicks inside `document_view`.
pub fn build_editor_context_menu(
    mut menu: PopupMenu,
    document_view: &Entity<RichDocumentView>,
    window: &mut Window,
    context: &mut Context<PopupMenu>,
) -> PopupMenu {
    let view = document_view.read(context);
    let editing = view.policy().editing.enabled;
    let disabled_commands = view.disabled_commands().clone();
    let allows = |command_id: &str| !disabled_commands.contains(command_id);
    let pointer = window.mouse_position();
    let hit = view.query(HitTestPoint(pointer));
    let has_selection = matches!(
        view.query(SelectionState).selection,
        Some(DocumentSelection::Text { anchor, focus, .. }) if anchor != focus
    );

    let mut table_target: Option<(gpui_rich::model::block::BlockId, usize, usize)> = None;
    if let Some(hit_info) = hit.as_ref()
        && let Some(pos) = hit_info.pos.as_ref()
    {
        for segment in &pos.path {
            if let PathSegment::TableCell { table_id, row, col } = *segment {
                table_target = Some((table_id, row, col));
                break;
            }
        }
    }

    // 1. Target-specific top section: Link, Image, or Table submenu
    if let Some(hit_info) = hit.as_ref() {
        match &hit_info.kind {
            HitTargetKind::Link { block_id, url } => {
                let href = url.clone();
                let open_href = href.clone();
                let copy_href = href;
                let block_id = *block_id;
                let link_range = hit_info.pos.as_ref().and_then(|pos| {
                    let inline = view
                        .document()
                        .find_block(block_id)?
                        .kind()
                        .inline_content()?;
                    inline
                        .link_range_at(pos.offset, Some(url.as_str()))
                        .map(|(range, _)| range)
                });
                let mut added_link_item = false;
                if allows("rich.navigation.open_link") {
                    menu = menu.item(rich_item("Open Link", document_view, move || {
                        RichCommand::OpenLink(open_href.clone())
                    }));
                    added_link_item = true;
                }
                if allows("rich.clipboard.copy") {
                    menu = menu.item(PopupMenuItem::new("Copy Link Address").on_click(
                        move |_, _window, application| {
                            application
                                .write_to_clipboard(ClipboardItem::new_string(copy_href.clone()));
                        },
                    ));
                    added_link_item = true;
                }
                if editing
                    && allows("rich.format.update_link_range")
                    && let Some(range) = link_range
                {
                    menu = menu.item(rich_item("Unlink", document_view, move || {
                        RichCommand::UpdateLinkRange {
                            block_id,
                            range: range.clone(),
                            text: None,
                            target: None,
                        }
                    }));
                    added_link_item = true;
                }
                if added_link_item {
                    menu = menu.separator();
                }
            }
            _ => {
                if editing
                    && allows("rich.edit.delete_inline_object")
                    && let Some(pos) = hit_info.pos.as_ref()
                    && let Some(block_id) = pos.leaf_block_id()
                    && let Some(entry) = view
                        .document()
                        .find_block(block_id)
                        .and_then(|block| block.kind().inline_content())
                        .and_then(|inline| {
                            inline.objects.iter().find(|entry| {
                                matches!(entry.object, InlineObject::Image { .. })
                                    && (entry.byte_offset == pos.offset
                                        || entry.byte_offset
                                            + gpui_rich::model::inline::OBJECT_REPLACEMENT_UTF8_LEN
                                            == pos.offset)
                            })
                        })
                {
                    let object_id = entry.id;
                    menu = menu
                        .item(rich_item("Delete Image", document_view, move || {
                            RichCommand::DeleteInlineObject {
                                block_id,
                                object_id,
                            }
                        }))
                        .separator();
                }
            }
        }
    }

    if editing && let Some((table_id, row, col)) = table_target {
        let can_insert_row = allows("rich.grid.insert_row");
        let can_delete_rows = allows("rich.grid.delete_rows");
        let can_insert_col = allows("rich.grid.insert_column");
        let can_delete_cols = allows("rich.grid.delete_columns");
        let can_align_col = allows("rich.grid.set_column_align");
        let can_delete_table = allows("rich.grid.delete_table");
        if can_insert_row
            || can_delete_rows
            || can_insert_col
            || can_delete_cols
            || can_align_col
            || can_delete_table
        {
            let table_view = document_view.clone();
            menu = menu
                .submenu("Table", window, context, move |mut sub, _, _| {
                    let mut has_prev = false;
                    if can_insert_row {
                        sub = sub
                            .item(rich_item("Insert Row Above", &table_view, move || {
                                RichCommand::Grid(GridCommand::InsertRow {
                                    target: TableTarget::row(table_id, row),
                                    after: false,
                                })
                            }))
                            .item(rich_item("Insert Row Below", &table_view, move || {
                                RichCommand::Grid(GridCommand::InsertRow {
                                    target: TableTarget::row(table_id, row),
                                    after: true,
                                })
                            }));
                        has_prev = true;
                    }
                    if can_delete_rows {
                        sub = sub.item(rich_item("Remove Row", &table_view, move || {
                            RichCommand::Grid(GridCommand::DeleteRows {
                                target: TableTarget::row(table_id, row),
                            })
                        }));
                        has_prev = true;
                    }
                    if can_insert_col || can_delete_cols {
                        if has_prev {
                            sub = sub.separator();
                        }
                        if can_insert_col {
                            sub = sub
                                .item(rich_item("Insert Column Left", &table_view, move || {
                                    RichCommand::Grid(GridCommand::InsertColumn {
                                        target: TableTarget::column(table_id, col),
                                        after: false,
                                    })
                                }))
                                .item(rich_item("Insert Column Right", &table_view, move || {
                                    RichCommand::Grid(GridCommand::InsertColumn {
                                        target: TableTarget::column(table_id, col),
                                        after: true,
                                    })
                                }));
                        }
                        if can_delete_cols {
                            sub = sub.item(rich_item("Remove Column", &table_view, move || {
                                RichCommand::Grid(GridCommand::DeleteColumns {
                                    target: TableTarget::column(table_id, col),
                                })
                            }));
                        }
                        has_prev = true;
                    }
                    if can_align_col {
                        if has_prev {
                            sub = sub.separator();
                        }
                        sub = sub
                            .item(rich_item("Align Left", &table_view, move || {
                                RichCommand::Grid(GridCommand::SetColumnAlign {
                                    target: TableTarget::column(table_id, col),
                                    align: TextAlign::Left,
                                })
                            }))
                            .item(rich_item("Align Center", &table_view, move || {
                                RichCommand::Grid(GridCommand::SetColumnAlign {
                                    target: TableTarget::column(table_id, col),
                                    align: TextAlign::Center,
                                })
                            }))
                            .item(rich_item("Align Right", &table_view, move || {
                                RichCommand::Grid(GridCommand::SetColumnAlign {
                                    target: TableTarget::column(table_id, col),
                                    align: TextAlign::Right,
                                })
                            }));
                        has_prev = true;
                    }
                    if can_delete_table {
                        if has_prev {
                            sub = sub.separator();
                        }
                        sub = sub.item(rich_item("Delete Table", &table_view, move || {
                            RichCommand::Grid(GridCommand::DeleteTable {
                                target: TableTarget::table(table_id),
                            })
                        }));
                    }
                    sub
                })
                .separator();
        }
    }

    // 2. Clipboard & selection section
    let can_copy = allows("rich.clipboard.copy");
    let can_delete = allows("rich.edit.delete");
    let can_paste_text = allows("rich.clipboard.paste_text");
    let can_select_all = allows("rich.selection.select_all");
    let mut has_clipboard_section = false;
    if editing && has_selection && can_copy && can_delete {
        let cut_view = document_view.clone();
        menu = menu.item(
            PopupMenuItem::new("Cut").on_click(move |_, _window, application| {
                cut_view.update(application, |editor, cx| {
                    editor.dispatch_command(RichCommand::CopySelection, cx);
                    editor.dispatch_command(
                        RichCommand::Delete {
                            direction: MoveDirection::Backward,
                            unit: MoveUnit::Grapheme,
                        },
                        cx,
                    );
                });
            }),
        );
        has_clipboard_section = true;
    }
    if has_selection && can_copy {
        menu = menu.item(rich_item("Copy", document_view, || {
            RichCommand::CopySelection
        }));
        has_clipboard_section = true;
    }
    if editing && can_paste_text {
        let paste_view = document_view.clone();
        let paste_plain_view = document_view.clone();
        menu = menu
            .item(
                PopupMenuItem::new("Paste").on_click(move |_, _window, application| {
                    let text = application
                        .read_from_clipboard()
                        .and_then(|item| item.text().map(|value| value.to_string()));
                    if let Some(text) = text {
                        paste_view.update(application, |editor, cx| {
                            editor.dispatch_command(RichCommand::PasteText(text), cx);
                        });
                    }
                }),
            )
            .item(PopupMenuItem::new("Paste Plain Text").on_click(
                move |_, _window, application| {
                    let text = application
                        .read_from_clipboard()
                        .and_then(|item| item.text().map(|value| value.to_string()));
                    if let Some(text) = text {
                        paste_plain_view.update(application, |editor, cx| {
                            editor.dispatch_command(RichCommand::PasteText(text), cx);
                        });
                    }
                },
            ));
        has_clipboard_section = true;
    }
    if can_select_all {
        menu = menu.item(rich_item("Select All", document_view, || {
            RichCommand::SelectAll
        }));
        has_clipboard_section = true;
    }

    // 3. Submenus: Format, Turn Into, Insert
    if editing {
        let can_marks = allows("rich.format.toggle_mark");
        let can_link = allows("richmark.link.open_picker") && allows("richmark.insert_link");
        let can_clear = allows("rich.format.clear_formatting");
        let show_format = has_selection && (can_marks || can_link || can_clear);

        let can_heading = allows("rich.format.set_heading");
        let can_list = allows("rich.format.toggle_list");
        let can_blockquote = allows("rich.format.toggle_blockquote");
        let can_code_block_toggle = allows("rich.format.toggle_code_block");
        let show_turn_into = table_target.is_none()
            && (can_heading || can_list || can_blockquote || can_code_block_toggle);

        let can_table = allows("richmark.table.open_picker") && allows("rich.table.insert");
        let can_insert_code = allows("richmark.insert_code_block");
        let can_equation = allows("equation.insert_block");
        let can_mermaid = allows("mermaid.insert");
        let can_flowchart = allows("flowchart.insert");
        let can_image = allows("richmark.image.open_picker") && allows("richmark.insert_image");
        let can_footnote = allows("richmark.footnote.open_picker");
        let can_hr = allows("rich.edit.insert_horizontal_rule");
        let show_insert = table_target.is_none()
            && (can_table
                || can_insert_code
                || can_equation
                || can_mermaid
                || can_flowchart
                || can_image
                || can_link
                || can_footnote
                || can_hr);

        if has_clipboard_section && (show_format || show_turn_into || show_insert) {
            menu = menu.separator();
        }

        if show_format {
            let fmt_view = document_view.clone();
            menu = menu.submenu("Format", window, context, move |mut sub, _, _| {
                if can_marks {
                    sub = sub
                        .item(rich_item("Bold", &fmt_view, || {
                            RichCommand::ToggleMark(MarkKind::Bold)
                        }))
                        .item(rich_item("Italic", &fmt_view, || {
                            RichCommand::ToggleMark(MarkKind::Italic)
                        }))
                        .item(rich_item("Strikethrough", &fmt_view, || {
                            RichCommand::ToggleMark(MarkKind::Strikethrough)
                        }))
                        .item(rich_item("Inline Code", &fmt_view, || {
                            RichCommand::ToggleMark(MarkKind::InlineCode)
                        }));
                    if can_link || can_clear {
                        sub = sub.separator();
                    }
                }
                if can_link {
                    let link_view = fmt_view.clone();
                    sub = sub.item(PopupMenuItem::new("Link…").on_click(
                        move |_, _window, application| {
                            link_view.update(application, |editor, cx| {
                                editor.dispatch_extension_command(OpenLinkPicker, cx);
                            });
                        },
                    ));
                }
                if can_clear {
                    sub = sub.item(rich_item("Clear Formatting", &fmt_view, || {
                        RichCommand::ClearFormatting
                    }));
                }
                sub
            });
        }

        if show_turn_into {
            let turn_view = document_view.clone();
            menu = menu.submenu("Turn Into", window, context, move |mut sub, _, _| {
                let mut has_prev = false;
                if can_heading {
                    sub = sub
                        .item(rich_item("Paragraph", &turn_view, || {
                            RichCommand::SetHeading(None)
                        }))
                        .item(rich_item("Heading 1", &turn_view, || {
                            RichCommand::SetHeading(Some(1))
                        }))
                        .item(rich_item("Heading 2", &turn_view, || {
                            RichCommand::SetHeading(Some(2))
                        }))
                        .item(rich_item("Heading 3", &turn_view, || {
                            RichCommand::SetHeading(Some(3))
                        }))
                        .item(rich_item("Heading 4", &turn_view, || {
                            RichCommand::SetHeading(Some(4))
                        }))
                        .item(rich_item("Heading 5", &turn_view, || {
                            RichCommand::SetHeading(Some(5))
                        }))
                        .item(rich_item("Heading 6", &turn_view, || {
                            RichCommand::SetHeading(Some(6))
                        }));
                    has_prev = true;
                }
                if can_list {
                    if has_prev {
                        sub = sub.separator();
                    }
                    sub = sub
                        .item(rich_item("Bullet List", &turn_view, || {
                            RichCommand::ToggleList(ListKind::Bullet)
                        }))
                        .item(rich_item("Ordered List", &turn_view, || {
                            RichCommand::ToggleList(ListKind::Ordered(NumberStyle::Decimal))
                        }))
                        .item(rich_item("Checklist", &turn_view, || {
                            RichCommand::ToggleList(ListKind::Checklist)
                        }));
                    has_prev = true;
                }
                if can_blockquote || can_code_block_toggle {
                    if has_prev {
                        sub = sub.separator();
                    }
                    if can_blockquote {
                        sub = sub.item(rich_item("Blockquote", &turn_view, || {
                            RichCommand::ToggleBlockquote
                        }));
                    }
                    if can_code_block_toggle {
                        sub = sub.item(rich_item("Code Block", &turn_view, || {
                            RichCommand::ToggleCodeBlock
                        }));
                    }
                }
                sub
            });
        }

        if show_insert {
            let ins_view = document_view.clone();
            menu = menu.submenu("Insert", window, context, move |mut sub, _, _| {
                let mut has_block_inserts = false;
                if can_table {
                    sub = sub.item(ext_item("Table…", &ins_view, OpenTablePicker::default));
                    has_block_inserts = true;
                }
                if can_insert_code {
                    sub = sub.item(ext_item("Code Block", &ins_view, || {
                        InsertCodeBlock::new(None)
                    }));
                    has_block_inserts = true;
                }
                if can_equation {
                    sub = sub.item(ext_item("Equation Block", &ins_view, || {
                        InsertEquationBlock::new("")
                    }));
                    has_block_inserts = true;
                }
                if can_mermaid {
                    sub = sub.item(ext_item("Mermaid Diagram", &ins_view, || {
                        InsertMermaidDiagram::new("graph TD\n    A --> B")
                    }));
                    has_block_inserts = true;
                }
                if can_flowchart {
                    sub = sub.item(ext_item("Flowchart", &ins_view, || {
                        InsertFlowchartDiagram {
                            source: "st=>start: Start\ne=>end: End\nst->e".to_owned(),
                        }
                    }));
                    has_block_inserts = true;
                }
                if has_block_inserts && (can_image || can_link || can_footnote || can_hr) {
                    sub = sub.separator();
                }
                if can_image {
                    sub = sub.item(ext_item("Image…", &ins_view, || OpenImagePicker));
                }
                if can_link {
                    sub = sub.item(ext_item("Link…", &ins_view, || OpenLinkPicker));
                }
                if can_footnote {
                    sub = sub.item(ext_item(
                        "Footnote…",
                        &ins_view,
                        OpenFootnotePicker::default,
                    ));
                }
                if can_hr {
                    sub = sub.item(rich_item("Horizontal Rule", &ins_view, || {
                        RichCommand::InsertHorizontalRule
                    }));
                }
                sub
            });
        }
    }

    menu
}

fn rich_item(
    label: &'static str,
    view: &Entity<RichDocumentView>,
    build_command: impl Fn() -> RichCommand + 'static,
) -> PopupMenuItem {
    let target_view = view.clone();
    PopupMenuItem::new(label).on_click(move |_, _window, application| {
        let command = build_command();
        target_view.update(application, |editor, cx| {
            editor.dispatch_command(command, cx);
        });
    })
}

fn ext_item<C>(
    label: &'static str,
    view: &Entity<RichDocumentView>,
    build_command: impl Fn() -> C + 'static,
) -> PopupMenuItem
where
    C: gpui_rich::model::command::ExtensionCommand + 'static,
{
    let target_view = view.clone();
    PopupMenuItem::new(label).on_click(move |_, _window, application| {
        let command = build_command();
        target_view.update(application, |editor, cx| {
            editor.dispatch_extension_command(command, cx);
        });
    })
}
