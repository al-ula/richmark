//! Canonical slash command registration for Richmark.
//!
//! Registers Richmark's core block formatting, insertion, code language, table, and Flowchart.js
//! commands into `gpui-rich`'s unified `/` slash command registry so they merge seamlessly with
//! built-in extension commands (`/mermaid`, `/math`, `/emoji`).

mod media;

pub use self::media::{InsertImage, InsertLink};
use self::media::{image_command, link_command, plan_insert_image, plan_insert_link};
use crate::flowchart;
use crate::footnote_picker::OpenFootnotePicker;
use crate::table_picker::OpenTablePicker;
use crate::table_size_picker::{TableSizePickerConfig, TableSizeSpec, parse_table_dimensions};
use gpui_kit::Context;
use gpui_rich::gpui::{
    completion::{
        CompletionAccept, CompletionDetail, CompletionItem, fuzzy_match_label,
        inline_preview_suffix,
    },
    extension::{EditCommandContext, ExtensionPlugin, ExtensionRegistrationError},
    slash::{SlashArgSpec, SlashCommandSpec, SlashInvocation, SlashPlacement, SlashSubcommandSpec},
    view::RichDocumentView,
};
use gpui_rich::model::{
    block::{BlockKind, BlockNode, ListKind, NumberStyle},
    command::{Edit, ExtensionCommand, RichCommand},
    extensions::mermaid::InsertFlowchartDiagram,
    inline::InlineContent,
    selection::{Affinity, DocPos, DocumentSelection},
    style::{BlockStyle, StyleId},
    transaction::{Step, Transaction},
};
use std::rc::Rc;

const COMMON_CODE_LANGUAGES: &[(&str, &str)] = &[
    ("rust", "Rust"),
    ("typescript", "TypeScript"),
    ("javascript", "JavaScript"),
    ("python", "Python"),
    ("json", "JSON"),
    ("toml", "TOML"),
    ("yaml", "YAML"),
    ("bash", "Bash / Shell"),
    ("sql", "SQL"),
    ("html", "HTML"),
    ("css", "CSS"),
    ("markdown", "Markdown"),
    ("go", "Go"),
    ("c", "C"),
    ("cpp", "C++"),
    ("java", "Java"),
];

/// Typed edit command that inserts a code block with an optional language tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InsertCodeBlock {
    pub language: Option<String>,
}

impl InsertCodeBlock {
    /// Creates an [`InsertCodeBlock`] command with an optional syntax language.
    pub fn new(language: Option<String>) -> Self {
        Self { language }
    }
}

impl ExtensionCommand for InsertCodeBlock {
    const ID: &'static str = "richmark.insert_code_block";
    type Effect = Edit;
}

/// Extension plugin registering Richmark's canonical slash commands and `/4x5` table pattern.
#[derive(Clone, Copy, Debug, Default)]
pub struct RichmarkSlashExtension;

impl RichmarkSlashExtension {
    /// Creates a new [`RichmarkSlashExtension`].
    pub const fn new() -> Self {
        Self
    }
}

impl ExtensionPlugin for RichmarkSlashExtension {
    fn install(
        self,
        view: &mut RichDocumentView,
        _cx: &mut Context<RichDocumentView>,
    ) -> Result<(), ExtensionRegistrationError> {
        view.register_edit_command::<InsertCodeBlock>(plan_insert_code_block)?;
        view.register_edit_command::<InsertImage>(plan_insert_image)?;
        view.register_edit_command::<InsertLink>(plan_insert_link)?;
        register_richmark_slash_commands(view)
    }
}

