use super::*;

#[derive(Clone, Debug)]
struct ValueAccumulator<T> {
    state: Option<SelectionValue<T>>,
}

impl<T> Default for ValueAccumulator<T> {
    fn default() -> Self {
        Self { state: None }
    }
}

impl<T: PartialEq> ValueAccumulator<T> {
    fn push(&mut self, value: T) {
        match &self.state {
            None => self.state = Some(SelectionValue::Uniform(value)),
            Some(SelectionValue::Uniform(first)) if *first == value => {}
            Some(SelectionValue::Uniform(_)) => self.state = Some(SelectionValue::Mixed),
            Some(SelectionValue::Mixed) => {}
        }
    }

    fn is_mixed(&self) -> bool {
        matches!(self.state, Some(SelectionValue::Mixed))
    }

    fn finish(self) -> Option<SelectionValue<T>> {
        self.state
    }
}

#[derive(Clone, Debug, Default)]
struct FontSizeAccumulator {
    state: Option<SelectionValue<f32>>,
}

impl FontSizeAccumulator {
    fn push(&mut self, value: f32) {
        match self.state {
            None => self.state = Some(SelectionValue::Uniform(value)),
            Some(SelectionValue::Uniform(first)) if (value - first).abs() < 0.05 => {}
            Some(SelectionValue::Uniform(_)) => self.state = Some(SelectionValue::Mixed),
            Some(SelectionValue::Mixed) => {}
        }
    }

    fn is_mixed(&self) -> bool {
        matches!(self.state, Some(SelectionValue::Mixed))
    }

    fn finish(self) -> Option<SelectionValue<f32>> {
        self.state
    }
}

#[derive(Default)]
struct InlineAccumulators {
    bold: ValueAccumulator<bool>,
    italic: ValueAccumulator<bool>,
    underline: ValueAccumulator<bool>,
    strikethrough: ValueAccumulator<bool>,
    inline_code: ValueAccumulator<bool>,
    superscript: ValueAccumulator<bool>,
    subscript: ValueAccumulator<bool>,
    font_family: ValueAccumulator<SharedStr>,
    font_size_pt: FontSizeAccumulator,
    text_color: ValueAccumulator<RgbaColor>,
    has_any: bool,
}

impl InlineAccumulators {
    fn push(&mut self, style: &ResolvedTextStyle) {
        self.has_any = true;
        self.bold.push(style.is_mark_active(MarkKind::Bold));
        self.italic.push(style.is_mark_active(MarkKind::Italic));
        self.underline
            .push(style.is_mark_active(MarkKind::Underline));
        self.strikethrough
            .push(style.is_mark_active(MarkKind::Strikethrough));
        self.inline_code
            .push(style.is_mark_active(MarkKind::InlineCode));
        self.superscript
            .push(style.is_mark_active(MarkKind::Superscript));
        self.subscript
            .push(style.is_mark_active(MarkKind::Subscript));
        match &self.font_family.state {
            None => {
                self.font_family.state = Some(SelectionValue::Uniform(style.font_family.clone()));
            }
            Some(SelectionValue::Uniform(first)) if *first == style.font_family => {}
            Some(SelectionValue::Uniform(_)) => {
                self.font_family.state = Some(SelectionValue::Mixed);
            }
            Some(SelectionValue::Mixed) => {}
        }
        self.font_size_pt.push(style.font_size_pt);
        self.text_color.push(style.color);
    }

    fn all_mixed(&self) -> bool {
        self.bold.is_mixed()
            && self.italic.is_mixed()
            && self.underline.is_mixed()
            && self.strikethrough.is_mixed()
            && self.inline_code.is_mixed()
            && self.superscript.is_mixed()
            && self.subscript.is_mixed()
            && self.font_family.is_mixed()
            && self.font_size_pt.is_mixed()
            && self.text_color.is_mixed()
    }
}

fn block_in_blockquote(document: &Document, block_id: BlockId) -> bool {
    document.path_for_block(block_id).is_some_and(|path| {
        path.iter().rev().skip(1).any(|segment| match *segment {
            PathSegment::Block(ancestor_id) => document
                .find_block(ancestor_id)
                .is_some_and(|block| block.kind.semantic_kind() == block_kinds::BLOCKQUOTE),
            PathSegment::TableCell { .. } => false,
        })
    })
}

