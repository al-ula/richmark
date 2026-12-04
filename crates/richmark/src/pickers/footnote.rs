//! Caret-anchored footnote picker extension for [`RichDocumentView`].
//!
//! Lets authors insert a reference to an existing footnote or create a new footnote
//! (with an optional custom identifier) via `/footnote` or [`OpenFootnotePicker`].

mod view;

use self::view::FootnotePickerView;
use crate::markdown::codec::parse_footnote_definition;
use gpui_kit::{AppContext as _, Context, Entity, IntoElement as _};
use gpui_rich::gpui::{
    extension::{ExtensionPlugin, ExtensionRegistrationError, ReadCommandOutcome},
    overlay::{
        OverlayAnchor, OverlayDismissPolicy, OverlayId, OverlayKeyAction, OverlayKeyResult,
        OverlayPlacement, OverlaySpec, OverlayZLayer,
    },
    view::{RichDocumentEvent, RichDocumentView},
};
use gpui_rich::model::command::{CommandOutcome, ExtensionCommand, ReadOnly};
use gpui_rich::model::source::{SourceBuffer, SourceEdit};
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

/// Overlay identifier for Richmark's caret-anchored footnote picker.
pub const FOOTNOTE_PICKER_OVERLAY_ID: &str = "richmark.footnote_picker";

/// Read-only [`ExtensionCommand`] that opens the caret-anchored footnote picker.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenFootnotePicker {
    /// Optional identifier to insert immediately without opening the picker.
    pub direct_id: Option<String>,
}

impl OpenFootnotePicker {
    /// Creates an [`OpenFootnotePicker`] command that inserts `id` directly.
    pub fn direct(id: impl Into<String>) -> Self {
        Self {
            direct_id: Some(id.into()),
        }
    }
}

impl ExtensionCommand for OpenFootnotePicker {
    const ID: &'static str = "richmark.footnote.open_picker";
    type Effect = ReadOnly;
}

/// Summary of an existing footnote definition in a Markdown document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExistingFootnote {
    pub id: String,
    pub number: u32,
    pub preview: String,
}

/// Collects existing `[^id]: ...` definitions from `markdown` in document order.
pub fn collect_existing_footnotes(markdown: &str) -> Vec<ExistingFootnote> {
    let lines: Vec<&str> = markdown.lines().collect();
    let mut existing = Vec::new();
    let mut index = 0usize;
    while index < lines.len() {
        if let Some((label, body_lines, consumed)) = parse_footnote_definition(&lines[index..]) {
            let preview = body_lines
                .iter()
                .map(|line| line.trim())
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let number = (existing.len() + 1) as u32;
            existing.push(ExistingFootnote {
                id: label,
                number,
                preview,
            });
            index += consumed;
        } else {
            index += 1;
        }
    }
    existing
}

/// Returns the smallest positive integer string not already used as a footnote identifier.
pub fn next_footnote_id(existing: &[ExistingFootnote]) -> String {
    let mut candidate = 1u32;
    loop {
        let label = candidate.to_string();
        if !existing
            .iter()
            .any(|item| item.id.eq_ignore_ascii_case(&label))
        {
            return label;
        }
        candidate += 1;
    }
}

/// Normalizes a user-provided footnote identifier, falling back to `next_footnote_id`.
pub fn sanitize_footnote_id(raw: &str, existing: &[ExistingFootnote]) -> String {
    let trimmed = raw.trim().strip_prefix("[^").unwrap_or_else(|| raw.trim());
    let trimmed = trimmed.strip_suffix(']').unwrap_or(trimmed).trim();
    let cleaned: String = trimmed
        .chars()
        .map(|character| {
            if character.is_whitespace() {
                '-'
            } else {
                character
            }
        })
        .filter(|&character| character != '[' && character != ']')
        .collect();
    if cleaned.is_empty() {
        next_footnote_id(existing)
    } else {
        cleaned
    }
}

