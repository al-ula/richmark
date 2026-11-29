use gpui_kit::{App, WeakEntity};
use gpui_rich::gpui::completion::{
    CompletionAccept, CompletionAcceptKeys, CompletionBlockScope, CompletionDetail, CompletionItem,
    CompletionProvider, CompletionQueryContext, CompletionQueryResult, CompletionTrigger,
    fuzzy_match_label, inline_preview_suffix,
};
use gpui_rich::model::block::ListKind;
use gpui_rich::model::inline::ChipKind;
use gpui_rich::prelude::*;

pub struct DocsSlashCompletionProvider {
    triggers: [CompletionTrigger; 2],
}

impl DocsSlashCompletionProvider {
    pub fn new() -> Self {
        Self {
            triggers: [CompletionTrigger::prefix("/"), CompletionTrigger::Manual],
        }
    }
}

impl CompletionProvider for DocsSlashCompletionProvider {
    fn id(&self) -> &'static str {
        "docs_viewer.slash"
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
        _cx: &mut App,
    ) -> CompletionQueryResult {
        struct SlashEntry {
            id: &'static str,
            label: &'static str,
            subtitle: &'static str,
            badge: &'static str,
            command: RichCommand,
            detail: Option<CompletionDetail>,
        }

        let entries = [
            SlashEntry {
                id: "heading-1",
                label: "Heading 1",
                subtitle: "Large section title",
                badge: "H1",
                command: RichCommand::SetHeading(Some(1)),
                detail: None,
            },
            SlashEntry {
                id: "heading-2",
                label: "Heading 2",
                subtitle: "Subsection heading",
                badge: "H2",
                command: RichCommand::SetHeading(Some(2)),
                detail: None,
            },
            SlashEntry {
                id: "heading-3",
                label: "Heading 3",
                subtitle: "Minor section heading",
                badge: "H3",
                command: RichCommand::SetHeading(Some(3)),
                detail: None,
            },
            SlashEntry {
                id: "bullet-list",
                label: "Bullet List",
                subtitle: "Start an unordered bullet list",
                badge: "list",
                command: RichCommand::ToggleList(ListKind::Bullet),
                detail: None,
            },
            SlashEntry {
                id: "checklist",
                label: "Checklist",
                subtitle: "Interactive task list with checkboxes",
                badge: "todo",
                command: RichCommand::ToggleList(ListKind::Checklist),
                detail: None,
            },
            SlashEntry {
                id: "blockquote",
                label: "Blockquote",
                subtitle: "Indented callout quotation",
                badge: "quote",
                command: RichCommand::ToggleBlockquote,
                detail: None,
            },
            SlashEntry {
                id: "code-block",
                label: "Code Block",
                subtitle: "Monospace block with syntax highlighting",
                badge: "```",
                command: RichCommand::ToggleCodeBlock,
                detail: Some(
                    CompletionDetail::new(
                        "Code Block",
                        "Creates a syntax-highlighted monospace block with built-in copy support.",
                    )
                    .with_preview("fn main() {\n    println!(\"hello\");\n}"),
                ),
            },
            SlashEntry {
                id: "table",
                label: "Table (3×3)",
                subtitle: "Insert a 3-column table with header row",
                badge: "table",
                command: RichCommand::InsertTable {
                    rows: 3,
                    columns: 3,
                    with_header: true,
                },
                detail: Some(
                    CompletionDetail::new(
                        "Structured Table",
                        "Inserts a resizable 3×3 grid table with a styled header row.",
                    )
                    .with_preview("| Column 1 | Column 2 | Column 3 |"),
                ),
            },
        ];

        let mut items = Vec::new();
        for entry in entries {
            if let Some((score, indices)) = fuzzy_match_label(context.query(), entry.label) {
                let mut item = CompletionItem::new(
                    entry.id,
                    entry.label,
                    CompletionAccept::command(entry.command),
                )
                .with_subtitle(entry.subtitle)
                .with_badge(entry.badge)
                .with_match(score, indices);
                if let Some(detail) = entry.detail {
                    item = item.with_detail(detail);
                }
                items.push(item);
            }
        }
        CompletionQueryResult::Ready(items)
    }
}

pub struct DocsMentionCompletionProvider {
    triggers: [CompletionTrigger; 1],
}

impl DocsMentionCompletionProvider {
    pub fn new() -> Self {
        Self {
            triggers: [CompletionTrigger::prefix_with_spaces("@")],
        }
    }
}

