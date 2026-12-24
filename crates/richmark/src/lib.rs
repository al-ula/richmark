//! Richmark source-preserving Markdown editor shared across native desktop and WebAssembly targets.

pub mod app;
pub mod book;
pub mod chrome;
#[cfg(not(target_family = "wasm"))]
pub mod cli;
pub mod directory_tree;
pub mod document_tab;
#[cfg(not(target_family = "wasm"))]
pub mod file_watcher;
mod flowchart;
pub mod frontmatter;
#[cfg(not(target_family = "wasm"))]
pub mod ipc;
pub mod markdown;
mod options;
pub mod pickers;
pub mod slash_commands;
pub mod storage;

#[cfg(target_family = "wasm")]
pub mod web;

pub use app::RichmarkApp;
pub use app::commands::register_keybindings;
pub use app::keymap::init_keymap;
pub use app::theme_settings::register_bundled_themes;
#[cfg(not(target_family = "wasm"))]
pub use chrome::register_app_menus;

pub use options::{
    BookActions, DialogsUi, DialogsUiFields, DialogsUiPatch, EditableSetting, FooterUi,
    FooterUiFields, FooterUiPatch, PreparedRichmarkOptions, RichmarkOptions, SidebarUi,
    SidebarUiFields, SidebarUiPatch, TabBarMode, TitleBarUi, TitleBarUiFields, TitleBarUiPatch,
    UiOptions, UiPatch, WorkspaceOptions, command_ids,
};
