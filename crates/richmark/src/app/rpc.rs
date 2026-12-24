//! Shared JSON RPC protocol for live Richmark sessions across native IPC and WebAssembly.

use super::commands::{
    ActiveBacklinks, ActiveDirectoryCapabilities, ActiveDirectoryLocation, ActiveDisabledCommands,
    ActiveDocumentStats, ActiveExternalChangePending, ActiveFrontmatterDisplay,
    ActiveFrontmatterView, ActiveLaunchBehavior, ActiveOutlineHeadings, ActivePresentationSettings,
    ActiveSidebarPanel, ActiveStatusMetric, ActiveStorageUsage, ActiveTabCanSave, ActiveTabIndex,
    ActiveTabIsBinary, ActiveTabIsReadOnly, ActiveUiOptions, ActiveWindowDecorations,
    ActiveWindowTitle, AlwaysShowTabBar, CanNavigateBack, CanNavigateForward, CollapsibleHeadings,
    EditorQuery, FooterVisible, HardBreakMarkersVisible, KeymapSettings,
    LaunchTargetsOverrideSession, SidebarOpen, SoftBreaksVisible, SourceRevealed, TabCount,
    ThemeSettings,
};
#[cfg(not(target_family = "wasm"))]
use super::commands::{
    AppCommand, OpenDirectoryPath, RecentDirectories, RecentFiles, SidebarPanel,
};
use crate::RichmarkApp;
#[cfg(not(target_family = "wasm"))]
use crate::cli::{LaunchConfig, SourceLocation};
#[cfg(not(target_family = "wasm"))]
use crate::document_tab::DocumentStats;
use crate::storage::DocumentLocation;
use gpui_kit::App;
#[cfg(not(target_family = "wasm"))]
use gpui_kit::{Context, Window};
use gpui_rich::gpui::view::ToolbarState;
use gpui_rich::model::command::CommandOutcome;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Current RPC wire protocol version.
pub const RPC_PROTOCOL_VERSION: u32 = 1;

/// JSON-serializable read-only query accepted by native IPC and the browser console bridge.
#[derive(Debug, Serialize, Deserialize)]
pub enum RemoteQuery {
    SourceRevealed,
    SoftBreaksVisible,
    HardBreakMarkersVisible,
    CollapsibleHeadings,
    ActiveFrontmatterDisplay,
    ActiveFrontmatterView,
    ActiveLaunchBehavior,
    LaunchTargetsOverrideSession,
    TabCount,
    ActiveTabIndex,
    ActiveTabCanSave,
    ActiveTabIsBinary,
    ActiveTabIsReadOnly,
    ActiveWindowTitle,
    SidebarOpen,
    ActiveSidebarPanel,
    FooterVisible,
    AlwaysShowTabBar,
    ActiveWindowDecorations,
    UiOptions,
    DisabledCommands,
    ActiveStatusMetric,
    ActivePresentationSettings,
    ActiveDocumentStats,
    ActiveOutlineHeadings,
    ActiveBacklinks,
    CanNavigateBack,
    CanNavigateForward,
    ActiveExternalChangePending,
    ThemeSettings,
    KeymapSettings,
    Tabs,
    ActiveDirectoryLocation,
    ActiveDirectoryCapabilities,
    ActiveStorageUsage,
    #[cfg(not(target_family = "wasm"))]
    OpenDirectoryPath,
    #[cfg(not(target_family = "wasm"))]
    RecentFiles,
    #[cfg(not(target_family = "wasm"))]
    RecentDirectories,
    Editor(RemoteEditorQuery),
}

/// JSON-serializable editor query forwarded to the active `RichDocumentView`.
#[derive(Debug, Serialize, Deserialize)]
pub enum RemoteEditorQuery {
    ToolbarState,
}

/// Read-only summary of an open document tab.
#[cfg_attr(not(target_family = "wasm"), derive(schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabSummary {
    pub id: u64,
    pub index: usize,
    pub title: String,
    pub path: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<DocumentLocation>,
    pub dirty: bool,
    pub read_only: bool,
    pub preview: bool,
    pub binary: bool,
    pub active: bool,
}

