//! Multi-tier loose keyword matcher and ranker for slash commands.

use crate::gpui::completion::fuzzy_match_label;

/// Describes why a slash candidate matched a query, used for ranking and subtle UI hints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlashMatchReason {
    Empty,
    ExactCanonical,
    PrefixCanonical,
    Alias,
    Subcommand,
    Label,
    Keyword(String),
    Description,
    Typo,
}

/// Scored result produced by [`score_slash_candidate`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlashMatchScore {
    pub score: i32,
    pub label_indices: Vec<usize>,
    pub reason: SlashMatchReason,
}

/// Searchable metadata slice for a single slash command or promoted subcommand.
pub struct SlashSearchFields<'entry> {
    pub canonical: &'entry str,
    pub subcommand_name: Option<&'entry str>,
    pub aliases: &'entry [&'entry str],
    pub label: &'entry str,
    pub keywords: &'entry [&'entry str],
    pub description: &'entry str,
}

/// Returns `true` when `left` and `right` are within Damerau-Levenshtein edit distance 1
/// (single substitution, insertion, deletion, or adjacent transposition).
pub fn is_within_edit_distance_one(left: &str, right: &str) -> bool {
    let left_chars: Vec<char> = left.chars().flat_map(char::to_lowercase).collect();
    let right_chars: Vec<char> = right.chars().flat_map(char::to_lowercase).collect();
    let left_len = left_chars.len();
    let right_len = right_chars.len();

    if left_len < 4 || right_len < 4 || left_len.abs_diff(right_len) > 1 {
        return false;
    }

    if left_len == right_len {
        let mut diffs = Vec::new();
        for index in 0..left_len {
            if left_chars[index] != right_chars[index] {
                diffs.push(index);
                if diffs.len() > 2 {
                    return false;
                }
            }
        }
        return match diffs.as_slice() {
            [_] => true,
            [first, second] => {
                *second == *first + 1
                    && left_chars[*first] == right_chars[*second]
                    && left_chars[*second] == right_chars[*first]
            }
            _ => false,
        };
    }

    let (shorter, longer) = if left_len < right_len {
        (&left_chars, &right_chars)
    } else {
        (&right_chars, &left_chars)
    };
    let mut short_index = 0usize;
    let mut long_index = 0usize;
    let mut skipped = false;
    while short_index < shorter.len() && long_index < longer.len() {
        if shorter[short_index] == longer[long_index] {
            short_index += 1;
            long_index += 1;
        } else if !skipped {
            skipped = true;
            long_index += 1;
        } else {
            return false;
        }
    }
    true
}

