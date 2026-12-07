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
                menu = menu
                    .item(rich_item("Open Link", document_view, move || {
                        RichCommand::OpenLink(open_href.clone())
                    }))
                    .item(PopupMenuItem::new("Copy Link Address").on_click(
                        move |_, _window, application| {
                            application
                                .write_to_clipboard(ClipboardItem::new_string(copy_href.clone()));
                        },
                    ));
                if editing && let Some(range) = link_range {
                    menu = menu.item(rich_item("Unlink", document_view, move || {
                        RichCommand::UpdateLinkRange {
                            block_id,
                            range: range.clone(),
                            text: None,
                            target: None,
                        }
                    }));
                }
                menu = menu.separator();
            }
            _ => {
                if editing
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
        let table_view = document_view.clone();
        menu = menu
            .submenu("Table", window, context, move |sub, _, _| {
                sub.item(rich_item("Insert Row Above", &table_view, move || {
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
                }))
                .item(rich_item("Remove Row", &table_view, move || {
                    RichCommand::Grid(GridCommand::DeleteRows {
                        target: TableTarget::row(table_id, row),
                    })
                }))
                .separator()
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
                }))
                .item(rich_item("Remove Column", &table_view, move || {
                    RichCommand::Grid(GridCommand::DeleteColumns {
                        target: TableTarget::column(table_id, col),
                    })
                }))
                .separator()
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
                }))
                .separator()
                .item(rich_item("Delete Table", &table_view, move || {
                    RichCommand::Grid(GridCommand::DeleteTable {
                        target: TableTarget::table(table_id),
                    })
                }))
            })
            .separator();
    }

    // 2. Clipboard & selection section
    if editing && has_selection {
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
    }
    if has_selection {
        menu = menu.item(rich_item("Copy", document_view, || {
            RichCommand::CopySelection
        }));
    }
    if editing {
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
    }
    menu = menu.item(rich_item("Select All", document_view, || {
        RichCommand::SelectAll
    }));

    // 3. Submenus: Format, Turn Into, Insert
    if editing {
        menu = menu.separator();

        if has_selection {
            let fmt_view = document_view.clone();
            menu = menu.submenu("Format", window, context, move |sub, _, _| {
                let link_view = fmt_view.clone();
                sub.item(rich_item("Bold", &fmt_view, || {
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
                }))
                .separator()
                .item(
                    PopupMenuItem::new("Link…").on_click(move |_, _window, application| {
                        link_view.update(application, |editor, cx| {
                            editor.dispatch_extension_command(OpenLinkPicker, cx);
                        });
                    }),
                )
                .item(rich_item("Clear Formatting", &fmt_view, || {
                    RichCommand::ClearFormatting
                }))
            });
        }

        if table_target.is_none() {
            let turn_view = document_view.clone();
            menu = menu.submenu("Turn Into", window, context, move |sub, _, _| {
                sub.item(rich_item("Paragraph", &turn_view, || {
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
                }))
                .separator()
                .item(rich_item("Bullet List", &turn_view, || {
                    RichCommand::ToggleList(ListKind::Bullet)
                }))
                .item(rich_item("Ordered List", &turn_view, || {
                    RichCommand::ToggleList(ListKind::Ordered(NumberStyle::Decimal))
                }))
                .item(rich_item("Checklist", &turn_view, || {
                    RichCommand::ToggleList(ListKind::Checklist)
                }))
                .separator()
                .item(rich_item("Blockquote", &turn_view, || {
                    RichCommand::ToggleBlockquote
                }))
                .item(rich_item("Code Block", &turn_view, || {
                    RichCommand::ToggleCodeBlock
                }))
            });

            let ins_view = document_view.clone();
            menu = menu.submenu("Insert", window, context, move |sub, _, _| {
                sub.item(ext_item("Table…", &ins_view, OpenTablePicker::default))
                    .item(ext_item("Code Block", &ins_view, || {
                        InsertCodeBlock::new(None)
                    }))
                    .item(ext_item("Equation Block", &ins_view, || {
                        InsertEquationBlock::new("")
                    }))
                    .item(ext_item("Mermaid Diagram", &ins_view, || {
                        InsertMermaidDiagram::new("graph TD\n    A --> B")
                    }))
                    .item(ext_item("Flowchart", &ins_view, || {
                        InsertFlowchartDiagram {
                            source: "st=>start: Start\ne=>end: End\nst->e".to_owned(),
                        }
                    }))
                    .separator()
                    .item(ext_item("Image…", &ins_view, || OpenImagePicker))
                    .item(ext_item("Link…", &ins_view, || OpenLinkPicker))
                    .item(ext_item(
                        "Footnote…",
                        &ins_view,
                        OpenFootnotePicker::default,
                    ))
                    .item(rich_item("Horizontal Rule", &ins_view, || {
                        RichCommand::InsertHorizontalRule
                    }))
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