impl CompletionProvider for DocsMentionCompletionProvider {
    fn id(&self) -> &'static str {
        "docs_viewer.mentions"
    }

    fn triggers(&self) -> &[CompletionTrigger] {
        &self.triggers
    }

    fn block_scope(&self) -> CompletionBlockScope {
        CompletionBlockScope::ProseOnly
    }

    fn header_title(&self) -> Option<&str> {
        Some("People & Chips")
    }

    fn query(
        &self,
        context: &CompletionQueryContext<'_>,
        view: WeakEntity<RichDocumentView>,
        cx: &mut App,
    ) -> CompletionQueryResult {
        let local_people = [
            ("alex", "Alex Rivera", "Core Layout · Recent", "local"),
            ("sam", "Sam Patel", "Renderer · Recent", "local"),
        ];
        let mut initial = Vec::new();
        for (id, name, subtitle, badge) in local_people {
            if let Some((score, indices)) = fuzzy_match_label(context.query(), name) {
                initial.push(
                    CompletionItem::new(
                        id,
                        name,
                        CompletionAccept::replace_inline_object(InlineObject::SmartChip {
                            kind: ChipKind::Person,
                            label: name.to_owned(),
                            accent: None,
                        }),
                    )
                    .with_subtitle(subtitle)
                    .with_badge(badge)
                    .with_match(score, indices),
                );
            }
        }

        let query_owned = context.query().to_owned();
        let session_id = context.session_id();
        let query_revision = context.query_revision();
        let provider_id = self.id();
        let mut remote_items = initial.clone();

        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(90))
                .await;
            let directory = [
                (
                    "alice",
                    "Alice Chen",
                    "Design Systems · alice@acme.dev",
                    "dir",
                ),
                (
                    "diego",
                    "Diego Morales",
                    "Text Shaping · diego@acme.dev",
                    "dir",
                ),
                ("mina", "Mina Park", "Product · mina@acme.dev", "dir"),
            ];
            for (id, name, subtitle, badge) in directory {
                if let Some((score, indices)) = fuzzy_match_label(&query_owned, name) {
                    remote_items.push(
                        CompletionItem::new(
                            id,
                            name,
                            CompletionAccept::replace_inline_object(InlineObject::SmartChip {
                                kind: ChipKind::Person,
                                label: name.to_owned(),
                                accent: None,
                            }),
                        )
                        .with_subtitle(subtitle)
                        .with_badge(badge)
                        .with_match(score + 4, indices),
                    );
                }
            }
            if view
                .update(cx, |document_view, cx| {
                    document_view.update_completion_items(
                        session_id,
                        query_revision,
                        provider_id,
                        remote_items,
                        true,
                        cx,
                    );
                })
                .is_err()
            {
                // View was dropped before the simulated directory lookup completed.
            }
        })
        .detach();

        CompletionQueryResult::Pending { initial }
    }
}

pub struct RustCodeCompletionProvider {
    triggers: [CompletionTrigger; 2],
}

impl RustCodeCompletionProvider {
    pub fn new() -> Self {
        Self {
            triggers: [CompletionTrigger::word_prefix(2), CompletionTrigger::Manual],
        }
    }
}

impl CompletionProvider for RustCodeCompletionProvider {
    fn id(&self) -> &'static str {
        "docs_viewer.rust_symbols"
    }

    fn triggers(&self) -> &[CompletionTrigger] {
        &self.triggers
    }

    fn block_scope(&self) -> CompletionBlockScope {
        CompletionBlockScope::CodeBlocks {
            language: Some("rust".into()),
        }
    }

    fn accept_keys(&self) -> CompletionAcceptKeys {
        CompletionAcceptKeys::TabOrSelectedEnter
    }

    fn header_title(&self) -> Option<&str> {
        Some("Rust Symbols")
    }

    fn query(
        &self,
        context: &CompletionQueryContext<'_>,
        _view: WeakEntity<RichDocumentView>,
        _cx: &mut App,
    ) -> CompletionQueryResult {
        let symbols: [(&str, &str, &str, Option<&str>); 8] = [
            ("return", "keyword", "kw", None),
            (
                "retain",
                "fn(&mut self, f: F)",
                "method",
                Some("Retains only the elements specified by the predicate."),
            ),
            (
                "Result",
                "enum Result<T, E>",
                "type",
                Some("Type used for returning and propagating recoverable errors."),
            ),
            (
                "Option",
                "enum Option<T>",
                "type",
                Some("Represents an optional value: Some(T) or None."),
            ),
            ("struct", "keyword", "kw", None),
            ("impl", "keyword", "kw", None),
            ("match", "keyword", "kw", None),
            ("pub fn", "snippet", "snip", None),
        ];

        let mut items = Vec::new();
        for (label, subtitle, badge, docs) in symbols {
            if let Some((score, indices)) = fuzzy_match_label(context.query(), label) {
                let mut item =
                    CompletionItem::new(label, label, CompletionAccept::replace_text(label))
                        .with_subtitle(subtitle)
                        .with_badge(badge)
                        .with_match(score, indices);
                if let Some(preview) = inline_preview_suffix(context.query(), label) {
                    item = item.with_inline_preview(preview);
                }
                if let Some(description) = docs {
                    item = item.with_detail(
                        CompletionDetail::new(label, description).with_preview(subtitle),
                    );
                }
                items.push(item);
            }
        }
        CompletionQueryResult::Ready(items)
    }
}