/// Converts a [`CommandOutcome`] into its stable camelCase RPC string representation.
pub fn command_outcome_name(outcome: CommandOutcome) -> Result<&'static str, String> {
    match outcome {
        CommandOutcome::Executed => Ok("executed"),
        CommandOutcome::NoOp => Ok("noOp"),
        CommandOutcome::RejectedReadOnly => Ok("rejectedReadOnly"),
        CommandOutcome::RejectedByPolicy => Ok("rejectedByPolicy"),
        CommandOutcome::Cancelled => Ok("cancelled"),
        CommandOutcome::Unsupported => Ok("unsupported"),
        CommandOutcome::UnregisteredCommand => Ok("unregisteredCommand"),
        CommandOutcome::MismatchedCommandType => Ok("mismatchedCommandType"),
        CommandOutcome::TargetHidden => Ok("targetHidden"),
        _ => Err(format!("Unknown editor command outcome: {outcome:?}")),
    }
}

/// Builds read-only summaries for all currently open tabs.
pub fn tab_summaries(app: &RichmarkApp, context: &App) -> Vec<TabSummary> {
    let active_index = app.active_tab_index();
    app.tabs
        .iter()
        .enumerate()
        .map(|(index, tab)| TabSummary {
            id: tab.id(),
            index,
            title: tab.title().to_string(),
            path: tab.native_path(),
            location: tab.location().cloned(),
            dirty: tab.is_dirty(context),
            read_only: tab.is_read_only(),
            preview: tab.is_preview(context),
            binary: tab.is_binary(),
            active: index == active_index,
        })
        .collect()
}

