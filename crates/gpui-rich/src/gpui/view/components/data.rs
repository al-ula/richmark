use super::*;

pub(crate) fn build_dropdown_options(
    popover: &ActiveSmartChipPopover,
    view: gpui_kit::Entity<RichDocumentView>,
    theme: &RichTheme,
    zoom: f32,
    custom_renderer: Option<&DropdownMenuRenderer>,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) -> Option<(gpui_kit::AnyElement, usize, bool)> {
    let (selected_id, options, can_choose) = {
        let this = view.read(cx);
        let (_, selected_id, options) =
            dropdown_options_for_inline(&this.document, popover.block_id, popover.object_id)?;
        let editing = this.policy.editing;
        (selected_id, options, editing.enabled && editing.components)
    };
    let option_count = options.len();
    if let Some(renderer) = custom_renderer {
        let snapshot = DropdownMenuSnapshot {
            block_id: popover.block_id,
            object_id: popover.object_id,
            selected_option_id: &selected_id,
            options: &options,
            can_choose,
            view,
            theme,
            zoom,
        };
        return Some((renderer(&snapshot, window, cx), option_count, true));
    }
    let hover_bg = theme.ui.item_hover_background;
    let selected_bg = theme.ui.item_selected_background;
    let selected_fg = theme.ui.item_selected_foreground;
    let pad_sm = theme.ui.spacing_sm;
    let pad_xs = theme.ui.spacing_xs;
    let mut menu = gpui_kit::div()
        .id("rich-dropdown-options")
        .p(gpui_kit::px((pad_sm * 0.75).max(4.0)))
        .font_family(theme.ui.font_family.clone())
        .text_size(gpui_kit::px(theme.ui.text_sm))
        .rounded(gpui_kit::px(theme.ui.popover_radius))
        .bg(theme.ui.popover_background)
        .border_1()
        .border_color(theme.ui.popover_border)
        .shadow(theme.ui.popover_shadow.clone())
        .flex()
        .max_h(gpui_kit::px(240.0))
        .overflow_y_scroll()
        .flex_col()
        .gap(gpui_kit::px((pad_xs * 0.5).max(2.0)));
    for option in options {
        let selected = option.id == selected_id;
        let view_for_option = view.clone();
        let block_id = popover.block_id;
        let object_id = popover.object_id;
        let option_id = option.id.clone();
        let row = gpui_kit::base::Button::new(format!("rich-dropdown-option-{}", option.id))
            .focusable(false)
            .selected(selected)
            .disabled(!can_choose)
            .w_full()
            .justify_start()
            .px(gpui_kit::px(pad_sm))
            .py(gpui_kit::px((pad_xs * 1.25).max(4.0)))
            .rounded(gpui_kit::px(theme.ui.control_radius))
            .text_size(gpui_kit::px(theme.ui.text_sm))
            .text_color(theme.canvas.text)
            .styles(move |styles| {
                styles
                    .selected(move |style| style.bg(selected_bg).text_color(selected_fg))
                    .disabled(|style| style.opacity(0.65))
            })
            .hover(
                move |style| {
                    if selected { style } else { style.bg(hover_bg) }
                },
            )
            .when(can_choose, |button| button.cursor_pointer())
            .on_click(move |_, _, cx| {
                view_for_option.update(cx, |this, cx| {
                    this.dispatch_command(
                        RichCommand::Component(ComponentCommand::SelectDropdownOption {
                            block_id,
                            object_id,
                            option_id: option_id.clone(),
                        }),
                        cx,
                    );
                    this.dismiss_chip_popover(cx);
                });
            })
            .child(option.label);
        menu = menu.child(row);
    }
    Some((menu.into_any_element(), option_count, false))
}

fn dropdown_options_for_inline(
    document: &Document,
    block_id: BlockId,
    object_id: InlineObjectId,
) -> Option<(String, String, Vec<DropdownOption>)> {
    let block = document.find_block(block_id)?;
    let entry = block
        .kind
        .inline_content()?
        .objects
        .iter()
        .find(|entry| entry.id == object_id)?;
    let InlineObject::Custom { kind, data } = &entry.object else {
        return None;
    };
    if kind.as_ref() != DROPDOWN_KIND {
        return None;
    }
    let json = data.to_json().ok()?;
    let definition_id = json.get("definition_id")?.as_str()?.to_owned();
    let selected_id = json.get("selected_option_id")?.as_str()?.to_owned();
    let definition = document.components.dropdowns.get(&definition_id)?;
    Some((definition_id, selected_id, definition.options.clone()))
}

