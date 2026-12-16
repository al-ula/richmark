use super::is_safe_link_target;
use gpui_rich::model::style::LinkTarget;

/// Parses a CommonMark angle-bracket autolink (`<https://example.com>` or `<user@example.com>`).
/// Returns `(display_text, LinkTarget, total_bytes_consumed)`.
pub(in super::super) fn parse_angle_autolink(input: &str) -> Option<(&str, LinkTarget, usize)> {
    let after_open = input.strip_prefix('<')?;
    let close = after_open.find('>')?;
    let inner = after_open.get(..close)?;
    if inner.is_empty()
        || inner
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || matches!(ch, '<' | '>'))
    {
        return None;
    }

    if let Some((scheme, rest)) = inner.split_once(':')
        && is_valid_uri_scheme(scheme)
        && !rest.is_empty()
        && is_safe_link_target(inner)
    {
        return Some((
            inner,
            LinkTarget {
                href: inner.to_owned(),
                title: None,
            },
            close + 2,
        ));
    }

    if is_valid_email(inner) {
        return Some((
            inner,
            LinkTarget {
                href: format!("mailto:{inner}"),
                title: None,
            },
            close + 2,
        ));
    }

    None
}

/// Parses a GFM extended bare autolink (`https://...`, `http://...`, `www....`, or `user@domain.tld`).
/// Returns `(display_text, LinkTarget, bytes_consumed)`.
pub(in super::super) fn parse_bare_autolink(
    input: &str,
    prev_char: Option<char>,
) -> Option<(&str, LinkTarget, usize)> {
    if !is_autolink_boundary(prev_char) {
        return None;
    }

    if input.starts_with("https://") || input.starts_with("http://") {
        let raw_end = scan_bare_url_end(input);
        let raw = input.get(..raw_end)?;
        let trimmed = trim_gfm_trailing_punctuation(raw);
        let scheme_len = if trimmed.starts_with("https://") {
            8
        } else {
            7
        };
        let host = trimmed.get(scheme_len..)?.split(['/', '?', '#']).next()?;
        if !is_valid_autolink_domain(host, false) {
            return None;
        }
        return Some((
            trimmed,
            LinkTarget {
                href: trimmed.to_owned(),
                title: None,
            },
            trimmed.len(),
        ));
    }

    if input.starts_with("www.") {
        let raw_end = scan_bare_url_end(input);
        let raw = input.get(..raw_end)?;
        let trimmed = trim_gfm_trailing_punctuation(raw);
        let host = trimmed.split(['/', '?', '#']).next()?;
        if !is_valid_autolink_domain(host, true) {
            return None;
        }
        return Some((
            trimmed,
            LinkTarget {
                href: format!("http://{trimmed}"),
                title: None,
            },
            trimmed.len(),
        ));
    }

    if let Some(after_mailto) = input.strip_prefix("mailto:")
        && let Some((_, target, email_len)) = parse_bare_email(after_mailto)
    {
        let total = 7 + email_len;
        let display = input.get(..total)?;
        return Some((display, target, total));
    }

    parse_bare_email(input)
}

fn is_valid_uri_scheme(scheme: &str) -> bool {
    let len = scheme.len();
    if !(2..=32).contains(&len) {
        return false;
    }
    let mut bytes = scheme.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'.' | b'-'))
}

fn is_valid_email(input: &str) -> bool {
    let Some((local, domain)) = input.split_once('@') else {
        return false;
    };
    if local.is_empty() || domain.is_empty() || domain.contains('@') {
        return false;
    }
    let local_ok = local.bytes().all(|byte| {
        byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'.' | b'!'
                    | b'#'
                    | b'$'
                    | b'%'
                    | b'&'
                    | b'\''
                    | b'*'
                    | b'+'
                    | b'/'
                    | b'='
                    | b'?'
                    | b'^'
                    | b'_'
                    | b'`'
                    | b'{'
                    | b'|'
                    | b'}'
                    | b'~'
                    | b'-'
            )
    });
    local_ok && is_valid_autolink_domain(domain, true)
}

fn is_autolink_boundary(prev: Option<char>) -> bool {
    match prev {
        None => true,
        Some(ch) => ch.is_whitespace() || matches!(ch, '(' | '*' | '_' | '~' | '[' | '>'),
    }
}

fn scan_bare_url_end(input: &str) -> usize {
    for (idx, ch) in input.char_indices() {
        if ch.is_whitespace() || ch.is_control() || matches!(ch, '<' | '>') {
            return idx;
        }
    }
    input.len()
}

fn trim_gfm_trailing_punctuation(mut url: &str) -> &str {
    loop {
        if let Some(last) = url.chars().next_back() {
            if matches!(last, '?' | '!' | '.' | ',' | ':' | '*' | '_' | '~') {
                url = &url[..url.len() - last.len_utf8()];
                continue;
            }
            if last == ';'
                && let Some(amp) = url.rfind('&')
                && amp + 1 < url.len() - 1
                && url[amp + 1..url.len() - 1]
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric())
            {
                url = &url[..amp];
                continue;
            }
            if last == ')' {
                let open_parens = url.bytes().filter(|&byte| byte == b'(').count();
                let close_parens = url.bytes().filter(|&byte| byte == b')').count();
                if close_parens > open_parens {
                    url = &url[..url.len() - 1];
                    continue;
                }
            }
        }
        break;
    }
    url
}

fn is_valid_autolink_domain(host: &str, require_dot: bool) -> bool {
    let host_without_port = host.split(':').next().unwrap_or(host);
    if host_without_port.is_empty()
        || host_without_port.starts_with('.')
        || host_without_port.ends_with('.')
    {
        return false;
    }
    let labels: Vec<&str> = host_without_port.split('.').collect();
    if require_dot && labels.len() < 2 {
        return false;
    }
    labels.iter().all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

fn parse_bare_email(input: &str) -> Option<(&str, LinkTarget, usize)> {
    let first = input.as_bytes().first().copied()?;
    if !(first.is_ascii_alphanumeric() || matches!(first, b'_' | b'-' | b'+')) {
        return None;
    }
    // RFC 5321 caps email local-parts at 64 octets; bounding avoids O(N^2) on long `_` identifiers.
    let mut local_end = 0usize;
    for (idx, ch) in input.char_indices() {
        if idx > 64 {
            return None;
        }
        if ch == '@' {
            local_end = idx;
            break;
        }
        if !(ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-' | '+')) {
            return None;
        }
    }
    if local_end == 0 {
        return None;
    }
    let after_at = input.get(local_end + 1..)?;
    let mut domain_end = 0usize;
    for (idx, ch) in after_at.char_indices() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
            domain_end = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    let mut domain = after_at.get(..domain_end)?;
    while let Some(stripped) = domain.strip_suffix('.') {
        domain = stripped;
    }
    if domain.ends_with(['-', '_']) || !is_valid_autolink_domain(domain, true) {
        return None;
    }
    let total = local_end + 1 + domain.len();
    let email = input.get(..total)?;
    Some((
        email,
        LinkTarget {
            href: format!("mailto:{email}"),
            title: None,
        },
        total,
    ))
}