/// Plans atomic [`SourceEdit`]s to insert a footnote reference (and a new footer definition when
/// `id` does not already exist). Returns `(edits, caret_offset_after)`.
pub fn plan_footnote_insertion(
    source: &SourceBuffer,
    selection: Range<usize>,
    raw_id: &str,
    existing: &[ExistingFootnote],
) -> (Vec<SourceEdit>, usize) {
    let id = sanitize_footnote_id(raw_id, existing);
    if let Some(matched) = existing
        .iter()
        .find(|item| item.id.eq_ignore_ascii_case(&id))
    {
        let reference = format!("[^{}]", matched.id);
        let caret = selection.start + reference.len();
        return (
            vec![SourceEdit {
                range: selection,
                text: reference,
            }],
            caret,
        );
    }

    let text = source.text();
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let reference = format!("[^{id}]");
    let def_prefix = format!("[^{id}]: ");
    let separator =
        if (text.is_empty() && selection.is_empty()) || text.ends_with(&format!("{eol}{eol}")) {
            ""
        } else if text.ends_with(eol) {
            eol
        } else {
            // Double line break separates the new footnote definition from the preceding block.
            if eol == "\r\n" { "\r\n\r\n" } else { "\n\n" }
        };

    let eof = text.len();
    if selection.end == eof {
        let combined = format!("{reference}{separator}{def_prefix}");
        let caret = selection.start + combined.len();
        (
            vec![SourceEdit {
                range: selection,
                text: combined,
            }],
            caret,
        )
    } else {
        let append = format!("{separator}{def_prefix}");
        let new_eof = eof - selection.len() + reference.len();
        let caret = new_eof + append.len();
        (
            vec![
                SourceEdit {
                    range: selection,
                    text: reference,
                },
                SourceEdit {
                    range: eof..eof,
                    text: append,
                },
            ],
            caret,
        )
    }
}

/// [`ExtensionPlugin`] installing [`OpenFootnotePicker`] and its caret-anchored picker UI.
#[derive(Clone, Copy, Debug, Default)]
pub struct FootnotePickerExtension;

impl FootnotePickerExtension {
    /// Creates a [`FootnotePickerExtension`].
    pub const fn new() -> Self {
        Self
    }
}

impl ExtensionPlugin for FootnotePickerExtension {
    fn install(
        self,
        view: &mut RichDocumentView,
        view_context: &mut Context<RichDocumentView>,
    ) -> Result<(), ExtensionRegistrationError> {
        let pending_direct = Rc::new(RefCell::new(None::<String>));

        let command_slot = Rc::clone(&pending_direct);
        view.register_read_command::<OpenFootnotePicker>(move |command, _context| {
            *command_slot.borrow_mut() = command.direct_id.clone();
            ReadCommandOutcome::Executed
        })?;

        let overlay_slot = Rc::clone(&pending_direct);
        view_context
            .subscribe_self(move |document_view, event, document_context| {
                if let RichDocumentEvent::CommandExecuted {
                    command_id,
                    outcome,
                    ..
                } = event
                    && *command_id == OpenFootnotePicker::ID
                    && *outcome == CommandOutcome::Executed
                    && document_view.policy().editing.enabled
                {
                    let direct_id = overlay_slot.borrow_mut().take();
                    if let Some(id) = direct_id {
                        commit_footnote(document_view, &id, document_context);
                    } else {
                        let existing = document_view
                            .source_buffer()
                            .map(|buffer| collect_existing_footnotes(buffer.text()))
                            .unwrap_or_default();
                        let overlay_spec = build_footnote_picker_overlay_spec(existing);
                        document_view.set_overlay(overlay_spec, document_context);
                    }
                }
            })
            .detach();

        Ok(())
    }
}

