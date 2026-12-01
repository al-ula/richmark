use super::*;

pub(crate) struct RegisteredSlashCommand {
    pub handle: SlashCommandId,
    pub spec: SlashCommandSpec,
}

pub(crate) struct RegisteredSlashPattern {
    pub handle: SlashPatternId,
    pub matcher: SlashPatternMatcher,
}

#[derive(Default)]
pub(crate) struct SlashRegistryState {
    pub commands: Vec<RegisteredSlashCommand>,
    pub patterns: Vec<RegisteredSlashPattern>,
    next_command_id: u64,
    next_pattern_id: u64,
}

impl SlashRegistryState {
    pub(crate) fn register_command(
        &mut self,
        spec: SlashCommandSpec,
    ) -> Result<SlashCommandId, ExtensionRegistrationError> {
        let key = spec.canonical;
        if key.trim().is_empty() {
            return Err(ExtensionRegistrationError::EmptyKey {
                namespace: ExtensionNamespace::SlashCommand,
            });
        }
        if self
            .commands
            .iter()
            .any(|registered| registered.spec.canonical.eq_ignore_ascii_case(key))
        {
            return Err(ExtensionRegistrationError::DuplicateKey {
                namespace: ExtensionNamespace::SlashCommand,
                key,
            });
        }
        self.next_command_id = self.next_command_id.saturating_add(1);
        let handle = SlashCommandId(self.next_command_id);
        self.commands.push(RegisteredSlashCommand { handle, spec });
        Ok(handle)
    }

    pub(crate) fn unregister_command(&mut self, handle: SlashCommandId) -> bool {
        let before = self.commands.len();
        self.commands
            .retain(|registered| registered.handle != handle);
        self.commands.len() != before
    }

    pub(crate) fn unregister_command_by_name(&mut self, canonical: &str) -> bool {
        let before = self.commands.len();
        self.commands
            .retain(|registered| !registered.spec.canonical.eq_ignore_ascii_case(canonical));
        self.commands.len() != before
    }

    pub(crate) fn register_pattern(&mut self, matcher: SlashPatternMatcher) -> SlashPatternId {
        self.next_pattern_id = self.next_pattern_id.saturating_add(1);
        let handle = SlashPatternId(self.next_pattern_id);
        self.patterns
            .push(RegisteredSlashPattern { handle, matcher });
        handle
    }

    pub(crate) fn unregister_pattern(&mut self, handle: SlashPatternId) -> bool {
        let before = self.patterns.len();
        self.patterns
            .retain(|registered| registered.handle != handle);
        self.patterns.len() != before
    }

    pub(crate) fn header_title_for(&self, query: &str) -> Option<String> {
        let parsed = parse_slash_input(query);
        if parsed.starts_with_whitespace || !parsed.has_args_separator {
            return Some("Slash Commands".to_owned());
        }
        if let Some((spec, subcommand)) = self.resolve_exact_head(parsed.command_token) {
            if let Some(sub) = subcommand {
                return Some(sub.usage_syntax(spec.canonical));
            }
            if let Some(first_token) = parsed.tokens.first()
                && let Some(sub) = find_exact_subcommand(spec, first_token)
            {
                return Some(sub.usage_syntax(spec.canonical));
            }
            return Some(spec.usage_syntax());
        }
        Some("Slash Commands".to_owned())
    }

    pub(crate) fn query_items(&self, context: &CompletionQueryContext<'_>) -> Vec<CompletionItem> {
        let parsed = parse_slash_input(context.query());
        if parsed.starts_with_whitespace {
            return Vec::new();
        }
        let is_inline = context.is_inline_trigger();

        if !parsed.has_args_separator {
            return self.query_root(parsed.command_token, is_inline, context);
        }

        if let Some((spec, bound_subcommand)) = self.resolve_exact_head(parsed.command_token) {
            return self.query_command_arguments(
                spec,
                bound_subcommand,
                &parsed,
                is_inline,
                context,
            );
        }

        let mut items = Vec::new();
        for registered in &self.commands {
            let spec = &registered.spec;
            let aliases: Vec<&str> = spec.aliases.iter().map(AsRef::as_ref).collect();
            if let Some((head_score, _)) =
                score_command_head(parsed.command_token, spec.canonical, &aliases)
            {
                let mut sub_items =
                    self.query_command_arguments(spec, None, &parsed, is_inline, context);
                for item in &mut sub_items {
                    item.score = (item.score + head_score / 4).saturating_sub(40);
                }
                items.extend(sub_items);
            }
        }

        for item in self.query_root(parsed.raw, is_inline, context) {
            if !items.iter().any(|existing| existing.id == item.id) {
                items.push(item);
            }
        }
        items
    }