/// Evaluates `query` against `app` and serializes the result to JSON.
pub fn execute_remote_query(
    query: RemoteQuery,
    app: &RichmarkApp,
    context: &App,
) -> Result<serde_json::Value, String> {
    let serialized = match query {
        RemoteQuery::SourceRevealed => serde_json::to_value(app.query(SourceRevealed, context)),
        RemoteQuery::SoftBreaksVisible => {
            serde_json::to_value(app.query(SoftBreaksVisible, context))
        }
        RemoteQuery::HardBreakMarkersVisible => {
            serde_json::to_value(app.query(HardBreakMarkersVisible, context))
        }
        RemoteQuery::CollapsibleHeadings => {
            serde_json::to_value(app.query(CollapsibleHeadings, context))
        }
        RemoteQuery::ActiveFrontmatterDisplay => {
            serde_json::to_value(app.query(ActiveFrontmatterDisplay, context))
        }
        RemoteQuery::ActiveFrontmatterView => {
            serde_json::to_value(app.query(ActiveFrontmatterView, context))
        }
        RemoteQuery::ActiveLaunchBehavior => {
            serde_json::to_value(app.query(ActiveLaunchBehavior, context))
        }
        RemoteQuery::LaunchTargetsOverrideSession => {
            serde_json::to_value(app.query(LaunchTargetsOverrideSession, context))
        }
        RemoteQuery::TabCount => serde_json::to_value(app.query(TabCount, context)),
        RemoteQuery::ActiveTabIndex => serde_json::to_value(app.query(ActiveTabIndex, context)),
        RemoteQuery::ActiveTabCanSave => serde_json::to_value(app.query(ActiveTabCanSave, context)),
        RemoteQuery::ActiveTabIsBinary => {
            serde_json::to_value(app.query(ActiveTabIsBinary, context))
        }
        RemoteQuery::ActiveTabIsReadOnly => {
            serde_json::to_value(app.query(ActiveTabIsReadOnly, context))
        }
        RemoteQuery::ActiveWindowTitle => {
            serde_json::to_value(app.query(ActiveWindowTitle, context).as_ref())
        }
        RemoteQuery::SidebarOpen => serde_json::to_value(app.query(SidebarOpen, context)),
        RemoteQuery::ActiveSidebarPanel => {
            serde_json::to_value(app.query(ActiveSidebarPanel, context))
        }
        RemoteQuery::FooterVisible => serde_json::to_value(app.query(FooterVisible, context)),
        RemoteQuery::AlwaysShowTabBar => serde_json::to_value(app.query(AlwaysShowTabBar, context)),
        RemoteQuery::ActiveWindowDecorations => {
            serde_json::to_value(app.query(ActiveWindowDecorations, context))
        }
        RemoteQuery::UiOptions => serde_json::to_value(app.query(ActiveUiOptions, context)),
        RemoteQuery::DisabledCommands => {
            serde_json::to_value(app.query(ActiveDisabledCommands, context))
        }
        RemoteQuery::ActiveStatusMetric => {
            serde_json::to_value(app.query(ActiveStatusMetric, context))
        }
        RemoteQuery::ActivePresentationSettings => {
            serde_json::to_value(app.query(ActivePresentationSettings, context))
        }
        RemoteQuery::ActiveDocumentStats => {
            serde_json::to_value(app.query(ActiveDocumentStats, context))
        }
        RemoteQuery::ActiveOutlineHeadings => {
            serde_json::to_value(app.query(ActiveOutlineHeadings, context))
        }
        RemoteQuery::ActiveBacklinks => serde_json::to_value(app.query(ActiveBacklinks, context)),
        RemoteQuery::CanNavigateBack => serde_json::to_value(app.query(CanNavigateBack, context)),
        RemoteQuery::CanNavigateForward => {
            serde_json::to_value(app.query(CanNavigateForward, context))
        }
        RemoteQuery::ActiveExternalChangePending => {
            serde_json::to_value(app.query(ActiveExternalChangePending, context))
        }
        RemoteQuery::ThemeSettings => serde_json::to_value(app.query(ThemeSettings, context)),
        RemoteQuery::KeymapSettings => serde_json::to_value(app.query(KeymapSettings, context)),
        RemoteQuery::Tabs => serde_json::to_value(tab_summaries(app, context)),
        RemoteQuery::ActiveDirectoryLocation => {
            serde_json::to_value(app.query(ActiveDirectoryLocation, context))
        }
        RemoteQuery::ActiveDirectoryCapabilities => {
            serde_json::to_value(app.query(ActiveDirectoryCapabilities, context))
        }
        RemoteQuery::ActiveStorageUsage => {
            serde_json::to_value(app.query(ActiveStorageUsage, context))
        }
        #[cfg(not(target_family = "wasm"))]
        RemoteQuery::OpenDirectoryPath => {
            serde_json::to_value(app.query(OpenDirectoryPath, context))
        }
        #[cfg(not(target_family = "wasm"))]
        RemoteQuery::RecentFiles => serde_json::to_value(app.query(RecentFiles, context)),
        #[cfg(not(target_family = "wasm"))]
        RemoteQuery::RecentDirectories => {
            serde_json::to_value(app.query(RecentDirectories, context))
        }
        RemoteQuery::Editor(RemoteEditorQuery::ToolbarState) => {
            serde_json::to_value(app.query(EditorQuery(ToolbarState), context))
        }
    };
    serialized.map_err(|error| format!("failed to serialize query result: {error}"))
}

/// Lightweight identity and liveness snapshot returned by `RpcRequest::Ping`.
#[cfg(not(target_family = "wasm"))]
#[cfg_attr(not(target_family = "wasm"), derive(schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub pid: u32,
    pub version: String,
    pub active_title: String,
    pub open_directory: Option<PathBuf>,
    pub tab_count: usize,
    pub active_tab_index: usize,
}

/// Detailed live-session snapshot returned by `RpcRequest::Status`.
#[cfg(not(target_family = "wasm"))]
#[cfg_attr(not(target_family = "wasm"), derive(schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionStatus {
    pub session: SessionInfo,
    pub source_revealed: Option<bool>,
    pub read_only: bool,
    pub sidebar_open: bool,
    pub sidebar_panel: SidebarPanel,
    pub stats: DocumentStats,
    pub tabs: Vec<TabSummary>,
}

