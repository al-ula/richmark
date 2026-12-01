use super::*;

pub(super) fn extract_css_property(header: &str, property: &str) -> Option<String> {
    let style = extract_xml_attribute(header, "style")?;
    for declaration in style.split(';') {
        let Some((key, value)) = declaration.split_once(':') else {
            continue;
        };
        if key.trim().eq_ignore_ascii_case(property) {
            let cleaned = value
                .trim()
                .strip_suffix("!important")
                .unwrap_or(value)
                .trim();
            if !cleaned.is_empty() {
                return Some(cleaned.to_owned());
            }
        }
    }
    None
}

pub(super) fn find_tag_end(svg: &str, lt_index: usize) -> Option<usize> {
    let bytes = svg.as_bytes();
    let mut index = lt_index + 1;
    let mut quote: Option<u8> = None;
    while index < bytes.len() {
        let byte = *bytes.get(index)?;
        match quote {
            Some(active) if byte == active => quote = None,
            Some(_) => {}
            None if byte == b'"' || byte == b'\'' => quote = Some(byte),
            None if byte == b'>' => return Some(index),
            None => {}
        }
        index += 1;
    }
    None
}

pub(super) fn parse_tag_name(raw: &str) -> &str {
    let trimmed = raw.trim_start();
    let end = trimmed
        .find(|ch: char| ch.is_ascii_whitespace() || ch == '/' || ch == '>')
        .unwrap_or(trimmed.len());
    trimmed.get(..end).unwrap_or_default()
}

pub(super) fn find_svg_open_tag(svg: &str) -> Option<usize> {
    let bytes = svg.as_bytes();
    let mut index = 0usize;
    while index + 4 <= bytes.len() {
        if bytes.get(index) == Some(&b'<')
            && svg
                .get(index + 1..index + 4)
                .is_some_and(|tag| tag.eq_ignore_ascii_case("svg"))
            && bytes
                .get(index + 4)
                .is_some_and(|next| next.is_ascii_whitespace() || *next == b'>')
        {
            return Some(index);
        }
        index += 1;
    }
    None
}

pub(super) fn extract_xml_attribute<'a>(tag_header: &'a str, attribute: &str) -> Option<&'a str> {
    let bytes = tag_header.as_bytes();
    let attr_len = attribute.len();
    let mut index = 0usize;
    while index + attr_len < bytes.len() {
        let preceded_by_space =
            index == 0 || bytes.get(index - 1).is_some_and(u8::is_ascii_whitespace);
        if preceded_by_space
            && tag_header
                .get(index..index + attr_len)
                .is_some_and(|slice| slice.eq_ignore_ascii_case(attribute))
        {
            let mut cursor = index + attr_len;
            while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
                cursor += 1;
            }
            if bytes.get(cursor) == Some(&b'=') {
                cursor += 1;
                while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
                    cursor += 1;
                }
                let quote = *bytes.get(cursor)?;
                if quote == b'"' || quote == b'\'' {
                    let value_start = cursor + 1;
                    let rest = tag_header.get(value_start..)?;
                    let value_end = rest.find(quote as char)?;
                    return rest.get(..value_end);
                }
            }
        }
        index += 1;
    }
    None
}

pub(super) fn parse_view_box_rect(raw: &str) -> Option<SvgViewBox> {
    let mut parts = raw
        .split(|character: char| character.is_ascii_whitespace() || character == ',')
        .filter(|part| !part.is_empty());
    let min_x: f32 = parts.next()?.parse().ok()?;
    let min_y: f32 = parts.next()?.parse().ok()?;
    let width: f32 = parts.next()?.parse().ok()?;
    let height: f32 = parts.next()?.parse().ok()?;
    if min_x.is_finite()
        && min_y.is_finite()
        && width.is_finite()
        && height.is_finite()
        && width > 0.0
        && height > 0.0
    {
        Some(SvgViewBox {
            x: min_x,
            y: min_y,
            width,
            height,
        })
    } else {
        None
    }
}

pub(super) fn parse_svg_number(raw: &str) -> Option<f32> {
    let trimmed = raw
        .trim()
        .strip_suffix("px")
        .or_else(|| raw.trim().strip_suffix("em"))
        .unwrap_or(raw.trim());
    let parsed: f32 = trimmed.trim().parse().ok()?;
    parsed.is_finite().then_some(parsed)
}

pub(super) fn parse_svg_dy(raw: &str) -> Option<f32> {
    let trimmed = raw.trim();
    if let Some(em) = trimmed.strip_suffix("em") {
        let value: f32 = em.trim().parse().ok()?;
        return value.is_finite().then_some(value * 16.0);
    }
    parse_svg_number(trimmed)
}

pub(super) fn parse_svg_length_px(raw: &str) -> Option<f32> {
    let trimmed = raw.trim();
    if trimmed.ends_with('%') {
        return None;
    }
    let (number, factor) = if let Some(value) = trimmed.strip_suffix("px") {
        (value, 1.0f32)
    } else if let Some(value) = trimmed.strip_suffix("pt") {
        (value, 4.0 / 3.0)
    } else {
        (trimmed, 1.0f32)
    };
    let parsed: f32 = number.trim().parse().ok()?;
    let scaled = parsed * factor;
    if scaled.is_finite() && scaled > 0.0 {
        Some(scaled)
    } else {
        None
    }
}

pub(super) fn decode_xml_entities(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_owned();
    }
    let mut output = String::with_capacity(raw.len());
    let mut cursor = 0usize;
    while let Some(rel_amp) = raw.get(cursor..).and_then(|slice| slice.find('&')) {
        let amp = cursor + rel_amp;
        if let Some(prefix) = raw.get(cursor..amp) {
            output.push_str(prefix);
        }
        let rest = raw.get(amp + 1..).unwrap_or_default();
        if let Some(semi) = rest.find(';') {
            let entity = rest.get(..semi).unwrap_or_default();
            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                numeric if numeric.starts_with("#x") || numeric.starts_with("#X") => {
                    u32::from_str_radix(numeric.get(2..).unwrap_or_default(), 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                numeric if numeric.starts_with('#') => numeric
                    .get(1..)
                    .unwrap_or_default()
                    .parse::<u32>()
                    .ok()
                    .and_then(char::from_u32),
                _ => None,
            };
            if let Some(ch) = decoded {
                output.push(ch);
                cursor = amp + 1 + semi + 1;
                continue;
            }
        }
        output.push('&');
        cursor = amp + 1;
    }
    if let Some(tail) = raw.get(cursor..) {
        output.push_str(tail);
    }
    output
}
