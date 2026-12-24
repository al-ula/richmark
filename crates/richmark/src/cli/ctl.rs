//! `richmark ctl` subcommands for discovering and controlling live Richmark sessions.

mod mcp;

use super::{
    AppearanceOption, CliArgs, SidebarOption, parse_positive_usize, resolve_launch_config,
};
use crate::app::commands::{AppCommand, SidebarPanel};
use crate::app::rpc::{
    RemoteQuery, RpcRequest, RpcResponse, SessionInfo, SessionStatus, TabSummary,
};
use crate::ipc::client::retain_title_matches;
use crate::ipc::{
    DiscoveredSession, EndpointTarget, list_live_sessions, resolve_target_endpoint, send_request,
};
use clap::{Args, Subcommand, ValueEnum};
use std::io::{self, IsTerminal as _, Read as _};

/// Arguments for the `richmark ctl` live-session control subcommand.
#[derive(Debug, Args)]
pub struct CtlArgs {
    /// Target a specific running Richmark process ID.
    #[arg(
        long = "pid",
        global = true,
        conflicts_with = "socket",
        value_name = "PID"
    )]
    pub pid: Option<u32>,

    /// Target an explicit IPC socket path or Windows named pipe.
    #[arg(
        long = "socket",
        global = true,
        conflicts_with = "pid",
        value_name = "PATH"
    )]
    pub socket: Option<String>,

    /// Target a window by its exact, case-sensitive title, or filter the session list.
    #[arg(long, global = true, conflicts_with_all = ["pid", "socket"], value_name = "TITLE")]
    pub title: Option<String>,

    /// Print machine-readable JSON output.
    #[arg(long = "json", global = true)]
    pub json: bool,

    /// Control action to execute.
    #[command(subcommand)]
    pub action: CtlAction,
}

impl CtlArgs {
    /// Builds the [`EndpointTarget`] selected by the explicit flags or automatic discovery.
    pub fn endpoint_target(&self) -> Result<EndpointTarget, String> {
        // Clap checks conflicts at each command level before propagating global flags.
        match (&self.socket, self.pid, &self.title) {
            (Some(socket), None, None) => Ok(EndpointTarget::Explicit(socket.clone())),
            (None, Some(pid), None) => Ok(EndpointTarget::Pid(pid)),
            (None, None, Some(title)) => Ok(EndpointTarget::Title(title.clone())),
            (None, None, None) => Ok(EndpointTarget::Auto),
            _ => Err("--pid, --socket, and --title cannot be used together".to_owned()),
        }
    }
}

/// View mode argument for `richmark ctl mode`.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, ValueEnum, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ModeArg {
    /// Projected rich Markdown view.
    Rich,
    /// Raw Markdown source view.
    Source,
}

impl ModeArg {
    fn request(self) -> RpcRequest {
        RpcRequest::Command {
            command: AppCommand::SetSourceRevealed(matches!(self, Self::Source)),
        }
    }
}

/// Subcommands available under `richmark ctl`.
#[derive(Debug, Subcommand)]
pub enum CtlAction {
    /// List running Richmark sessions.
    List,
    /// Serve live-session tools for an MCP client over stdin and stdout.
    Mcp,
    /// Inspect the active window, tabs, and cursor of a running session.
    Status,
    /// Bring the target Richmark window to the front.
    Focus,
    /// Open files, a directory, or stdin (`-`) in a running session.
    Open {
        /// Open target tab(s) in read-only mode.
        #[arg(short = 'r', long = "read-only")]
        read_only: bool,
        /// Open target tab(s) in Source mode.
        #[arg(short = 's', long = "source", conflicts_with = "rich")]
        source: bool,
        /// Open target tab(s) in Rich mode.
        #[arg(long = "rich", conflicts_with = "source")]
        rich: bool,
        /// Set the sidebar state.
        #[arg(long = "sidebar", value_enum)]
        sidebar: Option<SidebarOption>,
        /// Override the active theme name.
        #[arg(long = "theme", value_name = "NAME")]
        theme: Option<String>,
        /// Override the light/dark/system appearance mode.
        #[arg(long = "appearance", value_enum)]
        appearance: Option<AppearanceOption>,
        /// Keep window focus unchanged instead of activating the window.
        #[arg(long = "no-focus")]
        no_focus: bool,
        /// Files (optionally with :LINE or :LINE:COL), a directory, or '-' for stdin.
        #[arg(value_name = "PATH[:LINE[:COL]]")]
        paths: Vec<String>,
    },
    /// Save the active document tab.
    Save,
    /// Close the active document tab.
    Close {
        /// Discard unsaved edits without prompting.
        #[arg(long = "force")]
        force: bool,
    },
    /// Switch the active tab between Rich and Source mode.
    Mode {
        #[arg(value_enum)]
        mode: ModeArg,
    },
    /// Set the sidebar state (`outline`, `files`, or `off`).
    Sidebar {
        #[arg(value_enum)]
        state: SidebarOption,
    },
    /// Move the active cursor to `LINE` or `LINE:COL` (one-based).
    Jump {
        #[arg(value_name = "LINE[:COL]")]
        target: String,
    },
    /// Dispatch a raw JSON-encoded `AppCommand`.
    Command {
        /// Read the JSON command from standard input.
        #[arg(long = "stdin", conflicts_with = "payload")]
        stdin: bool,
        /// JSON-encoded `AppCommand` payload.
        #[arg(value_name = "JSON")]
        payload: Option<String>,
    },
    /// Evaluate a raw JSON-encoded `RemoteQuery`.
    Query {
        /// Read the JSON query from standard input.
        #[arg(long = "stdin", conflicts_with = "payload")]
        stdin: bool,
        /// JSON-encoded `RemoteQuery` payload.
        #[arg(value_name = "JSON")]
        payload: Option<String>,
    },
}

