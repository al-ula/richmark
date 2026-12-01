use super::*;

/// Runtime effect classification for a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum CommandEffectKind {
    /// May change view or host state, but does not edit the document.
    NonDocument,
    /// May mutate serialized document state through a transaction.
    Edit,
}

/// Sealed trait classifying an [`ExtensionCommand`] as [`ReadOnly`] or [`Edit`].
pub trait CommandEffect: command_effect_sealed::Sealed + 'static {
    const KIND: CommandEffectKind;
}

/// Marker [`CommandEffect`] for extension actions that cannot return document transactions.
pub struct ReadOnly;

/// Marker [`CommandEffect`] for commands that plan optional document [`crate::model::transaction::Transaction`]s.
pub struct Edit;

impl command_effect_sealed::Sealed for ReadOnly {}

impl command_effect_sealed::Sealed for Edit {}

impl CommandEffect for ReadOnly {
    const KIND: CommandEffectKind = CommandEffectKind::NonDocument;
}

impl CommandEffect for Edit {
    const KIND: CommandEffectKind = CommandEffectKind::Edit;
}

/// Typed downstream extension command routed through the unified dispatcher, middleware, and policy.
///
/// One Rust type defines a command's stable namespaced [`Self::ID`], sealed [`Self::Effect`], and
/// in-process argument payload. Serde is not required for in-process command arguments.
pub trait ExtensionCommand: Any + Send + Sync + fmt::Debug + 'static {
    /// Stable dot-namespaced command identifier (for example `"acme.status.rename"`).
    const ID: &'static str;
    /// Sealed effect type ([`ReadOnly`] or [`Edit`]).
    type Effect: CommandEffect;

    /// Returns the inline source object updated by this command, when applicable.
    fn source_inline_target(
        &self,
    ) -> Option<(
        crate::model::block::BlockId,
        crate::model::inline::InlineObjectId,
    )> {
        None
    }
}

trait ErasedCommandArgs: Any + Send + Sync + fmt::Debug {
    fn as_any(&self) -> &dyn Any;
    fn source_inline_target(
        &self,
    ) -> Option<(
        crate::model::block::BlockId,
        crate::model::inline::InlineObjectId,
    )>;
}

impl<T: ExtensionCommand> ErasedCommandArgs for T {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn source_inline_target(
        &self,
    ) -> Option<(
        crate::model::block::BlockId,
        crate::model::inline::InlineObjectId,
    )> {
        ExtensionCommand::source_inline_target(self)
    }
}

/// Opaque, type-checked in-process invocation of an [`ExtensionCommand`].
///
/// Constructed exclusively via [`ExtensionInvocation::new`] or [`RichCommand::extension`].
#[derive(Clone)]
pub struct ExtensionInvocation {
    pub(super) id: &'static str,
    pub(super) effect: CommandEffectKind,
    pub(super) type_id: TypeId,
    pub(super) type_name: &'static str,
    args: Arc<dyn ErasedCommandArgs>,
}

impl ExtensionInvocation {
    /// Wraps a typed [`ExtensionCommand`] value in an opaque invocation.
    pub fn new<C: ExtensionCommand>(command: C) -> Self {
        Self {
            id: C::ID,
            effect: C::Effect::KIND,
            type_id: TypeId::of::<C>(),
            type_name: type_name::<C>(),
            args: Arc::new(command),
        }
    }

