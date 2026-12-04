/// Parses a CommonMark backtick code span (1 or more backticks) with §6.1 edge-space stripping.
/// Returns `(inner_slice, total_bytes_consumed)`.
pub(super) fn parse_code_span(rest: &str) -> Option<(&str, usize)> {
    let bytes = rest.as_bytes();
    let tick_len = bytes.iter().take_while(|&&byte| byte == b'`').count();
    if tick_len == 0 {
        return None;
    }
    let mut cursor = tick_len;
    while cursor < bytes.len() {
        if bytes[cursor] == b'`' {
            let run = bytes[cursor..]
                .iter()
                .take_while(|&&byte| byte == b'`')
                .count();
            if run == tick_len {
                let raw_inner = rest.get(tick_len..cursor)?;
                // CommonMark §6.1: strip one leading and one trailing space if both exist
                // and the content is not all spaces.
                let inner = if raw_inner.len() >= 2
                    && raw_inner.starts_with(' ')
                    && raw_inner.ends_with(' ')
                    && !raw_inner.bytes().all(|byte| byte == b' ')
                {
                    &raw_inner[1..raw_inner.len() - 1]
                } else {
                    raw_inner
                };
                return Some((inner, cursor + run));
            }
            cursor += run;
        } else {
            cursor += 1;
        }
    }
    None
}

fn is_delimiter_punctuation(ch: char) -> bool {
    ch.is_ascii_punctuation()
        || matches!(
            ch,
            '\u{2010}'..='\u{2027}'
                | '\u{2030}'..='\u{205E}'
                | '\u{00A1}'..='\u{00BF}'
                | '\u{3001}'..='\u{301F}'
        )
}

fn flanking_flags(before: Option<char>, after: Option<char>) -> (bool, bool) {
    let before_ws = before.is_none_or(char::is_whitespace);
    let after_ws = after.is_none_or(char::is_whitespace);
    let before_punct = before.is_some_and(is_delimiter_punctuation);
    let after_punct = after.is_some_and(is_delimiter_punctuation);
    let left_flanking = !after_ws && (!after_punct || before_ws || before_punct);
    let right_flanking = !before_ws && (!before_punct || after_ws || after_punct);
    (left_flanking, right_flanking)
}

fn can_open_delimiter(marker_byte: u8, before: Option<char>, after: Option<char>) -> bool {
    let (left, right) = flanking_flags(before, after);
    match marker_byte {
        b'_' => left && (!right || before.is_some_and(is_delimiter_punctuation)),
        _ => left,
    }
}

fn can_close_delimiter(marker_byte: u8, before: Option<char>, after: Option<char>) -> bool {
    let (left, right) = flanking_flags(before, after);
    match marker_byte {
        b'_' => right && (!left || after.is_some_and(is_delimiter_punctuation)),
        _ => right,
    }
}

/// Parses an emphasis, strong, or GFM strikethrough delimited span using CommonMark flanking rules.
pub(super) fn parse_delimited<'a>(
    input: &'a str,
    marker: &str,
    prev_char: Option<char>,
) -> Option<(&'a str, usize)> {
    let marker_byte = *marker.as_bytes().first()?;
    let open_run = input
        .bytes()
        .take_while(|&byte| byte == marker_byte)
        .count();
    if open_run < marker.len() {
        return None;
    }
    // GFM strikethrough only allows exact 1 or 2 tilde runs.
    if marker_byte == b'~' && (open_run > 2 || open_run != marker.len()) {
        return None;
    }
    let after_open = input.get(marker.len()..)?;
    let first_after = after_open.chars().next()?;
    if !can_open_delimiter(marker_byte, prev_char, Some(first_after)) {
        return None;
    }

    let bytes = after_open.as_bytes();
    let mut cursor = 0usize;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'\\' => {
                if let Some(escaped) = after_open.get(cursor + 1..).and_then(|s| s.chars().next())
                    && escaped.is_ascii_punctuation()
                {
                    cursor += 1 + escaped.len_utf8();
                    continue;
                }
                cursor += 1;
            }
            b'`' => {
                if let Some((_, code_len)) = parse_code_span(&after_open[cursor..]) {
                    cursor += code_len;
                } else {
                    cursor += bytes[cursor..]
                        .iter()
                        .take_while(|&&byte| byte == b'`')
                        .count();
                }
            }
            byte if byte == marker_byte => {
                let run = bytes[cursor..]
                    .iter()
                    .take_while(|&&candidate| candidate == marker_byte)
                    .count();
                if cursor > 0 && run >= marker.len() {
                    if marker_byte == b'~' && run != marker.len() {
                        cursor += run;
                        continue;
                    }
                    let before_close = after_open.get(..cursor).and_then(|s| s.chars().next_back());
                    let after_close = after_open
                        .get(cursor + marker.len()..)
                        .and_then(|s| s.chars().next());
                    if can_close_delimiter(marker_byte, before_close, after_close) {
                        let inner = after_open.get(..cursor)?;
                        return Some((inner, marker.len() + cursor + marker.len()));
                    }
                }
                cursor += run;
            }
            _ => {
                let ch = after_open[cursor..].chars().next()?;
                cursor += ch.len_utf8();
            }
        }
    }
    None
}