/// Executes a `richmark ctl` invocation against a live session and prints its output.
pub fn run_ctl(args: CtlArgs) -> Result<(), String> {
    let json_output = args.json;
    let target = args.endpoint_target()?;

    match args.action {
        CtlAction::List => {
            let mut sessions = list_live_sessions()?;
            if let Some(title) = args.title.as_deref() {
                retain_title_matches(&mut sessions, title);
            }
            print_sessions(&sessions, json_output, args.title.as_deref())
        }
        CtlAction::Mcp => mcp::run(target),
        CtlAction::Status => {
            let endpoint = resolve_target_endpoint(&target)?;
            let data = unwrap_rpc(send_request(&endpoint, &RpcRequest::Status)?)?;
            if json_output {
                print_json(&data)
            } else {
                let status = serde_json::from_value::<SessionStatus>(data)
                    .map_err(|error| format!("unexpected status payload: {error}"))?;
                print_status(&status);
                Ok(())
            }
        }
        CtlAction::Focus => {
            let endpoint = resolve_target_endpoint(&target)?;
            let data = unwrap_rpc(send_request(&endpoint, &RpcRequest::Focus)?)?;
            if json_output {
                print_json(&data)
            } else {
                Ok(())
            }
        }
        CtlAction::Open {
            read_only,
            source,
            rich,
            sidebar,
            theme,
            appearance,
            no_focus,
            paths,
        } => {
            let current_dir = std::env::current_dir()
                .map_err(|error| format!("could not determine working directory: {error}"))?;
            let stdin_is_terminal = io::stdin().is_terminal();
            let launch_args = CliArgs {
                command: None,
                foreground: false,
                launch_config_stdin: false,
                read_only,
                source,
                rich,
                sidebar,
                theme,
                appearance,
                paths,
            };
            let config =
                resolve_launch_config(launch_args, &current_dir, stdin_is_terminal, || {
                    let mut buffer = String::new();
                    io::stdin()
                        .read_to_string(&mut buffer)
                        .map(|_| buffer)
                        .map_err(|error| format!("could not read standard input as UTF-8: {error}"))
                })?;
            let endpoint = resolve_target_endpoint(&target)?;
            let data = unwrap_rpc(send_request(
                &endpoint,
                &RpcRequest::Open {
                    config,
                    focus: !no_focus,
                },
            )?)?;
            if json_output {
                print_json(&data)
            } else {
                Ok(())
            }
        }
        CtlAction::Save => {
            let endpoint = resolve_target_endpoint(&target)?;
            let data = unwrap_rpc(send_request(
                &endpoint,
                &RpcRequest::Command {
                    command: AppCommand::SaveDocument,
                },
            )?)?;
            print_command_result(&data, json_output)
        }
        CtlAction::Close { force } => {
            let endpoint = resolve_target_endpoint(&target)?;
            let tabs_value = unwrap_rpc(send_request(
                &endpoint,
                &RpcRequest::Query {
                    query: RemoteQuery::Tabs,
                },
            )?)?;
            let tabs = serde_json::from_value::<Vec<TabSummary>>(tabs_value)
                .map_err(|error| format!("unexpected tabs payload: {error}"))?;
            let Some(active_tab) = tabs.into_iter().find(|tab| tab.active) else {
                return Err("session has no active tab to close".to_owned());
            };
            let command = if force {
                AppCommand::ForceCloseTab(active_tab.id)
            } else {
                AppCommand::CloseTab(active_tab.id)
            };
            let data = unwrap_rpc(send_request(&endpoint, &RpcRequest::Command { command })?)?;
            print_command_result(&data, json_output)
        }
        CtlAction::Mode { mode } => {
            let endpoint = resolve_target_endpoint(&target)?;
            let data = unwrap_rpc(send_request(&endpoint, &mode.request())?)?;
            print_command_result(&data, json_output)
        }
        CtlAction::Sidebar { state } => {
            let endpoint = resolve_target_endpoint(&target)?;
            let data = match state {
                SidebarOption::Off => unwrap_rpc(send_request(
                    &endpoint,
                    &RpcRequest::Command {
                        command: AppCommand::SetSidebarOpen(false),
                    },
                )?)?,
                SidebarOption::Outline | SidebarOption::Files => {
                    let panel = match state {
                        SidebarOption::Outline => SidebarPanel::Outline,
                        SidebarOption::Files => SidebarPanel::Files,
                        SidebarOption::Off => SidebarPanel::Outline,
                    };
                    unwrap_rpc(send_request(
                        &endpoint,
                        &RpcRequest::Command {
                            command: AppCommand::SetSidebarPanel(panel),
                        },
                    )?)?;
                    unwrap_rpc(send_request(
                        &endpoint,
                        &RpcRequest::Command {
                            command: AppCommand::SetSidebarOpen(true),
                        },
                    )?)?
                }
            };
            print_command_result(&data, json_output)
        }
        CtlAction::Jump { target: line_spec } => {
            let (line, column) = parse_line_column(&line_spec)?;
            let endpoint = resolve_target_endpoint(&target)?;
            let data = unwrap_rpc(send_request(&endpoint, &RpcRequest::Jump { line, column })?)?;
            print_command_result(&data, json_output)
        }
        CtlAction::Command { stdin, payload } => {
            let raw = read_json_argument(stdin, payload)?;
            let command = serde_json::from_str::<AppCommand>(&raw)
                .map_err(|error| format!("invalid AppCommand JSON: {error}"))?;
            let endpoint = resolve_target_endpoint(&target)?;
            let data = unwrap_rpc(send_request(&endpoint, &RpcRequest::Command { command })?)?;
            print_command_result(&data, json_output)
        }
        CtlAction::Query { stdin, payload } => {
            let raw = read_json_argument(stdin, payload)?;
            let query = serde_json::from_str::<RemoteQuery>(&raw)
                .map_err(|error| format!("invalid RemoteQuery JSON: {error}"))?;
            let endpoint = resolve_target_endpoint(&target)?;
            let data = unwrap_rpc(send_request(&endpoint, &RpcRequest::Query { query })?)?;
            print_json(&data)
        }
    }
}

