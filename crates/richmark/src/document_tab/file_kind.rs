//! File content classification for Markdown, non-Markdown text, and binary files.

use std::path::Path;

const BINARY_SNIFF_LEN: usize = 8192;

const MARKDOWN_EXTENSIONS: &[&str] = &[
    "md", "markdown", "mdown", "mkd", "mkdn", "mdwn", "mdtxt", "mdtext",
];

const KNOWN_EXTENSIONLESS_TEXT_NAMES: &[&str] = &[
    "makefile",
    "gnumakefile",
    "dockerfile",
    "containerfile",
    "justfile",
    "rakefile",
    "gemfile",
    "procfile",
    "vagrantfile",
    "brewfile",
    "license",
    "licence",
    "copying",
    "notice",
    "authors",
    "contributors",
    "changelog",
    "readme",
    "todo",
];

/// Decodes raw file bytes as UTF-8 text, returning `None` when the file contains NUL bytes
/// in its sniff prefix or invalid UTF-8 sequences.
pub fn decode_text_bytes(bytes: Vec<u8>) -> Option<String> {
    let sniff_len = bytes.len().min(BINARY_SNIFF_LEN);
    if bytes
        .get(..sniff_len)
        .is_some_and(|prefix| prefix.contains(&0))
    {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// Returns whether a file extension identifies a Markdown document (case-insensitive).
pub fn is_markdown_extension(extension: &str) -> bool {
    MARKDOWN_EXTENSIONS
        .iter()
        .any(|candidate| extension.eq_ignore_ascii_case(candidate))
}

/// Returns whether a document with optional `path` and `title` should open in Source mode.
///
/// Files on disk without a Markdown extension open in Source mode. Virtual documents without a
/// path (such as browser uploads) open in Source mode when their title has a non-Markdown
/// extension, is a dotfile, or matches a common extensionless text filename.
pub fn should_open_in_source_mode(path: Option<&Path>, title: &str) -> bool {
    if let Some(path) = path {
        return !path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(is_markdown_extension);
    }

    let trimmed = title.trim();
    if trimmed.is_empty() {
        return false;
    }

    let title_path = Path::new(trimmed);
    if let Some(extension) = title_path.extension().and_then(|ext| ext.to_str()) {
        return !is_markdown_extension(extension);
    }

    if trimmed.starts_with('.') && trimmed.len() > 1 {
        return true;
    }

    KNOWN_EXTENSIONLESS_TEXT_NAMES
        .iter()
        .any(|candidate| trimmed.eq_ignore_ascii_case(candidate))
}

/// Selects the syntax-highlighting language token for revealed source mode.
pub fn source_language_for_file(path: Option<&Path>, title: &str) -> String {
    let target = path.unwrap_or_else(|| Path::new(title));
    if let Some(extension) = target.extension().and_then(|ext| ext.to_str()) {
        if is_markdown_extension(extension) {
            return "markdown".to_owned();
        }
        return extension.to_ascii_lowercase();
    }

    if let Some(name) = target.file_name().and_then(|name| name.to_str()) {
        if name.eq_ignore_ascii_case("makefile") || name.eq_ignore_ascii_case("gnumakefile") {
            return "Makefile".to_owned();
        }
        if name.eq_ignore_ascii_case("dockerfile") || name.eq_ignore_ascii_case("containerfile") {
            return "Dockerfile".to_owned();
        }
    }

    if should_open_in_source_mode(path, title) {
        "text".to_owned()
    } else {
        "markdown".to_owned()
    }
}
