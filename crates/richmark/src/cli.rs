//! Command-line argument parsing and startup target resolution for native Richmark.

pub mod ctl;
pub mod detach;
#[cfg(test)]
mod tests;

use clap::{Parser, Subcommand, ValueEnum};
use std::io::{self, IsTerminal as _, Read as _};
use std::path::{Path, PathBuf};

/// Subcommands supported by the `richmark` binary.
#[derive(Debug, Subcommand)]
pub enum CliCommand {
    /// Discover and control running Richmark sessions over local IPC.
    Ctl(ctl::CtlArgs),
}

/// Top-level parsed invocation: either launch a new GUI window or control a live session.
#[derive(Debug)]
pub enum CliInvocation {
    /// Launch a new Richmark GUI window with the resolved startup configuration.
    Launch {
        /// Resolved startup targets and view overrides.
        config: LaunchConfig,
        /// When `true`, stay attached to the invoking terminal instead of detaching.
        foreground: bool,
    },
    /// Run a headless `richmark ctl` command against a live session.
    Control(ctl::CtlArgs),
}

/// Richmark command-line arguments.
// Uses `args_conflicts_with_subcommands` so headless subcommands can be added alongside
// the default GUI launcher invocation without changing argument syntax.
#[derive(Debug, Parser)]
#[command(
    name = "richmark",
    version,
    about = "Source-preserving Markdown editor",
    long_about = None,
    args_conflicts_with_subcommands = true
)]
pub struct CliArgs {
    /// Optional headless control subcommand.
    #[command(subcommand)]
    pub command: Option<CliCommand>,

    /// Stay attached to the current terminal instead of detaching into the background.
    #[arg(long = "foreground")]
    pub foreground: bool,

    /// Internal flag used by detached launches to read a serialized `LaunchConfig` from stdin.
    #[arg(long = "launch-config-stdin", hide = true)]
    pub launch_config_stdin: bool,

    /// Open initial document tab(s) in read-only mode.
    #[arg(short = 'r', long = "read-only")]
    pub read_only: bool,

    /// Open initial document tab(s) in Source mode.
    #[arg(short = 's', long = "source", conflicts_with = "rich")]
    pub source: bool,

    /// Open initial document tab(s) in Rich mode.
    #[arg(long = "rich", conflicts_with = "source")]
    pub rich: bool,

    /// Set the initial sidebar state.
    #[arg(long = "sidebar", value_enum)]
    pub sidebar: Option<SidebarOption>,

    /// Override the active theme name.
    #[arg(long = "theme", value_name = "NAME")]
    pub theme: Option<String>,

    /// Override the light/dark/system appearance mode.
    #[arg(long = "appearance", value_enum)]
    pub appearance: Option<AppearanceOption>,

    /// Files (optionally with :LINE or :LINE:COL), a directory, or '-' for stdin.
    #[arg(value_name = "PATH[:LINE[:COL]]")]
    pub paths: Vec<String>,
}

/// Explicit initial view mode override requested from the CLI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewMode {
    /// Projected rich Markdown view.
    Rich,
    /// Raw source view.
    Source,
}

/// Initial sidebar state requested from the CLI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SidebarOption {
    /// Open the heading outline panel.
    Outline,
    /// Open the directory tree panel.
    Files,
    /// Keep the sidebar closed.
    Off,
}

/// Initial appearance selection requested from the CLI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppearanceOption {
    /// Follow the operating system appearance.
    Auto,
    /// Always use the light theme slot.
    Light,
    /// Always use the dark theme slot.
    Dark,
}

/// One-based line and optional one-based column target inside a source buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SourceLocation {
    /// One-based line number.
    pub line: usize,
    /// Optional one-based Unicode scalar column within `line`.
    pub column: Option<usize>,
}

