//! Richmark source-preserving Markdown editor shared across native desktop and WebAssembly targets.

pub mod app;
pub mod chrome;
#[cfg(not(target_family = "wasm"))]
pub mod directory_tree;
pub mod document_tab;
#[cfg(not(target_family = "wasm"))]
pub mod file_watcher;
mod flowchart;
pub mod footnote_picker;
pub mod markdown_codec;
pub mod markdown_input;
pub mod markdown_source;
pub mod media_picker;
pub mod slash_commands;
pub mod table_picker;
pub mod table_size_picker;

#[cfg(target_family = "wasm")]
pub mod web;

pub use app::RichmarkApp;
pub use app::commands::register_keybindings;
pub use app::theme_settings::register_bundled_themes;
