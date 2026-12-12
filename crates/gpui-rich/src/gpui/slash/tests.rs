use super::*;
use crate::gpui::completion::{CompletionSessionId, CompletionTriggerKind};
use crate::model::block::{BlockId, BlockKind, Document};
use crate::model::inline::InlineContent;
use crate::model::style::BlockStyle;

fn make_context<'doc>(
    document: &'doc Document,
    block_id: BlockId,
    block_kind: &'doc BlockKind,
    query: &'doc str,
    trigger_start: usize,
) -> CompletionQueryContext<'doc> {
    CompletionQueryContext {
        session_id: CompletionSessionId(1),
        query_revision: 1,
        block_id,
        block_kind,
        trigger: CompletionTriggerKind::Prefix("/".into()),
        query,
        trigger_start,
        caret_offset: trigger_start + 1 + query.len(),
        document,
        selection: None,
        source_text: None,
    }
}

#[test]
fn parser_handles_subcommands_quoted_args_and_raw_tail() {
    let simple = parse_slash_input("mermaid");
    assert_eq!(simple.command_token, "mermaid");
    assert!(!simple.has_args_separator);
    assert!(simple.tokens.is_empty());

    let with_sub = parse_slash_input("mermaid sequence");
    assert_eq!(with_sub.command_token, "mermaid");
    assert!(with_sub.has_args_separator);
    assert_eq!(with_sub.tokens, vec!["sequence"]);
    assert!(!with_sub.has_trailing_space);
    assert_eq!(with_sub.active_arg_prefix(), "sequence");

    let with_tail = parse_slash_input("math inline E = mc^2");
    assert_eq!(with_tail.command_token, "math");
    assert_eq!(with_tail.tokens, vec!["inline", "E", "=", "mc^2"]);
    assert_eq!(with_tail.tail_after_first_arg(), "E = mc^2");

    let quoted = parse_slash_input("callout \"Heads up\" ");
    assert_eq!(quoted.tokens, vec!["Heads up"]);
    assert!(quoted.has_trailing_space);
    assert_eq!(quoted.active_arg_index(), 1);
    assert_eq!(quoted.active_arg_prefix(), "");

    let leading_space = parse_slash_input(" hello");
    assert!(leading_space.starts_with_whitespace);
}

