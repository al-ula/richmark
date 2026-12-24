//! Caret-anchored table size picker extension for [`RichDocumentView`].
//!
//! Bridges the reusable [`TableSizePicker`] widget to `gpui-rich`'s Layer A overlay
//! system and registers the [`OpenTablePicker`] read-only extension command.

mod controls;
#[cfg(test)]
mod tests;
mod widget;

pub use self::controls::TableSizePicker;
pub use self::widget::{
    TableSizeChangeCallback, TableSizeConfirmCallback, TableSizePickerConfig,
    TableSizePickerPalette, TableSizePickerState, TableSizeSpec, parse_table_dimensions,
};
use gpui_kit::base::Theme as BaseTheme;
use gpui_kit::{Context, IntoElement as _};
use gpui_rich::gpui::{
    extension::{ExtensionPlugin, ExtensionRegistrationError, ReadCommandOutcome},
    overlay::{
        OverlayAnchor, OverlayDismissPolicy, OverlayId, OverlayKeyAction, OverlayKeyResult,
        OverlayPlacement, OverlaySpec, OverlayZLayer,
    },
    view::{RichDocumentEvent, RichDocumentView},
};
use gpui_rich::model::command::{CommandOutcome, ExtensionCommand, ReadOnly, RichCommand};
use std::cell::RefCell;
use std::rc::Rc;

/// Overlay identifier for Richmark's caret-anchored table size picker.
pub const TABLE_PICKER_OVERLAY_ID: &str = "richmark.table_picker";

/// Read-only [`ExtensionCommand`] that opens the caret-anchored table size picker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenTablePicker {
    /// Optional initial dimensions and header setting preloaded into the picker.
    pub initial: Option<TableSizeSpec>,
}

impl OpenTablePicker {
    /// Creates an [`OpenTablePicker`] command preloaded with `initial`.
    pub const fn with_initial(initial: TableSizeSpec) -> Self {
        Self {
            initial: Some(initial),
        }
    }
}

impl ExtensionCommand for OpenTablePicker {
    const ID: &'static str = "richmark.table.open_picker";
    type Effect = ReadOnly;
}

/// [`ExtensionPlugin`] installing [`OpenTablePicker`] and its caret-anchored hybrid UI.
#[derive(Clone, Copy, Debug, Default)]
pub struct TablePickerExtension {
    config: TableSizePickerConfig,
}

impl TablePickerExtension {
    /// Creates a [`TablePickerExtension`] with default grid and stepper bounds.
    pub const fn new() -> Self {
        Self {
            config: TableSizePickerConfig::new(),
        }
    }

    /// Overrides the picker configuration used by the overlay.
    pub const fn with_config(mut self, config: TableSizePickerConfig) -> Self {
        self.config = config;
        self
    }
}

impl ExtensionPlugin for TablePickerExtension {
    fn install(
        self,
        view: &mut RichDocumentView,
        view_context: &mut Context<RichDocumentView>,
    ) -> Result<(), ExtensionRegistrationError> {
        let shared_state = Rc::new(RefCell::new(TableSizePickerState::new(self.config)));

        let command_state = Rc::clone(&shared_state);
        view.register_read_command::<OpenTablePicker>(move |command, _context| {
            let initial = command.initial.unwrap_or_default();
            command_state.borrow_mut().reset(initial);
            ReadCommandOutcome::Executed
        })?;

        let overlay_state = Rc::clone(&shared_state);
        view_context
            .subscribe_self(move |document_view, event, document_context| {
                if let RichDocumentEvent::CommandExecuted {
                    command_id,
                    outcome,
                    ..
                } = event
                    && *command_id == OpenTablePicker::ID
                    && *outcome == CommandOutcome::Executed
                    && document_view.policy().editing.enabled
                {
                    let overlay_spec = build_table_picker_overlay_spec(Rc::clone(&overlay_state));
                    document_view.set_overlay(overlay_spec, document_context);
                }
            })
            .detach();

        Ok(())
    }
}

fn insert_table(
    spec: TableSizeSpec,
    document_view: &mut RichDocumentView,
    document_context: &mut Context<RichDocumentView>,
) {
    document_view.remove_overlay(&OverlayId::new(TABLE_PICKER_OVERLAY_ID), document_context);
    document_view.dispatch_command(
        RichCommand::InsertTable {
            rows: spec.rows,
            columns: spec.columns,
            with_header: spec.with_header,
        },
        document_context,
    );
}

fn build_table_picker_overlay_spec(state: Rc<RefCell<TableSizePickerState>>) -> OverlaySpec {
    let render_state = Rc::clone(&state);
    let key_state = Rc::clone(&state);

    OverlaySpec::new(
        OverlayId::new(TABLE_PICKER_OVERLAY_ID),
        OverlayAnchor::Caret,
        move |overlay_context, _window, application| {
            let (config, selection) = {
                let picker_state = render_state.borrow();
                (picker_state.config(), picker_state.selection())
            };
            let palette = TableSizePickerPalette::from_gpui_theme(&BaseTheme::global(application));

            let change_state = Rc::clone(&render_state);
            let change_view = overlay_context.view.clone();
            let confirm_view = overlay_context.view.clone();

            TableSizePicker::new("richmark-table-picker", selection, palette)
                .with_config(config)
                .on_change(move |next_selection, _window, application| {
                    if change_state.borrow_mut().set_selection(next_selection) {
                        change_view.update(application, |_, view_context| view_context.notify());
                    }
                })
                .on_confirm(move |confirmed_selection, _window, application| {
                    confirm_view.update(application, |document_view, document_context| {
                        insert_table(confirmed_selection, document_view, document_context);
                    });
                })
                .into_any_element()
        },
    )
    .with_placement(OverlayPlacement::below_start())
    .with_z_layer(OverlayZLayer::Menu)
    .with_dismiss_policy(OverlayDismissPolicy::popover())
    .with_key_handler(
        move |action, document_view, _window, document_context| match action {
            OverlayKeyAction::Up => {
                if key_state.borrow_mut().adjust_rows(-1) {
                    document_context.notify();
                }
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Down => {
                if key_state.borrow_mut().adjust_rows(1) {
                    document_context.notify();
                }
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Left => {
                if key_state.borrow_mut().adjust_columns(-1) {
                    document_context.notify();
                }
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Right => {
                if key_state.borrow_mut().adjust_columns(1) {
                    document_context.notify();
                }
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::PageUp => {
                let step = key_state.borrow().config().effective_grid_rows() as isize;
                if key_state.borrow_mut().adjust_rows(-step) {
                    document_context.notify();
                }
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::PageDown => {
                let step = key_state.borrow().config().effective_grid_rows() as isize;
                if key_state.borrow_mut().adjust_rows(step) {
                    document_context.notify();
                }
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Tab | OverlayKeyAction::ShiftTab => {
                key_state.borrow_mut().toggle_header();
                document_context.notify();
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Enter => {
                let selection = key_state.borrow().selection();
                insert_table(selection, document_view, document_context);
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Escape => {
                document_view
                    .remove_overlay(&OverlayId::new(TABLE_PICKER_OVERLAY_ID), document_context);
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::ZoomIn | OverlayKeyAction::ZoomOut | OverlayKeyAction::ZoomReset => {
                OverlayKeyResult::PassThrough
            }
        },
    )
}
