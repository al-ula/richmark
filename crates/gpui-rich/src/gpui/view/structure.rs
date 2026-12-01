//! Structural editing glue and policy-gated authoring rules.
use super::*;
use crate::model::edit::StructureCommand;

/// Editing feature an input rule requires, in addition to the global input-rule switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum InputRuleFeature {
    Text,
    Lists,
    Blocks,
    Headings,
    InlineMarks,
    RichStyles,
    Links,
    InlineObjects,
}

impl InputRuleFeature {
    const fn permitted(self, policy: &InteractionPolicy) -> bool {
        let formatting = &policy.editing.formatting;
        match self {
            Self::Text => true,
            Self::Lists => policy.can_format_lists(),
            Self::Blocks => policy.can_format_blocks(),
            Self::Headings => formatting.enabled && formatting.headings,
            Self::InlineMarks => formatting.enabled && formatting.inline_marks,
            Self::RichStyles => policy.can_apply_rich_styles(),
            Self::Links => formatting.enabled && formatting.links,
            Self::InlineObjects => policy.editing.inline_objects,
        }
    }
}

/// A collapsed text insertion before the newly typed grapheme has been applied.
pub struct InputRuleContext<'a> {
    pub(crate) document: &'a Document,
    pub(crate) policy: &'a InteractionPolicy,
    pub(crate) block: &'a BlockNode,
    pub(crate) inline: &'a InlineContent,
    pub(crate) caret: &'a DocPos,
    pub(crate) typed: &'a str,
}

impl<'a> InputRuleContext<'a> {
    /// Borrows the current [`Document`].
    pub const fn document(&self) -> &'a Document {
        self.document
    }

    /// Borrows the active [`InteractionPolicy`].
    pub const fn policy(&self) -> &'a InteractionPolicy {
        self.policy
    }

    /// Borrows the [`BlockNode`] receiving the typed text.
    pub const fn block(&self) -> &'a BlockNode {
        self.block
    }

    /// Returns whether the receiving block is an editable slot of a custom block.
    pub fn is_editable_slot(&self) -> bool {
        self.document.is_editable_slot(self.block.id)
    }

    /// Borrows the block's [`InlineContent`] before the incoming grapheme is applied.
    pub const fn inline(&self) -> &'a InlineContent {
        self.inline
    }

    /// Borrows the caret position before the incoming grapheme is applied.
    pub const fn caret(&self) -> &'a DocPos {
        self.caret
    }

    /// Returns the incoming typed grapheme or text slice.
    pub const fn typed(&self) -> &'a str {
        self.typed
    }

    /// Text before the caret, excluding the incoming grapheme.
    pub fn prefix(&self) -> &str {
        self.inline
            .text
            .get(..self.caret.offset)
            .unwrap_or_default()
    }

    /// A caret within the rule's block after the planned edit.
    pub fn caret_at(&self, offset: usize) -> DocumentSelection {
        let mut position = self.caret.clone();
        position.offset = offset;
        DocumentSelection::caret(position, Affinity::Downstream)
    }
}

/// A planned input conversion. The view fills in `transaction.selection_before`.
pub struct InputRuleMatch {
    pub transaction: Transaction,
    /// Optional non-mutating command dispatched after a successful conversion.
    pub after_apply: Option<RichCommand>,
}

impl From<Transaction> for InputRuleMatch {
    fn from(transaction: Transaction) -> Self {
        Self {
            transaction,
            after_apply: None,
        }
    }
}

/// Plans an atomic conversion for typed text. The view tries rules in registration order.
/// Immediate Backspace restores the original content with the typed grapheme inserted literally.
pub trait InputRule: 'static {
    fn feature(&self) -> InputRuleFeature;
    fn plan(&self, context: &InputRuleContext<'_>) -> Option<InputRuleMatch>;
}

pub(super) struct InputRuleUndo {
    inverse: Transaction,
    feature: InputRuleFeature,
}

