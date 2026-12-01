//! Pure-Rust tokenizer and parser for `/command [subcommand] [args...]` slash queries.

/// Parsed representation of the text typed after `/` in a slash completion session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedSlashInput<'query> {
    /// Original raw query string following `/`.
    pub raw: &'query str,
    /// `true` when the query starts with whitespace (e.g. `"/ "`), which dismisses slash mode.
    pub starts_with_whitespace: bool,
    /// First whitespace-delimited token (empty when `raw` is empty or starts with whitespace).
    pub command_token: &'query str,
    /// `true` once whitespace has appeared after `command_token`.
    pub has_args_separator: bool,
    /// Raw text after `command_token` and its immediately following whitespace.
    pub raw_tail: &'query str,
    /// Parsed argument tokens following `command_token`, with surrounding quotes unescaped.
    pub tokens: Vec<String>,
    /// Byte offset inside `raw_tail` where each token in `tokens` begins.
    pub token_starts: Vec<usize>,
    /// `true` when `raw` ends with unquoted whitespace (indicating a new argument slot).
    pub has_trailing_space: bool,
}

impl<'query> ParsedSlashInput<'query> {
    /// Returns the argument token currently being edited, or `""` when at a fresh slot.
    pub fn active_arg_prefix(&self) -> &str {
        if !self.has_args_separator || self.has_trailing_space {
            ""
        } else {
            self.tokens.last().map(String::as_str).unwrap_or("")
        }
    }

    /// Returns the 0-based index of the argument currently being typed.
    pub fn active_arg_index(&self) -> usize {
        if !self.has_args_separator {
            0
        } else if self.has_trailing_space {
            self.tokens.len()
        } else {
            self.tokens.len().saturating_sub(1)
        }
    }

    /// Returns the raw slice after the first argument token (useful when token 0 is a subcommand).
    pub fn tail_after_first_arg(&self) -> &'query str {
        let Some(first_start) = self.token_starts.first().copied() else {
            return "";
        };
        if let Some(second_start) = self.token_starts.get(1).copied() {
            return self.raw_tail.get(second_start..).unwrap_or("");
        }
        let after_first = self.raw_tail.get(first_start..).unwrap_or("");
        let trimmed = skip_first_token(after_first);
        trimmed.trim_start()
    }
}

/// Parses `query` (the text following `/`) into command token, argument tokens, and raw tail.
pub fn parse_slash_input(query: &str) -> ParsedSlashInput<'_> {
    if query.is_empty() {
        return ParsedSlashInput {
            raw: query,
            starts_with_whitespace: false,
            command_token: "",
            has_args_separator: false,
            raw_tail: "",
            tokens: Vec::new(),
            token_starts: Vec::new(),
            has_trailing_space: false,
        };
    }

    if query.chars().next().is_some_and(char::is_whitespace) {
        return ParsedSlashInput {
            raw: query,
            starts_with_whitespace: true,
            command_token: "",
            has_args_separator: false,
            raw_tail: "",
            tokens: Vec::new(),
            token_starts: Vec::new(),
            has_trailing_space: false,
        };
    }

    let first_whitespace = query.find(char::is_whitespace);
    let Some(split_index) = first_whitespace else {
        return ParsedSlashInput {
            raw: query,
            starts_with_whitespace: false,
            command_token: query,
            has_args_separator: false,
            raw_tail: "",
            tokens: Vec::new(),
            token_starts: Vec::new(),
            has_trailing_space: false,
        };
    };

    let command_token = query.get(..split_index).unwrap_or("");
    let after_command = query.get(split_index..).unwrap_or("");
    let raw_tail = after_command.trim_start_matches(char::is_whitespace);
    let (tokens, token_starts, ended_in_quote) = tokenize_arguments(raw_tail);
    let has_trailing_space =
        !ended_in_quote && query.chars().next_back().is_some_and(char::is_whitespace);

    ParsedSlashInput {
        raw: query,
        starts_with_whitespace: false,
        command_token,
        has_args_separator: true,
        raw_tail,
        tokens,
        token_starts,
        has_trailing_space,
    }
}

fn tokenize_arguments(input: &str) -> (Vec<String>, Vec<usize>, bool) {
    let mut tokens = Vec::new();
    let mut starts = Vec::new();
    let mut current = String::new();
    let mut current_start: Option<usize> = None;
    let mut in_quotes = false;
    let mut escaped = false;

    for (byte_index, character) in input.char_indices() {
        if escaped {
            if current_start.is_none() {
                current_start = Some(byte_index);
            }
            current.push(character);
            escaped = false;
            continue;
        }
        if in_quotes {
            match character {
                '\\' => escaped = true,
                '"' => in_quotes = false,
                other => current.push(other),
            }
            continue;
        }
        match character {
            '"' => {
                if current_start.is_none() {
                    current_start = Some(byte_index);
                }
                in_quotes = true;
            }
            other if other.is_whitespace() => {
                if let Some(start) = current_start.take() {
                    tokens.push(std::mem::take(&mut current));
                    starts.push(start);
                }
            }
            other => {
                if current_start.is_none() {
                    current_start = Some(byte_index);
                }
                current.push(other);
            }
        }
    }

    if let Some(start) = current_start {
        tokens.push(current);
        starts.push(start);
    }

    (tokens, starts, in_quotes)
}

fn skip_first_token(input: &str) -> &str {
    let mut in_quotes = false;
    let mut escaped = false;
    for (byte_index, character) in input.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_quotes {
            match character {
                '\\' => escaped = true,
                '"' => in_quotes = false,
                _ => {}
            }
            continue;
        }
        if character == '"' {
            in_quotes = true;
        } else if character.is_whitespace() {
            return input.get(byte_index..).unwrap_or("");
        }
    }
    ""
}
