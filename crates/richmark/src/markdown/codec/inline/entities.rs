/// Parses a CommonMark HTML character reference (`&amp;`, `&#123;`, `&#x1F600;`) at the start
/// of `input`. Returns `(decoded_string, bytes_consumed)`.
pub(in crate::markdown::codec) fn parse_html_entity(input: &str) -> Option<(String, usize)> {
    let rest = input.strip_prefix('&')?;
    // Cap scan at 33 bytes so unmatched `&` characters never scan to EOF (O(1) instead of O(N)).
    let scan_end = rest.floor_char_boundary(rest.len().min(33));
    let semi = rest[..scan_end].find(';')?;
    if semi == 0 || semi > 32 {
        return None;
    }
    let body = rest.get(..semi)?;
    let consumed = 1 + semi + 1;

    if let Some(num) = body.strip_prefix('#') {
        let code_point = if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X'))
        {
            if hex.is_empty() || hex.len() > 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            u32::from_str_radix(hex, 16).ok()?
        } else {
            if num.is_empty() || num.len() > 7 || !num.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            num.parse::<u32>().ok()?
        };
        // CommonMark §2.5: U+0000 and invalid Unicode scalar values map to U+FFFD.
        let ch = if code_point == 0 {
            '\u{FFFD}'
        } else {
            char::from_u32(code_point).unwrap_or('\u{FFFD}')
        };
        return Some((ch.to_string(), consumed));
    }

    if !body.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    lookup_named_entity(body).map(|decoded| (decoded.to_owned(), consumed))
}

fn lookup_named_entity(name: &str) -> Option<&'static str> {
    Some(match name {
        "amp" | "AMP" => "&",
        "lt" | "LT" => "<",
        "gt" | "GT" => ">",
        "quot" | "QUOT" => "\"",
        "apos" => "'",
        "nbsp" => "\u{00A0}",
        "copy" | "COPY" => "\u{00A9}",
        "reg" | "REG" => "\u{00AE}",
        "trade" => "\u{2122}",
        "mdash" => "\u{2014}",
        "ndash" => "\u{2013}",
        "hellip" => "\u{2026}",
        "lsquo" => "\u{2018}",
        "rsquo" => "\u{2019}",
        "ldquo" => "\u{201C}",
        "rdquo" => "\u{201D}",
        "bull" => "\u{2022}",
        "middot" => "\u{00B7}",
        "times" => "\u{00D7}",
        "divide" => "\u{00F7}",
        "plusmn" => "\u{00B1}",
        "laquo" => "\u{00AB}",
        "raquo" => "\u{00BB}",
        "larr" => "\u{2190}",
        "uarr" => "\u{2191}",
        "rarr" => "\u{2192}",
        "darr" => "\u{2193}",
        "harr" => "\u{2194}",
        "deg" => "\u{00B0}",
        "sect" => "\u{00A7}",
        "para" => "\u{00B6}",
        "euro" => "\u{20AC}",
        "pound" => "\u{00A3}",
        "yen" => "\u{00A5}",
        "cent" => "\u{00A2}",
        "frac12" => "\u{00BD}",
        "frac14" => "\u{00BC}",
        "frac34" => "\u{00BE}",
        "ne" | "neq" => "\u{2260}",
        "le" | "leq" => "\u{2264}",
        "ge" | "geq" => "\u{2265}",
        "infin" => "\u{221E}",
        "check" => "\u{2713}",
        "cross" => "\u{2717}",
        "ensp" => "\u{2002}",
        "emsp" => "\u{2003}",
        "thinsp" => "\u{2009}",
        "shy" => "\u{00AD}",
        "iexcl" => "\u{00A1}",
        "iquest" => "\u{00BF}",
        "micro" => "\u{00B5}",
        "sup1" => "\u{00B9}",
        "sup2" => "\u{00B2}",
        "sup3" => "\u{00B3}",
        "alpha" => "\u{03B1}",
        "beta" => "\u{03B2}",
        "gamma" => "\u{03B3}",
        "delta" => "\u{03B4}",
        "pi" => "\u{03C0}",
        "sigma" => "\u{03C3}",
        "omega" => "\u{03C9}",
        "Delta" => "\u{0394}",
        "Omega" => "\u{03A9}",
        "Sigma" => "\u{03A3}",
        "Pi" => "\u{03A0}",
        "auml" => "\u{00E4}",
        "ouml" => "\u{00F6}",
        "uuml" => "\u{00FC}",
        "Auml" => "\u{00C4}",
        "Ouml" => "\u{00D6}",
        "Uuml" => "\u{00DC}",
        "szlig" => "\u{00DF}",
        "eacute" => "\u{00E9}",
        "egrave" => "\u{00E8}",
        "ntilde" => "\u{00F1}",
        "ccedil" => "\u{00E7}",
        _ => return None,
    })
}

/// Decodes CommonMark HTML entities within an already-unescaped string (such as a link destination
/// or title).
pub(in crate::markdown::codec) fn decode_entities_in_string(input: &str) -> String {
    if !input.contains('&') {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while let Some(rest) = input.get(cursor..).filter(|rest| !rest.is_empty()) {
        if rest.starts_with('&')
            && let Some((decoded, consumed)) = parse_html_entity(rest)
        {
            out.push_str(&decoded);
            cursor += consumed;
        } else if let Some(ch) = rest.chars().next() {
            out.push(ch);
            cursor += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}