    fn resolve_exact_head(
        &self,
        head: &str,
    ) -> Option<(&SlashCommandSpec, Option<&SlashSubcommandSpec>)> {
        for registered in &self.commands {
            let spec = &registered.spec;
            if spec.canonical.eq_ignore_ascii_case(head)
                || spec
                    .aliases
                    .iter()
                    .any(|alias| alias.as_ref().eq_ignore_ascii_case(head))
            {
                return Some((spec, None));
            }
            for subcommand in &spec.subcommands {
                if subcommand
                    .aliases
                    .iter()
                    .any(|alias| alias.as_ref().eq_ignore_ascii_case(head))
                {
                    return Some((spec, Some(subcommand)));
                }
            }
        }
        None
    }

    fn query_root(
        &self,
        query: &str,
        is_inline: bool,
        context: &CompletionQueryContext<'_>,
    ) -> Vec<CompletionItem> {
        let mut items = Vec::new();
        for pattern in &self.patterns {
            items.extend((pattern.matcher)(query, context));
        }

        for registered in &self.commands {
            let spec = &registered.spec;
            let aliases: Vec<&str> = spec.aliases.iter().map(AsRef::as_ref).collect();
            let keywords: Vec<&str> = spec.keywords.iter().map(AsRef::as_ref).collect();
            let fields = SlashSearchFields {
                canonical: spec.canonical,
                subcommand_name: None,
                aliases: &aliases,
                label: spec.label.as_ref(),
                keywords: &keywords,
                description: spec.description.as_ref(),
            };

            if let Some(matched) = score_slash_candidate(query, &fields)
                && let Some(accept) =
                    (spec.handler)(&empty_invocation(spec.canonical, None, is_inline, context))
            {
                let score = apply_inline_boost(matched.score, spec.placement, is_inline, query);
                let mut item =
                    build_root_item(spec, accept, score, matched.label_indices, &matched.reason);
                if let Some(preview) = inline_preview_suffix(query, spec.canonical) {
                    item = item.with_inline_preview(preview);
                }
                items.push(item);
            }

            if query.is_empty() {
                continue;
            }
            for subcommand in &spec.subcommands {
                if !subcommand.promote_in_root_search
                    && !subcommand
                        .aliases
                        .iter()
                        .any(|alias| alias.as_ref().eq_ignore_ascii_case(query))
                {
                    continue;
                }
                let sub_aliases: Vec<&str> = subcommand.aliases.iter().map(AsRef::as_ref).collect();
                let mut sub_keywords: Vec<&str> =
                    subcommand.keywords.iter().map(AsRef::as_ref).collect();
                sub_keywords.extend(spec.keywords.iter().map(AsRef::as_ref));
                let sub_fields = SlashSearchFields {
                    canonical: spec.canonical,
                    subcommand_name: Some(subcommand.name.as_ref()),
                    aliases: &sub_aliases,
                    label: subcommand.label.as_ref(),
                    keywords: &sub_keywords,
                    description: subcommand.description.as_ref(),
                };
                let Some(matched) = score_slash_candidate(query, &sub_fields) else {
                    continue;
                };
                // Skip subcommand echo when only a parent-level keyword matched.
                if matches!(matched.reason, SlashMatchReason::Keyword(ref word) if !subcommand.keywords.iter().any(|keyword| keyword.as_ref().eq_ignore_ascii_case(word)))
                {
                    continue;
                }
                let invocation = empty_invocation(
                    spec.canonical,
                    Some(subcommand.name.as_ref()),
                    is_inline,
                    context,
                );
                let Some(accept) = (subcommand.handler)(&invocation) else {
                    continue;
                };
                let placement = subcommand.placement.unwrap_or(spec.placement);
                let score = apply_inline_boost(matched.score, placement, is_inline, query);
                items.push(build_subcommand_item(
                    spec,
                    subcommand,
                    accept,
                    score,
                    matched.label_indices,
                    &matched.reason,
                ));
            }
        }

        items
    }

