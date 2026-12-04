//! Source-backed Markdown projection, editing, and table serialization helpers.

pub(super) mod edits;
pub(super) mod paragraphs;
pub(super) mod tables;

pub(crate) use self::edits::{complete_markdown_source_fence, plan_markdown_source_edit};
pub(crate) use self::tables::serialize_markdown_source_block;
