//! Local IPC client used by `richmark ctl` and its MCP bridge.

use super::endpoint::{
    EndpointTarget, ProcessEndpoint, discover_endpoints, discover_endpoints_in_dir,
    env_target_override,
};
use super::server::MAX_RPC_LINE_BYTES;
use crate::app::rpc::{RpcRequest, RpcResponse, SessionInfo};
use gpui_rich::gpui::completion::fuzzy_match_label;
#[cfg(not(windows))]
use interprocess::local_socket::tokio::{Stream as IpcStream, prelude::*};
use std::io;
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
#[cfg(windows)]
use tokio::net::windows::named_pipe::NamedPipeClient as IpcStream;
use tokio::runtime::{Builder, Runtime};
use tokio::time::timeout;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const PROBE_TIMEOUT: Duration = Duration::from_millis(500);
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(5);

/// A live Richmark session discovered via its per-process IPC endpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredSession {
    pub endpoint: ProcessEndpoint,
    pub info: SessionInfo,
}

pub(crate) fn client_runtime() -> Result<Runtime, String> {
    Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|error| format!("could not initialize the IPC runtime: {error}"))
}

/// Sends a single [`RpcRequest`] to `endpoint` and returns the decoded [`RpcResponse`].
pub fn send_request(
    endpoint: &ProcessEndpoint,
    request: &RpcRequest,
) -> Result<RpcResponse, String> {
    client_runtime()?.block_on(send_request_async(endpoint, request))
}

pub(crate) async fn send_request_async(
    endpoint: &ProcessEndpoint,
    request: &RpcRequest,
) -> Result<RpcResponse, String> {
    let stream = timeout(REQUEST_TIMEOUT, connect(endpoint))
        .await
        .map_err(|_| {
            format!(
                "timed out connecting to Richmark session at '{}'",
                endpoint.display
            )
        })?
        .map_err(|error| {
            format!(
                "could not connect to Richmark session at '{}': {error}",
                endpoint.display
            )
        })?;

    timeout(REQUEST_TIMEOUT, exchange(stream, request))
        .await
        .map_err(|_| {
            let mut message = format!(
                "timed out waiting for Richmark session at '{}'",
                endpoint.display
            );
            if !matches!(request, RpcRequest::Ping | RpcRequest::Status | RpcRequest::Query { .. }) {
                message.push_str(". The operation may have taken effect. Inspect session status before retrying.");
            }
            message
        })?
}

#[cfg(not(windows))]
async fn connect(endpoint: &ProcessEndpoint) -> io::Result<IpcStream> {
    IpcStream::connect(endpoint.to_socket_name().map_err(io::Error::other)?).await
}

#[cfg(windows)]
async fn connect(endpoint: &ProcessEndpoint) -> io::Result<IpcStream> {
    use tokio::net::windows::named_pipe::ClientOptions;
    use windows_sys::Win32::Foundation::ERROR_PIPE_BUSY;

    let path = endpoint.named_pipe_path();
    let options = ClientOptions::new();
    // Waiting for a busy pipe via interprocess would leave a blocking task behind on timeout.
    loop {
        match options.open(&path) {
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            result => return result,
        }
    }
}

async fn exchange(mut stream: IpcStream, request: &RpcRequest) -> Result<RpcResponse, String> {
    let mut encoded = serde_json::to_vec(request)
        .map_err(|error| format!("failed to serialize RPC request: {error}"))?;
    encoded.push(b'\n');
    if encoded.len() as u64 > MAX_RPC_LINE_BYTES {
        return Err(format!(
            "RPC request exceeded {MAX_RPC_LINE_BYTES} byte limit"
        ));
    }
    stream
        .write_all(&encoded)
        .await
        .map_err(|error| format!("failed to send RPC request: {error}"))?;

    let mut line = String::new();
    let bytes_read = BufReader::new(stream)
        .take(MAX_RPC_LINE_BYTES + 1)
        .read_line(&mut line)
        .await
        .map_err(|error| format!("failed to read RPC response: {error}"))?;
    if bytes_read == 0 {
        return Err("Richmark session closed connection without replying".to_owned());
    }
    if bytes_read as u64 > MAX_RPC_LINE_BYTES {
        return Err(format!(
            "RPC response exceeded {MAX_RPC_LINE_BYTES} byte limit"
        ));
    }

    serde_json::from_str::<RpcResponse>(line.trim())
        .map_err(|error| format!("invalid RPC response JSON: {error}"))
}

/// Discovers all live Richmark sessions in the default runtime directory, cleaning up stale files.
pub fn list_live_sessions() -> Result<Vec<DiscoveredSession>, String> {
    client_runtime()?.block_on(list_live_sessions_async())
}

pub(crate) async fn list_live_sessions_async() -> Result<Vec<DiscoveredSession>, String> {
    discover_live(discover_endpoints()?).await
}

/// Discovers all live Richmark sessions inside an explicit `directory`, cleaning up stale files.
pub fn list_live_sessions_in_dir(directory: &Path) -> Result<Vec<DiscoveredSession>, String> {
    client_runtime()?.block_on(discover_live(discover_endpoints_in_dir(directory)?))
}