    fn query_command_arguments(
        &self,
        spec: &SlashCommandSpec,
        bound_subcommand: Option<&SlashSubcommandSpec>,
        parsed: &ParsedSlashInput<'_>,
        is_inline: bool,
        context: &CompletionQueryContext<'_>,
    ) -> Vec<CompletionItem> {
        let mut items = Vec::new();
        let matched_subcommand = bound_subcommand.or_else(|| {
            let first = parsed.tokens.first()?;
            if parsed.tokens.len() > 1 || parsed.has_trailing_space {
                find_exact_subcommand(spec, first)
            } else {
                None
            }
        });

        if let Some(subcommand) = matched_subcommand {
            let (args, raw_tail) = if bound_subcommand.is_some() {
                (parsed.tokens.clone(), parsed.raw_tail)
            } else {
                (
                    parsed.tokens.iter().skip(1).cloned().collect(),
                    parsed.tail_after_first_arg(),
                )
            };
            let active_arg_index = if parsed.has_trailing_space {
                args.len()
            } else {
                args.len().saturating_sub(1)
            };
            let active_prefix = if parsed.has_trailing_space {
                ""
            } else if bound_subcommand.is_some() {
                parsed.tokens.last().map(String::as_str).unwrap_or("")
            } else {
                parsed
                    .tokens
                    .get(1..)
                    .and_then(|slice| slice.last())
                    .map(String::as_str)
                    .unwrap_or("")
            };
            let invocation = SlashInvocation {
                command: spec.canonical,
                subcommand: Some(subcommand.name.as_ref()),
                args,
                raw_tail,
                active_arg_index,
                active_prefix,
                has_trailing_space: parsed.has_trailing_space,
                is_inline,
                query_context: context,
            };
            if let Some(completer) = &subcommand.arg_completer {
                items.extend((completer)(&invocation));
            }
            items.extend(complete_enum_arg(
                spec.canonical,
                Some(subcommand.name.as_ref()),
                &subcommand.args,
                &invocation,
            ));
            if let Some(accept) = (subcommand.handler)(&invocation) {
                items.push(build_subcommand_item(
                    spec,
                    subcommand,
                    accept,
                    520,
                    Vec::new(),
                    &SlashMatchReason::Subcommand,
                ));
            }
            return items;
        }

        if !spec.subcommands.is_empty()
            && ((parsed.tokens.len() <= 1 && !parsed.has_trailing_space)
                || parsed.tokens.is_empty())
        {
            let sub_query = parsed.tokens.first().map(String::as_str).unwrap_or("");
            for subcommand in &spec.subcommands {
                let sub_aliases: Vec<&str> = subcommand.aliases.iter().map(AsRef::as_ref).collect();
                let sub_keywords: Vec<&str> =
                    subcommand.keywords.iter().map(AsRef::as_ref).collect();
                let fields = SlashSearchFields {
                    canonical: spec.canonical,
                    subcommand_name: Some(subcommand.name.as_ref()),
                    aliases: &sub_aliases,
                    label: subcommand.label.as_ref(),
                    keywords: &sub_keywords,
                    description: subcommand.description.as_ref(),
                };
                let Some(matched) = score_slash_candidate(sub_query, &fields) else {
                    continue;
                };
                let invocation = empty_invocation(
                    spec.canonical,
                    Some(subcommand.name.as_ref()),
                    is_inline,
                    context,
                );
                let Some(accept) = (subcommand.handler)(&invocation) else {
                    continue;
                };
                let mut item = build_subcommand_item(
                    spec,
                    subcommand,
                    accept,
                    matched.score + 100,
                    matched.label_indices,
                    &SlashMatchReason::Subcommand,
                );
                if let Some(preview) = inline_preview_suffix(sub_query, subcommand.name.as_ref()) {
                    item = item.with_inline_preview(preview);
                }
                items.push(item);
            }
        }

        let invocation = SlashInvocation {
            command: spec.canonical,
            subcommand: None,
            args: parsed.tokens.clone(),
            raw_tail: parsed.raw_tail,
            active_arg_index: parsed.active_arg_index(),
            active_prefix: parsed.active_arg_prefix(),
            has_trailing_space: parsed.has_trailing_space,
            is_inline,
            query_context: context,
        };
        if let Some(completer) = &spec.arg_completer {
            items.extend((completer)(&invocation));
        }
        items.extend(complete_enum_arg(
            spec.canonical,
            None,
            &spec.args,
            &invocation,
        ));

        if items.is_empty()
            && (!parsed.raw_tail.is_empty() || spec.subcommands.is_empty())
            && let Some(accept) = (spec.handler)(&invocation)
        {
            items.push(build_root_item(
                spec,
                accept,
                450,
                Vec::new(),
                &SlashMatchReason::ExactCanonical,
            ));
        }

        items
    }
}

fn empty_invocation<'query>(
    command: &'static str,
    subcommand: Option<&'query str>,
    is_inline: bool,
    query_context: &'query CompletionQueryContext<'query>,
) -> SlashInvocation<'query> {
    SlashInvocation {
        command,
        subcommand,
        args: Vec::new(),
        raw_tail: "",
        active_arg_index: 0,
        active_prefix: "",
        has_trailing_space: false,
        is_inline,
        query_context,
    }
}

