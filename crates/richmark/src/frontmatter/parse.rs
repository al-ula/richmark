//! Frontmatter delimiter detection and YAML/TOML structured property parsing.

use super::FrontmatterFormat;
use std::fmt;
use yaml_rust2::{Yaml, YamlLoader};

/// Line-range span of a detected frontmatter block starting at line 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrontmatterSpan {
    /// Detected frontmatter syntax (`Yaml` or `Toml`).
    pub format: FrontmatterFormat,
    /// Exclusive end line index (`0..end_line` spans opening delimiter, body, and closing delimiter).
    pub end_line: usize,
}

/// Byte-range span of a detected frontmatter block at the start of a UTF-8 Markdown string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrontmatterStrSpan {
    /// Detected frontmatter syntax (`Yaml` or `Toml`).
    pub format: FrontmatterFormat,
    /// Byte offset immediately after the closing delimiter line (including its trailing newline).
    pub byte_end: usize,
    /// Number of physical lines consumed by the frontmatter block.
    pub line_count: usize,
}

/// Structured value parsed from a YAML or TOML frontmatter entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrontmatterValue {
    String(String),
    Bool(bool),
    Number(String),
    Date(String),
    Null,
    Array(Vec<FrontmatterValue>),
    Map(Vec<FrontmatterEntry>),
}

/// A single key/value property entry parsed from frontmatter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontmatterEntry {
    pub key: String,
    pub value: FrontmatterValue,
}

/// Syntax or structure error encountered while parsing frontmatter body text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontmatterParseError {
    /// Optional 1-based line number within the frontmatter body.
    pub line: Option<usize>,
    /// Concise human-readable error message.
    pub message: String,
}

impl fmt::Display for FrontmatterParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(formatter, "Line {line}: {}", self.message),
            None => formatter.write_str(&self.message),
        }
    }
}

/// Detects a YAML (`---`) or TOML (`+++`) frontmatter block starting at line 0 of `lines`.
pub fn detect_frontmatter_in_lines(lines: &[&str]) -> Option<FrontmatterSpan> {
    let first = lines.first()?.strip_prefix('\u{FEFF}').unwrap_or(lines[0]);
    let format = parse_opening_delimiter(first)?;
    let close_index = (1..lines.len()).find(|&index| is_closing_delimiter(lines[index], format))?;
    let body_lines = &lines[1..close_index];

    if !is_plausible_frontmatter_body(format, body_lines) {
        return None;
    }

    Some(FrontmatterSpan {
        format,
        end_line: close_index + 1,
    })
}

/// Detects a YAML or TOML frontmatter block at the start of a UTF-8 Markdown `source` string.
pub fn detect_frontmatter_in_str(source: &str) -> Option<FrontmatterStrSpan> {
    if source.is_empty() {
        return None;
    }
    let mut raw_lines = Vec::new();
    let mut trimmed_lines = Vec::new();
    let mut offset = 0usize;

    let mut line_iterator = source.split_inclusive('\n');
    let first_raw = line_iterator.next()?;
    let first_line = first_raw.trim_end_matches(['\r', '\n']);
    let first_clean = first_line.strip_prefix('\u{FEFF}').unwrap_or(first_line);
    let format = parse_opening_delimiter(first_clean)?;

    raw_lines.push((offset, offset + first_raw.len()));
    trimmed_lines.push(first_line);
    offset += first_raw.len();

    let mut close_index = None;
    for raw_line in line_iterator {
        let line = raw_line.trim_end_matches(['\r', '\n']);
        let current_index = trimmed_lines.len();
        raw_lines.push((offset, offset + raw_line.len()));
        trimmed_lines.push(line);
        offset += raw_line.len();
        if is_closing_delimiter(line, format) {
            close_index = Some(current_index);
            break;
        }
    }

    let close_index = close_index?;
    let body_lines = trimmed_lines.get(1..close_index)?;
    if !is_plausible_frontmatter_body(format, body_lines) {
        return None;
    }

    let byte_end = raw_lines.get(close_index).map(|(_, end)| *end)?;
    Some(FrontmatterStrSpan {
        format,
        byte_end,
        line_count: close_index + 1,
    })
}

/// Returns the portion of `source` following any leading YAML/TOML frontmatter block.
pub fn strip_frontmatter_str(source: &str) -> &str {
    match detect_frontmatter_in_str(source) {
        Some(span) => source.get(span.byte_end..).unwrap_or(""),
        None => source,
    }
}

/// Parses a frontmatter body string into an ordered list of structured key/value properties.
pub fn parse_frontmatter_body(
    format: FrontmatterFormat,
    body: &str,
) -> Result<Vec<FrontmatterEntry>, FrontmatterParseError> {
    if body.trim().is_empty() {
        return Ok(Vec::new());
    }
    match format {
        FrontmatterFormat::Yaml => parse_yaml_body(body),
        FrontmatterFormat::Toml => parse_toml_body(body),
    }
}

/// Counts leaf properties across top-level and nested mapping sections.
pub fn count_frontmatter_fields(entries: &[FrontmatterEntry]) -> usize {
    entries
        .iter()
        .map(|entry| match &entry.value {
            FrontmatterValue::Map(children) if !children.is_empty() => {
                count_frontmatter_fields(children)
            }
            _ => 1,
        })
        .sum()
}

fn parse_opening_delimiter(line: &str) -> Option<FrontmatterFormat> {
    let trimmed_end = line.trim_end_matches([' ', '\t']);
    match trimmed_end {
        "---" => Some(FrontmatterFormat::Yaml),
        "+++" => Some(FrontmatterFormat::Toml),
        _ => None,
    }
}

