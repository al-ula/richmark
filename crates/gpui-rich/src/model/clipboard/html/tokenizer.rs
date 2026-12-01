// ============================================================================
// Normalized HTML Parsing
// ============================================================================

#[derive(Debug)]
pub(super) enum HtmlToken {
    StartTag {
        name: String,
        attrs: Vec<(String, String)>,
        self_closing: bool,
    },
    EndTag {
        name: String,
    },
    Text(String),
}

pub(super) fn extract_html_fragment_slice(html: &str) -> &str {
    const START_MARKER: &str = "<!--StartFragment-->";
    const END_MARKER: &str = "<!--EndFragment-->";
    if let Some(start_idx) = html.find(START_MARKER) {
        let after_start = start_idx + START_MARKER.len();
        if let Some(rest) = html.get(after_start..) {
            if let Some(end_rel) = rest.find(END_MARKER) {
                return rest.get(..end_rel).unwrap_or(rest);
            }
            return rest;
        }
    }
    html
}

pub(super) fn tokenize_html(input: &str) -> Vec<HtmlToken> {
    let mut tokens = Vec::new();
    let bytes = input.as_bytes();
    let mut cursor = 0usize;

    while cursor < bytes.len() {
        let rest = input.get(cursor..).unwrap_or("");
        let Some(lt_rel) = rest.find('<') else {
            if !rest.is_empty() {
                tokens.push(HtmlToken::Text(decode_html_entities(rest)));
            }
            break;
        };

        if lt_rel > 0
            && let Some(text_slice) = rest.get(..lt_rel)
        {
            tokens.push(HtmlToken::Text(decode_html_entities(text_slice)));
        }

        let tag_start = cursor + lt_rel;
        let from_tag = input.get(tag_start..).unwrap_or("");

        // Skip HTML comments (`<!-- ... -->`).
        if from_tag.starts_with("<!--") {
            if let Some(end_rel) = from_tag.find("-->") {
                cursor = tag_start + end_rel + 3;
            } else {
                break;
            }
            continue;
        }

        // Skip DOCTYPE or processing instructions (`<!...>` / `<?...>`).
        if from_tag.starts_with("<!") || from_tag.starts_with("<?") {
            if let Some(gt_rel) = from_tag.find('>') {
                cursor = tag_start + gt_rel + 1;
            } else {
                break;
            }
            continue;
        }

        let Some(gt_rel) = find_tag_close(from_tag) else {
            tokens.push(HtmlToken::Text(decode_html_entities(from_tag)));
            break;
        };

        let inner = from_tag.get(1..gt_rel).unwrap_or("").trim();
        cursor = tag_start + gt_rel + 1;

        if inner.is_empty() {
            continue;
        }

        if let Some(closing_name) = inner.strip_prefix('/') {
            let name = closing_name
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if !name.is_empty() {
                tokens.push(HtmlToken::EndTag { name });
            }
        } else {
            let self_closing = inner.ends_with('/');
            let trimmed = inner.trim_end_matches('/').trim();
            if let Some((name, attrs)) = parse_tag_and_attributes(trimmed) {
                let is_void = matches!(
                    name.as_str(),
                    "br" | "hr" | "img" | "meta" | "link" | "input" | "col"
                );
                tokens.push(HtmlToken::StartTag {
                    name,
                    attrs,
                    self_closing: self_closing || is_void,
                });
            }
        }
    }

    tokens
}

fn find_tag_close(slice: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (index, character) in slice.char_indices().skip(1) {
        if let Some(active_quote) = quote {
            if character == active_quote {
                quote = None;
            }
        } else if character == '"' || character == '\'' {
            quote = Some(character);
        } else if character == '>' {
            return Some(index);
        }
    }
    None
}

fn parse_tag_and_attributes(input: &str) -> Option<(String, Vec<(String, String)>)> {
    let mut chars = input.char_indices().peekable();
    let mut name_end = input.len();
    while let Some(&(index, character)) = chars.peek() {
        if character.is_ascii_whitespace() {
            name_end = index;
            break;
        }
        chars.next();
    }
    let name = input.get(..name_end)?.to_ascii_lowercase();
    if name.is_empty() {
        return None;
    }

    let mut attrs = Vec::new();
    let mut rest = input.get(name_end..).unwrap_or("").trim_start();

    while !rest.is_empty() {
        let attr_name_end = rest
            .find(|c: char| c.is_ascii_whitespace() || c == '=')
            .unwrap_or(rest.len());
        let attr_name = rest
            .get(..attr_name_end)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        rest = rest.get(attr_name_end..).unwrap_or("").trim_start();
        if attr_name.is_empty() {
            break;
        }
        if let Some(after_eq) = rest.strip_prefix('=') {
            let after_eq = after_eq.trim_start();
            let (value, remaining) = if let Some(quoted) = after_eq.strip_prefix('"') {
                if let Some(end_quote) = quoted.find('"') {
                    (
                        quoted.get(..end_quote).unwrap_or(""),
                        quoted.get((end_quote + 1)..).unwrap_or(""),
                    )
                } else {
                    (quoted, "")
                }
            } else if let Some(quoted) = after_eq.strip_prefix('\'') {
                if let Some(end_quote) = quoted.find('\'') {
                    (
                        quoted.get(..end_quote).unwrap_or(""),
                        quoted.get((end_quote + 1)..).unwrap_or(""),
                    )
                } else {
                    (quoted, "")
                }
            } else {
                let end_val = after_eq
                    .find(|c: char| c.is_ascii_whitespace())
                    .unwrap_or(after_eq.len());
                (
                    after_eq.get(..end_val).unwrap_or(""),
                    after_eq.get(end_val..).unwrap_or(""),
                )
            };
            attrs.push((attr_name, decode_html_entities(value)));
            rest = remaining.trim_start();
        } else {
            attrs.push((attr_name, String::new()));
        }
    }

    Some((name, attrs))
}

fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_owned();
    }
    let mut output = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while let Some(rest) = input.get(cursor..) {
        let Some(amp_rel) = rest.find('&') else {
            output.push_str(rest);
            break;
        };
        if let Some(before) = rest.get(..amp_rel) {
            output.push_str(before);
        }
        let after_amp = rest.get((amp_rel + 1)..).unwrap_or("");
        if let Some(semi_rel) = after_amp.find(';')
            && semi_rel > 0
            && semi_rel <= 12
            && let Some(entity) = after_amp.get(..semi_rel)
            && let Some(decoded) = decode_single_entity(entity)
        {
            output.push_str(&decoded);
            cursor += amp_rel + 1 + semi_rel + 1;
            continue;
        }
        output.push('&');
        cursor += amp_rel + 1;
    }
    output
}

fn decode_single_entity(entity: &str) -> Option<String> {
    match entity {
        "amp" => Some("&".into()),
        "lt" => Some("<".into()),
        "gt" => Some(">".into()),
        "quot" => Some("\"".into()),
        "apos" => Some("'".into()),
        "nbsp" => Some(" ".into()),
        _ => {
            let num = entity.strip_prefix('#')?;
            let code_point =
                if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
                    u32::from_str_radix(hex, 16).ok()?
                } else {
                    num.parse::<u32>().ok()?
                };
            char::from_u32(code_point).map(|character| character.to_string())
        }
    }
}

pub(super) fn attr_value<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}