/// Parses a one-based `LINE` or `LINE:COL` specification.
pub fn parse_line_column(spec: &str) -> Result<(usize, Option<usize>), String> {
    if let Some((line_str, column_str)) = spec.split_once(':') {
        let line = parse_positive_usize(line_str)
            .ok_or_else(|| format!("invalid line number '{line_str}' in '{spec}'"))?;
        let column = parse_positive_usize(column_str)
            .ok_or_else(|| format!("invalid column number '{column_str}' in '{spec}'"))?;
        Ok((line, Some(column)))
    } else {
        let line =
            parse_positive_usize(spec).ok_or_else(|| format!("invalid line number '{spec}'"))?;
        Ok((line, None))
    }
}

fn read_json_argument(use_stdin: bool, payload: Option<String>) -> Result<String, String> {
    if use_stdin {
        let mut buffer = String::new();
        io::stdin()
            .read_to_string(&mut buffer)
            .map_err(|error| format!("could not read JSON from standard input: {error}"))?;
        Ok(buffer)
    } else if let Some(text) = payload {
        Ok(text)
    } else {
        Err("expected a JSON payload argument or --stdin".to_owned())
    }
}

fn unwrap_rpc(response: RpcResponse) -> Result<serde_json::Value, String> {
    match response {
        RpcResponse::Ok { data } => Ok(data),
        RpcResponse::Error { code, message } => Err(format!("{code}: {message}")),
    }
}

fn print_json(value: &serde_json::Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|error| format!("failed to format JSON output: {error}"))?;
    println!("{text}");
    Ok(())
}

fn print_command_result(data: &serde_json::Value, json_output: bool) -> Result<(), String> {
    if json_output {
        return print_json(data);
    }
    if let Some(outcome) = data.get("outcome").and_then(serde_json::Value::as_str) {
        println!("{outcome}");
        Ok(())
    } else {
        print_json(data)
    }
}