pub(super) fn valid_inline_offset(document: &Document, block_id: BlockId, offset: usize) -> bool {
    document
        .find_block(block_id)
        .and_then(|block| block.kind.inline_content())
        .is_some_and(|content| {
            offset <= content.text.len() && content.text.is_char_boundary(offset)
        })
}

pub(super) fn object_data(object: &InlineObject) -> serde_json::Value {
    match object {
        InlineObject::Custom { data, .. } => data.to_json().unwrap_or(serde_json::Value::Null),
        _ => serde_json::Value::Null,
    }
}

pub(super) fn selected_dropdown_objects(
    document: &Document,
    definition: &str,
    option: &str,
) -> Vec<(BlockId, InlineObjectId, InlineObject)> {
    let mut selected = Vec::new();
    for block in &document.blocks {
        collect_dropdowns(block, definition, option, &mut selected);
    }
    selected
}

fn collect_dropdowns(
    block: &BlockNode,
    definition: &str,
    option: &str,
    out: &mut Vec<(BlockId, InlineObjectId, InlineObject)>,
) {
    match &block.kind {
        BlockKind::Text { content, .. } => {
            for entry in &content.objects {
                if let InlineObject::Custom { kind, data } = &entry.object
                    && let Ok(value) = data.to_json()
                    && kind.as_ref() == DROPDOWN_KIND
                    && value
                        .get("definition_id")
                        .and_then(serde_json::Value::as_str)
                        == Some(definition)
                    && value
                        .get("selected_option_id")
                        .and_then(serde_json::Value::as_str)
                        == Some(option)
                {
                    out.push((block.id, entry.id, entry.object.clone()));
                }
            }
        }
        BlockKind::Container { children, .. } => {
            for child in children {
                collect_dropdowns(child, definition, option, out);
            }
        }
        BlockKind::Grid { table, .. } => {
            for row in &table.rows {
                for cell in &row.cells {
                    for child in &cell.blocks {
                        collect_dropdowns(child, definition, option, out);
                    }
                }
            }
        }
        BlockKind::Leaf { .. } => {}
    }
}

pub(super) fn collect_variable_refs(
    block: &BlockNode,
    variable_id: &str,
    out: &mut Vec<(BlockId, usize)>,
) {
    match &block.kind {
        BlockKind::Text { content, .. } => {
            for entry in &content.objects {
                if let InlineObject::Custom { kind, data } = &entry.object
                    && kind.as_ref() == VARIABLE_KIND
                    && data
                        .to_json()
                        .ok()
                        .and_then(|value| {
                            value
                                .get("variable_id")
                                .and_then(serde_json::Value::as_str)
                                .map(|id| id == variable_id)
                        })
                        .unwrap_or(false)
                {
                    out.push((block.id, entry.byte_offset));
                }
            }
        }
        BlockKind::Container { children, .. } => {
            for child in children {
                collect_variable_refs(child, variable_id, out);
            }
        }
        BlockKind::Grid { table, .. } => {
            for row in &table.rows {
                for cell in &row.cells {
                    for child in &cell.blocks {
                        collect_variable_refs(child, variable_id, out);
                    }
                }
            }
        }
        BlockKind::Leaf { .. } => {}
    }
}

pub(super) fn assign_fresh_block_ids(
    document: &mut Document,
    block: &mut BlockNode,
    lists: &mut HashMap<crate::model::block::ListId, crate::model::block::ListId>,
    next_list: &mut u64,
) {
    block.id = document.alloc_block_id();
    block.version = 1;
    if let Some(mut item) = block.kind.list_item_data() {
        item.list_id = *lists.entry(item.list_id).or_insert_with(|| {
            let id = crate::model::block::ListId(*next_list);
            *next_list += 1;
            id
        });
        *block.kind.data_mut() = CustomPayload::typed(item);
    }
    match &mut block.kind {
        BlockKind::Container { children, .. } => {
            for child in children {
                assign_fresh_block_ids(document, child, lists, next_list);
            }
        }
        BlockKind::Grid { table, .. } => {
            for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
                cell.id = document.alloc_block_id();
                for child in &mut cell.blocks {
                    assign_fresh_block_ids(document, child, lists, next_list);
                }
            }
        }
        BlockKind::Text { content, .. } if !content.objects.is_empty() => {
            let mut fresh = InlineContent::empty();
            fresh.insert_content(0, content);
            *content = fresh;
        }
        _ => {}
    }
}
