//! Opt-in Markdown authoring shortcuts for [`RichDocumentView`].

use gpui_rich::gpui::view::{
    InputRule, InputRuleContext, InputRuleFeature, InputRuleMatch, RichDocumentView,
};
use gpui_rich::model::block::{BlockKind, ListKind, NumberStyle};
use gpui_rich::model::command::MarkKind;
use gpui_rich::model::edit::ListNumbering;
use gpui_rich::model::inline::{InlineContent, OBJECT_REPLACEMENT_CHAR};
use gpui_rich::model::style::{BlockStyle, InlineStyle, LinkTarget};
use gpui_rich::model::transaction::{Step, Transaction};

/// Registers Markdown list, emphasis, inline-code, and link shortcuts on a view.
pub fn register_markdown_input_rules(view: &mut RichDocumentView) {
    view.register_input_rule(ListInputRule);
    for (delimiter, mark) in [
        ("**", MarkKind::Bold),
        ("*", MarkKind::Italic),
        ("_", MarkKind::Italic),
        ("`", MarkKind::InlineCode),
        ("~~", MarkKind::Strikethrough),
    ] {
        view.register_input_rule(MarkdownInputRule::Mark(delimiter, mark));
    }
    view.register_input_rule(MarkdownInputRule::Link);
    view.register_input_rule(MarkdownInputRule::Autolink);
}

struct ListInputRule;

impl InputRule for ListInputRule {
    fn feature(&self) -> InputRuleFeature {
        InputRuleFeature::Lists
    }

    fn plan(&self, context: &InputRuleContext<'_>) -> Option<InputRuleMatch> {
        if context.typed() != " "
            || !context.block().kind().is_paragraph()
            || context.caret().offset != context.inline().len()
            || context.is_editable_slot()
        {
            return None;
        }
        let (kind, start) = typed_list_prefix(context.prefix())?;
        let block_id = context.block().id();
        let mut steps = vec![
            Step::SetBlockKind {
                block_id,
                kind: BlockKind::list_item(
                    context.document().alloc_list_id(),
                    kind,
                    0,
                    None,
                    InlineContent::empty(),
                ),
            },
            Step::SetBlockStyle {
                block_id,
                style: BlockStyle::default().with_indent(24.0, 0.0),
            },
        ];
        if let Some(start) = start {
            steps.push(Step::SetListNumbering {
                block_id,
                numbering: Some(ListNumbering::Restart(start)),
            });
        }
        Some(
            Transaction::new(steps)
                .with_selections(None, Some(context.caret_at(0)))
                .into(),
        )
    }
}

fn typed_list_prefix(prefix: &str) -> Option<(ListKind, Option<u32>)> {
    if prefix == "-" {
        return Some((ListKind::Bullet, None));
    }
    let digits = prefix.strip_suffix('.')?;
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let number = digits.parse::<u32>().ok()?;
    (number > 0).then_some((ListKind::Ordered(NumberStyle::Decimal), Some(number)))
}

enum MarkdownInputRule {
    Mark(&'static str, MarkKind),
    Link,
    Autolink,
}

impl InputRule for MarkdownInputRule {
    fn feature(&self) -> InputRuleFeature {
        match self {
            Self::Mark(..) => InputRuleFeature::InlineMarks,
            Self::Link | Self::Autolink => InputRuleFeature::Links,
        }
    }