fn plan_insert_code_block(
    command: &InsertCodeBlock,
    context: &mut EditCommandContext<'_>,
) -> Option<Transaction> {
    let block_id = context.reserve_block_id();
    let block = BlockNode::new(
        block_id,
        BlockKind::code_block(command.language.clone(), InlineContent::empty()),
        BlockStyle::named(StyleId::CODE_BLOCK),
    );
    let document = context.document();
    let index = context
        .selection()
        .and_then(|selection| match selection {
            DocumentSelection::Text { focus, .. } => focus.top_level_block_id(),
            DocumentSelection::TableCells { table_id, .. } => Some(*table_id),
        })
        .and_then(|id| {
            document
                .blocks()
                .iter()
                .position(|existing| existing.id() == id)
        })
        .map_or(document.blocks().len(), |position| position + 1);
    let caret = DocumentSelection::caret(DocPos::top_level(block_id, 0), Affinity::Downstream);
    Some(
        Transaction::new(vec![Step::InsertBlock { index, block }])
            .with_selections(context.selection().cloned(), Some(caret)),
    )
}

/// Registers all Richmark canonical slash commands and shorthand patterns on `view`.
pub fn register_richmark_slash_commands(
    view: &mut RichDocumentView,
) -> Result<(), ExtensionRegistrationError> {
    for spec in core_slash_commands() {
        view.register_slash_command(spec)?;
    }

    // Shorthand `/4x5` or `/table4x5` quick-insert pattern.
    view.register_slash_pattern(Rc::new(|query, _context| {
        let Some((rows, columns)) = parse_table_dimensions(query) else {
            return Vec::new();
        };
        build_table_dimension_items(rows, columns, true)
    }));

    Ok(())
}

fn core_slash_commands() -> Vec<SlashCommandSpec> {
    vec![
        paragraph_command(),
        heading_command(),
        list_command(),
        quote_command(),
        code_command(),
        horizontal_rule_command(),
        table_command(),
        link_command(),
        image_command(),
        footnote_command(),
        flowchart_command(),
    ]
}

fn paragraph_command() -> SlashCommandSpec {
    SlashCommandSpec::command(
        "paragraph",
        "Paragraph",
        "Plain body text block",
        RichCommand::SetHeading(None),
    )
    .with_aliases(["p", "text"])
    .with_keywords(["normal", "body", "plain", "paragraph"])
    .with_badge("P")
    .with_category("Text")
    .with_placement(SlashPlacement::BlockTransform)
}

fn heading_command() -> SlashCommandSpec {
    let levels: [(
        u8,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
    ); 6] = [
        (1, "1", "h1", "Heading 1", "Top-level document title", "#"),
        (2, "2", "h2", "Heading 2", "Major section heading", "##"),
        (3, "3", "h3", "Heading 3", "Subsection heading", "###"),
        (4, "4", "h4", "Heading 4", "Minor heading level 4", "####"),
        (5, "5", "h5", "Heading 5", "Minor heading level 5", "#####"),
        (6, "6", "h6", "Heading 6", "Minor heading level 6", "######"),
    ];

    let subcommands = levels
        .into_iter()
        .map(|(level, name, alias, label, description, hashes)| {
            SlashSubcommandSpec::command(
                name,
                label,
                description,
                RichCommand::SetHeading(Some(level)),
            )
            .with_aliases([alias, hashes])
            .with_keywords(["heading", "title", "section", alias])
            .with_badge(format!("H{level}"))
            .with_placement(SlashPlacement::BlockTransform)
            .promoted(true)
        })
        .collect();

    SlashCommandSpec::with_handler(
        "heading",
        "Heading",
        "Convert block to a heading (levels 1–6)",
        Rc::new(|invocation| {
            let level = invocation
                .args
                .first()
                .and_then(|raw| raw.parse::<u8>().ok())
                .filter(|level| (1..=6).contains(level))
                .unwrap_or(1);
            Some(CompletionAccept::command(RichCommand::SetHeading(Some(
                level,
            ))))
        }),
    )
    .with_aliases(["h"])
    .with_keywords(["heading", "title", "subtitle", "section", "header"])
    .with_badge("H1–6")
    .with_category("Text")
    .with_placement(SlashPlacement::BlockTransform)
    .with_subcommands(subcommands)
}