fn is_closing_delimiter(line: &str, format: FrontmatterFormat) -> bool {
    let trimmed_end = line.trim_end_matches([' ', '\t']);
    match format {
        FrontmatterFormat::Yaml => trimmed_end == "---" || trimmed_end == "...",
        FrontmatterFormat::Toml => trimmed_end == "+++",
    }
}

/// Avoids capturing a document that starts with a Markdown horizontal rule (`---\n\n# Heading\n...`)
/// while still recognizing empty frontmatter (`---\n---`) and malformed YAML/TOML during live edits.
fn is_plausible_frontmatter_body(format: FrontmatterFormat, body_lines: &[&str]) -> bool {
    let Some(first_body) = body_lines.first() else {
        return true;
    };
    if !first_body.trim().is_empty() {
        return true;
    }
    if body_lines.iter().all(|line| line.trim().is_empty()) {
        return true;
    }
    let joined = body_lines.join("\n");
    parse_frontmatter_body(format, &joined).is_ok()
}

fn parse_yaml_body(body: &str) -> Result<Vec<FrontmatterEntry>, FrontmatterParseError> {
    let docs = YamlLoader::load_from_str(body).map_err(|error| FrontmatterParseError {
        line: Some(error.marker().line()),
        message: error.info().to_owned(),
    })?;
    let Some(root) = docs.first() else {
        return Ok(Vec::new());
    };
    match root {
        Yaml::Null => Ok(Vec::new()),
        Yaml::Hash(map) => Ok(convert_yaml_hash(map)),
        _ => Err(FrontmatterParseError {
            line: Some(1),
            message: "Expected key-value mapping".to_owned(),
        }),
    }
}

fn convert_yaml_hash(map: &yaml_rust2::yaml::Hash) -> Vec<FrontmatterEntry> {
    map.iter()
        .map(|(key, value)| FrontmatterEntry {
            key: yaml_key_to_string(key),
            value: convert_yaml_value(value),
        })
        .collect()
}

fn yaml_key_to_string(key: &Yaml) -> String {
    match key {
        Yaml::String(text) => text.clone(),
        Yaml::Integer(number) => number.to_string(),
        Yaml::Real(number) => number.clone(),
        Yaml::Boolean(flag) => flag.to_string(),
        Yaml::Null => "null".to_owned(),
        _ => format!("{key:?}"),
    }
}

fn convert_yaml_value(value: &Yaml) -> FrontmatterValue {
    match value {
        Yaml::String(text) => {
            if looks_like_iso_date(text) {
                FrontmatterValue::Date(text.clone())
            } else {
                FrontmatterValue::String(text.clone())
            }
        }
        Yaml::Boolean(flag) => FrontmatterValue::Bool(*flag),
        Yaml::Integer(number) => FrontmatterValue::Number(number.to_string()),
        Yaml::Real(number) => FrontmatterValue::Number(number.clone()),
        Yaml::Null | Yaml::BadValue => FrontmatterValue::Null,
        Yaml::Array(items) => {
            FrontmatterValue::Array(items.iter().map(convert_yaml_value).collect())
        }
        Yaml::Hash(map) => FrontmatterValue::Map(convert_yaml_hash(map)),
        Yaml::Alias(index) => FrontmatterValue::String(format!("*{index}")),
    }
}

fn parse_toml_body(body: &str) -> Result<Vec<FrontmatterEntry>, FrontmatterParseError> {
    let table: toml::Table = toml::from_str(body).map_err(|error| {
        let line = error.span().map(|span| {
            let clamped = span.start.min(body.len());
            let mut offset = clamped;
            while offset > 0 && !body.is_char_boundary(offset) {
                offset -= 1;
            }
            body.get(..offset).map_or(1, |prefix| {
                prefix.bytes().filter(|&b| b == b'\n').count() + 1
            })
        });
        FrontmatterParseError {
            line,
            message: error.message().to_owned(),
        }
    })?;
    Ok(convert_toml_table(&table))
}

fn convert_toml_table(table: &toml::Table) -> Vec<FrontmatterEntry> {
    table
        .iter()
        .map(|(key, value)| FrontmatterEntry {
            key: key.clone(),
            value: convert_toml_value(value),
        })
        .collect()
}

fn convert_toml_value(value: &toml::Value) -> FrontmatterValue {
    match value {
        toml::Value::String(text) => FrontmatterValue::String(text.clone()),
        toml::Value::Boolean(flag) => FrontmatterValue::Bool(*flag),
        toml::Value::Integer(number) => FrontmatterValue::Number(number.to_string()),
        toml::Value::Float(number) => FrontmatterValue::Number(number.to_string()),
        toml::Value::Datetime(datetime) => FrontmatterValue::Date(datetime.to_string()),
        toml::Value::Array(items) => {
            FrontmatterValue::Array(items.iter().map(convert_toml_value).collect())
        }
        toml::Value::Table(table) => FrontmatterValue::Map(convert_toml_table(table)),
    }
}

fn looks_like_iso_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() < 10 {
        return false;
    }
    let is_date_prefix = bytes[0..4].iter().all(u8::is_ascii_digit)
        && bytes[4] == b'-'
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[7] == b'-'
        && bytes[8..10].iter().all(u8::is_ascii_digit);
    if !is_date_prefix {
        return false;
    }
    bytes.len() == 10 || matches!(bytes.get(10), Some(b'T' | b't' | b' '))
}
