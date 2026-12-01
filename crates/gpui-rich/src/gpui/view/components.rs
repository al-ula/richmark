//! Component command execution and custom inline display resolution.
use super::*;
use crate::model::components::{
    BuildingBlock, ComponentCommand, DROPDOWN_KIND, DropdownOption, PLACEHOLDER_KIND, VARIABLE_KIND,
};
use crate::model::inline::{InlineContent, InlineObject};
use crate::model::payload::CustomPayload;
use crate::model::transaction::Transaction;
use gpui_kit::{AnyElement, App, Entity, StatefulInteractiveElement, Window};
use std::rc::Rc;

/// Snapshot passed to a custom [`DropdownMenuRenderer`] overriding the default component dropdown
/// popover UI.
pub struct DropdownMenuSnapshot<'render> {
    pub block_id: BlockId,
    pub object_id: InlineObjectId,
    pub selected_option_id: &'render str,
    pub options: &'render [DropdownOption],
    pub can_choose: bool,
    pub view: Entity<RichDocumentView>,
    pub theme: &'render RichTheme,
    pub zoom: f32,
}

impl DropdownMenuSnapshot<'_> {
    /// Dispatches [`ComponentCommand::SelectDropdownOption`] and closes the dropdown popover.
    pub fn select_option(&self, option_id: String, cx: &mut App) {
        if !self.can_choose {
            return;
        }
        let block_id = self.block_id;
        let object_id = self.object_id;
        self.view.update(cx, |this, cx| {
            this.dispatch_command(
                RichCommand::Component(ComponentCommand::SelectDropdownOption {
                    block_id,
                    object_id,
                    option_id,
                }),
                cx,
            );
            this.dismiss_chip_popover(cx);
        });
    }

    /// Dismisses the active dropdown popover without modifying the document.
    pub fn dismiss(&self, cx: &mut App) {
        self.view.update(cx, |this, cx| {
            this.dismiss_chip_popover(cx);
        });
    }
}