/// Scores a single query token against a candidate's searchable fields.
fn score_single_token(token: &str, fields: &SlashSearchFields<'_>) -> Option<SlashMatchScore> {
    if token.is_empty() {
        return Some(SlashMatchScore {
            score: 0,
            label_indices: Vec::new(),
            reason: SlashMatchReason::Empty,
        });
    }

    let mut best: Option<SlashMatchScore> = None;
    let mut consider = |candidate: SlashMatchScore| {
        if best
            .as_ref()
            .is_none_or(|current| candidate.score > current.score)
        {
            best = Some(candidate);
        }
    };

    let token_lower = token.to_ascii_lowercase();
    let label_indices = fuzzy_match_label(token, fields.label)
        .map(|(_, indices)| indices)
        .unwrap_or_default();
    let bounded_fuzzy = |raw: i32| (raw / 4).clamp(0, 100);

    // 1. Canonical command (or canonical + subcommand)
    if let Some(subcommand) = fields.subcommand_name {
        let sub_lower = subcommand.to_ascii_lowercase();
        let full_canonical = format!("{} {}", fields.canonical, subcommand);
        if token_lower == sub_lower {
            consider(SlashMatchScore {
                score: 860,
                label_indices: label_indices.clone(),
                reason: SlashMatchReason::Subcommand,
            });
        } else if sub_lower.starts_with(&token_lower) {
            let bonus = 670 - (sub_lower.len().saturating_sub(token_lower.len())).min(40) as i32;
            consider(SlashMatchScore {
                score: bonus,
                label_indices: label_indices.clone(),
                reason: SlashMatchReason::Subcommand,
            });
        } else if let Some((fuzzy_score, _)) = fuzzy_match_label(token, subcommand) {
            consider(SlashMatchScore {
                score: 480 + bounded_fuzzy(fuzzy_score),
                label_indices: label_indices.clone(),
                reason: SlashMatchReason::Subcommand,
            });
        } else if is_within_edit_distance_one(&token_lower, &sub_lower) {
            consider(SlashMatchScore {
                score: 215,
                label_indices: Vec::new(),
                reason: SlashMatchReason::Typo,
            });
        }

        if let Some((fuzzy_score, _)) = fuzzy_match_label(token, &full_canonical) {
            consider(SlashMatchScore {
                score: 360 + bounded_fuzzy(fuzzy_score),
                label_indices: label_indices.clone(),
                reason: SlashMatchReason::Subcommand,
            });
        }
    } else {
        let canonical_lower = fields.canonical.to_ascii_lowercase();
        if token_lower == canonical_lower {
            consider(SlashMatchScore {
                score: 1000,
                label_indices: label_indices.clone(),
                reason: SlashMatchReason::ExactCanonical,
            });
        } else if canonical_lower.starts_with(&token_lower) {
            let bonus =
                840 - (canonical_lower.len().saturating_sub(token_lower.len())).min(40) as i32;
            consider(SlashMatchScore {
                score: bonus,
                label_indices: label_indices.clone(),
                reason: SlashMatchReason::PrefixCanonical,
            });
        } else if let Some((fuzzy_score, _)) = fuzzy_match_label(token, fields.canonical) {
            consider(SlashMatchScore {
                score: 520 + bounded_fuzzy(fuzzy_score),
                label_indices: label_indices.clone(),
                reason: SlashMatchReason::PrefixCanonical,
            });
        } else if is_within_edit_distance_one(&token_lower, &canonical_lower) {
            consider(SlashMatchScore {
                score: 230,
                label_indices: Vec::new(),
                reason: SlashMatchReason::Typo,
            });
        }
    }

    // 2. Aliases
    for alias in fields.aliases {
        let alias_lower = alias.to_ascii_lowercase();
        if token_lower == alias_lower {
            consider(SlashMatchScore {
                score: 920,
                label_indices: label_indices.clone(),
                reason: SlashMatchReason::Alias,
            });
        } else if alias_lower.starts_with(&token_lower) {
            let bonus = 740 - (alias_lower.len().saturating_sub(token_lower.len())).min(40) as i32;
            consider(SlashMatchScore {
                score: bonus,
                label_indices: label_indices.clone(),
                reason: SlashMatchReason::Alias,
            });
        } else if let Some((fuzzy_score, _)) = fuzzy_match_label(token, alias) {
            consider(SlashMatchScore {
                score: 460 + bounded_fuzzy(fuzzy_score),
                label_indices: label_indices.clone(),
                reason: SlashMatchReason::Alias,
            });
        } else if is_within_edit_distance_one(&token_lower, &alias_lower) {
            consider(SlashMatchScore {
                score: 210,
                label_indices: Vec::new(),
                reason: SlashMatchReason::Typo,
            });
        }
    }

    // 3. Display label
    if let Some((fuzzy_score, indices)) = fuzzy_match_label(token, fields.label) {
        let label_lower = fields.label.to_ascii_lowercase();
        let boost = if label_lower == token_lower {
            600
        } else if label_lower.starts_with(&token_lower) {
            500
        } else {
            360
        };
        consider(SlashMatchScore {
            score: boost + bounded_fuzzy(fuzzy_score),
            label_indices: indices,
            reason: SlashMatchReason::Label,
        });
    } else if fields
        .label
        .split(|character: char| !character.is_alphanumeric())
        .any(|word| is_within_edit_distance_one(&token_lower, word))
    {
        consider(SlashMatchScore {
            score: 200,
            label_indices: Vec::new(),
            reason: SlashMatchReason::Typo,
        });
    }

    // 4. Loose keywords / tags
    for keyword in fields.keywords {
        let keyword_lower = keyword.to_ascii_lowercase();
        if token_lower == keyword_lower {
            consider(SlashMatchScore {
                score: 460,
                label_indices: label_indices.clone(),
                reason: SlashMatchReason::Keyword((*keyword).to_owned()),
            });
        } else if keyword_lower.starts_with(&token_lower) {
            let bonus =
                440 - (keyword_lower.len().saturating_sub(token_lower.len())).min(40) as i32;
            consider(SlashMatchScore {
                score: bonus,
                label_indices: label_indices.clone(),
                reason: SlashMatchReason::Keyword((*keyword).to_owned()),
            });
        } else if let Some((fuzzy_score, _)) = fuzzy_match_label(token, keyword) {
            consider(SlashMatchScore {
                score: 240 + bounded_fuzzy(fuzzy_score),
                label_indices: label_indices.clone(),
                reason: SlashMatchReason::Keyword((*keyword).to_owned()),
            });
        } else if is_within_edit_distance_one(&token_lower, &keyword_lower) {
            consider(SlashMatchScore {
                score: 190,
                label_indices: Vec::new(),
                reason: SlashMatchReason::Keyword((*keyword).to_owned()),
            });
        }
    }

    // 5. Description fallback (word prefix or exact word)
    if token_lower.len() >= 3 {
        for word in fields
            .description
            .split(|character: char| !character.is_alphanumeric())
        {
            if word.len() < 3 {
                continue;
            }
            let word_lower = word.to_ascii_lowercase();
            if word_lower == token_lower {
                consider(SlashMatchScore {
                    score: 135,
                    label_indices: Vec::new(),
                    reason: SlashMatchReason::Description,
                });
            } else if word_lower.starts_with(&token_lower) {
                consider(SlashMatchScore {
                    score: 110,
                    label_indices: Vec::new(),
                    reason: SlashMatchReason::Description,
                });
            }
        }
    }

    best
}