    /// Returns the command's stable identifier.
    pub const fn id(&self) -> &'static str {
        self.id
    }

    /// Returns the command's declared effect ([`CommandEffectKind::NonDocument`] or [`CommandEffectKind::Edit`]).
    pub const fn effect(&self) -> CommandEffectKind {
        self.effect
    }

    /// Returns the concrete Rust [`TypeId`] of the wrapped command type.
    pub const fn type_id(&self) -> TypeId {
        self.type_id
    }

    /// Returns the Rust type name of the wrapped command type for diagnostics.
    pub const fn type_name(&self) -> &'static str {
        self.type_name
    }

    /// Performs a checked borrow of the wrapped arguments as `C`.
    pub fn args<C: ExtensionCommand>(&self) -> Option<&C> {
        if self.id != C::ID || self.effect != C::Effect::KIND || self.type_id != TypeId::of::<C>() {
            return None;
        }
        (*self.args).as_any().downcast_ref::<C>()
    }
    /// Returns a source inline-object target exposed by the wrapped command.
    pub fn source_inline_target(
        &self,
    ) -> Option<(
        crate::model::block::BlockId,
        crate::model::inline::InlineObjectId,
    )> {
        self.args.source_inline_target()
    }
}

impl fmt::Debug for ExtensionInvocation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExtensionInvocation")
            .field("id", &self.id)
            .field("effect", &self.effect)
            .field("type_name", &self.type_name)
            .field("args", &self.args)
            .finish()
    }
}

impl PartialEq for ExtensionInvocation {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.effect == other.effect
            && self.type_id == other.type_id
            && Arc::ptr_eq(&self.args, &other.args)
    }
}

impl Serialize for ExtensionInvocation {
    fn serialize<S>(&self, _serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        Err(serde::ser::Error::custom(format!(
            "typed extension command invocation '{}' cannot be serialized",
            self.id
        )))
    }
}

impl<'de> Deserialize<'de> for ExtensionInvocation {
    fn deserialize<D>(_deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        Err(serde::de::Error::custom(
            "extension command invocations cannot be deserialized directly",
        ))
    }
}

/// Resolution state of a [`RichCommand`] against the active extension registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CommandResolution {
    /// Built-in [`RichCommand`] variant handled directly by the editor.
    BuiltIn,
    /// Extension command matching a registered handler and its concrete Rust type.
    RegisteredExtension,
    /// Extension command whose identifier is not registered on the view.
    UnregisteredExtension,
    /// Extension command whose identifier is registered for a different Rust type or effect.
    MismatchedExtension,
}

/// Resolved metadata describing a command prior to middleware, policy, and completion events.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ResolvedCommandMeta {
    pub id: &'static str,
    pub effect: CommandEffectKind,
    pub resolution: CommandResolution,
}

/// Read-only view of a resolved [`RichCommand`] passed to [`CommandMiddleware::before_command`].
pub struct ResolvedCommand<'a> {
    pub(super) command: &'a RichCommand,
    pub(super) meta: ResolvedCommandMeta,
}

impl<'a> ResolvedCommand<'a> {
    /// Constructs a resolved command wrapper from `command` and its lookup `resolution`.
    pub fn new(command: &'a RichCommand, resolution: CommandResolution) -> Self {
        let meta = ResolvedCommandMeta {
            id: command.command_id(),
            effect: command.effect(),
            resolution,
        };
        Self { command, meta }
    }

    /// Borrows the underlying [`RichCommand`].
    pub fn command(&self) -> &'a RichCommand {
        self.command
    }

    /// Returns the resolved command identifier.
    pub const fn id(&self) -> &'static str {
        self.meta.id
    }

    /// Returns the resolved command effect.
    pub const fn effect(&self) -> CommandEffectKind {
        self.meta.effect
    }

    /// Returns how this command resolved against the view's command registry.
    pub const fn resolution(&self) -> CommandResolution {
        self.meta.resolution
    }

    /// Returns the full resolved command metadata.
    pub const fn meta(&self) -> ResolvedCommandMeta {
        self.meta
    }

    /// Returns `true` when this command is an edit command.
    pub const fn is_document_mutation(&self) -> bool {
        matches!(self.meta.effect, CommandEffectKind::Edit)
    }

    /// Performs a checked borrow of typed extension arguments as `C`.
    pub fn args<C: ExtensionCommand>(&self) -> Option<&'a C> {
        self.command.extension_args::<C>()
    }
}