pub(super) fn commit_footnote(
    document_view: &mut RichDocumentView,
    raw_id: &str,
    document_context: &mut Context<RichDocumentView>,
) {
    document_view.remove_overlay(
        &OverlayId::new(FOOTNOTE_PICKER_OVERLAY_ID),
        document_context,
    );
    let Some(buffer) = document_view.source_buffer() else {
        return;
    };
    let revision = buffer.revision();
    let selection = document_view
        .source_selection()
        .unwrap_or_else(|| buffer.text().len()..buffer.text().len());
    let existing = collect_existing_footnotes(buffer.text());
    let (edits, caret_after) = plan_footnote_insertion(buffer, selection, raw_id, &existing);
    match document_view.apply_source_edits(revision, edits, document_context) {
        Ok(true) => {
            document_view.jump_to_source(caret_after, document_context);
        }
        Ok(false) => {}
        Err(error) => {
            eprintln!("richmark footnote insert failed: {error}");
        }
    }
}

fn build_footnote_picker_overlay_spec(existing: Vec<ExistingFootnote>) -> OverlaySpec {
    let picker_entity: Rc<RefCell<Option<Entity<FootnotePickerView>>>> =
        Rc::new(RefCell::new(None));
    let render_entity = Rc::clone(&picker_entity);
    let key_entity = Rc::clone(&picker_entity);

    OverlaySpec::new(
        OverlayId::new(FOOTNOTE_PICKER_OVERLAY_ID),
        OverlayAnchor::Caret,
        move |overlay_context, window, application| {
            let mut slot = render_entity.borrow_mut();
            let entity = slot
                .get_or_insert_with(|| {
                    let view_entity = overlay_context.view.clone();
                    let footnotes = existing.clone();
                    application
                        .new(|cx| FootnotePickerView::new(view_entity, footnotes, window, cx))
                })
                .clone();
            entity.into_any_element()
        },
    )
    .with_placement(OverlayPlacement::below_start())
    .with_z_layer(OverlayZLayer::Menu)
    .with_dismiss_policy(OverlayDismissPolicy::popover())
    .with_key_handler(
        move |action, document_view, window, document_context| match action {
            OverlayKeyAction::Escape => {
                document_view.remove_overlay(
                    &OverlayId::new(FOOTNOTE_PICKER_OVERLAY_ID),
                    document_context,
                );
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Up => {
                if let Some(entity) = key_entity.borrow().as_ref() {
                    entity.update(document_context, |picker, cx| picker.move_selection(-1, cx));
                }
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Down => {
                if let Some(entity) = key_entity.borrow().as_ref() {
                    entity.update(document_context, |picker, cx| picker.move_selection(1, cx));
                }
                OverlayKeyResult::Handled
            }
            OverlayKeyAction::Enter => {
                if let Some(entity) = key_entity.borrow().as_ref() {
                    entity.update(document_context, |picker, cx| {
                        picker.confirm_selected(window, cx)
                    });
                }
                OverlayKeyResult::Handled
            }
            _ => OverlayKeyResult::PassThrough,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_footnotes_and_plans_reuse_vs_new_insertion() {
        let source = SourceBuffer::new(
            "Intro[^arch] and more[^2].\n\n[^arch]: Architecture note\n[^2]: Second note".into(),
        );
        let existing = collect_existing_footnotes(source.text());
        assert_eq!(existing.len(), 2);
        assert_eq!(existing[0].id, "arch");
        assert_eq!(existing[0].number, 1);
        assert_eq!(existing[0].preview, "Architecture note");
        assert_eq!(next_footnote_id(&existing), "1");

        // Reusing an existing footnote only inserts the reference.
        let (reuse_edits, reuse_caret) = plan_footnote_insertion(&source, 5..5, "arch", &existing);
        assert_eq!(reuse_edits.len(), 1);
        assert_eq!(reuse_edits[0].text, "[^arch]");
        assert_eq!(reuse_caret, 12);

        // Creating a new footnote inserts both the inline reference and footer definition.
        let (new_edits, new_caret) = plan_footnote_insertion(&source, 5..5, "custom id", &existing);
        assert_eq!(new_edits.len(), 2);
        assert_eq!(new_edits[0].text, "[^custom-id]");
        assert_eq!(new_edits[1].text, "\n\n[^custom-id]: ");
        let mut updated = source.clone();
        updated.apply(updated.revision(), new_edits).unwrap();
        assert!(updated.text().ends_with("\n\n[^custom-id]: "));
        assert_eq!(new_caret, updated.text().len());
    }
}
