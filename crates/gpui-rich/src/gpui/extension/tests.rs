use super::*;
use crate::model::inline::InlineContent;
use crate::model::style::BlockStyle;

#[derive(Debug)]
struct ReservedQuery;
impl ExtensionQuery for ReservedQuery {
    const ID: &'static str = "rich.query.custom";
    type Output = usize;
}

#[derive(Debug)]
struct EmptyKeyQuery;
impl ExtensionQuery for EmptyKeyQuery {
    const ID: &'static str = "   ";
    type Output = usize;
}

#[derive(Debug)]
struct ParagraphCount {
    min_len: usize,
}
impl ExtensionQuery for ParagraphCount {
    const ID: &'static str = "acme.doc.paragraph_count";
    type Output = usize;
}

#[derive(Debug)]
struct ConflictingParagraphCount;
impl ExtensionQuery for ConflictingParagraphCount {
    const ID: &'static str = "acme.doc.paragraph_count";
    type Output = String;
}

#[test]
fn extension_query_registry_enforces_keys_and_type_safety() {
    let mut registry = ExtensionRegistry::new();
    assert_eq!(
        registry.register_query::<ReservedQuery>(|_, _| 0),
        Err(ExtensionRegistrationError::ReservedKey {
            namespace: ExtensionNamespace::Query,
            key: ReservedQuery::ID,
        })
    );
    assert_eq!(
        registry.register_query::<EmptyKeyQuery>(|_, _| 0),
        Err(ExtensionRegistrationError::EmptyKey {
            namespace: ExtensionNamespace::Query,
        })
    );

    let mut document = Document::new();
    document.add_paragraph(InlineContent::plain("hi"), BlockStyle::default());
    document.add_paragraph(InlineContent::plain("hello world"), BlockStyle::default());
    let search = SearchState::default();
    let context = QueryContext::new(&document, None, InteractionPolicy::viewer(), &search, None);

    assert_eq!(
        registry.execute_extension_query(&ParagraphCount { min_len: 1 }, &context),
        Err(QueryError::UnregisteredQuery)
    );

    registry
        .register_query::<ParagraphCount>(|query, context| {
            context
                .document()
                .blocks
                .iter()
                .filter(|block| {
                    block
                        .kind
                        .inline_content()
                        .is_some_and(|inline| inline.text.len() >= query.min_len)
                })
                .count()
        })
        .expect("register ParagraphCount");
    assert!(registry.has_query(ParagraphCount::ID));

    assert_eq!(
        registry.register_query::<ParagraphCount>(|_, _| 0),
        Err(ExtensionRegistrationError::DuplicateKey {
            namespace: ExtensionNamespace::Query,
            key: ParagraphCount::ID,
        })
    );

    assert_eq!(
        registry.execute_extension_query(&ParagraphCount { min_len: 5 }, &context),
        Ok(1)
    );
    assert_eq!(
        registry.execute_extension_query(&ConflictingParagraphCount, &context),
        Err(QueryError::MismatchedQueryType)
    );

    assert!(registry.unregister_query::<ParagraphCount>());
    assert!(!registry.has_query(ParagraphCount::ID));
    assert_eq!(
        registry.execute_extension_query(&ParagraphCount { min_len: 1 }, &context),
        Err(QueryError::UnregisteredQuery)
    );
}

#[derive(Debug)]
struct InspectFirstBlock;
impl ExtensionCommand for InspectFirstBlock {
    const ID: &'static str = "acme.test.inspect_first";
    type Effect = ReadOnly;
}

#[derive(Debug)]
struct AppendParagraph {
    text: String,
}
impl ExtensionCommand for AppendParagraph {
    const ID: &'static str = "acme.test.append_paragraph";
    type Effect = Edit;
}

#[derive(Debug)]
struct ConflictingAppend;
impl ExtensionCommand for ConflictingAppend {
    const ID: &'static str = "acme.test.append_paragraph";
    type Effect = ReadOnly;
}

#[test]
fn extension_command_headless_execution_and_undo_round_trip() {
    use crate::model::block::{BlockKind, BlockNode};
    use crate::model::transaction::{History, Step};

    let mut registry = ExtensionRegistry::new();
    let mut document = Document::new();
    let first_id = document.add_paragraph(InlineContent::plain("Hello"), BlockStyle::default());
    let mut history = History::default();

    assert_eq!(
        registry.execute_command(InspectFirstBlock, &document, None),
        CommandExecutionResult::Unregistered
    );

    registry
        .register_read_command::<InspectFirstBlock>(|_command, context| {
            if let Some(first) = context.document().blocks.first() {
                context.invalidate_block_layout(first.id);
                ReadCommandOutcome::Executed
            } else {
                ReadCommandOutcome::NoOp
            }
        })
        .expect("register read command");
    registry
        .register_edit_command::<AppendParagraph>(|command, context| {
            let id = context.reserve_block_id();
            Some(Transaction::new(vec![Step::InsertBlock {
                index: context.document().blocks.len(),
                block: BlockNode::new(
                    id,
                    BlockKind::paragraph(InlineContent::plain(&command.text)),
                    BlockStyle::default(),
                ),
            }]))
        })
        .expect("register edit command");

    assert_eq!(
        registry.execute_command(InspectFirstBlock, &document, None),
        CommandExecutionResult::Read {
            outcome: ReadCommandOutcome::Executed,
            invalidated_blocks: vec![first_id],
        }
    );
    assert_eq!(
        registry.execute_command(ConflictingAppend, &document, None),
        CommandExecutionResult::Mismatched
    );

    let CommandExecutionResult::Edit {
        transaction: Some(transaction),
        next_block_id,
        history_group,
    } = registry.execute_command(
        AppendParagraph {
            text: "World".into(),
        },
        &document,
        None,
    )
    else {
        panic!("expected edit transaction");
    };
    document.reserve_block_ids_up_to(next_block_id);
    let applied = document.apply(*transaction);
    history.push_inverse_grouped(applied.inverse, history_group);
    assert_eq!(document.blocks.len(), 2);
    assert_eq!(
        document.blocks[1]
            .kind
            .inline_content()
            .map(|inline| inline.text.as_str()),
        Some("World")
    );

    history.undo(&mut document).expect("undo extension edit");
    assert_eq!(document.blocks.len(), 1);
}