/// Optional host callback overriding the default component dropdown menu UI.
pub type DropdownMenuRenderer =
    Rc<dyn Fn(&DropdownMenuSnapshot<'_>, &mut Window, &mut App) -> AnyElement>;

pub(super) fn execute_component_command(
    view: &mut RichDocumentView,
    command: &ComponentCommand,
    cx: &mut Context<RichDocumentView>,
) -> CommandOutcome {
    use ComponentCommand as C;
    let mut steps = Vec::new();
    match command {
        C::DefineDropdown(definition) => {
            let mut definitions = view.document.components.clone();
            definitions
                .dropdowns
                .insert(definition.id.clone(), definition.clone());
            steps.push(Step::SetComponents {
                components: definitions,
            });
        }
        C::RenameDropdownOption {
            definition_id,
            option_id,
            label,
        } => {
            let mut definitions = view.document.components.clone();
            let Some(option) = definitions
                .dropdowns
                .get_mut(definition_id)
                .and_then(|d| d.options.iter_mut().find(|o| o.id == *option_id))
            else {
                return CommandOutcome::NoOp;
            };
            if option.label == *label {
                return CommandOutcome::NoOp;
            }
            option.label = label.clone();
            steps.push(Step::SetComponents {
                components: definitions,
            });
        }
        C::ReorderDropdownOptions {
            definition_id,
            option_ids,
        } => {
            let mut definitions = view.document.components.clone();
            let Some(definition) = definitions.dropdowns.get_mut(definition_id) else {
                return CommandOutcome::NoOp;
            };
            if option_ids.len() != definition.options.len() {
                return CommandOutcome::NoOp;
            }
            let mut reordered = Vec::with_capacity(option_ids.len());
            for id in option_ids {
                let Some(option) = definition.options.iter().find(|o| o.id == *id).cloned() else {
                    return CommandOutcome::NoOp;
                };
                if reordered
                    .iter()
                    .any(|entry: &DropdownOption| entry.id == *id)
                {
                    return CommandOutcome::NoOp;
                }
                reordered.push(option);
            }
            if reordered == definition.options {
                return CommandOutcome::NoOp;
            }
            definition.options = reordered;
            steps.push(Step::SetComponents {
                components: definitions,
            });
        }
        C::RemoveDropdownOption {
            definition_id,
            option_id,
            replacement_option_id,
        } => {
            let mut definitions = view.document.components.clone();
            let Some(definition) = definitions.dropdowns.get_mut(definition_id) else {
                return CommandOutcome::NoOp;
            };
            if !definition.options.iter().any(|o| o.id == *option_id) {
                return CommandOutcome::NoOp;
            }
            let selected = selected_dropdown_objects(&view.document, definition_id, option_id);
            if !selected.is_empty() {
                let Some(replacement) = replacement_option_id else {
                    return CommandOutcome::NoOp;
                };
                if replacement == option_id
                    || !definition.options.iter().any(|o| o.id == *replacement)
                {
                    return CommandOutcome::NoOp;
                }
                for (block_id, object_id, object) in selected {
                    let mut data = object_data(&object);
                    data["selected_option_id"] = replacement.clone().into();
                    steps.push(Step::UpdateInlineObject {
                        block_id,
                        object_id,
                        object: ComponentCommand::dropdown_object(data),
                    });
                }
            }
            definition.options.retain(|o| o.id != *option_id);
            steps.push(Step::SetComponents {
                components: definitions,
            });
        }
        C::InsertDropdown {
            block_id,
            offset,
            definition_id,
            selected_option_id,
        } => {
            if view
                .document
                .components
                .dropdown_label(definition_id, selected_option_id)
                .is_none()
                || !valid_inline_offset(&view.document, *block_id, *offset)
            {
                return CommandOutcome::NoOp;
            }
            let mut content = InlineContent::empty();
            content.push_object(
                ComponentCommand::dropdown_object(ComponentCommand::dropdown_payload(
                    definition_id.clone(),
                    selected_option_id.clone(),
                )),
                Default::default(),
            );
            steps.push(Step::InsertContent {
                block_id: *block_id,
                offset: *offset,
                content,
            });
        }
        C::SelectDropdownOption {
            block_id,
            object_id,
            option_id,
        } => {
            let Some(block) = view.document.find_block(*block_id) else {
                return CommandOutcome::NoOp;
            };
            let Some(entry) = block
                .kind
                .inline_content()
                .and_then(|c| c.objects.iter().find(|e| e.id == *object_id))
            else {
                return CommandOutcome::NoOp;
            };
            let InlineObject::Custom { kind, data } = &entry.object else {
                return CommandOutcome::NoOp;
            };
            if kind.as_ref() != DROPDOWN_KIND {
                return CommandOutcome::NoOp;
            }
            let Ok(mut payload) = data.to_json() else {
                return CommandOutcome::NoOp;
            };
            let definition_id = payload
                .get("definition_id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            if view
                .document
                .components
                .dropdown_label(definition_id, option_id)
                .is_none()
            {
                return CommandOutcome::NoOp;
            }
            if payload
                .get("selected_option_id")
                .and_then(serde_json::Value::as_str)
                == Some(option_id)
            {
                return CommandOutcome::NoOp;
            }
            payload["selected_option_id"] = option_id.clone().into();
            steps.push(Step::UpdateInlineObject {
                block_id: *block_id,
                object_id: *object_id,
                object: ComponentCommand::dropdown_object(payload),
            });
        }
        C::DefineVariable(definition) => {
            let mut definitions = view.document.components.clone();
            definitions
                .variables
                .insert(definition.id.clone(), definition.clone());
            steps.push(Step::SetComponents {
                components: definitions,
            });
        }
        C::SetVariableValue { variable_id, value } => {
            let mut definitions = view.document.components.clone();
            let Some(definition) = definitions.variables.get_mut(variable_id) else {
                return CommandOutcome::NoOp;
            };
            if definition.value == *value {
                return CommandOutcome::NoOp;
            }
            definition.value = value.clone();
            steps.push(Step::SetComponents {
                components: definitions,
            });
        }
        C::RemoveVariable { variable_id } => {
            let mut definitions = view.document.components.clone();
            if definitions.variables.remove(variable_id).is_none() {
                return CommandOutcome::NoOp;
            }
            let mut references = Vec::new();
            for block in &view.document.blocks {
                collect_variable_refs(block, variable_id, &mut references);
            }
            references.sort_by(|a, b| a.0.0.cmp(&b.0.0).then_with(|| b.1.cmp(&a.1)));
            for (block_id, offset) in references {
                steps.push(Step::DeleteRange {
                    block_id,
                    range: offset..offset + '\u{fffc}'.len_utf8(),
                });
            }
            steps.push(Step::SetComponents {
                components: definitions,
            });
        }
        C::InsertVariable {
            block_id,
            offset,
            variable_id,
        } => {
            let Some(definition) = view.document.components.variables.get(variable_id) else {
                return CommandOutcome::NoOp;
            };
            if !valid_inline_offset(&view.document, *block_id, *offset) {
                return CommandOutcome::NoOp;
            }
            let mut content = InlineContent::empty();
            content.push_object(
                ComponentCommand::variable_object(ComponentCommand::variable_payload(
                    variable_id.clone(),
                    definition.value.clone(),
                )),
                Default::default(),
            );
            steps.push(Step::InsertContent {
                block_id: *block_id,
                offset: *offset,
                content,
            });
        }
        C::InsertPlaceholder {
            block_id,
            offset,
            kind,
            label,
        } => {
            if !valid_inline_offset(&view.document, *block_id, *offset) {
                return CommandOutcome::NoOp;
            }
            let mut content = InlineContent::empty();
            content.push_object(kind.object(label), Default::default());
            steps.push(Step::InsertContent {
                block_id: *block_id,
                offset: *offset,
                content,
            });
        }
        C::FillPlaceholder {
            block_id,
            object_id,
            value,
        } => {
            let Some(block) = view.document.find_block(*block_id) else {
                return CommandOutcome::NoOp;
            };
            let Some(entry) = block
                .kind
                .inline_content()
                .and_then(|c| c.objects.iter().find(|e| e.id == *object_id))
            else {
                return CommandOutcome::NoOp;
            };
            let InlineObject::Custom { kind, data } = &entry.object else {
                return CommandOutcome::NoOp;
            };
            if kind.as_ref() != PLACEHOLDER_KIND {
                return CommandOutcome::NoOp;
            }
            let Ok(mut payload) = data.to_json() else {
                return CommandOutcome::NoOp;
            };
            if payload.get("value").and_then(serde_json::Value::as_str) == Some(value) {
                return CommandOutcome::NoOp;
            }
            payload["value"] = value.clone().into();
            steps.push(Step::UpdateInlineObject {
                block_id: *block_id,
                object_id: *object_id,
                object: crate::model::components::PlaceholderKind::filled_object(payload),
            });
        }
        C::CaptureBuildingBlock { id, name, blocks } => {
            let mut components = view.document.components.clone();
            components.building_blocks.insert(
                id.clone(),
                BuildingBlock {
                    id: id.clone(),
                    name: name.clone(),
                    blocks: blocks.clone(),
                },
            );
            steps.push(Step::SetComponents { components });
        }
        C::CaptureSelectionAsBuildingBlock { id, name } => {
            let Some(fragment) = view.query(crate::model::query::SelectedFragment) else {
                return CommandOutcome::NoOp;
            };
            let blocks = fragment.to_block_nodes(&mut Document::new());
            let mut components = view.document.components.clone();
            components.building_blocks.insert(
                id.clone(),
                BuildingBlock {
                    id: id.clone(),
                    name: name.clone(),
                    blocks,
                },
            );
            steps.push(Step::SetComponents { components });
        }
        C::InsertBuildingBlock { id, target, index } => {
            let Some(templates) = view
                .document
                .components
                .building_blocks
                .get(id)
                .map(|f| f.blocks.clone())
            else {
                return CommandOutcome::NoOp;
            };
            let mut lists = HashMap::new();
            let mut next_list = view.document.alloc_list_id().0;
            for (offset, mut block) in templates.into_iter().enumerate() {
                assign_fresh_block_ids(&mut view.document, &mut block, &mut lists, &mut next_list);
                steps.push(Step::InsertBlockIn {
                    target: *target,
                    index: index + offset,
                    block,
                });
            }
        }
    }
    if steps.is_empty() {
        return CommandOutcome::NoOp;
    }
    let change = view.apply_transaction_grouped(
        Transaction::new(steps),
        Some(HistoryMergeGroup::Atomic),
        cx,
    );
    if change.dirty_blocks.is_empty() && !change.structure_changed {
        CommandOutcome::NoOp
    } else {
        CommandOutcome::Executed
    }
}

mod component_data;
pub(crate) use component_data::build_dropdown_options;
use component_data::{
    assign_fresh_block_ids, collect_variable_refs, object_data, selected_dropdown_objects,
    valid_inline_offset,
};