/// Scores a single- or multi-word query against a slash command candidate.
///
/// Multi-word queries (such as `"flow chart"` or `"bullet list"`) require every token to match at
/// least one searchable field (canonical, subcommand, alias, label, keyword, or description),
/// combining their scores while also checking the joined query string directly.
pub fn score_slash_candidate(
    query: &str,
    fields: &SlashSearchFields<'_>,
) -> Option<SlashMatchScore> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Some(SlashMatchScore {
            score: 0,
            label_indices: Vec::new(),
            reason: SlashMatchReason::Empty,
        });
    }

    let query_tokens: Vec<&str> = trimmed
        .split(|character: char| character.is_whitespace() || character == '-' || character == '_')
        .filter(|token| !token.is_empty())
        .collect();

    if query_tokens.len() <= 1 {
        return score_single_token(trimmed, fields);
    }

    // Check full-string match first (for example `"bullet list"` against label `"Bullet List"`).
    let mut best = score_single_token(trimmed, fields);

    // Also try matching each token independently and averaging + combining scores.
    let mut total_score = 0i32;
    let mut combined_indices = Vec::new();
    let mut primary_reason = SlashMatchReason::Label;
    let mut highest_token_score = i32::MIN;
    let mut all_matched = true;

    for token in &query_tokens {
        let Some(token_match) = score_single_token(token, fields) else {
            all_matched = false;
            break;
        };
        total_score += token_match.score;
        if token_match.score > highest_token_score {
            highest_token_score = token_match.score;
            primary_reason = token_match.reason;
        }
        combined_indices.extend(token_match.label_indices);
    }

    if all_matched {
        combined_indices.sort_unstable();
        combined_indices.dedup();
        let combined_score = total_score / (query_tokens.len() as i32) + 25;
        let candidate = SlashMatchScore {
            score: combined_score,
            label_indices: combined_indices,
            reason: primary_reason,
        };
        if best
            .as_ref()
            .is_none_or(|current| candidate.score > current.score)
        {
            best = Some(candidate);
        }
    }

    best
}

/// Scores a command name or alias prefix/fuzzy match for the first token in argument mode
/// (e.g. `merm` matching `mermaid` in `/merm seq`).
pub fn score_command_head(head: &str, canonical: &str, aliases: &[&str]) -> Option<(i32, bool)> {
    let head_lower = head.to_ascii_lowercase();
    let canonical_lower = canonical.to_ascii_lowercase();
    if head_lower == canonical_lower {
        return Some((600, true));
    }
    for alias in aliases {
        if head_lower == alias.to_ascii_lowercase() {
            return Some((580, true));
        }
    }
    if canonical_lower.starts_with(&head_lower) {
        return Some((440, false));
    }
    for alias in aliases {
        if alias.to_ascii_lowercase().starts_with(&head_lower) {
            return Some((400, false));
        }
    }
    if let Some((fuzzy_score, _)) = fuzzy_match_label(head, canonical) {
        return Some((260 + fuzzy_score, false));
    }
    if is_within_edit_distance_one(&head_lower, &canonical_lower) {
        return Some((200, false));
    }
    None
}