#[derive(serde::Serialize, schemars::JsonSchema)]
struct SessionListing<'a> {
    #[serde(flatten)]
    info: &'a SessionInfo,
    endpoint: &'a str,
}

impl<'a> From<&'a DiscoveredSession> for SessionListing<'a> {
    fn from(session: &'a DiscoveredSession) -> Self {
        Self {
            info: &session.info,
            endpoint: &session.endpoint.display,
        }
    }
}

fn print_sessions(
    sessions: &[DiscoveredSession],
    json_output: bool,
    title: Option<&str>,
) -> Result<(), String> {
    if json_output {
        let items: Vec<_> = sessions.iter().map(SessionListing::from).collect();
        let value = serde_json::to_value(items)
            .map_err(|error| format!("failed to serialize session list: {error}"))?;
        return print_json(&value);
    }

    if sessions.is_empty() {
        if let Some(title) = title {
            println!("No running Richmark sessions have title {title:?}.");
        } else {
            println!("No running richmark sessions.");
        }
        return Ok(());
    }
    for session in sessions {
        println!(
            "pid={}  tabs={}  title={:?}  endpoint={}",
            session.info.pid,
            session.info.tab_count,
            session.info.active_title,
            session.endpoint.display
        );
    }
    Ok(())
}

fn print_status(status: &SessionStatus) {
    let mode = match status.source_revealed {
        Some(true) => "source",
        Some(false) => "rich",
        None => "binary",
    };
    println!(
        "pid={}  mode={}  read_only={}  cursor={}:{}  words={}",
        status.session.pid,
        mode,
        status.read_only,
        status.stats.line,
        status.stats.column,
        status.stats.words
    );
    if let Some(directory) = &status.session.open_directory {
        println!("directory={}", directory.display());
    }
    for tab in &status.tabs {
        let marker = if tab.active { "*" } else { " " };
        let dirty = if tab.dirty { " [modified]" } else { "" };
        let path_suffix = tab
            .path
            .as_ref()
            .map(|path| format!(" ({})", path.display()))
            .unwrap_or_default();
        println!(
            " {marker} [{}] {}{}{}",
            tab.index, tab.title, dirty, path_suffix
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{CtlAction, ModeArg, parse_line_column};
    use crate::cli::{CliArgs, CliCommand};
    use crate::ipc::EndpointTarget;
    use clap::Parser as _;

    #[test]
    fn parses_ctl_subcommands_without_breaking_launch_flags() {
        let launch = CliArgs::try_parse_from(["richmark", "--source", "notes.md:4:2"])
            .expect("parse GUI launch args");
        assert!(launch.command.is_none());
        assert!(launch.source);
        assert_eq!(launch.paths, vec!["notes.md:4:2"]);

        let control =
            CliArgs::try_parse_from(["richmark", "ctl", "--pid", "42", "--json", "mode", "source"])
                .expect("parse ctl mode args");
        let Some(CliCommand::Ctl(ctl_args)) = control.command else {
            panic!("expected ctl subcommand");
        };
        assert_eq!(ctl_args.pid, Some(42));
        assert!(ctl_args.json);
        assert!(matches!(
            ctl_args.action,
            CtlAction::Mode {
                mode: ModeArg::Source
            }
        ));

        assert_eq!(parse_line_column("15"), Ok((15, None)));
        assert_eq!(parse_line_column("15:8"), Ok((15, Some(8))));
        assert!(parse_line_column("0:1").is_err());
    }

    #[test]
    fn title_targets_are_global_and_exclusive() {
        for action in ["status", "list", "mcp"] {
            let args = CliArgs::try_parse_from(["richmark", "ctl", action, "--title", "My Notes"])
                .expect("parse title selector");
            let Some(CliCommand::Ctl(ctl_args)) = args.command else {
                panic!("expected ctl subcommand");
            };
            assert_eq!(
                ctl_args.endpoint_target(),
                Ok(EndpointTarget::Title("My Notes".to_owned()))
            );
        }
        for (selector, value) in [("--pid", "42"), ("--socket", "session.sock")] {
            let args = CliArgs::try_parse_from([
                "richmark", "ctl", selector, value, "status", "--title", "My Notes",
            ])
            .expect("parse selectors across command levels");
            let Some(CliCommand::Ctl(ctl_args)) = args.command else {
                panic!("expected ctl subcommand");
            };
            assert!(ctl_args.endpoint_target().is_err());
        }
    }
}
