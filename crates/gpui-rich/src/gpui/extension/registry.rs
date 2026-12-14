use super::*;

/// Outcome returned by [`ExtensionRegistry::execute_extension_command`] and
/// [`ExtensionRegistry::execute_command`].
#[derive(Clone, Debug, PartialEq)]
pub enum CommandExecutionResult {
    /// A [`ReadOnly`] command handler executed and optionally requested block layout invalidation.
    Read {
        outcome: ReadCommandOutcome,
        invalidated_blocks: Vec<BlockId>,
    },
    /// An [`Edit`] command planner returned an optional [`Transaction`] and block-ID reservation.
    Edit {
        transaction: Option<Box<Transaction>>,
        next_block_id: u64,
        history_group: HistoryMergeGroup,
    },
    /// No command handler was registered for the invocation's identifier.
    Unregistered,
    /// A handler was registered for the identifier, but with a different Rust type or effect.
    Mismatched,
}

type ErasedReadHandler =
    Box<dyn Fn(&ExtensionInvocation, &ReadCommandContext<'_>) -> ReadCommandOutcome>;

type ErasedEditHandler =
    Box<dyn Fn(&ExtensionInvocation, &mut EditCommandContext<'_>) -> Option<Transaction>>;

type ErasedQueryHandler = Box<dyn Fn(&dyn Any, &QueryContext<'_>) -> Option<Box<dyn Any>>>;

enum RegisteredCommandHandler {
    Read(ErasedReadHandler),
    Edit(ErasedEditHandler),
}

struct RegisteredCommand {
    type_id: TypeId,
    effect: CommandEffectKind,
    handler: RegisteredCommandHandler,
}

struct RegisteredQuery {
    query_type_id: TypeId,
    output_type_id: TypeId,
    handler: ErasedQueryHandler,
}

fn is_reserved_block_kind(kind: &str) -> bool {
    matches!(
        kind,
        block_kinds::PARAGRAPH
            | block_kinds::HEADING
            | block_kinds::LIST_ITEM
            | block_kinds::CODE_BLOCK
            | block_kinds::BLOCKQUOTE
            | block_kinds::TABLE
            | block_kinds::HORIZONTAL_RULE
            | FOOTNOTE_BODY_KIND
    )
}

fn is_reserved_inline_kind(kind: &str) -> bool {
    matches!(
        kind,
        "image"
            | "smart_chip"
            | "footnote_ref"
            | DROPDOWN_KIND
            | VARIABLE_KIND
            | PLACEHOLDER_KIND
            | FOOTNOTE_REFERENCE_KIND
    )
}

fn is_reserved_command_id(id: &str) -> bool {
    id.starts_with("rich.") || id.starts_with("anchor.")
}

fn is_reserved_query_id(id: &str) -> bool {
    id.starts_with("rich.") || id.starts_with("anchor.")
}

/// Registry storing spec-bound [`BlockRenderer`]s, [`InlineRenderer`]s, typed
/// [`ExtensionCommand`] handlers, and typed [`ExtensionQuery`] handlers in separate namespaces.
#[derive(Default)]
pub struct ExtensionRegistry {
    pub(super) blocks: HashMap<&'static str, Rc<dyn ErasedBlockRenderer>>,
    pub(super) inlines: HashMap<&'static str, Rc<dyn ErasedInlineRenderer>>,
    commands: HashMap<&'static str, RegisteredCommand>,
    queries: HashMap<&'static str, RegisteredQuery>,
}

impl ExtensionRegistry {
    /// Creates an empty [`ExtensionRegistry`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a spec-bound [`BlockRenderer`] under `R::Spec::KIND`.
    ///
    /// Rejects empty, reserved built-in, and duplicate block keys. Block and inline namespaces are
    /// independent, so the same kind spelling may be registered in both.
    pub fn register_block<R: BlockRenderer>(
        &mut self,
        renderer: R,
    ) -> Result<(), ExtensionRegistrationError> {
        let key = R::Spec::KIND;
        if key.trim().is_empty() {
            return Err(ExtensionRegistrationError::EmptyKey {
                namespace: ExtensionNamespace::Block,
            });
        }
        if is_reserved_block_kind(key) {
            return Err(ExtensionRegistrationError::ReservedKey {
                namespace: ExtensionNamespace::Block,
                key,
            });
        }
        if self.blocks.contains_key(key) {
            return Err(ExtensionRegistrationError::DuplicateKey {
                namespace: ExtensionNamespace::Block,
                key,
            });
        }
        self.blocks
            .insert(key, Rc::new(BlockRendererAdapter::new(renderer)));
        Ok(())
    }

    /// Registers a spec-bound [`InlineRenderer`] under `R::Spec::KIND`.
    ///
    /// Rejects empty, reserved built-in, and duplicate inline keys. Block and inline namespaces are
    /// independent, so the same kind spelling may be registered in both.
    pub fn register_inline<R: InlineRenderer>(
        &mut self,
        renderer: R,
    ) -> Result<(), ExtensionRegistrationError> {
        let key = R::Spec::KIND;
        if key.trim().is_empty() {
            return Err(ExtensionRegistrationError::EmptyKey {
                namespace: ExtensionNamespace::Inline,
            });
        }
        if is_reserved_inline_kind(key) {
            return Err(ExtensionRegistrationError::ReservedKey {
                namespace: ExtensionNamespace::Inline,
                key,
            });
        }
        if self.inlines.contains_key(key) {
            return Err(ExtensionRegistrationError::DuplicateKey {
                namespace: ExtensionNamespace::Inline,
                key,
            });
        }
        self.inlines
            .insert(key, Rc::new(InlineRendererAdapter::new(renderer)));
        Ok(())
    }

    /// Removes the registered [`BlockRenderer`] for [`BlockSpec`] `S`.
    pub fn unregister_block<S: BlockSpec>(&mut self) -> bool {
        self.blocks.remove(S::KIND).is_some()
    }

    /// Removes the registered [`InlineRenderer`] for [`InlineSpec`] `S`.
    pub fn unregister_inline<S: InlineSpec>(&mut self) -> bool {
        self.inlines.remove(S::KIND).is_some()
    }

    /// Returns `true` when a block renderer is registered for `kind`.
    pub fn has_block(&self, kind: &str) -> bool {
        self.blocks.contains_key(kind)
    }

    /// Returns `true` when an inline renderer is registered for `kind`.
    pub fn has_inline(&self, kind: &str) -> bool {
        self.inlines.contains_key(kind)
    }

    /// Registers a handler for a [`ReadOnly`] [`ExtensionCommand`] type `C`.
    pub fn register_read_command<C>(
        &mut self,
        handler: impl Fn(&C, &ReadCommandContext<'_>) -> ReadCommandOutcome + 'static,
    ) -> Result<(), ExtensionRegistrationError>
    where
        C: ExtensionCommand<Effect = ReadOnly>,
    {
        let key = C::ID;
        if key.trim().is_empty() {
            return Err(ExtensionRegistrationError::EmptyKey {
                namespace: ExtensionNamespace::Command,
            });
        }
        if is_reserved_command_id(key) {
            return Err(ExtensionRegistrationError::ReservedKey {
                namespace: ExtensionNamespace::Command,
                key,
            });
        }
        if self.commands.contains_key(key) {
            return Err(ExtensionRegistrationError::DuplicateKey {
                namespace: ExtensionNamespace::Command,
                key,
            });
        }
        let erased: ErasedReadHandler = Box::new(move |invocation, context| {
            let Some(args) = invocation.args::<C>() else {
                return ReadCommandOutcome::NoOp;
            };
            handler(args, context)
        });
        self.commands.insert(
            key,
            RegisteredCommand {
                type_id: TypeId::of::<C>(),
                effect: CommandEffectKind::NonDocument,
                handler: RegisteredCommandHandler::Read(erased),
            },
        );
        Ok(())
    }

    /// Registers a transaction planner for an [`Edit`] [`ExtensionCommand`] type `C`.
    pub fn register_edit_command<C>(
        &mut self,
        handler: impl Fn(&C, &mut EditCommandContext<'_>) -> Option<Transaction> + 'static,
    ) -> Result<(), ExtensionRegistrationError>
    where
        C: ExtensionCommand<Effect = Edit>,
    {
        let key = C::ID;
        if key.trim().is_empty() {
            return Err(ExtensionRegistrationError::EmptyKey {
                namespace: ExtensionNamespace::Command,
            });
        }
        if is_reserved_command_id(key) {
            return Err(ExtensionRegistrationError::ReservedKey {
                namespace: ExtensionNamespace::Command,
                key,
            });
        }
        if self.commands.contains_key(key) {
            return Err(ExtensionRegistrationError::DuplicateKey {
                namespace: ExtensionNamespace::Command,
                key,
            });
        }
        let erased: ErasedEditHandler = Box::new(move |invocation, context| {
            let args = invocation.args::<C>()?;
            handler(args, context)
        });
        self.commands.insert(
            key,
            RegisteredCommand {
                type_id: TypeId::of::<C>(),
                effect: CommandEffectKind::Edit,
                handler: RegisteredCommandHandler::Edit(erased),
            },
        );
        Ok(())
    }

    /// Removes the registered handler for [`ExtensionCommand`] `C`.
    pub fn unregister_command<C: ExtensionCommand>(&mut self) -> bool {
        self.commands.remove(C::ID).is_some()
    }

    /// Registers a read-only handler for a typed [`ExtensionQuery`] `Q`.
    pub fn register_query<Q: ExtensionQuery>(
        &mut self,
        handler: impl Fn(&Q, &QueryContext<'_>) -> Q::Output + 'static,
    ) -> Result<(), ExtensionRegistrationError> {
        let key = Q::ID;
        if key.trim().is_empty() {
            return Err(ExtensionRegistrationError::EmptyKey {
                namespace: ExtensionNamespace::Query,
            });
        }
        if is_reserved_query_id(key) {
            return Err(ExtensionRegistrationError::ReservedKey {
                namespace: ExtensionNamespace::Query,
                key,
            });
        }
        if self.queries.contains_key(key) {
            return Err(ExtensionRegistrationError::DuplicateKey {
                namespace: ExtensionNamespace::Query,
                key,
            });
        }
        let erased: ErasedQueryHandler = Box::new(move |query, context| {
            let typed = query.downcast_ref::<Q>()?;
            Some(Box::new(handler(typed, context)))
        });
        self.queries.insert(
            key,
            RegisteredQuery {
                query_type_id: TypeId::of::<Q>(),
                output_type_id: TypeId::of::<Q::Output>(),
                handler: erased,
            },
        );
        Ok(())
    }

    /// Removes the registered handler for [`ExtensionQuery`] `Q`.
    pub fn unregister_query<Q: ExtensionQuery>(&mut self) -> bool {
        self.queries.remove(Q::ID).is_some()
    }

    /// Returns `true` when an extension query handler is registered for `id`.
    pub fn has_query(&self, id: &str) -> bool {
        self.queries.contains_key(id)
    }

    /// Executes a registered [`ExtensionQuery`] against `context`.
    pub fn execute_extension_query<Q: ExtensionQuery>(
        &self,
        query: &Q,
        context: &QueryContext<'_>,
    ) -> Result<Q::Output, QueryError> {
        let Some(entry) = self.queries.get(Q::ID) else {
            return Err(QueryError::UnregisteredQuery);
        };
        if entry.query_type_id != TypeId::of::<Q>()
            || entry.output_type_id != TypeId::of::<Q::Output>()
        {
            return Err(QueryError::MismatchedQueryType);
        }
        let Some(boxed) = (entry.handler)(query, context) else {
            return Err(QueryError::MismatchedQueryType);
        };
        boxed
            .downcast::<Q::Output>()
            .map(|value| *value)
            .map_err(|_| QueryError::MismatchedQueryType)
    }

    /// Resolves `command` against registered command IDs, concrete Rust types, and effects.
    pub fn resolve_command(&self, command: &RichCommand) -> CommandResolution {
        match command {
            RichCommand::Extension(invocation) => self.resolve_invocation(invocation),
            _ => CommandResolution::BuiltIn,
        }
    }

    pub(crate) fn resolve_invocation(&self, invocation: &ExtensionInvocation) -> CommandResolution {
        let Some(entry) = self.commands.get(invocation.id()) else {
            return CommandResolution::UnregisteredExtension;
        };
        if entry.type_id == invocation.type_id() && entry.effect == invocation.effect() {
            CommandResolution::RegisteredExtension
        } else {
            CommandResolution::MismatchedExtension
        }
    }

    /// Executes a registered [`ExtensionCommand`] invocation against `document` and `selection`
    /// without requiring a GPUI window or [`RichDocumentView`].
    pub fn execute_extension_command(
        &self,
        invocation: &ExtensionInvocation,
        document: &Document,
        selection: Option<&DocumentSelection>,
    ) -> CommandExecutionResult {
        let Some(entry) = self.commands.get(invocation.id()) else {
            return CommandExecutionResult::Unregistered;
        };
        if entry.type_id != invocation.type_id() || entry.effect != invocation.effect() {
            return CommandExecutionResult::Mismatched;
        }
        match &entry.handler {
            RegisteredCommandHandler::Read(handler) => {
                let context = ReadCommandContext::new(document, selection);
                let outcome = handler(invocation, &context);
                CommandExecutionResult::Read {
                    outcome,
                    invalidated_blocks: context.take_invalidated_blocks(),
                }
            }
            RegisteredCommandHandler::Edit(handler) => {
                let mut context = EditCommandContext::new(document, selection);
                let transaction = handler(invocation, &mut context).map(Box::new);
                CommandExecutionResult::Edit {
                    transaction,
                    next_block_id: context.next_block_id(),
                    history_group: context.history_group(),
                }
            }
        }
    }

    /// Executes a typed [`ExtensionCommand`] against `document` and `selection` headlessly.
    pub fn execute_command<C: ExtensionCommand>(
        &self,
        command: C,
        document: &Document,
        selection: Option<&DocumentSelection>,
    ) -> CommandExecutionResult {
        self.execute_extension_command(&ExtensionInvocation::new(command), document, selection)
    }

    pub(crate) fn get_block(&self, kind: &str) -> Option<Rc<dyn ErasedBlockRenderer>> {
        self.blocks.get(kind).cloned()
    }

    pub(crate) fn get_inline(&self, kind: &str) -> Option<Rc<dyn ErasedInlineRenderer>> {
        self.inlines.get(kind).cloned()
    }

    pub(crate) fn clear_resolved_caches(&self) {
        for renderer in self.blocks.values() {
            renderer.clear_cache();
        }
        for renderer in self.inlines.values() {
            renderer.clear_cache();
        }
    }

    pub(crate) fn leaf_height_estimator(&self) -> Option<crate::layout::flow::LeafHeightEstimator> {
        if self.blocks.is_empty() {
            return None;
        }
        let renderers: HashMap<&'static str, Rc<dyn ErasedBlockRenderer>> = self
            .blocks
            .iter()
            .map(|(&kind, renderer)| (kind, Rc::clone(renderer)))
            .collect();
        Some(Rc::new(
            move |block: &crate::model::block::BlockNode, max_width: f32, zoom: f32| {
                let crate::model::block::BlockKind::Leaf { kind, data } = &block.kind else {
                    return None;
                };
                let renderer = renderers.get(kind.as_ref())?;
                renderer.estimate_leaf_height(block.id, data, max_width, zoom)
            },
        ))
    }

    pub(crate) fn premeasure_leaf_blocks(&self, document: &Document, cx: &mut App) {
        if self.blocks.is_empty() {
            return;
        }
        let mut grouped: HashMap<&'static str, Vec<(BlockId, &CustomPayload)>> = HashMap::new();
        for block in &document.blocks {
            collect_leaf_blocks_for_premeasurement(block, &self.blocks, &mut grouped);
        }
        for (kind, entries) in grouped {
            if let Some(renderer) = self.blocks.get(kind) {
                renderer.premeasure_leaf_blocks(&entries, cx);
            }
        }
    }
}

fn collect_leaf_blocks_for_premeasurement<'doc>(
    block: &'doc crate::model::block::BlockNode,
    registered: &HashMap<&'static str, Rc<dyn ErasedBlockRenderer>>,
    grouped: &mut HashMap<&'static str, Vec<(BlockId, &'doc CustomPayload)>>,
) {
    match &block.kind {
        crate::model::block::BlockKind::Leaf { kind, data } => {
            if let Some((&static_key, _)) = registered.get_key_value(kind.as_ref()) {
                grouped
                    .entry(static_key)
                    .or_default()
                    .push((block.id, data));
            }
        }
        crate::model::block::BlockKind::Container { children, .. } => {
            for child in children {
                collect_leaf_blocks_for_premeasurement(child, registered, grouped);
            }
        }
        crate::model::block::BlockKind::Grid { table, .. } => {
            for row in &table.rows {
                for cell in &row.cells {
                    for child in &cell.blocks {
                        collect_leaf_blocks_for_premeasurement(child, registered, grouped);
                    }
                }
            }
        }
        crate::model::block::BlockKind::Text { .. } => {}
    }
}

impl ClipboardCustomFormatter for ExtensionRegistry {
    fn plain_text_block(
        &self,
        shape: BlockShapeKind,
        kind: &str,
        data: &CustomPayload,
    ) -> Option<String> {
        self.blocks.get(kind)?.plain_text(shape, data)
    }

    fn html_block(
        &self,
        shape: BlockShapeKind,
        kind: &str,
        data: &CustomPayload,
    ) -> Option<String> {
        self.blocks.get(kind)?.html(shape, data)
    }

    fn plain_text_inline(&self, kind: &str, data: &CustomPayload) -> Option<String> {
        self.inlines.get(kind)?.plain_text(data)
    }

    fn html_inline(&self, kind: &str, data: &CustomPayload) -> Option<String> {
        self.inlines.get(kind)?.html(data)
    }
}
