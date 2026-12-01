//! Core slash command completion provider for Richmark.
//!
//! Supplies `/` block formatting and insertion commands that merge with built-in
//! `gpui-rich` extension providers (emoji, equations, and Mermaid diagrams).

use crate::flowchart;
use crate::table_picker::OpenTablePicker;
use crate::table_size_picker::{TableSizePickerConfig, TableSizeSpec, parse_table_dimensions};
use gpui_kit::{App, WeakEntity};
use gpui_rich::gpui::{
    completion::{
        CompletionAccept, CompletionBlockScope, CompletionDetail, CompletionItem,
        CompletionProvider, CompletionQueryContext, CompletionQueryResult, CompletionTrigger,
        fuzzy_match_label,
    },
    view::RichDocumentView,
};
use gpui_rich::model::{
    block::{ListKind, NumberStyle},
    command::RichCommand,
    extensions::mermaid::InsertFlowchartDiagram,
};

/// Provider identifier for Richmark's core slash command menu.
pub const SLASH_COMMAND_PROVIDER_ID: &str = "richmark.slash";

struct SlashCommandEntry {
    id: &'static str,
    label: &'static str,
    subtitle: &'static str,
    badge: &'static str,
    aliases: &'static [&'static str],
    command: RichCommand,
    detail: Option<CompletionDetail>,
}

fn match_entry(query: &str, entry: &SlashCommandEntry) -> Option<(i32, Vec<usize>)> {
    if let Some(label_match) = fuzzy_match_label(query, entry.label) {
        return Some(label_match);
    }
    entry
        .aliases
        .iter()
        .filter_map(|alias| fuzzy_match_label(query, alias))
        .max_by_key(|(score, _)| *score)
        .map(|(score, _)| (score - 8, Vec::new()))
}

fn core_slash_entries() -> Vec<SlashCommandEntry> {
    vec![
        SlashCommandEntry {
            id: "paragraph",
            label: "Paragraph",
            subtitle: "Plain body text block",
            badge: "P",
            aliases: &["text", "normal", "body"],
            command: RichCommand::SetHeading(None),
            detail: None,
        },
        SlashCommandEntry {
            id: "heading-1",
            label: "Heading 1",
            subtitle: "Top-level document title",
            badge: "H1",
            aliases: &["h1", "title", "#"],
            command: RichCommand::SetHeading(Some(1)),
            detail: None,
        },
        SlashCommandEntry {
            id: "heading-2",
            label: "Heading 2",
            subtitle: "Major section heading",
            badge: "H2",
            aliases: &["h2", "subtitle", "##"],
            command: RichCommand::SetHeading(Some(2)),
            detail: None,
        },
        SlashCommandEntry {
            id: "heading-3",
            label: "Heading 3",
            subtitle: "Subsection heading",
            badge: "H3",
            aliases: &["h3", "section", "###"],
            command: RichCommand::SetHeading(Some(3)),
            detail: None,
        },
        SlashCommandEntry {
            id: "heading-4",
            label: "Heading 4",
            subtitle: "Minor heading level 4",
            badge: "H4",
            aliases: &["h4", "####"],
            command: RichCommand::SetHeading(Some(4)),
            detail: None,
        },
        SlashCommandEntry {
            id: "heading-5",
            label: "Heading 5",
            subtitle: "Minor heading level 5",
            badge: "H5",
            aliases: &["h5", "#####"],
            command: RichCommand::SetHeading(Some(5)),
            detail: None,
        },
        SlashCommandEntry {
            id: "heading-6",
            label: "Heading 6",
            subtitle: "Minor heading level 6",
            badge: "H6",
            aliases: &["h6", "######"],
            command: RichCommand::SetHeading(Some(6)),
            detail: None,
        },
        SlashCommandEntry {
            id: "bullet-list",
            label: "Bullet List",
            subtitle: "Unordered list with bullet markers",
            badge: "list",
            aliases: &["ul", "unordered", "bullets", "-"],
            command: RichCommand::ToggleList(ListKind::Bullet),
            detail: None,
        },
        SlashCommandEntry {
            id: "numbered-list",
            label: "Numbered List",
            subtitle: "Ordered list with decimal numbering",
            badge: "1.",
            aliases: &["ol", "ordered", "numbers", "1."],
            command: RichCommand::ToggleList(ListKind::Ordered(NumberStyle::Decimal)),
            detail: None,
        },
        SlashCommandEntry {
            id: "checklist",
            label: "Checklist",
            subtitle: "Interactive task list with checkboxes",
            badge: "todo",
            aliases: &["todo", "task", "checkbox", "[]"],
            command: RichCommand::ToggleList(ListKind::Checklist),
            detail: None,
        },
        SlashCommandEntry {
            id: "blockquote",
            label: "Blockquote",
            subtitle: "Indented quotation block",
            badge: "quote",
            aliases: &["quote", "callout", ">"],
            command: RichCommand::ToggleBlockquote,
            detail: None,
        },
        SlashCommandEntry {
            id: "code-block",
            label: "Code Block",
            subtitle: "Monospace block for source code",
            badge: "```",
            aliases: &["code", "fence", "pre", "```"],
            command: RichCommand::ToggleCodeBlock,
            detail: Some(
                CompletionDetail::new(
                    "Code Block",
                    "Converts the current paragraph into a monospace code block.",
                )
                .with_preview("fn main() {\n    println!(\"hello\");\n}"),
            ),
        },
        SlashCommandEntry {
            id: "horizontal-rule",
            label: "Horizontal Rule",
            subtitle: "Insert a horizontal section divider",
            badge: "---",
            aliases: &["divider", "hr", "line", "separator", "---"],
            command: RichCommand::InsertHorizontalRule,
            detail: None,
        },
        SlashCommandEntry {
            id: "flowchart",
            label: "Flowchart.js",
            subtitle: "Insert an editable Flowchart.js diagram",
            badge: "diagram",
            aliases: &[],
            command: RichCommand::extension(InsertFlowchartDiagram {
                source: flowchart::DEFAULT_SOURCE.into(),
            }),
            detail: None,
        },
        SlashCommandEntry {
            id: "table",
            label: "Table",
            subtitle: "Choose rows, columns, and header row",
            badge: "table",
            aliases: &["grid", "rows", "columns"],
            command: RichCommand::extension(OpenTablePicker::default()),
            detail: Some(
                CompletionDetail::new(
                    "Structured Table",
                    "Opens the table size picker at the caret. You can also type /4x5 or /table4x5 directly.",
                )
                .with_preview("Grid + steppers · ↑↓←→ resize · Tab header · Enter insert"),
            ),
        },
    ]
}