    fn plan(&self, context: &InputRuleContext<'_>) -> Option<InputRuleMatch> {
        if context.block().kind().code_block_data().is_some() {
            return None;
        }
        let prefix = context.prefix();
        let (opening, content, style) = match *self {
            Self::Mark(delimiter, mark) => {
                let (closing_prefix, last) = delimiter.split_at(delimiter.len() - 1);
                if context.typed() != last {
                    return None;
                }
                let before_close = prefix.strip_suffix(closing_prefix)?;
                let opening = before_close
                    .rmatch_indices(delimiter)
                    .find_map(|(start, _)| {
                        let after = before_close.get(start + delimiter.len()..)?;
                        let before = before_close.get(..start)?;
                        (!escaped(before)
                            && !before.ends_with(last)
                            && !after.starts_with(last)
                            && (last != "_" || !before.ends_with(char::is_alphanumeric)))
                        .then_some(start)
                    })?;
                let content = opening + delimiter.len()..before_close.len();
                let text = before_close.get(content.clone())?;
                if text.ends_with(last) || text.contains(delimiter) || escaped(text) {
                    return None;
                }
                let style = match mark {
                    MarkKind::Bold => InlineStyle::bold(),
                    MarkKind::Italic => InlineStyle::italic(),
                    MarkKind::Strikethrough => InlineStyle::default().with_strikethrough(true),
                    MarkKind::InlineCode => InlineStyle::code(),
                    _ => return None,
                };
                (opening, content, style)
            }
            Self::Link => {
                if context.typed() != ")" {
                    return None;
                }
                let (label, target_str) = prefix.rsplit_once("](")?;
                let opening = label.rfind('[')?;
                if escaped(label.get(..opening)?) {
                    return None;
                }
                let (href, title) = parse_typed_link_target(target_str)?;
                let mut style = InlineStyle::default();
                style.link = Some(LinkTarget { href, title });
                (opening, opening + 1..label.len(), style)
            }
            Self::Autolink => {
                if context.typed() != ">" {
                    return None;
                }
                let opening = prefix.rfind('<')?;
                if escaped(prefix.get(..opening)?) {
                    return None;
                }
                let inner = prefix.get(opening + 1..)?;
                if inner.is_empty()
                    || inner.contains(|character: char| {
                        character.is_whitespace()
                            || matches!(character, '<' | '>' | OBJECT_REPLACEMENT_CHAR)
                    })
                {
                    return None;
                }
                let href = if inner.starts_with("http://")
                    || inner.starts_with("https://")
                    || inner.starts_with("mailto:")
                {
                    inner.to_owned()
                } else if inner
                    .split_once('@')
                    .is_some_and(|(local, domain)| !local.is_empty() && domain.contains('.'))
                {
                    format!("mailto:{inner}")
                } else {
                    return None;
                };
                (
                    opening,
                    opening + 1..prefix.len(),
                    InlineStyle::default().with_link(href),
                )
            }
        };
        let text = prefix.get(content.clone())?;
        if text.is_empty()
            || text.starts_with(char::is_whitespace)
            || text.ends_with(char::is_whitespace)
            || text.contains(['\n', OBJECT_REPLACEMENT_CHAR])
        {
            return None;
        }
        let block_id = context.block().id();
        let end = opening + content.len();
        Some(
            Transaction::new(vec![
                Step::DeleteRange {
                    block_id,
                    range: content.end..context.caret().offset,
                },
                Step::DeleteRange {
                    block_id,
                    range: opening..content.start,
                },
                Step::ApplyInlineStyle {
                    block_id,
                    range: opening..end,
                    style,
                },
            ])
            .with_selections(None, Some(context.caret_at(end)))
            .into(),
        )
    }
}

fn parse_typed_link_target(target: &str) -> Option<(String, Option<String>)> {
    let trimmed = target.trim();
    if trimmed.is_empty() || trimmed.contains(OBJECT_REPLACEMENT_CHAR) {
        return None;
    }
    if let Some((raw_href, raw_title)) = trimmed.split_once([' ', '\t']) {
        let title_trimmed = raw_title.trim();
        let title = title_trimmed
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
            .or_else(|| {
                title_trimmed
                    .strip_prefix('\'')
                    .and_then(|rest| rest.strip_suffix('\''))
            })?;
        if raw_href.is_empty() || raw_href.contains(['(', ')']) {
            return None;
        }
        return Some((raw_href.to_owned(), Some(title.to_owned())));
    }
    if trimmed.contains(['(', ')']) {
        return None;
    }
    Some((trimmed.to_owned(), None))
}

fn escaped(before: &str) -> bool {
    !before
        .bytes()
        .rev()
        .take_while(|&byte| byte == b'\\')
        .count()
        .is_multiple_of(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_rules_require_complete_prefix_and_positive_number() {
        assert_eq!(typed_list_prefix("-"), Some((ListKind::Bullet, None)));
        assert_eq!(
            typed_list_prefix("12.").and_then(|(_, start)| start),
            Some(12)
        );
        assert!(typed_list_prefix("12").is_none());
        assert!(typed_list_prefix("0.").is_none());
        assert!(typed_list_prefix("x-").is_none());
    }
}
