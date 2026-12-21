//! YAML (`---`) and TOML (`+++`) Markdown frontmatter model, detection, parsing,
//! and interactive collapsible properties card extension.

mod editor;
mod extension;
mod parse;
mod render;
#[cfg(test)]
mod tests;

pub use self::extension::{
    FrontmatterExtension, SetFrontmatterCardDefaults, SetFrontmatterCardState,
    UpdateFrontmatterSource,
};
pub use self::parse::{
    FrontmatterEntry, FrontmatterParseError, FrontmatterSpan, FrontmatterStrSpan, FrontmatterValue,
    count_frontmatter_fields, detect_frontmatter_in_lines, detect_frontmatter_in_str,
    parse_frontmatter_body, strip_frontmatter_str,
};
use gpui_rich::model::block::{BlockSpec, block_shape};
use serde::{Deserialize, Serialize};

/// Semantic block kind identifier for [`FrontmatterSpec`].
pub const FRONTMATTER_KIND: &str = "richmark.frontmatter";

/// Frontmatter serialization syntax at the top of a Markdown document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrontmatterFormat {
    /// YAML frontmatter delimited by `---` (and optionally closed by `...`).
    #[default]
    Yaml,
    /// TOML frontmatter delimited by `+++`.
    Toml,
}

impl FrontmatterFormat {
    /// Opening/default closing delimiter line for this format.
    pub const fn delimiter(self) -> &'static str {
        match self {
            Self::Yaml => "---",
            Self::Toml => "+++",
        }
    }

    /// Short uppercase badge label shown in the properties card header.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Yaml => "YAML",
            Self::Toml => "TOML",
        }
    }

    /// Syntax highlighting language identifier for the embedded source editor.
    pub const fn syntax_language(self) -> &'static str {
        match self {
            Self::Yaml => "yaml",
            Self::Toml => "toml",
        }
    }
}

/// How frontmatter appears in formatted (Rich) mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrontmatterDisplayMode {
    /// Show the collapsible properties card expanded by default.
    #[default]
    Expanded,
    /// Show the collapsible properties card collapsed to its header row by default.
    Collapsed,
    /// Hide frontmatter in formatted mode while preserving it in Source mode.
    Hidden,
}

impl FrontmatterDisplayMode {
    pub const ALL: [Self; 3] = [Self::Expanded, Self::Collapsed, Self::Hidden];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Expanded => "Expanded",
            Self::Collapsed => "Collapsed",
            Self::Hidden => "Hidden",
        }
    }
}

/// Which body view an expanded frontmatter card displays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrontmatterCardView {
    /// Structured two-column key/value fields view.
    #[default]
    Fields,
    /// Embedded monospace YAML/TOML source editor.
    Source,
}

impl FrontmatterCardView {
    pub const ALL: [Self; 2] = [Self::Fields, Self::Source];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Fields => "Fields",
            Self::Source => "Source",
        }
    }
}

/// Typed payload stored on a [`FrontmatterSpec`] leaf block.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrontmatterData {
    /// Frontmatter syntax (`yaml` or `toml`).
    pub format: FrontmatterFormat,
    /// Raw frontmatter body text between the opening and closing delimiters.
    pub source: String,
}

impl FrontmatterData {
    /// Creates a new frontmatter payload from `format` and raw `source` body.
    pub fn new(format: FrontmatterFormat, source: impl Into<String>) -> Self {
        Self {
            format,
            source: source.into(),
        }
    }

    /// Formats the complete delimited frontmatter block for copying or Markdown encoding.
    pub fn to_delimited_markdown(&self) -> String {
        let delimiter = self.format.delimiter();
        if self.source.is_empty() {
            format!("{delimiter}\n{delimiter}")
        } else {
            format!("{delimiter}\n{}\n{delimiter}", self.source)
        }
    }
}

/// `gpui-rich` custom leaf [`BlockSpec`] representing a Markdown frontmatter block.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrontmatterSpec;

impl BlockSpec for FrontmatterSpec {
    const KIND: &'static str = FRONTMATTER_KIND;
    type Shape = block_shape::Leaf;
    type Data = FrontmatterData;
}