fn list_command() -> SlashCommandSpec {
    SlashCommandSpec::command(
        "list",
        "List",
        "Start a bullet, numbered, or checklist",
        RichCommand::ToggleList(ListKind::Bullet),
    )
    .with_keywords([
        "list",
        "ul",
        "ol",
        "bullet",
        "numbered",
        "checklist",
        "todo",
        "task",
    ])
    .with_badge("list")
    .with_category("Lists")
    .with_placement(SlashPlacement::BlockTransform)
    .with_subcommands(vec![
        SlashSubcommandSpec::command(
            "bullet",
            "Bullet List",
            "Unordered list with bullet markers",
            RichCommand::ToggleList(ListKind::Bullet),
        )
        .with_aliases(["ul", "unordered", "bullets", "-"])
        .with_keywords(["bullet", "unordered", "ul", "list"])
        .with_badge("list")
        .with_placement(SlashPlacement::BlockTransform)
        .promoted(true),
        SlashSubcommandSpec::command(
            "numbered",
            "Numbered List",
            "Ordered list with decimal numbering",
            RichCommand::ToggleList(ListKind::Ordered(NumberStyle::Decimal)),
        )
        .with_aliases(["ol", "ordered", "numbers", "1."])
        .with_keywords(["numbered", "ordered", "ol", "numbers", "list"])
        .with_badge("1.")
        .with_placement(SlashPlacement::BlockTransform)
        .promoted(true),
        SlashSubcommandSpec::command(
            "checklist",
            "Checklist",
            "Interactive task list with checkboxes",
            RichCommand::ToggleList(ListKind::Checklist),
        )
        .with_aliases(["todo", "task", "checkbox", "[]"])
        .with_keywords(["checklist", "todo", "task", "checkbox", "list"])
        .with_badge("todo")
        .with_placement(SlashPlacement::BlockTransform)
        .promoted(true),
    ])
}

fn quote_command() -> SlashCommandSpec {
    SlashCommandSpec::command(
        "quote",
        "Blockquote",
        "Indented quotation block",
        RichCommand::ToggleBlockquote,
    )
    .with_aliases(["blockquote", ">"])
    .with_keywords(["quote", "blockquote", "callout", "citation"])
    .with_badge("quote")
    .with_category("Text")
    .with_placement(SlashPlacement::BlockTransform)
}

fn code_command() -> SlashCommandSpec {
    SlashCommandSpec::with_handler(
        "code",
        "Code Block",
        "Monospace block for source code",
        Rc::new(|invocation| {
            let language = invocation
                .args
                .first()
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty());
            if let Some(language) = language {
                Some(CompletionAccept::command(RichCommand::extension(
                    InsertCodeBlock::new(Some(language)),
                )))
            } else {
                Some(CompletionAccept::command(RichCommand::ToggleCodeBlock))
            }
        }),
    )
    .with_aliases(["code-block", "fence", "pre", "```"])
    .with_keywords(["code", "fence", "pre", "snippet", "source", "monospace"])
    .with_badge("```")
    .with_category("Text")
    .with_placement(SlashPlacement::BlockTransform)
    .with_args(vec![
        SlashArgSpec::optional_token("language")
            .with_description("Syntax language (for example rust, python, json)"),
    ])
    .with_detail(
        CompletionDetail::new(
            "Code Block",
            "Creates a monospace code block. Type /code <language> to set syntax highlighting.",
        )
        .with_preview("fn main() {\n    println!(\"hello\");\n}"),
    )
    .with_arg_completer(Rc::new(complete_code_language))
}