pub(crate) fn is_escaped(before: &str) -> bool {
    !before
        .bytes()
        .rev()
        .take_while(|&byte| byte == b'\\')
        .count()
        .is_multiple_of(2)
}

impl RichDocumentView {
    /// Executes a structural command through the normal transaction/history/layout path.
    pub(super) fn execute_structure_command(
        &mut self,
        command: &StructureCommand,
        cx: &mut Context<Self>,
    ) -> CommandOutcome {
        let Some(transaction) = command.transaction(&self.document) else {
            return CommandOutcome::NoOp;
        };
        let selection = self.selection.clone();
        let transaction = transaction.with_selections(selection.clone(), selection);
        self.ime_preedit = None;
        self.history.break_coalescing();
        let changes =
            self.apply_transaction_grouped(transaction, Some(HistoryMergeGroup::Atomic), cx);
        if changes.dirty_blocks.is_empty() && !changes.structure_changed {
            CommandOutcome::NoOp
        } else {
            CommandOutcome::Executed
        }
    }

    /// Appends a rule to the view's input-rule chain.
    pub fn register_input_rule(&mut self, rule: impl InputRule) {
        self.input_rules.push(Box::new(rule));
    }

    pub(super) fn try_apply_input_rule(&mut self, typed: &str, cx: &mut Context<Self>) -> bool {
        if self.source.is_some()
            || !self.policy.can_apply_input_rules()
            || typed.contains(['\r', '\n'])
            || typed.graphemes(true).count() != 1
        {
            return false;
        }
        let Some(DocumentSelection::Text {
            anchor,
            focus: caret,
            stored_marks,
            ..
        }) = self.selection.as_ref()
        else {
            return false;
        };
        if anchor != caret {
            return false;
        }
        let Some(block_id) = caret.leaf_block_id() else {
            return false;
        };
        let Some(block) = self.document.find_block(block_id) else {
            return false;
        };
        let Some(inline) = block.kind.inline_content() else {
            return false;
        };
        if !inline.text.is_char_boundary(caret.offset) {
            return false;
        }
        let context = InputRuleContext {
            document: &self.document,
            policy: &self.policy,
            block,
            inline,
            caret,
            typed,
        };
        let Some((feature, mut planned)) =
            self.input_rules.iter().map(Box::as_ref).find_map(|rule| {
                let feature = rule.feature();
                if !feature.permitted(context.policy) {
                    return None;
                }
                rule.plan(&context).map(|planned| (feature, planned))
            })
        else {
            return false;
        };
        let literal_caret = context.caret_at(caret.offset + typed.len());
        let offset = caret.offset;
        let style = stored_marks.clone();
        planned.transaction.selection_before = self.selection.clone();
        let mut inverse = Transaction::new(Vec::new());
        self.apply_transaction_inner(
            planned.transaction,
            Some(HistoryMergeGroup::Atomic),
            Some(&mut inverse),
            cx,
        );
        if inverse.steps.is_empty() {
            return false;
        }
        inverse.steps.push(Step::InsertText {
            block_id,
            offset,
            text: typed.to_owned(),
            style,
        });
        inverse.selection_after = Some(literal_caret);
        inverse.selection_before = self.selection.clone();
        let revision = self.document_revision;
        if let Some(command) = planned.after_apply
            && !command.is_document_mutation()
        {
            self.dispatch_command(command, cx);
        }
        if revision == self.document_revision && inverse.selection_before == self.selection {
            self.pending_input_rule_undo = Some(InputRuleUndo { inverse, feature });
        }
        true
    }

    pub(super) fn try_undo_input_rule(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(pending) = self.pending_input_rule_undo.take() else {
            return false;
        };
        if pending.inverse.selection_before != self.selection
            || !self.policy.can_apply_input_rules()
            || !pending.feature.permitted(&self.policy)
        {
            return false;
        }
        let changes =
            self.apply_transaction_grouped(pending.inverse, Some(HistoryMergeGroup::Atomic), cx);
        !changes.dirty_blocks.is_empty() || changes.structure_changed
    }
}