/// Wire request sent over a per-process local IPC connection.
#[cfg(not(target_family = "wasm"))]
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RpcRequest {
    Ping,
    Status,
    Focus,
    Open {
        config: LaunchConfig,
        #[serde(default = "default_true")]
        focus: bool,
    },
    Jump {
        line: usize,
        #[serde(default)]
        column: Option<usize>,
    },
    Command {
        command: AppCommand,
    },
    Query {
        query: RemoteQuery,
    },
}

#[cfg(not(target_family = "wasm"))]
const fn default_true() -> bool {
    true
}

/// Wire response returned over a per-process local IPC connection.
#[cfg(not(target_family = "wasm"))]
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum RpcResponse {
    Ok { data: serde_json::Value },
    Error { code: String, message: String },
}

#[cfg(not(target_family = "wasm"))]
impl RpcResponse {
    /// Builds a successful JSON response payload.
    pub fn ok<T: Serialize>(value: T) -> Self {
        match serde_json::to_value(value) {
            Ok(data) => Self::Ok { data },
            Err(error) => Self::error(
                "serialization_error",
                format!("failed to serialize response: {error}"),
            ),
        }
    }

    /// Builds an error response payload.
    pub fn error(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Error {
            code: code.into(),
            message: message.into(),
        }
    }
}

/// Executes a native IPC [`RpcRequest`] on the GPUI foreground thread.
#[cfg(not(target_family = "wasm"))]
pub fn execute_rpc_request(
    request: RpcRequest,
    app: &mut RichmarkApp,
    window: &mut Window,
    context: &mut Context<RichmarkApp>,
) -> RpcResponse {
    match request {
        RpcRequest::Ping => RpcResponse::ok(build_session_info(app, context)),
        RpcRequest::Status => RpcResponse::ok(SessionStatus {
            session: build_session_info(app, context),
            source_revealed: app.query(SourceRevealed, context),
            read_only: app.query(ActiveTabIsReadOnly, context),
            sidebar_open: app.query(SidebarOpen, context),
            sidebar_panel: app.query(ActiveSidebarPanel, context),
            stats: app.query(ActiveDocumentStats, context),
            tabs: tab_summaries(app, context),
        }),
        RpcRequest::Focus => {
            window.activate_window();
            context.activate(true);
            RpcResponse::ok(serde_json::json!({ "focused": true }))
        }
        RpcRequest::Open { config, focus } => {
            app.apply_launch_config(config, window, context);
            if focus {
                window.activate_window();
                context.activate(true);
            }
            RpcResponse::ok(serde_json::json!({ "opened": true }))
        }
        RpcRequest::Jump { line, column } => {
            let location = SourceLocation { line, column };
            let Some(offset) = app
                .active_tab()
                .and_then(|tab| tab.source(context))
                .map(|source| location.resolve_byte_offset(source))
            else {
                return RpcResponse::error(
                    "no_source_buffer",
                    "active tab does not have a text source buffer",
                );
            };
            let outcome =
                app.dispatch_command_in_window(AppCommand::JumpToOffset(offset), window, context);
            match command_outcome_name(outcome) {
                Ok(name) => RpcResponse::ok(serde_json::json!({
                    "outcome": name,
                    "offset": offset,
                })),
                Err(message) => RpcResponse::error("unknown_outcome", message),
            }
        }
        RpcRequest::Command { command } => {
            let outcome = app.dispatch_command_in_window(command, window, context);
            match command_outcome_name(outcome) {
                Ok(name) => RpcResponse::ok(serde_json::json!({ "outcome": name })),
                Err(message) => RpcResponse::error("unknown_outcome", message),
            }
        }
        RpcRequest::Query { query } => match execute_remote_query(query, app, context) {
            Ok(data) => RpcResponse::Ok { data },
            Err(message) => RpcResponse::error("query_error", message),
        },
    }
}

#[cfg(not(target_family = "wasm"))]
fn build_session_info(app: &RichmarkApp, context: &App) -> SessionInfo {
    SessionInfo {
        pid: std::process::id(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        active_title: app.query(ActiveWindowTitle, context).to_string(),
        open_directory: app.query(OpenDirectoryPath, context),
        tab_count: app.query(TabCount, context),
        active_tab_index: app.query(ActiveTabIndex, context),
    }
}
