use super::*;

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
    let styles = collect_resolved_styles(document, &anchor, &focus, active_inline_style.as_ref());
    let styles_slice = styles.as_deref();

    let font_family = styles_slice
        .and_then(|list| uniform_or_mixed(list.iter().map(|style| style.font_family.clone())));
    let font_size_pt = styles_slice.and_then(|list| {
        let first = list.first()?.font_size_pt;
        if list
            .iter()
            .all(|style| (style.font_size_pt - first).abs() < 0.05)
        {
            Some(SelectionValue::Uniform(first))
        } else {
            Some(SelectionValue::Mixed)
        }
    });
    let text_color =
        styles_slice.and_then(|list| uniform_or_mixed(list.iter().map(|style| style.color)));

    let selected_block_ids: Vec<BlockId> = if anchor == focus {
        focus.leaf_block_id().into_iter().collect()
    } else {
        covered_leaf_ranges(document, &anchor, &focus)
            .into_iter()
            .map(|(block_id, _)| block_id)
            .collect()
    };

    let text_align = uniform_or_mixed(selected_block_ids.iter().filter_map(|id| {
        document
            .find_block(*id)
            .map(|block| block.style.resolved_align(&document.stylesheet))
    }));
    let heading_level = uniform_or_mixed(selected_block_ids.iter().filter_map(|id| {
        document
            .find_block(*id)
            .map(|block| block.kind.heading_data().map(|heading| heading.level))
    }));
    let in_blockquote = uniform_or_mixed(selected_block_ids.iter().map(|id| {
        document.path_for_block(*id).is_some_and(|path| {
            path.iter().rev().skip(1).any(|segment| match *segment {
                PathSegment::Block(ancestor_id) => document
                    .find_block(ancestor_id)
                    .is_some_and(|block| block.kind.semantic_kind() == block_kinds::BLOCKQUOTE),
                PathSegment::TableCell { .. } => false,
            })
        })
    }));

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
        bold: mark_state_from_styles(styles_slice, MarkKind::Bold),
        italic: mark_state_from_styles(styles_slice, MarkKind::Italic),
        underline: mark_state_from_styles(styles_slice, MarkKind::Underline),
        strikethrough: mark_state_from_styles(styles_slice, MarkKind::Strikethrough),
        inline_code: mark_state_from_styles(styles_slice, MarkKind::InlineCode),
        superscript: mark_state_from_styles(styles_slice, MarkKind::Superscript),
        subscript: mark_state_from_styles(styles_slice, MarkKind::Subscript),
        font_family,
        font_size_pt,
        text_color,
        text_align,
        heading_level,
        active_list_kind,
        in_blockquote,
        active_code_block,
    }
}