#[test]
fn loose_keyword_search_surfaces_both_flowchart_and_mermaid_and_handles_typos() {
    let mut registry = SlashRegistryState::default();
    let register_mermaid = registry.register_command(
        SlashCommandSpec::command(
            "mermaid",
            "Mermaid Diagram",
            "Insert an interactive Mermaid diagram",
            RichCommand::InsertHorizontalRule,
        )
        .with_aliases(["mmd"])
        .with_keywords(["diagram", "flowchart", "chart", "graph"])
        .with_subcommands(vec![
            SlashSubcommandSpec::command(
                "flowchart",
                "Mermaid: Flowchart",
                "Flowchart diagram",
                RichCommand::InsertHorizontalRule,
            )
            .promoted(true),
            SlashSubcommandSpec::command(
                "sequence",
                "Mermaid: Sequence",
                "Sequence diagram",
                RichCommand::InsertHorizontalRule,
            )
            .promoted(true),
            SlashSubcommandSpec::command(
                "internal",
                "Mermaid: Internal",
                "Unpromoted subcommand",
                RichCommand::InsertHorizontalRule,
            ),
        ]),
    );
    assert!(register_mermaid.is_ok());

    let register_flowchart = registry.register_command(
        SlashCommandSpec::command(
            "flowchart",
            "Flowchart.js",
            "Insert a Flowchart.js diagram",
            RichCommand::InsertHorizontalRule,
        )
        .with_keywords(["diagram", "chart", "flow"]),
    );
    assert!(register_flowchart.is_ok());

    let mut document = Document::new();
    let block_id =
        document.add_paragraph(InlineContent::plain("/flowchart"), BlockStyle::default());
    let block_kind = BlockKind::paragraph(InlineContent::plain("/flowchart"));

    // Empty `/` query includes root commands and promoted subcommands, omitting unpromoted ones.
    let empty_context = make_context(&document, block_id, &block_kind, "", 0);
    let empty_items = registry.query_items(&empty_context);
    let empty_ids: Vec<&str> = empty_items.iter().map(|item| item.id.as_ref()).collect();
    assert!(empty_ids.contains(&"slash.mermaid"));
    assert!(empty_ids.contains(&"slash.mermaid.flowchart"));
    assert!(empty_ids.contains(&"slash.mermaid.sequence"));
    assert!(empty_ids.contains(&"slash.flowchart"));
    assert!(!empty_ids.contains(&"slash.mermaid.internal"));

    // `/flowchart` surfaces both Flowchart.js (exact canonical) and Mermaid: Flowchart (subcommand).
    let context = make_context(&document, block_id, &block_kind, "flowchart", 0);
    let mut items = registry.query_items(&context);
    items.sort_by_key(|item| std::cmp::Reverse(item.score));
    let ids: Vec<&str> = items.iter().map(|item| item.id.as_ref()).collect();
    assert!(ids.contains(&"slash.flowchart"));
    assert!(ids.contains(&"slash.mermaid.flowchart"));
    assert_eq!(ids.first().copied(), Some("slash.flowchart"));

    // `/diagram` surfaces both Mermaid Diagram and Flowchart.js via loose keyword.
    let diagram_context = make_context(&document, block_id, &block_kind, "diagram", 0);
    let diagram_items = registry.query_items(&diagram_context);
    let diagram_ids: Vec<&str> = diagram_items.iter().map(|item| item.id.as_ref()).collect();
    assert!(diagram_ids.contains(&"slash.mermaid"));
    assert!(diagram_ids.contains(&"slash.flowchart"));

    // Partial first token + subcommand (`/merm seq`) resolves to Mermaid: Sequence.
    let partial_context = make_context(&document, block_id, &block_kind, "merm seq", 0);
    let partial_items = registry.query_items(&partial_context);
    assert!(
        partial_items
            .iter()
            .any(|item| item.id.as_ref() == "slash.mermaid.sequence")
    );

    // Typo tolerance (`/mermiad`) still matches `/mermaid`.
    let typo_context = make_context(&document, block_id, &block_kind, "mermiad", 0);
    let typo_items = registry.query_items(&typo_context);
    assert!(
        typo_items
            .iter()
            .any(|item| item.id.as_ref() == "slash.mermaid")
    );

    // Leading space (`/ `) dismisses immediately.
    let space_context = make_context(&document, block_id, &block_kind, " ", 0);
    assert!(registry.query_items(&space_context).is_empty());
}

#[test]
fn inline_trigger_boosts_inline_placement_commands() {
    let mut registry = SlashRegistryState::default();
    assert!(
        registry
            .register_command(
                SlashCommandSpec::command(
                    "emoji",
                    "Emoji Picker",
                    "Insert an emoji",
                    RichCommand::InsertText("😀".into()),
                )
                .with_placement(SlashPlacement::Inline),
            )
            .is_ok()
    );
    assert!(
        registry
            .register_command(
                SlashCommandSpec::command(
                    "hr",
                    "Horizontal Rule",
                    "Insert a divider",
                    RichCommand::InsertHorizontalRule,
                )
                .with_placement(SlashPlacement::BlockInsert),
            )
            .is_ok()
    );

    let mut document = Document::new();
    let text = "Hello /";
    let block_id = document.add_paragraph(InlineContent::plain(text), BlockStyle::default());
    let block_kind = BlockKind::paragraph(InlineContent::plain(text));

    let context = make_context(&document, block_id, &block_kind, "", 6);
    assert!(context.is_inline_trigger());
    let mut items = registry.query_items(&context);
    items.sort_by_key(|item| std::cmp::Reverse(item.score));
    assert_eq!(
        items.first().map(|item| item.id.as_ref()),
        Some("slash.emoji")
    );
}
