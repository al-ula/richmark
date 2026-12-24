//! Value types and pure helpers for document tab status, outline headings, and external changes.

use gpui_kit::SharedString;

/// Decision taken when a watched document's contents change on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternalChangeDecision {
    /// Disk contents match the active state or were already dismissed.
    NoOp,
    /// Document has no unsaved edits, so replace the editor buffer directly.
    AutoReload,
    /// Disk contents now match the user's edited buffer; clear dirty and conflict state.
    SyncClean,
    /// Disk contents reverted to the original saved snapshot; clear any pending conflict.
    ClearConflict,
    /// Document has unsaved edits that diverge from disk; show the conflict warning ribbon.
    ShowConflict,
}

/// Evaluates how an external disk update should affect a tab based on its current state.
pub fn decide_external_change(
    saved_source: &str,
    current_source: &str,
    disk_source: &str,
    pending_external_source: Option<&str>,
    dismissed_external_source: Option<&str>,
) -> ExternalChangeDecision {
    let is_dirty = current_source != saved_source;
    if !is_dirty {
        if disk_source == saved_source {
            if pending_external_source.is_some() {
                return ExternalChangeDecision::ClearConflict;
            }
            return ExternalChangeDecision::NoOp;
        }
        return ExternalChangeDecision::AutoReload;
    }

    if disk_source == current_source {
        return ExternalChangeDecision::SyncClean;
    }
    if disk_source == saved_source {
        if pending_external_source.is_some() {
            return ExternalChangeDecision::ClearConflict;
        }
        return ExternalChangeDecision::NoOp;
    }
    if dismissed_external_source == Some(disk_source) {
        return ExternalChangeDecision::NoOp;
    }
    if pending_external_source == Some(disk_source) {
        return ExternalChangeDecision::NoOp;
    }

    ExternalChangeDecision::ShowConflict
}

/// A Markdown heading entry shown in the document outline sidebar.
#[cfg_attr(not(target_family = "wasm"), derive(schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct OutlineHeading {
    /// Heading depth from 1 (`#`) to 6 (`######`).
    pub level: u8,
    /// Display text of the heading without leading or trailing `#` markers.
    #[cfg_attr(not(target_family = "wasm"), schemars(with = "String"))]
    pub text: SharedString,
    /// Byte offset of the heading line start inside the active `SourceBuffer`.
    pub line_offset: usize,
    /// Byte offset of the heading text start right after the `#` marker and space.
    pub content_offset: usize,
}

/// Live cursor and size statistics computed from the active document's source buffer.
#[cfg_attr(not(target_family = "wasm"), derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DocumentStats {
    /// One-based line number of the active cursor.
    pub line: usize,
    /// One-based Unicode scalar column of the active cursor.
    pub column: usize,
    /// Whitespace-delimited word count.
    pub words: usize,
    /// Unicode scalar character count.
    pub characters: usize,
}

impl Default for DocumentStats {
    fn default() -> Self {
        Self {
            line: 1,
            column: 1,
            words: 0,
            characters: 0,
        }
    }
}

/// Which document metric is shown in the footer status bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusMetric {
    /// Show whitespace-delimited word count.
    #[default]
    Words,
    /// Show Unicode scalar character count.
    Characters,
    /// Show both word and character counts.
    WordsAndCharacters,
}

impl StatusMetric {
    /// Advances to the next display mode in the cycle.
    pub fn next(self) -> Self {
        match self {
            Self::Words => Self::Characters,
            Self::Characters => Self::WordsAndCharacters,
            Self::WordsAndCharacters => Self::Words,
        }
    }

    /// Formats `stats` according to the active metric mode.
    pub fn format(self, stats: DocumentStats) -> String {
        match self {
            Self::Words => {
                let unit = if stats.words == 1 { "word" } else { "words" };
                format!("{} {unit}", stats.words)
            }
            Self::Characters => {
                let unit = if stats.characters == 1 {
                    "char"
                } else {
                    "chars"
                };
                format!("{} {unit}", stats.characters)
            }
            Self::WordsAndCharacters => format!("{}w · {}c", stats.words, stats.characters),
        }
    }
}
