# Changelog

All notable changes to Richmark are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [0.1.0] - 2026-12-14

### Added

- **Richmark desktop & WebAssembly application**: Integrated Richmark into the workspace with a tabbed document interface, outline and Files sidebars, app menu, status bar, and interactive auto-hiding scrollbars.
- **Source-preserving Markdown editing**: CommonMark and GFM support for links, footnotes, hidden link definitions, task lists, tables, collapsible headings, and lossless source projection.
- **Contextual editing & pickers**:
  - Slash commands with canonical schema, loose search, subcommands, and promoted root entries.
  - Caret-anchored `/link` and `/image` insert pickers with preview and autocomplete, footnote picker, searchable code block language picker, and live-search emoji picker.
  - Contextual editing controls for tables (including symmetric spacing and compact column triggers), selections, media, leaf blocks, and unified click-to-persist hover menus with delete actions for code blocks, diagrams, and images.
  - Extensible hover popup system with link previews and a zoom/pan popup overlay for diagrams and images.
- **Syntax highlighting & Source mode**: Asynchronous `syntect` syntax highlighting, code-editor Source mode, automatic Source mode for non-Markdown text files, and a binary file notice.
- **Workspace, files & navigation**:
  - App-wide open directory support with Files sidebar context menus and directory entry operations.
  - Wikilink support rooted at the open directory, with `[[#` completion and error toasts.
  - File watching, automatic reload on external edits, external conflict warning ribbon, write-permission enforcement with read-only UX, asynchronous file I/O, and unsaved-document close confirmation dialogs.
- **Settings, themes, keymaps & persistence**:
  - Two-column searchable Settings dialog, layout modes, typography settings, footer zoom control, and a dedicated Keymap settings dialog.
  - Bundled theme catalog and auto-watched custom theme directory.
  - Persistence for app settings, keymaps, window/session state, themes, and web workspaces, plus session locking and launch behavior settings for multi-instance launches.
- **Command launcher & CLI / IPC**:
  - Command launcher with subcommands and inline arguments.
  - Native `richmark` CLI supporting file paths with `:LINE[:COL]`, directories, stdin, and startup flags, plus per-process local IPC with `richmark ctl` live-session control.
- **Linux release packaging**:
  - GitHub Release workflow publishing Linux `x86_64` AppImage (`Richmark-<version>-x86_64.AppImage`) with embedded `gh-releases-zsync` delta update metadata (`.AppImage.zsync`), desktop entry, AppStream metadata, custom application icon, and `.tar.gz` archive with SHA-256 checksums.

### Changed

- Simplified UI copy, popovers, command launcher placeholder, and tab bar controls (including middle-click tab close) using `gpui-kit` components.
- Improved Mermaid diagram rendering with real font metrics for label measurement and width fitting.
- Kept `gpui-rich` format-neutral and restructured both `gpui-rich` and `richmark` modules with updated crate and module rustdocs.

### Fixed

- Fixed image asset loading, natural sizing, and unavailable image placeholders.
- Fixed `[[#` wikilink completion crashes and enforced open-folder wikilink error toasts.
- Fixed rich-mode Markdown projection, soft-break handling, decoration run colors, clickable footnote references, and scroll/focus on internal link jumps.
- Fixed outline sidebar scrolling and inline Markdown labels.

[0.1.0]: https://github.com/al-ula/richmark/compare/v0.1.0-pre.3...v0.1.0
