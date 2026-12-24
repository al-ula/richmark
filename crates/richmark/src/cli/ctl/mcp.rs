//! MCP tool adapter for the native Richmark IPC client.
//!
//! Tool discovery works without a running desktop session. The first successful target lookup
//! binds the bridge to an endpoint so title changes cannot redirect later calls.

use super::{ModeArg, SessionListing};
use crate::app::commands::AppCommand;
use crate::app::rpc::{RemoteQuery, RpcRequest, RpcResponse, SessionStatus};
use crate::cli::{CliArgs, resolve_launch_config};
use crate::document_tab::OutlineHeading;
use crate::ipc::client::{
    client_runtime, list_live_sessions_async, resolve_target_endpoint_async, send_request_async,
};
use crate::ipc::{EndpointTarget, ProcessEndpoint};
use rmcp::handler::server::{
    common::schema_for_output, router::tool::ToolRouter, wrapper::Parameters,
};
use rmcp::model::{CallToolResult, Implementation, ServerCapabilities, ServerConfig};
use rmcp::service::{QuitReason, ServerInitializeError};
use rmcp::{ServerHandler, ServiceExt as _, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::num::NonZeroUsize;
use tokio::sync::Mutex;

pub(super) fn run(target: EndpointTarget) -> Result<(), String> {
    let runtime = client_runtime()?;
    let result = runtime.block_on(async {
        let service = RichmarkMcp {
            target,
            endpoint: Mutex::new(None),
            tool_router: RichmarkMcp::tool_router(),
        }
        .serve(rmcp::transport::stdio_pipes())
        .await;
        let server = match service {
            Ok(server) => server,
            Err(ServerInitializeError::ConnectionClosed(_)) => return Ok(()),
            Err(error) => return Err(format!("could not initialize the MCP bridge: {error}")),
        };

        match server.waiting().await {
            Ok(QuitReason::JoinError(error)) | Err(error) => {
                Err(format!("MCP bridge failed: {error}"))
            }
            Ok(_) => Ok(()),
        }
    });
    // Tokio's stdio fallback can leave a blocking read pending after the service exits.
    runtime.shutdown_background();
    result
}

struct RichmarkMcp {
    target: EndpointTarget,
    endpoint: Mutex<Option<ProcessEndpoint>>,
    tool_router: ToolRouter<Self>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoArguments {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OpenArguments {
    /// One or more files or a directory. File paths may end with :LINE or :LINE:COL.
    #[schemars(length(min = 1))]
    paths: Vec<String>,
    mode: Option<ModeArg>,
    #[serde(default)]
    read_only: bool,
    /// Bring the window to the foreground.
    #[serde(default)]
    focus: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct JumpArguments {
    /// One-based source line.
    line: NonZeroUsize,
    /// One-based source column.
    column: Option<NonZeroUsize>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ModeArguments {
    mode: ModeArg,
}

#[allow(dead_code)] // These types describe successful IPC replies for MCP clients.
mod output {
    use super::*;

    #[derive(JsonSchema)]
    pub(super) struct Sessions {
        sessions: Vec<SessionListing<'static>>,
    }

    #[derive(JsonSchema)]
    pub(super) struct Outline {
        headings: Vec<OutlineHeading>,
    }

    #[derive(JsonSchema)]
    pub(super) struct Open {
        opened: bool,
    }

    #[derive(JsonSchema)]
    pub(super) struct Jump {
        outcome: String,
        offset: usize,
    }

    #[derive(JsonSchema)]
    pub(super) struct Command {
        outcome: String,
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for RichmarkMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions("Inspect and control a running Richmark desktop session.")
    }
}

#[tool_router]
impl RichmarkMcp {
    #[tool(
        description = "List live Richmark windows with their titles, PIDs, and endpoints.",
        annotations(read_only_hint = true, open_world_hint = false),
        output_schema = schema_for_output::<output::Sessions>()
    )]
    async fn richmark_list_sessions(&self, _: Parameters<NoArguments>) -> CallToolResult {
        match list_live_sessions_async().await {
            Ok(sessions) => {
                let sessions: Vec<_> = sessions.iter().map(SessionListing::from).collect();
                CallToolResult::structured(json!({ "sessions": sessions }))
            }
            Err(message) => tool_error("discovery_failed", &message),
        }
    }

    #[tool(
        description = "Inspect the target window, its tabs, and the active document's cursor and statistics.",
        annotations(read_only_hint = true, open_world_hint = false),
        output_schema = schema_for_output::<SessionStatus>()
    )]
    async fn richmark_status(&self, _: Parameters<NoArguments>) -> CallToolResult {
        self.call(RpcRequest::Status, None).await
    }

    #[tool(
        description = "List the active document's Markdown headings and their source byte offsets.",
        annotations(read_only_hint = true, open_world_hint = false),
        output_schema = schema_for_output::<output::Outline>()
    )]
    async fn richmark_get_outline(&self, _: Parameters<NoArguments>) -> CallToolResult {
        self.call(
            RpcRequest::Query {
                query: RemoteQuery::ActiveOutlineHeadings,
            },
            Some("headings"),
        )
        .await
    }

    #[tool(
        description = "Open files or a directory in the target window. Relative paths use the server's working directory. Use richmark_status to inspect the resulting tabs.",
        annotations(destructive_hint = false, open_world_hint = false),
        output_schema = schema_for_output::<output::Open>()
    )]
    async fn richmark_open(
        &self,
        Parameters(arguments): Parameters<OpenArguments>,
    ) -> CallToolResult {
        if arguments.paths.is_empty()
            || arguments
                .paths
                .iter()
                .any(|path| path.is_empty() || path == "-")
        {
            return tool_error(
                "invalid_paths",
                "Supply one or more nonempty paths. The stdin target '-' is reserved.",
            );
        }
        let current_dir = match std::env::current_dir() {
            Ok(path) => path,
            Err(error) => return tool_error("working_directory", &error.to_string()),
        };
        let launch_args = CliArgs {
            command: None,
            foreground: false,
            launch_config_stdin: false,
            read_only: arguments.read_only,
            source: arguments.mode == Some(ModeArg::Source),
            rich: arguments.mode == Some(ModeArg::Rich),
            sidebar: None,
            theme: None,
            appearance: None,
            paths: arguments.paths,
        };
        let config = match resolve_launch_config(launch_args, &current_dir, true, || {
            Err("MCP stdin is reserved for protocol messages".to_owned())
        }) {
            Ok(config) => config,
            Err(message) => return tool_error("invalid_paths", &message),
        };
        self.call(
            RpcRequest::Open {
                config,
                focus: arguments.focus,
            },
            None,
        )
        .await
    }

    #[tool(
        description = "Move the active document's cursor to a one-based source line and optional column.",
        annotations(destructive_hint = false, idempotent_hint = true, open_world_hint = false),
        output_schema = schema_for_output::<output::Jump>()
    )]
    async fn richmark_jump(
        &self,
        Parameters(arguments): Parameters<JumpArguments>,
    ) -> CallToolResult {
        self.call(
            RpcRequest::Jump {
                line: arguments.line.get(),
                column: arguments.column.map(NonZeroUsize::get),
            },
            None,
        )
        .await
    }

    #[tool(
        description = "Set the active tab to Rich or Source view.",
        annotations(destructive_hint = false, idempotent_hint = true, open_world_hint = false),
        output_schema = schema_for_output::<output::Command>()
    )]
    async fn richmark_set_view_mode(
        &self,
        Parameters(arguments): Parameters<ModeArguments>,
    ) -> CallToolResult {
        self.call(arguments.mode.request(), None).await
    }

    #[tool(
        description = "Save the currently active document using Richmark's normal save command. This can overwrite the document on disk or open a Save As dialog.",
        annotations(destructive_hint = true, open_world_hint = false),
        output_schema = schema_for_output::<output::Command>()
    )]
    async fn richmark_save(&self, _: Parameters<NoArguments>) -> CallToolResult {
        self.call(
            RpcRequest::Command {
                command: AppCommand::SaveDocument,
            },
            None,
        )
        .await
    }
}