pub(crate) fn compute_formatting_snapshot(
    document: &Document,
    selection: Option<&DocumentSelection>,
) -> FormattingSnapshot {
    let Some((anchor, focus, stored_marks)) = active_text_selection(document, selection) else {
        return FormattingSnapshot {
            active_inline_style: None,
            active_link: None,
            bold: None,
            italic: None,
            underline: None,
            strikethrough: None,
            inline_code: None,
            superscript: None,
            subscript: None,
            font_family: None,
            font_size_pt: None,
            text_color: None,
            text_align: None,
            heading_level: None,
            active_list_kind: None,
            in_blockquote: None,
            active_code_block: None,
        };
    };

    let active_inline_style =
        resolve_active_inline_style(document, &anchor, &focus, stored_marks.as_ref());
    let active_link = active_inline_style
        .as_ref()
        .and_then(|style| style.link.clone());

    let mut inline_acc = InlineAccumulators::default();
    let mut text_align = ValueAccumulator::<TextAlign>::default();
    let mut heading_level = ValueAccumulator::<Option<u8>>::default();
    let mut in_blockquote = ValueAccumulator::<bool>::default();

    if anchor == focus {
        if let Some(style) = active_inline_style.as_ref() {
            inline_acc.push(style);
        }
        if let Some(block_id) = focus.leaf_block_id()
            && let Some(block) = document.find_block(block_id)
        {
            text_align.push(block.style.resolved_align(&document.stylesheet));
            heading_level.push(block.kind.heading_data().map(|heading| heading.level));
            in_blockquote.push(block_in_blockquote(document, block_id));
        }
    } else {
        let default_inline = crate::model::style::InlineStyle::default();
        let mut cached_named_style: Option<Option<crate::model::style::StyleId>> = None;
        let mut cached_base_style = document.config.default_style.clone();
        visit_covered_leaf_blocks(document, &anchor, &focus, |block, range, known_in_quote| {
            if !text_align.is_mixed() {
                text_align.push(block.style.resolved_align(&document.stylesheet));
            }
            if !heading_level.is_mixed() {
                heading_level.push(block.kind.heading_data().map(|heading| heading.level));
            }
            if !in_blockquote.is_mixed() {
                let inside =
                    known_in_quote.unwrap_or_else(|| block_in_blockquote(document, block.id));
                in_blockquote.push(inside);
            }
            if !inline_acc.all_mixed()
                && !range.is_empty()
                && let Some(inline) = block.kind.inline_content()
            {
                if cached_named_style != Some(block.style.named_style) {
                    cached_base_style = block
                        .style
                        .resolved_base_text(&document.stylesheet, &document.config.default_style);
                    cached_named_style = Some(block.style.named_style);
                }
                let first_span = inline
                    .spans
                    .partition_point(|span| span.range.end <= range.start);
                for span in &inline.spans[first_span..] {
                    if span.range.start >= range.end {
                        break;
                    }
                    if span.style == default_inline {
                        inline_acc.push(&cached_base_style);
                    } else {
                        let resolved = span.style.resolve(&cached_base_style);
                        inline_acc.push(&resolved);
                    }
                    if inline_acc.all_mixed() {
                        break;
                    }
                }
            }
            !(inline_acc.all_mixed()
                && text_align.is_mixed()
                && heading_level.is_mixed()
                && in_blockquote.is_mixed())
        });
        if !inline_acc.has_any
            && let Some(style) = active_inline_style.as_ref()
        {
            inline_acc.push(style);
        }
    }

    let focus_block = focus
        .leaf_block_id()
        .and_then(|block_id| document.find_block(block_id));
    let active_list_kind = focus_block
        .and_then(|block| block.kind.list_item_data())
        .map(|item| item.kind);
    let active_code_block = focus_block.and_then(|block| {
        block
            .kind
            .code_block_data()
            .map(|code| (block.id, code.language.clone()))
    });

    FormattingSnapshot {
        active_inline_style,
        active_link,
        bold: inline_acc.bold.finish(),
        italic: inline_acc.italic.finish(),
        underline: inline_acc.underline.finish(),
        strikethrough: inline_acc.strikethrough.finish(),
        inline_code: inline_acc.inline_code.finish(),
        superscript: inline_acc.superscript.finish(),
        subscript: inline_acc.subscript.finish(),
        font_family: inline_acc.font_family.finish(),
        font_size_pt: inline_acc.font_size_pt.finish(),
        text_color: inline_acc.text_color.finish(),
        text_align: text_align.finish(),
        heading_level: heading_level.finish(),
        active_list_kind,
        in_blockquote: in_blockquote.finish(),
        active_code_block,
    }
}