fn build_root_item(
    spec: &SlashCommandSpec,
    accept: CompletionAccept,
    score: i32,
    match_indices: Vec<usize>,
    reason: &SlashMatchReason,
) -> CompletionItem {
    let mut item = CompletionItem::new(
        format!("slash.{}", spec.canonical),
        spec.label.as_ref(),
        accept,
    )
    .with_subtitle(format_subtitle(spec.description.as_ref(), reason))
    .with_command_hint(spec.usage_syntax())
    .with_match(score, match_indices);
    if let Some(badge) = &spec.badge {
        item = item.with_badge(badge.as_ref());
    }
    if let Some(category) = &spec.category {
        item = item.with_category(category.as_ref());
    }
    if let Some(icon) = &spec.icon {
        item = item.with_icon(icon.clone());
    }
    if let Some(detail) = &spec.detail {
        item = item.with_detail(detail.clone());
    }
    if spec.accepts_arguments() {
        item = item.with_tab_accept(CompletionAccept::complete_input(format!(
            "/{} ",
            spec.canonical
        )));
    }
    item
}

fn build_subcommand_item(
    spec: &SlashCommandSpec,
    subcommand: &SlashSubcommandSpec,
    accept: CompletionAccept,
    score: i32,
    match_indices: Vec<usize>,
    reason: &SlashMatchReason,
) -> CompletionItem {
    let mut item = CompletionItem::new(
        format!("slash.{}.{}", spec.canonical, subcommand.name),
        subcommand.label.as_ref(),
        accept,
    )
    .with_subtitle(format_subtitle(subcommand.description.as_ref(), reason))
    .with_command_hint(subcommand.usage_syntax(spec.canonical))
    .with_match(score, match_indices);
    if let Some(badge) = subcommand.badge.as_ref().or(spec.badge.as_ref()) {
        item = item.with_badge(badge.as_ref());
    }
    if let Some(category) = &spec.category {
        item = item.with_category(category.as_ref());
    }
    if let Some(icon) = subcommand.icon.as_ref().or(spec.icon.as_ref()) {
        item = item.with_icon(icon.clone());
    }
    if let Some(detail) = &subcommand.detail {
        item = item.with_detail(detail.clone());
    }
    if !subcommand.args.is_empty() || subcommand.arg_completer.is_some() {
        item = item.with_tab_accept(CompletionAccept::complete_input(format!(
            "/{} {} ",
            spec.canonical, subcommand.name
        )));
    }
    item
}

fn find_exact_subcommand<'spec>(
    spec: &'spec SlashCommandSpec,
    token: &str,
) -> Option<&'spec SlashSubcommandSpec> {
    spec.subcommands.iter().find(|subcommand| {
        subcommand.name.as_ref().eq_ignore_ascii_case(token)
            || subcommand
                .aliases
                .iter()
                .any(|alias| alias.as_ref().eq_ignore_ascii_case(token))
    })
}

fn apply_inline_boost(score: i32, placement: SlashPlacement, is_inline: bool, query: &str) -> i32 {
    if is_inline && placement == SlashPlacement::Inline {
        if query.is_empty() {
            score + 120
        } else {
            score + 45
        }
    } else {
        score
    }
}

fn format_subtitle(description: &str, reason: &SlashMatchReason) -> String {
    match reason {
        SlashMatchReason::Keyword(keyword) => format!("{description} · matches “{keyword}”"),
        _ => description.to_owned(),
    }
}

fn complete_enum_arg(
    canonical: &str,
    subcommand: Option<&str>,
    args: &[SlashArgSpec],
    invocation: &SlashInvocation<'_>,
) -> Vec<CompletionItem> {
    let Some(arg_spec) = args.get(invocation.active_arg_index) else {
        return Vec::new();
    };
    let SlashArgKind::Enum(values) = &arg_spec.kind else {
        return Vec::new();
    };
    let mut items = Vec::new();
    let prefix_before = invocation
        .args
        .iter()
        .take(invocation.active_arg_index)
        .cloned()
        .collect::<Vec<_>>()
        .join(" ");

    for value in values {
        let Some((score, indices)) = fuzzy_match_label(invocation.active_prefix, value.as_ref())
        else {
            continue;
        };
        let mut completed = format!("/{canonical}");
        if let Some(sub) = subcommand {
            completed.push(' ');
            completed.push_str(sub);
        }
        if !prefix_before.is_empty() {
            completed.push(' ');
            completed.push_str(&prefix_before);
        }
        completed.push(' ');
        completed.push_str(value.as_ref());
        completed.push(' ');

        let mut item = CompletionItem::new(
            format!("slash.arg.{canonical}.{}.{}", arg_spec.name, value),
            value.as_ref(),
            CompletionAccept::complete_input(completed),
        )
        .with_badge(arg_spec.name.as_ref())
        .with_match(350 + score, indices);
        if let Some(description) = &arg_spec.description {
            item = item.with_subtitle(description.as_ref());
        }
        if let Some(preview) = inline_preview_suffix(invocation.active_prefix, value.as_ref()) {
            item = item.with_inline_preview(preview);
        }
        items.push(item);
    }
    items
}