impl SourceLocation {
    /// Converts this one-based `(line, column)` location into a UTF-8 byte offset in `text`.
    ///
    /// Out-of-range lines clamp to the end of `text`, and out-of-range columns clamp to the
    /// end of the resolved line (excluding line endings).
    pub fn resolve_byte_offset(self, text: &str) -> usize {
        let target_line = self.line.max(1);
        let mut line_start = 0usize;
        let mut current_line = 1usize;

        while current_line < target_line {
            let Some(remaining) = text.get(line_start..) else {
                return text.len();
            };
            let Some(newline_index) = remaining.find('\n') else {
                return text.len();
            };
            line_start += newline_index + 1;
            current_line += 1;
        }

        let Some(remaining) = text.get(line_start..) else {
            return text.len();
        };
        let line_slice = match remaining.find('\n') {
            Some(newline_index) => remaining
                .get(..newline_index)
                .unwrap_or(remaining)
                .strip_suffix('\r')
                .unwrap_or_else(|| remaining.get(..newline_index).unwrap_or(remaining)),
            None => remaining,
        };

        let Some(column) = self.column else {
            return line_start;
        };
        let char_offset = column.saturating_sub(1);
        let column_bytes = line_slice
            .char_indices()
            .nth(char_offset)
            .map_or(line_slice.len(), |(byte_index, _)| byte_index);

        line_start + column_bytes
    }
}

/// A document target resolved from CLI arguments.
#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LaunchFileTarget {
    /// Existing file on disk to load into a tab.
    Existing {
        /// Resolved filesystem path.
        path: PathBuf,
        /// Optional cursor target inside the file.
        location: Option<SourceLocation>,
    },
    /// Non-existent file path whose parent directory exists, opened as a new bound tab.
    NewFile {
        /// Target filesystem path for saving.
        path: PathBuf,
        /// Optional cursor target (applied if non-empty or clamped to 0).
        location: Option<SourceLocation>,
    },
    /// UTF-8 text read from standard input.
    Stdin {
        /// Exact UTF-8 text read from stdin.
        source: String,
    },
}

/// Validated startup configuration applied when creating the native window.
#[derive(Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct LaunchConfig {
    /// Optional app-level directory to open in the Files sidebar.
    pub directory: Option<PathBuf>,
    /// Ordered file and stdin targets to open as tabs.
    pub files: Vec<LaunchFileTarget>,
    /// Open initial document tabs in read-only mode.
    pub read_only: bool,
    /// Optional explicit view mode override for initial document tabs.
    pub view_mode: Option<ViewMode>,
    /// Optional explicit sidebar state override.
    pub sidebar: Option<SidebarOption>,
    /// Optional explicit appearance override.
    pub appearance: Option<AppearanceOption>,
    /// Optional explicit theme name override.
    pub theme: Option<String>,
}

/// Parses process arguments into either a GUI [`LaunchConfig`] or a headless `ctl` invocation.
pub fn parse_invocation_from_env() -> Result<CliInvocation, String> {
    let args = CliArgs::parse();
    if let Some(CliCommand::Ctl(ctl_args)) = args.command {
        return Ok(CliInvocation::Control(ctl_args));
    }
    if args.launch_config_stdin {
        let config = detach::read_launch_config_from_stdin()?;
        return Ok(CliInvocation::Launch {
            config,
            foreground: true,
        });
    }
    let foreground = args.foreground;
    let current_dir = std::env::current_dir()
        .map_err(|error| format!("could not determine working directory: {error}"))?;
    let stdin = io::stdin();
    let stdin_is_terminal = stdin.is_terminal();
    let config = resolve_launch_config(args, &current_dir, stdin_is_terminal, || {
        let mut buffer = String::new();
        io::stdin()
            .read_to_string(&mut buffer)
            .map(|_| buffer)
            .map_err(|error| format!("could not read standard input as UTF-8: {error}"))
    })?;
    Ok(CliInvocation::Launch { config, foreground })
}

/// Parses process arguments and resolves paths and stdin into a [`LaunchConfig`].
pub fn parse_from_env() -> Result<LaunchConfig, String> {
    match parse_invocation_from_env()? {
        CliInvocation::Launch { config, .. } => Ok(config),
        CliInvocation::Control(_) => {
            Err("expected GUI launch arguments, found subcommand".to_owned())
        }
    }
}