async fn discover_live(candidates: Vec<ProcessEndpoint>) -> Result<Vec<DiscoveredSession>, String> {
    timeout(DISCOVERY_TIMEOUT, async {
        let mut live = Vec::new();
        for endpoint in candidates {
            if let Ok(Some(info)) = timeout(PROBE_TIMEOUT, probe_endpoint(&endpoint)).await {
                live.push(DiscoveredSession { endpoint, info });
            }
        }
        live
    })
    .await
    .map_err(|_| {
        "timed out discovering Richmark sessions. Specify --pid or --socket to target one directly."
            .to_owned()
    })
}

/// Resolves `target` (falling back to env overrides and single-session auto-discovery).
pub fn resolve_target_endpoint(target: &EndpointTarget) -> Result<ProcessEndpoint, String> {
    client_runtime()?.block_on(resolve_target_endpoint_async(target))
}

pub(crate) async fn resolve_target_endpoint_async(
    target: &EndpointTarget,
) -> Result<ProcessEndpoint, String> {
    let override_target = if *target == EndpointTarget::Auto {
        env_target_override()?
    } else {
        None
    };
    match override_target.as_ref().unwrap_or(target) {
        EndpointTarget::Explicit(raw) => Ok(ProcessEndpoint::from_explicit(raw.clone())),
        EndpointTarget::Pid(pid) => ProcessEndpoint::for_pid(*pid),
        EndpointTarget::Title(title) => {
            let mut sessions = list_live_sessions_async().await?;
            retain_title_matches(&mut sessions, title);
            select_session(sessions, Some(title))
        }
        EndpointTarget::Auto => select_single_session(list_live_sessions_async().await?),
    }
}

pub(crate) fn retain_title_matches(sessions: &mut Vec<DiscoveredSession>, title: &str) {
    let query = title.trim();
    sessions.retain(|session| {
        !query.is_empty() && fuzzy_match_label(query, &session.info.active_title).is_some()
    });
}

/// Selects the unique live session or produces an actionable error listing active sessions.
pub fn select_single_session(sessions: Vec<DiscoveredSession>) -> Result<ProcessEndpoint, String> {
    select_session(sessions, None)
}

fn select_session(
    sessions: Vec<DiscoveredSession>,
    title: Option<&str>,
) -> Result<ProcessEndpoint, String> {
    match sessions.as_slice() {
        [] => Err(match title {
            Some(title) => format!(
                "no running Richmark session matches title query {title:?}. Run richmark ctl list to see current titles."
            ),
            None => "no running richmark sessions found".to_owned(),
        }),
        [only] => Ok(only.endpoint.clone()),
        _ => {
            let mut lines = vec![match title {
                Some(title) => format!(
                    "multiple Richmark sessions match title query {title:?}; specify --pid <PID> or --socket <PATH>:"
                ),
                None => "multiple richmark sessions are running; specify --pid <PID>, --socket <PATH>, or --title <TITLE>:".to_owned(),
            }];
            for session in sessions {
                lines.push(format!(
                    "  pid {}  ({} tabs)  {:?}  endpoint={}",
                    session.info.pid,
                    session.info.tab_count,
                    session.info.active_title,
                    session.endpoint.display
                ));
            }
            Err(lines.join("\n"))
        }
    }
}

async fn probe_endpoint(endpoint: &ProcessEndpoint) -> Option<SessionInfo> {
    let stream = match connect(endpoint).await {
        Ok(stream) => stream,
        Err(error) => {
            if matches!(
                error.kind(),
                io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
            ) {
                endpoint.cleanup();
            }
            return None;
        }
    };
    match exchange(stream, &RpcRequest::Ping).await {
        Ok(RpcResponse::Ok { data }) => serde_json::from_value(data).ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_title_search_requires_a_unique_match_to_target_a_session() {
        let sessions: Vec<_> = [
            (11, "Project Notes - Richmark"),
            (22, "Project Network - Richmark"),
            (33, "Scratch - Richmark"),
        ]
        .into_iter()
        .map(|(pid, title)| DiscoveredSession {
            endpoint: ProcessEndpoint::for_pid_in_dir(pid, Path::new("runtime")),
            info: SessionInfo {
                pid,
                version: String::new(),
                active_title: title.to_owned(),
                open_directory: None,
                tab_count: 1,
                active_tab_index: 0,
            },
        })
        .collect();

        let mut unique = sessions.clone();
        retain_title_matches(&mut unique, "  PJ NTS  ");
        let selected = select_session(unique, Some("PJ NTS")).expect("one matching session");
        assert_eq!(selected.pid, Some(11));

        let mut ambiguous = sessions;
        retain_title_matches(&mut ambiguous, "pjn");
        let error = select_session(ambiguous, Some("pjn")).expect_err("ambiguous query");
        assert!(error.contains("pid 11") && error.contains("pid 22"));
        assert!(!error.contains("pid 33"));
    }
}
