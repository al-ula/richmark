//! Command-line argument parsing and startup target resolution for native Richmark.

pub mod ctl;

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
    Launch(LaunchConfig),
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
    let current_dir = std::env::current_dir()
        .map_err(|error| format!("could not determine working directory: {error}"))?;
    let stdin = io::stdin();
    let stdin_is_terminal = stdin.is_terminal();
    resolve_launch_config(args, &current_dir, stdin_is_terminal, || {
        let mut buffer = String::new();
        io::stdin()
            .read_to_string(&mut buffer)
            .map(|_| buffer)
            .map_err(|error| format!("could not read standard input as UTF-8: {error}"))
    })
    .map(CliInvocation::Launch)
}

/// Parses process arguments and resolves paths and stdin into a [`LaunchConfig`].
pub fn parse_from_env() -> Result<LaunchConfig, String> {
    match parse_invocation_from_env()? {
        CliInvocation::Launch(config) => Ok(config),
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

#[cfg(test)]
mod tests {
    use super::{
        AppearanceOption, CliArgs, LaunchFileTarget, SidebarOption, SourceLocation, ViewMode,
        parse_path_and_location, resolve_launch_config,
    };
    use clap::Parser as _;
    use std::fs;
    use std::path::{Path, PathBuf};

    #[test]
    fn parses_path_with_line_and_column_and_preserves_existing_colon_filenames() {
        assert_eq!(
            parse_path_and_location("notes.md:12", |_| false),
            (
                PathBuf::from("notes.md"),
                Some(SourceLocation {
                    line: 12,
                    column: None,
                })
            )
        );
        assert_eq!(
            parse_path_and_location("notes.md:12:5", |_| false),
            (
                PathBuf::from("notes.md"),
                Some(SourceLocation {
                    line: 12,
                    column: Some(5),
                })
            )
        );
        assert_eq!(
            parse_path_and_location("C:\\docs\\notes.md:7:3", |_| false),
            (
                PathBuf::from("C:\\docs\\notes.md"),
                Some(SourceLocation {
                    line: 7,
                    column: Some(3),
                })
            )
        );
        assert_eq!(
            parse_path_and_location("notes:2026.md", |path| path == Path::new("notes:2026.md")),
            (PathBuf::from("notes:2026.md"), None)
        );
        assert_eq!(
            parse_path_and_location("notes.md:0", |_| false),
            (PathBuf::from("notes.md:0"), None)
        );
    }

    #[test]
    fn resolves_utf8_and_crlf_line_and_column_offsets() {
        let text = "first\r\ncafé line\nthird";
        assert_eq!(
            SourceLocation {
                line: 1,
                column: Some(1),
            }
            .resolve_byte_offset(text),
            0
        );
        assert_eq!(
            SourceLocation {
                line: 2,
                column: None,
            }
            .resolve_byte_offset(text),
            7
        );
        // "café" is 5 bytes ('c','a','f', 2-byte 'é'), so column 5 is the space after 'é'.
        assert_eq!(
            SourceLocation {
                line: 2,
                column: Some(5),
            }
            .resolve_byte_offset(text),
            12
        );
        // Out-of-bounds line clamps to end of buffer; out-of-bounds column clamps to line end.
        assert_eq!(
            SourceLocation {
                line: 1,
                column: Some(99),
            }
            .resolve_byte_offset(text),
            5
        );
        assert_eq!(
            SourceLocation {
                line: 99,
                column: Some(1),
            }
            .resolve_byte_offset(text),
            text.len()
        );
    }

    #[test]
    fn resolves_flags_directory_existing_and_new_files() -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let docs_dir = temp.path().join("docs");
        fs::create_dir(&docs_dir)?;
        let existing = docs_dir.join("readme.md");
        fs::write(&existing, "# Hi\n")?;

        let args = CliArgs::try_parse_from([
            "richmark",
            "--read-only",
            "--source",
            "--sidebar",
            "outline",
            "--appearance",
            "dark",
            "--theme",
            "Catppuccin Mocha",
            "docs",
            "docs/readme.md:1:3",
            "docs/new.md",
        ])?;

        let config = resolve_launch_config(args, temp.path(), true, || Ok(String::new()))?;
        assert_eq!(config.directory, Some(docs_dir));
        assert!(config.read_only);
        assert_eq!(config.view_mode, Some(ViewMode::Source));
        assert_eq!(config.sidebar, Some(SidebarOption::Outline));
        assert_eq!(config.appearance, Some(AppearanceOption::Dark));
        assert_eq!(config.theme.as_deref(), Some("Catppuccin Mocha"));
        assert_eq!(
            config.files,
            vec![
                LaunchFileTarget::Existing {
                    path: existing,
                    location: Some(SourceLocation {
                        line: 1,
                        column: Some(3),
                    }),
                },
                LaunchFileTarget::NewFile {
                    path: temp.path().join("docs/new.md"),
                    location: None,
                },
            ]
        );
        Ok(())
    }

    #[test]
    fn rejects_invalid_directory_and_missing_parent_combinations()
    -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        fs::create_dir(temp.path().join("a"))?;
        fs::create_dir(temp.path().join("b"))?;

        let multi_dir = CliArgs::try_parse_from(["richmark", "a", "b"])?;
        assert!(resolve_launch_config(multi_dir, temp.path(), true, || Ok(String::new())).is_err());

        let missing_parent = CliArgs::try_parse_from(["richmark", "missing/file.md"])?;
        assert!(
            resolve_launch_config(missing_parent, temp.path(), true, || Ok(String::new())).is_err()
        );

        assert!(CliArgs::try_parse_from(["richmark", "--source", "--rich"]).is_err());
        Ok(())
    }

    #[test]
    fn handles_explicit_and_piped_stdin() -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;

        let explicit = CliArgs::try_parse_from(["richmark", "-"])?;
        let config = resolve_launch_config(explicit, temp.path(), true, || Ok("# Stdin".into()))?;
        assert_eq!(
            config.files,
            vec![LaunchFileTarget::Stdin {
                source: "# Stdin".to_owned(),
            }]
        );

        let piped = CliArgs::try_parse_from(["richmark"])?;
        let config = resolve_launch_config(piped, temp.path(), false, || Ok("piped".into()))?;
        assert_eq!(
            config.files,
            vec![LaunchFileTarget::Stdin {
                source: "piped".to_owned(),
            }]
        );

        let empty_non_tty = CliArgs::try_parse_from(["richmark"])?;
        let config =
            resolve_launch_config(empty_non_tty, temp.path(), false, || Ok(String::new()))?;
        assert!(config.files.is_empty());
        Ok(())
    }
}