/// Resolves parsed [`CliArgs`] against `base_dir` and a pluggable stdin reader.
pub fn resolve_launch_config<F>(
    args: CliArgs,
    base_dir: &Path,
    stdin_is_terminal: bool,
    mut read_stdin: F,
) -> Result<LaunchConfig, String>
where
    F: FnMut() -> Result<String, String>,
{
    let view_mode = if args.source {
        Some(ViewMode::Source)
    } else if args.rich {
        Some(ViewMode::Rich)
    } else {
        None
    };

    let mut directory: Option<PathBuf> = None;
    let mut files: Vec<LaunchFileTarget> = Vec::new();
    let mut consumed_stdin = false;

    for raw in &args.paths {
        if raw == "-" {
            if consumed_stdin {
                return Err("standard input ('-') may only be specified once".to_owned());
            }
            consumed_stdin = true;
            let source = read_stdin()?;
            files.push(LaunchFileTarget::Stdin { source });
            continue;
        }

        let (parsed_path, location) = parse_path_and_location(raw, |candidate| {
            resolve_relative(base_dir, candidate).exists()
        });
        let resolved_path = resolve_relative(base_dir, &parsed_path);

        match std::fs::metadata(&resolved_path) {
            Ok(metadata) if metadata.is_dir() => {
                if location.is_some() {
                    return Err(format!(
                        "cannot specify a line number for directory '{}'",
                        resolved_path.display()
                    ));
                }
                if directory.is_some() {
                    return Err("multiple directories cannot be opened at once".to_owned());
                }
                directory = Some(resolved_path);
            }
            Ok(_) => {
                files.push(LaunchFileTarget::Existing {
                    path: resolved_path,
                    location,
                });
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if let Some(parent) = resolved_path.parent()
                    && !parent.as_os_str().is_empty()
                    && !parent.is_dir()
                {
                    return Err(format!(
                        "parent directory does not exist for '{}'",
                        resolved_path.display()
                    ));
                }
                files.push(LaunchFileTarget::NewFile {
                    path: resolved_path,
                    location,
                });
            }
            Err(error) => {
                return Err(format!(
                    "could not access '{}': {error}",
                    resolved_path.display()
                ));
            }
        }
    }

    // Read piped stdin automatically when no paths were provided. Ignore empty non-TTY stdin
    // so desktop launchers that attach /dev/null still open a regular Untitled tab.
    if args.paths.is_empty() && !stdin_is_terminal {
        let source = read_stdin()?;
        if !source.is_empty() {
            files.push(LaunchFileTarget::Stdin { source });
        }
    }

    Ok(LaunchConfig {
        directory,
        files,
        read_only: args.read_only,
        view_mode,
        sidebar: args.sidebar,
        appearance: args.appearance,
        theme: args.theme,
    })
}

/// Splits an optional trailing `:LINE` or `:LINE:COL` suffix from `raw`.
///
/// If `path_exists` reports that `raw` exists verbatim on disk, no suffix is stripped.
pub fn parse_path_and_location(
    raw: &str,
    path_exists: impl Fn(&Path) -> bool,
) -> (PathBuf, Option<SourceLocation>) {
    let raw_path = Path::new(raw);
    if path_exists(raw_path) {
        return (raw_path.to_path_buf(), None);
    }

    let Some((prefix, last_segment)) = raw.rsplit_once(':') else {
        return (raw_path.to_path_buf(), None);
    };
    let Some(last_number) = parse_positive_usize(last_segment) else {
        return (raw_path.to_path_buf(), None);
    };
    if prefix.is_empty() {
        return (raw_path.to_path_buf(), None);
    }

    if path_exists(Path::new(prefix)) {
        return (
            PathBuf::from(prefix),
            Some(SourceLocation {
                line: last_number,
                column: None,
            }),
        );
    }

    if let Some((outer_prefix, middle_segment)) = prefix.rsplit_once(':')
        && !outer_prefix.is_empty()
        && let Some(line_number) = parse_positive_usize(middle_segment)
    {
        return (
            PathBuf::from(outer_prefix),
            Some(SourceLocation {
                line: line_number,
                column: Some(last_number),
            }),
        );
    }

    (
        PathBuf::from(prefix),
        Some(SourceLocation {
            line: last_number,
            column: None,
        }),
    )
}

pub(crate) fn parse_positive_usize(segment: &str) -> Option<usize> {
    if segment.is_empty() || !segment.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let value = segment.parse::<usize>().ok()?;
    (value >= 1).then_some(value)
}

fn resolve_relative(base_dir: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base_dir.join(path)
    }
}
