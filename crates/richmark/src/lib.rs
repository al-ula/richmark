//! Richmark source-preserving Markdown editor shared across native desktop and WebAssembly targets.

pub mod app;
pub mod app_commands;
pub mod chrome;
pub mod document_tab;
#[cfg(not(target_family = "wasm"))]
pub mod file_watcher;
mod flowchart;
pub mod markdown_codec;
pub mod markdown_input;
pub mod markdown_source;
pub mod slash_commands;
pub mod table_picker;
pub mod table_size_picker;
mod theme_settings;

#[cfg(target_family = "wasm")]
pub mod web;

pub use app::RichmarkApp;
pub use app_commands::register_keybindings;
pub use theme_settings::register_bundled_themes;
