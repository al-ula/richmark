use super::*;

/// Decision returned by [`CommandMiddleware::before_command`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum CommandDecision {
    /// Proceed with the current command.
    Continue,
    /// Abort command execution and report [`CommandOutcome::Cancelled`].
    Cancel,
    /// Substitute a different command for remaining middleware, policy, and execution.
    Replace(Box<RichCommand>),
}

/// Read-only view state passed to [`CommandMiddleware::before_command`].
#[derive(Clone, Copy, Debug)]
pub struct MiddlewareContext<'a> {
    pub(crate) source: CommandSource,
    pub(crate) document: &'a Document,
    pub(crate) selection: Option<&'a DocumentSelection>,
    pub(crate) policy: &'a InteractionPolicy,
}

impl<'a> MiddlewareContext<'a> {
    /// Returns whether this command came from user input or programmatic host dispatch.
    pub const fn source(&self) -> CommandSource {
        self.source
    }

    /// Borrows the current [`Document`] immutably.
    pub const fn document(&self) -> &'a Document {
        self.document
    }

    /// Borrows the current [`DocumentSelection`], if any.
    pub const fn selection(&self) -> Option<&'a DocumentSelection> {
        self.selection
    }

    /// Borrows the active [`InteractionPolicy`].
    pub const fn policy(&self) -> &'a InteractionPolicy {
        self.policy
    }
}

/// Extension hook intercepting commands before execution and observing applied transactions.
pub trait CommandMiddleware {
    /// Inspects, cancels, or replaces a resolved command prior to policy enforcement and execution.
    fn before_command(
        &mut self,
        _command: &ResolvedCommand<'_>,
        _context: &MiddlewareContext<'_>,
    ) -> CommandDecision {
        CommandDecision::Continue
    }

    /// Invoked after a [`crate::model::transaction::Transaction`] mutates the [`Document`].
    fn after_transaction(
        &mut self,
        _change_set: &ChangeSet,
        _document: &Document,
        _selection: Option<&DocumentSelection>,
    ) {
    }
}

/// Outcome returned by a command dispatcher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CommandOutcome {
    Executed,
    NoOp,
    RejectedReadOnly,
    RejectedByPolicy,
    Cancelled,
    Unsupported,
    /// Dispatched an extension command whose identifier is not registered on the view.
    UnregisteredCommand,
    /// Dispatched an extension command whose identifier is registered for another Rust type or effect.
    MismatchedCommandType,
    TargetHidden,
}
