# Changelog

All notable changes to Richmark are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [0.3.0] - 2026-12-24

### Added

- Run a stdio MCP server via `richmark ctl mcp` to discover, inspect, navigate, and save live desktop sessions over local IPC, with bounded IPC timeouts and case-insensitive fuzzy window-title matching in `richmark ctl`.
- Choose between client-side and server-side window decorations on Linux in Settings, the Command Palette, and remote queries, with native OS window title syncing and OS app menu registration.
- Expose remaining settings, navigation commands, and app queries across the Command Palette and `RemoteQuery`.
- Zoom the active media overlay using trackpad pinch gestures and `ZoomIn`, `ZoomOut`, and `ZoomReset` shortcuts.

### Changed

- Default Linux window decorations to client-side decorations and enable **Always show tab bar** by default. Under server-side decorations on Linux, the top bar embeds the segmented tab strip and omits duplicate window title text.
- Set the default Mermaid node wrapping width to 200px while preserving explicit diagram-level init directives and frontmatter overrides.
- Use a dropdown picker for the **On launch** setting to prevent label overlap.

### Fixed

- Enforce user command policy on compound Command Palette actions and keymap dialog buttons, and apply frontmatter settings when restoring untitled native recovery tabs.

## [0.2.1] - 2026-12-23

### Added

- Choose **Empty window** as the startup setting on desktop and web. Closing the last tab leaves the workspace empty, and session restore preserves that state.

### Fixed

- The command launcher shows **Frontmatter: Show** or **Frontmatter: Hide** based on the current display mode. Showing frontmatter opens the expanded properties card.
- Pressing Enter in the link and image pickers reliably applies edits, including changes to wikilink aliases.

## [0.2.0] - 2026-12-23

### Added

- Embed Richmark in a web app with the typed `createRichmark` API. Hosts can supply a custom book storage provider, save drafts with revision checks, and control which file actions and settings users can access.
- Configure the title bar, sidebars, tab bar, footer, dialogs, and editor context menu at startup or during an embedded session. Hosts can also disable individual commands in the UI while retaining programmatic access.
- Use the Files sidebar with native folders or browser storage. The web app can import files and images, save documents to browser storage, and sync changes across tabs. File operations include moves between folders and confirmation before permanent deletion.
- Edit YAML or TOML frontmatter in a collapsible properties card with Fields and Source views, parse-error feedback, and display preferences.
- Embed book images with `![[…]]` wikilinks, including completion previews, width and alt text modifiers, and link updates when images are renamed.
- Keep the tab bar visible with a single tab using a new appearance setting.
- Publish the WebAssembly package `@al-ula/richmark-wasm` to GitHub Packages alongside desktop releases.

### Changed

- Desktop CLI launches run in the background by default. Pass `--foreground` to keep the process attached. Opening a file or folder starts a fresh session by default, with a setting to restore the previous session instead.
- Improved responsiveness when editing large documents and browsing large books through incremental layout and Markdown projection, faster wikilink lookups, virtualized sidebars, and more background I/O.

### Fixed

- Desktop window close prompts for unsaved documents. A clean shutdown clears recovery snapshots and removes discarded untitled tabs from the saved session.
- Selecting a category, section, or search result in Settings scrolls the content pane to the corresponding section.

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

[0.3.0]: https://github.com/al-ula/richmark/compare/v0.2.1...v0.3.0
[0.2.1]: https://github.com/al-ula/richmark/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/al-ula/richmark/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/al-ula/richmark/compare/v0.1.0-pre.3...v0.1.0
