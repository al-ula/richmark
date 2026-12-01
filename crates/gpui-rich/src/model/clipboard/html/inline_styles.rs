use super::*;

pub(super) fn inline_style_for_tag(
    name: &str,
    attrs: &[(String, String)],
    css_style: &str,
) -> InlineStyle {
    let mut style = InlineStyle::default();
    match name {
        "b" | "strong" => style.weight = Some(FontWeight::BOLD),
        "i" | "em" => style.italic = Some(true),
        "u" => style.underline = Some(UnderlineKind::Solid),
        "s" | "del" | "strike" => style.strikethrough = Some(true),
        "code" => style.inline_code = Some(true),
        "sup" => style.baseline_shift = Some(BaselineShift::Superscript),
        "sub" => style.baseline_shift = Some(BaselineShift::Subscript),
        "a" => {
            if let Some(href) = attr_value(attrs, "href")
                && is_safe_href(href)
            {
                style.link = Some(LinkTarget {
                    href: href.to_owned(),
                    title: attr_value(attrs, "title").map(ToOwned::to_owned),
                });
            }
        }
        _ => {}
    }

    if !css_style.is_empty() {
        apply_css_inline_style(css_style, &mut style);
    }
    style
}

fn apply_css_inline_style(css: &str, style: &mut InlineStyle) {
    for declaration in css.split(';') {
        let Some((raw_prop, raw_val)) = declaration.split_once(':') else {
            continue;
        };
        let prop = raw_prop.trim().to_ascii_lowercase();
        let value = raw_val.trim();
        let value_lower = value.to_ascii_lowercase();
        match prop.as_str() {
            "font-weight" => {
                if value_lower == "normal" || value_lower == "lighter" {
                    style.weight = Some(FontWeight(400));
                } else if value_lower == "bold" || value_lower == "bolder" {
                    style.weight = Some(FontWeight::BOLD);
                } else if let Ok(numeric) = value_lower.parse::<u16>() {
                    style.weight = Some(FontWeight(numeric.clamp(1, 1000)));
                }
            }
            "font-style" => {
                style.italic = Some(value_lower == "italic" || value_lower == "oblique");
            }
            "text-decoration" | "text-decoration-line" => {
                if value_lower.contains("underline") {
                    style.underline = Some(UnderlineKind::Solid);
                }
                style.strikethrough = Some(value_lower.contains("line-through"));
            }
            "vertical-align" => {
                if value_lower == "super" {
                    style.baseline_shift = Some(BaselineShift::Superscript);
                } else if value_lower == "sub" {
                    style.baseline_shift = Some(BaselineShift::Subscript);
                } else if value_lower == "baseline" {
                    style.baseline_shift = Some(BaselineShift::Normal);
                }
            }
            "color" => {
                if let Some(color) = parse_css_color(&value_lower) {
                    style.color = Some(color);
                }
            }
            "background-color" | "background" => {
                if let Some(color) = parse_css_color(&value_lower) {
                    style.background = Some(color);
                }
            }
            "font-family" => {
                if let Some(primary) = value
                    .split(',')
                    .next()
                    .map(|entry| entry.trim().trim_matches(|c| c == '\'' || c == '"').trim())
                    .filter(|entry| !entry.is_empty())
                {
                    style.font_family = Some(std::sync::Arc::from(primary));
                }
            }
            "font-size" => {
                if let Some(pt_str) = value_lower.strip_suffix("pt")
                    && let Ok(pt) = pt_str.trim().parse::<f32>()
                    && (6.0..=96.0).contains(&pt)
                {
                    style.font_size_pt = Some(pt);
                } else if let Some(px_str) = value_lower.strip_suffix("px")
                    && let Ok(px_val) = px_str.trim().parse::<f32>()
                {
                    let pt = px_val * 0.75;
                    if (6.0..=96.0).contains(&pt) {
                        style.font_size_pt = Some(pt);
                    }
                }
            }
            _ => {}
        }
    }
}

pub(super) fn parse_css_text_align(css: &str) -> Option<TextAlign> {
    for declaration in css.split(';') {
        let Some((raw_prop, raw_val)) = declaration.split_once(':') else {
            continue;
        };
        if raw_prop.trim().eq_ignore_ascii_case("text-align") {
            return match raw_val.trim().to_ascii_lowercase().as_str() {
                "center" => Some(TextAlign::Center),
                "right" | "end" => Some(TextAlign::Right),
                "justify" => Some(TextAlign::Justify),
                "left" | "start" => Some(TextAlign::Left),
                _ => None,
            };
        }
    }
    None
}

fn parse_css_color(value: &str) -> Option<RgbaColor> {
    let trimmed = value.trim();
    if let Some(hex) = trimmed.strip_prefix('#') {
        if hex.len() == 6 {
            let r = u8::from_str_radix(hex.get(0..2)?, 16).ok()?;
            let g = u8::from_str_radix(hex.get(2..4)?, 16).ok()?;
            let b = u8::from_str_radix(hex.get(4..6)?, 16).ok()?;
            return Some(RgbaColor::rgb(r, g, b));
        }
        if hex.len() == 3 {
            let r = u8::from_str_radix(hex.get(0..1)?, 16).ok()? * 17;
            let g = u8::from_str_radix(hex.get(1..2)?, 16).ok()? * 17;
            let b = u8::from_str_radix(hex.get(2..3)?, 16).ok()? * 17;
            return Some(RgbaColor::rgb(r, g, b));
        }
        return None;
    }
    if let Some(inner) = trimmed
        .strip_prefix("rgb(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let mut parts = inner.split(',').map(str::trim);
        let r = parts.next()?.parse::<u8>().ok()?;
        let g = parts.next()?.parse::<u8>().ok()?;
        let b = parts.next()?.parse::<u8>().ok()?;
        return Some(RgbaColor::rgb(r, g, b));
    }
    if let Some(inner) = trimmed
        .strip_prefix("rgba(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let mut parts = inner.split(',').map(str::trim);
        let r = parts.next()?.parse::<u8>().ok()?;
        let g = parts.next()?.parse::<u8>().ok()?;
        let b = parts.next()?.parse::<u8>().ok()?;
        let alpha = parts.next()?.parse::<f32>().ok()?.clamp(0.0, 1.0);
        return Some(RgbaColor::rgba(r, g, b, (alpha * 255.0).round() as u8));
    }
    None
}

pub(super) fn collapse_html_whitespace(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut previous_space = false;
    for character in text.chars() {
        if character.is_whitespace() {
            if !previous_space {
                output.push(' ');
                previous_space = true;
            }
        } else {
            output.push(character);
            previous_space = false;
        }
    }
    output
}

pub(super) fn is_safe_href(href: &str) -> bool {
    let trimmed = href.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:")
        || lower.starts_with("doc://")
        || lower.starts_with('#')
        || lower.starts_with('/')
    {
        return true;
    }
    !lower.contains(':')
}
