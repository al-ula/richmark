# Richmark

Richmark is a source-preserving Markdown editor built on GPUI for desktop and WebAssembly. It pairs a rich document canvas with lossless Markdown source projection, built on top of [`gpui-rich`](crates/gpui-rich/README.md) and `gpui-kit`.

## Features

- **Source-preserving rich editing**: CommonMark and GitHub Flavored Markdown support for headings, lists, task lists, tables, blockquotes, links, hidden link definitions, footnotes, and collapsible headings. Switch between Rich mode and a syntax-highlighted Source mode while preserving exact Markdown source.
- **Code, math, diagrams, and frontmatter**: Pure-Rust syntax highlighting (`syntect`), inline and block LaTeX equations, Mermaid diagrams, image rendering with a zoom/pan overlay, and a collapsible YAML/TOML frontmatter editor with Fields and Source views.
- **Contextual editing**: Slash commands (`/`), caret-anchored pickers for links, images, footnotes, code languages, and emoji, hover previews, and contextual controls for tables, selections, and blocks.
- **Workspaces and wikilinks**: Tabbed editing, Outline and Files sidebars, directory operations, book wikilinks (`[[...]]` and `![[...]]`) with autocomplete and automatic rename updates, live file watching with external-change notices, and read-only enforcement.
- **Themes, keymaps, and layout**: Bundled theme catalog with a watched custom themes directory, searchable Settings and Keymap dialogs, a Command Palette, Full Width and Paper layouts, typography controls, and zoom.
- **Desktop CLI and IPC**: Open files at `:LINE[:COL]`, directories, or piped stdin from the terminal, and inspect or drive live windows with `richmark ctl`.
- **WebAssembly and embedding**: Run standalone in the browser with browser-backed storage, or embed Richmark in a web app through the typed `@al-ula/richmark-wasm` (`createRichmark`) session API with custom storage providers, configurable UI chrome, and command policies.

## Workspace Layout

| Path | Description |
| :--- | :--- |
| [`crates/richmark`](crates/richmark) | Native desktop and WebAssembly Richmark application. |
| [`crates/gpui-rich`](crates/gpui-rich/README.md) | Format-neutral rich text document model, layout engine, and GPUI editor crate. |
| [`crates/richmark/web`](crates/richmark/web) | WebAssembly build script, standalone browser entry, and `@al-ula/richmark-wasm` TypeScript session API. |
| [`crates/richmark/examples`](crates/richmark/examples) | Desktop and web viewer examples, including a Markdown source example. |

## Installation

### Linux Prebuilt Releases

Download the latest `x86_64` AppImage (with `.zsync` delta update metadata) or `.tar.gz` archive from [GitHub Releases](https://github.com/al-ula/richmark/releases).

### WebAssembly Package

The browser package `@al-ula/richmark-wasm` is published to [GitHub Packages](https://npm.pkg.github.com) alongside desktop releases.

## Building from Source

### Prerequisites

- **Rust**: Pinned in [`rust-toolchain.toml`](rust-toolchain.toml) (`rustfmt` and `clippy` components included).
- **`just`** (optional): Provides shortcuts in [`justfile`](justfile) for desktop, WebAssembly, packaging, and verification tasks.
- **Linux system libraries**: Wayland, X11/XCB, `libxkbcommon`, FreeType, and Vulkan development packages (see [`.github/workflows/ci.yml`](.github/workflows/ci.yml) for the Ubuntu package list). [`.cargo/config.toml`](.cargo/config.toml) sets `RUST_FONTCONFIG_DLOPEN = "1"` so `libfontconfig.so.1` loads dynamically at runtime.

### Desktop

```bash
# Run in debug mode
just run

# Build a release binary
just build-release

# Package a Linux x86_64 AppImage
just package-appimage
```

Without `just`, run `cargo run -p richmark -j 4` or `cargo build -p richmark --release -j 4`.

### WebAssembly

Building the WebAssembly bundle requires the Rust `nightly` toolchain with the `wasm32-unknown-unknown` target, `wasm-bindgen-cli`, and TypeScript (`tsc`):

```bash
rustup toolchain install nightly --target wasm32-unknown-unknown
cargo install --locked wasm-bindgen-cli

# Build and serve locally on http://localhost:8080
just web-serve

# Build an optimized release bundle
just web-build-release

# Optionally download web fonts into crates/richmark/web/fonts/ for offline serving
just web-fetch-fonts
```

## CLI Usage

Desktop launches detach from the terminal by default. Pass `--foreground` to stay attached.

```bash
# Open a file at line 42, column 5
richmark notes.md:42:5

# Open a folder in the Files sidebar alongside a specific file
richmark docs/ docs/index.md

# Open piped Markdown from stdin
cat README.md | richmark

# Launch with view and appearance flags
richmark --source --read-only --sidebar outline --appearance dark README.md
```

### Live Session Control (`richmark ctl`)

Control running Richmark windows over local IPC:

```bash
richmark ctl list
richmark ctl list --title 'nts'
richmark ctl --title 'nts' status
richmark ctl status --json
richmark ctl open docs/guide.md:10
richmark ctl mode source
richmark ctl sidebar files
richmark ctl jump 24:1
richmark ctl save
richmark ctl focus
```

Use `--pid PID`, `--socket PATH`, or `--title QUERY` to target a session. Title searches ignore case and match characters in order, so `nts` matches `Notes.md - Richmark`. `list --title` shows all matches, and other commands require a unique match. Use `richmark ctl command` and `richmark ctl query` to dispatch raw JSON commands and queries.

#### MCP clients

Configure a local stdio server with your installed `richmark` executable and the arguments `ctl mcp`. This example uses an `mcpServers` configuration map.

```json
{
  "mcpServers": {
    "richmark": {
      "command": "/absolute/path/to/richmark",
      "args": ["ctl", "mcp"]
    }
  }
}
```

The bridge can start before you open the desktop app. It resolves the target on the first tool call that needs a window and keeps that endpoint for the life of the bridge. To select a window when several are open, configure arguments such as `["ctl", "--title", "notes.md", "mcp"]`.

The tools list sessions, inspect status and outline, open files or a directory, move the cursor, switch views, and save the active tab. Relative paths use the MCP subprocess working directory. Opening a file preserves window focus by default.

## Embedding on the Web

Richmark exposes a typed browser session API via `createRichmark` (see [`crates/richmark/web/session.d.ts`](crates/richmark/web/session.d.ts) and [`crates/richmark/web/embed.html`](crates/richmark/web/embed.html)):

```ts
import { createRichmark } from "@al-ula/richmark-wasm";

const session = await createRichmark({
  fonts, // Record<string, Uint8Array> including "IBMPlexSans-Regular.ttf"
  ui: {
    titleBar: false,
    sidebar: { enabled: true, files: false, outline: true },
    tabBar: "auto",
  },
  disabledCommands: ["app.open_folder"],
});

session.openMarkdown("# Draft\n\nEdit this document.", "Draft.md");
const markdown = session.getMarkdown();
session.dispatch({ Editor: "Undo" });
session.dispose();
```

Hosts can supply a custom `workspace` provider to back the Files sidebar, save documents with revision checks, and restrict which settings or commands are available to users.

## Development

```bash
# Format, clippy, native check, and WebAssembly check
just check

# Run Richmark tests
just test

# Run headless gpui-rich model and layout tests without GPUI
cargo test -p gpui-rich --no-default-features -j 4
```

## Changelog

Release notes are maintained in [`CHANGELOG.md`](CHANGELOG.md).