/// Completion provider registering Richmark's core `/` block commands.
pub struct SlashCommandProvider {
    triggers: [CompletionTrigger; 2],
}

impl SlashCommandProvider {
    /// Creates a new [`SlashCommandProvider`] triggered by `/` and manual completion (`Ctrl+Space`).
    pub fn new() -> Self {
        Self {
            triggers: [CompletionTrigger::prefix("/"), CompletionTrigger::Manual],
        }
    }
}

impl Default for SlashCommandProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl CompletionProvider for SlashCommandProvider {
    fn id(&self) -> &'static str {
        SLASH_COMMAND_PROVIDER_ID
    }

    fn triggers(&self) -> &[CompletionTrigger] {
        &self.triggers
    }

    fn block_scope(&self) -> CompletionBlockScope {
        CompletionBlockScope::ProseOnly
    }

    fn priority(&self) -> i32 {
        10
    }

    fn header_title(&self) -> Option<&str> {
        Some("Slash Commands")
    }

    fn query(
        &self,
        context: &CompletionQueryContext<'_>,
        _view: WeakEntity<RichDocumentView>,
        _application: &mut App,
    ) -> CompletionQueryResult {
        let mut items = Vec::new();
        if let Some((rows, columns)) = parse_table_dimensions(context.query()) {
            let spec =
                TableSizePickerConfig::default().clamp(TableSizeSpec::new(rows, columns, true));
            items.push(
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
                    "Insert a {}×{} table with a header row",
                    spec.rows, spec.columns
                ))
                .with_badge("table")
                .with_match(120, Vec::new()),
            );
            items.push(
                CompletionItem::new(
                    "table-customize",
                    format!("Customize Table ({}×{})", spec.rows, spec.columns),
                    CompletionAccept::command(RichCommand::extension(
                        OpenTablePicker::with_initial(spec),
                    )),
                )
                .with_subtitle("Open the table size picker with these dimensions")
                .with_badge("picker")
                .with_match(100, Vec::new()),
            );
        }

        for entry in core_slash_entries() {
            if let Some((score, match_indices)) = match_entry(context.query(), &entry) {
                let mut item = CompletionItem::new(
                    entry.id,
                    entry.label,
                    CompletionAccept::command(entry.command),
                )
                .with_subtitle(entry.subtitle)
                .with_badge(entry.badge)
                .with_match(score, match_indices);
                if let Some(detail) = entry.detail {
                    item = item.with_detail(detail);
                }
                items.push(item);
            }
        }
        CompletionQueryResult::Ready(items)
    }
}
