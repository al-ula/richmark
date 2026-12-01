use super::*;

impl HtmlFragmentParser {
    pub(super) fn handle_start_tag(
        &mut self,
        name: &str,
        attrs: &[(String, String)],
        self_closing: bool,
    ) {
        if self.skip_depth > 0 {
            if !self_closing {
                self.skip_depth += 1;
            }
            return;
        }
        if self.skip_custom_inner_depth > 0 {
            if !self_closing {
                self.skip_custom_inner_depth += 1;
            }
            return;
        }

        if matches!(name, "script" | "style" | "head" | "title") {
            if !self_closing {
                self.skip_depth = 1;
            }
            return;
        }

        // Custom block round-trip (`<div data-gpui-rich-custom-block="...">`).
        if let Some(custom_block_kind) = attr_value(attrs, "data-gpui-rich-custom-block") {
            self.flush_current_block();
            let data = CustomPayload::from_json(
                attr_value(attrs, "data-gpui-rich-payload")
                    .and_then(|raw| serde_json::from_str(raw).ok())
                    .unwrap_or(serde_json::Value::Null),
            );
            self.push_block(ClipboardBlock::Custom {
                kind: SharedStr::from(custom_block_kind),
                data,
            });
            if !self_closing {
                self.skip_custom_inner_depth = 1;
            }
            return;
        }

        // Custom inline round-trip (`<span data-gpui-rich-custom-inline="...">`).
        if let Some(custom_inline_kind) = attr_value(attrs, "data-gpui-rich-custom-inline") {
            let data = CustomPayload::from_json(
                attr_value(attrs, "data-gpui-rich-payload")
                    .and_then(|raw| serde_json::from_str(raw).ok())
                    .unwrap_or(serde_json::Value::Null),
            );
            self.ensure_paragraph();
            let style = self.current_inline_style();
            if let Some(block) = self.current_block.as_mut() {
                block
                    .content
                    .push_object(InlineObject::raw_custom(custom_inline_kind, data), style);
            }
            if !self_closing {
                self.skip_custom_inner_depth = 1;
            }
            return;
        }

        // Smart chip round-trip.
        if let Some(chip_attr) = attr_value(attrs, "data-gpui-rich-chip") {
            let chip_kind = match chip_attr {
                "person" => ChipKind::Person,
                "date" => ChipKind::Date,
                "document" => ChipKind::Document,
                _ => ChipKind::Tag,
            };
            if !self_closing {
                self.pending_chip = Some((chip_kind, String::new()));
            }
            return;
        }

        // Footnote round-trip.
        if let Some(footnote_attr) = attr_value(attrs, "data-gpui-rich-footnote")
            && let Ok(index) = footnote_attr.parse::<u32>()
        {
            self.ensure_paragraph();
            let style = self.current_inline_style();
            if let Some(block) = self.current_block.as_mut() {
                block
                    .content
                    .push_object(InlineObject::FootnoteRef { index }, style);
            }
            if !self_closing {
                self.pending_footnote = Some(index);
            }
            return;
        }

        let css_style = attr_value(attrs, "style").unwrap_or("");
        let parsed_align = parse_css_text_align(css_style).unwrap_or(TextAlign::Left);

        match name {
            "p" | "div" => {
                self.flush_current_block();
                self.current_block = Some(PendingInlineBlock {
                    kind: PendingBlockKind::Paragraph {
                        align: parsed_align,
                    },
                    content: InlineContent::empty(),
                });
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush_current_block();
                let level = name
                    .as_bytes()
                    .get(1)
                    .map(|byte| byte.saturating_sub(b'0'))
                    .unwrap_or(1)
                    .clamp(1, 6);
                self.current_block = Some(PendingInlineBlock {
                    kind: PendingBlockKind::Heading {
                        level,
                        align: parsed_align,
                    },
                    content: InlineContent::empty(),
                });
            }
            "ul" | "ol" => {
                self.flush_current_block();
                let group_id = self.next_list_group;
                self.next_list_group += 1;
                let kind = match attr_value(attrs, "data-gpui-rich-list") {
                    Some("checklist") => ListKind::Checklist,
                    Some("lower-alpha") => ListKind::Ordered(NumberStyle::LowerAlpha),
                    Some("lower-roman") => ListKind::Ordered(NumberStyle::LowerRoman),
                    Some("decimal") => ListKind::Ordered(NumberStyle::Decimal),
                    Some("bullet") => ListKind::Bullet,
                    _ if name == "ol" => ListKind::Ordered(NumberStyle::Decimal),
                    _ => ListKind::Bullet,
                };
                self.list_stack.push(ListContext { group_id, kind });
            }
            "li" => {
                self.flush_current_block();
                let list_ctx = self.list_stack.last();
                let list_group = list_ctx.map(|ctx| ctx.group_id).unwrap_or(1);
                let mut kind = list_ctx.map(|ctx| ctx.kind).unwrap_or(ListKind::Bullet);
                let checked = match attr_value(attrs, "data-checked") {
                    Some("true") => {
                        kind = ListKind::Checklist;
                        Some(true)
                    }
                    Some("false") => {
                        kind = ListKind::Checklist;
                        Some(false)
                    }
                    _ => matches!(kind, ListKind::Checklist).then_some(false),
                };
                let indent_level = attr_value(attrs, "data-gpui-rich-indent")
                    .and_then(|raw| raw.parse::<u8>().ok())
                    .unwrap_or_else(|| self.list_stack.len().saturating_sub(1).min(6) as u8);
                self.current_block = Some(PendingInlineBlock {
                    kind: PendingBlockKind::ListItem {
                        list_group,
                        kind,
                        indent_level,
                        checked,
                        align: parsed_align,
                    },
                    content: InlineContent::empty(),
                });
            }
            "blockquote" => {
                self.flush_current_block();
                self.blockquote_stack.push(Vec::new());
            }
            "pre" => {
                self.flush_current_block();
                self.in_pre = true;
                self.current_block = Some(PendingInlineBlock {
                    kind: PendingBlockKind::CodeBlock { language: None },
                    content: InlineContent::empty(),
                });
            }
            "code" => {
                if self.in_pre {
                    if let Some(PendingInlineBlock {
                        kind: PendingBlockKind::CodeBlock { language },
                        ..
                    }) = self.current_block.as_mut()
                        && let Some(class_attr) = attr_value(attrs, "class")
                        && let Some(lang) = class_attr
                            .split_whitespace()
                            .find_map(|token| token.strip_prefix("language-"))
                    {
                        *language = Some(lang.to_owned());
                    }
                } else if !self_closing {
                    self.style_stack
                        .push((name.to_owned(), InlineStyle::code()));
                }
            }
            "table" => {
                self.flush_current_block();
                self.table_stack.push(TableBuildState {
                    rows: Vec::new(),
                    column_kinds: attr_value(attrs, "data-rich-column-kinds")
                        .unwrap_or_default()
                        .split(',')
                        .filter_map(|pair| {
                            let (column, kind) = pair.split_once(':')?;
                            Some((column.parse().ok()?, PlaceholderKind::from_name(kind)?))
                        })
                        .collect(),
                    current_row: None,
                    current_cell: None,
                });
            }
            "tr" => {
                self.flush_current_block();
                if let Some(table) = self.table_stack.last_mut() {
                    if let Some(prev_row) = table.current_row.take()
                        && !prev_row.cells.is_empty()
                    {
                        table.rows.push(prev_row);
                    }
                    table.current_row = Some(ClipboardTableRow {
                        is_header: false,
                        cells: Vec::new(),
                    });
                }
            }
            "th" | "td" => {
                self.flush_current_block();
                if let Some(table) = self.table_stack.last_mut() {
                    if table.current_row.is_none() {
                        table.current_row = Some(ClipboardTableRow {
                            is_header: name == "th",
                            cells: Vec::new(),
                        });
                    }
                    if name == "th"
                        && let Some(row) = table.current_row.as_mut()
                    {
                        row.is_header = true;
                    }
                    let colspan = attr_value(attrs, "colspan")
                        .and_then(|v| v.parse::<u16>().ok())
                        .unwrap_or(1)
                        .max(1);
                    let rowspan = attr_value(attrs, "rowspan")
                        .and_then(|v| v.parse::<u16>().ok())
                        .unwrap_or(1)
                        .max(1);
                    table.current_cell = Some((colspan, rowspan, Vec::new()));
                }
            }
            "hr" => {
                self.flush_current_block();
                self.push_block(ClipboardBlock::HorizontalRule);
            }
            "br" => {
                self.ensure_paragraph();
                let style = self.current_inline_style();
                if let Some(block) = self.current_block.as_mut() {
                    block.content.push_text("\n", style);
                }
            }
            "img" => {
                let asset_id = ["data-asset-id", "src"]
                    .into_iter()
                    .filter_map(|name| attr_value(attrs, name))
                    .find_map(|source| ImageAssetId::new(source).ok());
                let alt = attr_value(attrs, "alt").unwrap_or("");
                let width_pt = attr_value(attrs, "width")
                    .and_then(|v| v.parse::<f32>().ok())
                    .unwrap_or(120.0)
                    .clamp(12.0, 640.0);
                let height_pt = attr_value(attrs, "height")
                    .and_then(|v| v.parse::<f32>().ok())
                    .unwrap_or(32.0)
                    .clamp(12.0, 480.0);
                self.ensure_paragraph();
                let style = self.current_inline_style();
                if let Some(block) = self.current_block.as_mut() {
                    let Some(asset_id) = asset_id else {
                        block.content.push_text(alt, style);
                        return;
                    };
                    block.content.push_object(
                        InlineObject::Image {
                            asset_id,
                            alt: alt.to_owned(),
                            width_pt,
                            height_pt,
                            valign: InlineVAlign::Middle,
                        },
                        style,
                    );
                }
            }
            _ => {
                if !self_closing {
                    let overlay = inline_style_for_tag(name, attrs, css_style);
                    if overlay != InlineStyle::default() {
                        self.style_stack.push((name.to_owned(), overlay));
                    }
                }
            }
        }
    }