fn complete_code_language(invocation: &SlashInvocation<'_>) -> Vec<CompletionItem> {
    let prefix = invocation.args.first().map(String::as_str).unwrap_or("");
    let mut items = Vec::new();
    let mut exact_seen = false;

    for &(language_id, display_name) in COMMON_CODE_LANGUAGES {
        if language_id.eq_ignore_ascii_case(prefix) {
            exact_seen = true;
        }
        let matched = fuzzy_match_label(prefix, language_id).or_else(|| {
            fuzzy_match_label(prefix, display_name).map(|(score, _)| (score - 6, Vec::new()))
        });
        let Some((score, indices)) = matched else {
            continue;
        };
        let mut item = CompletionItem::new(
            format!("slash.code.lang.{language_id}"),
            format!("Code Block ({display_name})"),
            CompletionAccept::command(RichCommand::extension(InsertCodeBlock::new(Some(
                language_id.to_owned(),
            )))),
        )
        .with_subtitle(format!("Insert a {display_name} code block"))
        .with_command_hint(format!("/code {language_id}"))
        .with_badge(language_id)
        .with_match(400 + score, indices);
        if let Some(preview) = inline_preview_suffix(prefix, language_id) {
            item = item.with_inline_preview(preview);
        }
        items.push(item);
    }

    if !prefix.is_empty() && !exact_seen {
        items.push(
            CompletionItem::new(
                format!("slash.code.lang.custom.{prefix}"),
                format!("Code Block ({prefix})"),
                CompletionAccept::command(RichCommand::extension(InsertCodeBlock::new(Some(
                    prefix.to_owned(),
                )))),
            )
            .with_subtitle(format!("Insert a code block tagged \"{prefix}\""))
            .with_command_hint(format!("/code {prefix}"))
            .with_badge("custom")
            .with_match(380, Vec::new()),
        );
    }

    items
}

fn horizontal_rule_command() -> SlashCommandSpec {
    SlashCommandSpec::command(
        "hr",
        "Horizontal Rule",
        "Insert a horizontal section divider",
        RichCommand::InsertHorizontalRule,
    )
    .with_aliases(["divider", "horizontal-rule", "---"])
    .with_keywords(["divider", "hr", "line", "separator", "rule", "horizontal"])
    .with_badge("---")
    .with_category("Insert")
    .with_placement(SlashPlacement::BlockInsert)
}

fn flowchart_command() -> SlashCommandSpec {
    SlashCommandSpec::command(
        "flowchart",
        "Flowchart.js",
        "Insert an editable Flowchart.js diagram",
        RichCommand::extension(InsertFlowchartDiagram {
            source: flowchart::DEFAULT_SOURCE.into(),
        }),
    )
    .with_aliases(["flowchartjs", "flowchart.js"])
    .with_keywords(["diagram", "chart", "flow", "nodes", "graph", "flowchart"])
    .with_badge("diagram")
    .with_category("Media")
    .with_placement(SlashPlacement::BlockInsert)
    .with_detail(
        CompletionDetail::new(
            "Flowchart.js",
            "Inserts an editable Flowchart.js node-and-edge diagram block.",
        )
        .with_preview(flowchart::DEFAULT_SOURCE),
    )
}

fn table_command() -> SlashCommandSpec {
    SlashCommandSpec::with_handler(
        "table",
        "Table",
        "Choose rows, columns, and header row",
        Rc::new(|invocation| {
            if let Some((rows, columns, with_header)) =
                parse_table_invocation_args(&invocation.args)
            {
                let spec = TableSizePickerConfig::default().clamp(TableSizeSpec::new(
                    rows,
                    columns,
                    with_header,
                ));
                return Some(CompletionAccept::command(RichCommand::InsertTable {
                    rows: spec.rows,
                    columns: spec.columns,
                    with_header: spec.with_header,
                }));
            }
            Some(CompletionAccept::command(RichCommand::extension(
                OpenTablePicker::default(),
            )))
        }),
    )
    .with_aliases(["grid"])
    .with_keywords(["table", "grid", "rows", "columns", "spreadsheet", "matrix"])
    .with_badge("table")
    .with_category("Insert")
    .with_placement(SlashPlacement::BlockInsert)
    .with_args(vec![
        SlashArgSpec::optional_token("rows×cols").with_description("Dimensions such as 4x5 or 4 5"),
        SlashArgSpec::optional_enum("style", ["header", "plain"])
            .with_description("Include or omit the header row"),
    ])
    .with_detail(
        CompletionDetail::new(
            "Structured Table",
            "Opens the table size picker, or type /table 4x5, /table 4 5, or /table 4x5 plain.",
        )
        .with_preview("Grid + steppers · ↑↓←→ resize · Tab header · Enter insert"),
    )
    .with_subcommands(vec![
        SlashSubcommandSpec::command(
            "picker",
            "Table Size Picker",
            "Open the interactive table dimension picker",
            RichCommand::extension(OpenTablePicker::default()),
        )
        .with_badge("picker"),
    ])
    .with_arg_completer(Rc::new(|invocation| {
        if let Some((rows, columns, with_header)) = parse_table_invocation_args(&invocation.args) {
            return build_table_dimension_items(rows, columns, with_header);
        }
        Vec::new()
    }))
}

