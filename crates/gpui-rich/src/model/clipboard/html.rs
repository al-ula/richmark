//! HTML/CSS serialization, tokenization, sanitization, and parsing for [`ClipboardFragment`].

use super::*;
mod serialize;
pub(super) use serialize::{write_blocks_html, write_inline_html};

pub(super) fn parse_html_fragment(html: &str) -> ClipboardFragment {
    let body = extract_html_fragment_slice(html);
    let tokens = tokenize_html(body);
    let has_block_boundary = tokens.iter().any(|token| match token {
        HtmlToken::StartTag { name, .. } | HtmlToken::EndTag { name } => matches!(
            name.as_str(),
            "p" | "div"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "blockquote"
                | "pre"
                | "ul"
                | "ol"
                | "table"
                | "hr"
        ),
        HtmlToken::Text(_) => false,
    });
    let mut parser = HtmlFragmentParser::new();
    parser.parse(&tokens);
    let mut fragment = parser.finish();
    if !has_block_boundary
        && matches!(
            fragment.blocks.as_slice(),
            [ClipboardBlock::Paragraph { .. }]
        )
    {
        fragment.start_open = true;
        fragment.end_open = true;
    }
    fragment
}

mod tokenizer;
use tokenizer::{HtmlToken, attr_value, extract_html_fragment_slice, tokenize_html};

#[derive(Clone, Debug)]
enum PendingBlockKind {
    Paragraph {
        align: TextAlign,
    },
    Heading {
        level: u8,
        align: TextAlign,
    },
    ListItem {
        list_group: u64,
        kind: ListKind,
        indent_level: u8,
        checked: Option<bool>,
        align: TextAlign,
    },
    CodeBlock {
        language: Option<String>,
    },
}

struct PendingInlineBlock {
    kind: PendingBlockKind,
    content: InlineContent,
}

struct ListContext {
    group_id: u64,
    kind: ListKind,
}

struct TableBuildState {
    rows: Vec<ClipboardTableRow>,
    column_kinds: BTreeMap<usize, PlaceholderKind>,
    current_row: Option<ClipboardTableRow>,
    current_cell: Option<(u16, u16, Vec<ClipboardBlock>)>,
}

struct HtmlFragmentParser {
    blocks: Vec<ClipboardBlock>,
    blockquote_stack: Vec<Vec<ClipboardBlock>>,
    table_stack: Vec<TableBuildState>,
    list_stack: Vec<ListContext>,
    next_list_group: u64,
    style_stack: Vec<(String, InlineStyle)>,
    current_block: Option<PendingInlineBlock>,
    skip_depth: usize,
    in_pre: bool,
    pending_chip: Option<(ChipKind, String)>,
    pending_footnote: Option<u32>,
    skip_custom_inner_depth: usize,
}

mod tag_handlers;
impl HtmlFragmentParser {
    fn new() -> Self {
        Self {
            blocks: Vec::new(),
            blockquote_stack: Vec::new(),
            table_stack: Vec::new(),
            list_stack: Vec::new(),
            next_list_group: 1,
            style_stack: Vec::new(),
            current_block: None,
            skip_depth: 0,
            in_pre: false,
            pending_chip: None,
            pending_footnote: None,
            skip_custom_inner_depth: 0,
        }
    }

    fn parse(&mut self, tokens: &[HtmlToken]) {
        for token in tokens {
            match token {
                HtmlToken::StartTag {
                    name,
                    attrs,
                    self_closing,
                } => self.handle_start_tag(name, attrs, *self_closing),
                HtmlToken::EndTag { name } => self.handle_end_tag(name),
                HtmlToken::Text(text) => self.handle_text(text),
            }
        }
    }

    fn finish(mut self) -> ClipboardFragment {
        self.flush_current_block();
        while let Some(table) = self.table_stack.pop() {
            let built = finish_table_state(table);
            if !built.rows.is_empty() {
                self.push_block(ClipboardBlock::Table(built));
            }
        }
        while let Some(quote_blocks) = self.blockquote_stack.pop() {
            if !quote_blocks.is_empty() {
                self.push_block(ClipboardBlock::Blockquote(quote_blocks));
            }
        }
        ClipboardFragment {
            blocks: self.blocks,
            start_open: false,
            end_open: false,
        }
    }

    fn current_inline_style(&self) -> InlineStyle {
        let mut combined = InlineStyle::default();
        for (_, overlay) in &self.style_stack {
            combined = combined.merge(overlay);
        }
        combined
    }

    fn push_block(&mut self, block: ClipboardBlock) {
        if let Some(table) = self.table_stack.last_mut()
            && let Some((_, _, cell_blocks)) = table.current_cell.as_mut()
        {
            cell_blocks.push(block);
            return;
        }
        if let Some(quote) = self.blockquote_stack.last_mut() {
            quote.push(block);
            return;
        }
        self.blocks.push(block);
    }

    fn flush_current_block(&mut self) {
        let Some(pending) = self.current_block.take() else {
            return;
        };
        let block = match pending.kind {
            PendingBlockKind::Paragraph { align } => ClipboardBlock::Paragraph {
                content: pending.content,
                align,
            },
            PendingBlockKind::Heading { level, align } => ClipboardBlock::Heading {
                level,
                content: pending.content,
                align,
            },
            PendingBlockKind::ListItem {
                list_group,
                kind,
                indent_level,
                checked,
                align,
            } => ClipboardBlock::ListItem {
                list_group,
                kind,
                indent_level,
                checked,
                content: pending.content,
                align,
            },
            PendingBlockKind::CodeBlock { language } => ClipboardBlock::CodeBlock {
                language,
                content: pending.content,
            },
        };
        self.push_block(block);
    }

    fn ensure_paragraph(&mut self) {
        if self.current_block.is_none() {
            self.current_block = Some(PendingInlineBlock {
                kind: PendingBlockKind::Paragraph {
                    align: TextAlign::Left,
                },
                content: InlineContent::empty(),
            });
        }
    }
}

fn finish_table_state(mut state: TableBuildState) -> ClipboardTable {
    if let Some((colspan, rowspan, blocks)) = state.current_cell.take()
        && let Some(row) = state.current_row.as_mut()
    {
        row.cells.push(ClipboardTableCell {
            colspan,
            rowspan,
            blocks,
        });
    }
    if let Some(row) = state.current_row.take()
        && !row.cells.is_empty()
    {
        state.rows.push(row);
    }
    ClipboardTable {
        rows: state.rows,
        column_kinds: state.column_kinds,
    }
}

mod inline_styles;
use inline_styles::{
    collapse_html_whitespace, inline_style_for_tag, is_safe_href, parse_css_text_align,
};