    pub(super) fn handle_end_tag(&mut self, name: &str) {
        if self.skip_depth > 0 {
            self.skip_depth -= 1;
            return;
        }
        if self.skip_custom_inner_depth > 0 {
            self.skip_custom_inner_depth -= 1;
            return;
        }
        if name == "span"
            && let Some((kind, label)) = self.pending_chip.take()
        {
            self.ensure_paragraph();
            let style = self.current_inline_style();
            if let Some(block) = self.current_block.as_mut() {
                block.content.push_object(
                    InlineObject::SmartChip {
                        kind,
                        label,
                        accent: None,
                    },
                    style,
                );
            }
            return;
        }
        if name == "sup" && self.pending_footnote.take().is_some() {
            return;
        }

        match name {
            "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li" => {
                self.flush_current_block();
            }
            "pre" => {
                self.flush_current_block();
                self.in_pre = false;
            }
            "ul" | "ol" => {
                self.flush_current_block();
                self.list_stack.pop();
            }
            "blockquote" => {
                self.flush_current_block();
                if let Some(children) = self.blockquote_stack.pop() {
                    self.push_block(ClipboardBlock::Blockquote(children));
                }
            }
            "td" | "th" => {
                self.flush_current_block();
                if let Some(table) = self.table_stack.last_mut()
                    && let Some((colspan, rowspan, blocks)) = table.current_cell.take()
                    && let Some(row) = table.current_row.as_mut()
                {
                    row.cells.push(ClipboardTableCell {
                        colspan,
                        rowspan,
                        blocks,
                    });
                }
            }
            "tr" => {
                self.flush_current_block();
                if let Some(table) = self.table_stack.last_mut() {
                    if let Some((colspan, rowspan, blocks)) = table.current_cell.take()
                        && let Some(row) = table.current_row.as_mut()
                    {
                        row.cells.push(ClipboardTableCell {
                            colspan,
                            rowspan,
                            blocks,
                        });
                    }
                    if let Some(row) = table.current_row.take()
                        && !row.cells.is_empty()
                    {
                        table.rows.push(row);
                    }
                }
            }
            "table" => {
                self.flush_current_block();
                if let Some(table_state) = self.table_stack.pop() {
                    let table = finish_table_state(table_state);
                    if !table.rows.is_empty() {
                        self.push_block(ClipboardBlock::Table(table));
                    }
                }
            }
            _ => {
                if let Some(position) = self
                    .style_stack
                    .iter()
                    .rposition(|(tag_name, _)| tag_name == name)
                {
                    self.style_stack.remove(position);
                }
            }
        }
    }

    pub(super) fn handle_text(&mut self, raw_text: &str) {
        if self.skip_depth > 0
            || self.skip_custom_inner_depth > 0
            || self.pending_footnote.is_some()
        {
            return;
        }
        if let Some((_, label)) = self.pending_chip.as_mut() {
            label.push_str(raw_text);
            return;
        }

        let normalized = if self.in_pre {
            raw_text.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            collapse_html_whitespace(raw_text)
        };

        if normalized.is_empty() {
            return;
        }
        if !self.in_pre && normalized == " " && self.current_block.is_none() {
            return;
        }
        if !self.in_pre
            && normalized == " "
            && self
                .current_block
                .as_ref()
                .is_some_and(|block| block.content.text.ends_with(' ') || block.content.is_empty())
        {
            return;
        }

        self.ensure_paragraph();
        let style = if self.in_pre {
            InlineStyle::default()
        } else {
            self.current_inline_style()
        };
        if let Some(block) = self.current_block.as_mut() {
            let trimmed = if !self.in_pre && block.content.is_empty() {
                normalized.trim_start_matches(' ')
            } else {
                normalized.as_str()
            };
            if !trimmed.is_empty() {
                block.content.push_text(trimmed, style);
            }
        }
    }
}