impl RichmarkMcp {
    async fn call(&self, request: RpcRequest, result_key: Option<&str>) -> CallToolResult {
        // Holding the endpoint lock through dispatch also serializes operations on the active tab.
        let mut bound = self.endpoint.lock().await;
        let endpoint = match &*bound {
            Some(endpoint) => endpoint,
            None => match resolve_target_endpoint_async(&self.target).await {
                Ok(endpoint) => bound.insert(endpoint),
                Err(message) => return tool_error("target_resolution_failed", &message),
            },
        };

        match send_request_async(endpoint, &request).await {
            Ok(RpcResponse::Error { code, message }) => tool_error(&code, &message),
            Ok(RpcResponse::Ok { data }) => {
                if let Some(outcome) = data.get("outcome").and_then(Value::as_str)
                    && !matches!(outcome, "executed" | "noOp")
                {
                    return tool_error(outcome, &format!("Richmark returned {outcome}"));
                }
                CallToolResult::structured(match result_key {
                    Some(key) => json!({ (key): data }),
                    None => data,
                })
            }
            Err(message) => tool_error(
                "ipc_failed",
                &format!(
                    "{message}\nIf the target session exited, restart the MCP bridge against the intended session."
                ),
            ),
        }
    }
}

fn tool_error(code: &str, message: &str) -> CallToolResult {
    CallToolResult::structured_error(json!({ "code": code, "message": message }))
}