fn footnote_command() -> SlashCommandSpec {
    SlashCommandSpec::with_handler(
        "footnote",
        "Footnote",
        "Insert a footnote reference or create a new footnote",
        Rc::new(|invocation| {
            let command = match invocation.args.first().map(String::as_str) {
                Some(id) if !id.trim().is_empty() => OpenFootnotePicker::direct(id.trim()),
                _ => OpenFootnotePicker::default(),
            };
            Some(CompletionAccept::command(RichCommand::extension(command)))
        }),
    )
    .with_aliases(["fn", "note"])
    .with_keywords(["footnote", "note", "reference", "citation", "footer"])
    .with_badge("[^]")
    .with_category("Insert")
    .with_placement(SlashPlacement::Inline)
    .with_args(vec![SlashArgSpec::optional_token("id").with_description(
        "Optional footnote identifier (for example 1 or arch)",
    )])
}

fn parse_table_invocation_args(args: &[String]) -> Option<(usize, usize, bool)> {
    let first = args.first()?;
    let (rows, columns, flag_index) = if let Some((rows, columns)) = parse_table_dimensions(first) {
        (rows, columns, 1usize)
    } else {
        let rows = first.parse::<usize>().ok().filter(|value| *value > 0)?;
        let columns = args
            .get(1)?
            .parse::<usize>()
            .ok()
            .filter(|value| *value > 0)?;
        (rows, columns, 2usize)
    };
    let with_header = match args.get(flag_index).map(String::as_str) {
        Some(flag)
            if flag.eq_ignore_ascii_case("plain")
                || flag.eq_ignore_ascii_case("no-header")
                || flag.eq_ignore_ascii_case("noheader") =>
        {
            false
        }
        _ => true,
    };
    Some((rows, columns, with_header))
}

fn build_table_dimension_items(
    rows: usize,
    columns: usize,
    with_header: bool,
) -> Vec<CompletionItem> {
    let spec =
        TableSizePickerConfig::default().clamp(TableSizeSpec::new(rows, columns, with_header));
    let header_note = if spec.with_header {
        "with a header row"
    } else {
        "without a header row"
    };
    let syntax = if spec.with_header {
        format!("/table {}x{}", spec.rows, spec.columns)
    } else {
        format!("/table {}x{} plain", spec.rows, spec.columns)
    };
    vec![
        CompletionItem::new(
            "table-quick-insert",
            format!("Table ({}×{})", spec.rows, spec.columns),
            CompletionAccept::command(RichCommand::InsertTable {
                rows: spec.rows,
                columns: spec.columns,
                with_header: spec.with_header,
            }),
        )
        .with_subtitle(format!(
            "Insert a {}×{} table {header_note}",
            spec.rows, spec.columns
        ))
        .with_command_hint(syntax)
        .with_badge("table")
        .with_match(620, Vec::new()),
        CompletionItem::new(
            "table-customize",
            format!("Customize Table ({}×{})", spec.rows, spec.columns),
            CompletionAccept::command(RichCommand::extension(OpenTablePicker::with_initial(spec))),
        )
        .with_subtitle("Open the table size picker with these dimensions")
        .with_command_hint("/table picker")
        .with_badge("picker")
        .with_match(560, Vec::new()),
    ]
}
