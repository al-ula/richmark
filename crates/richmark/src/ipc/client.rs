//! Synchronous local IPC client used by `richmark ctl` subcommands.

use super::endpoint::{
    EndpointTarget, ProcessEndpoint, discover_endpoints, discover_endpoints_in_dir,
    env_target_override,
};
use super::server::MAX_RPC_LINE_BYTES;
use crate::app::rpc::{RpcRequest, RpcResponse, SessionInfo};
use interprocess::local_socket::{Stream, prelude::*};
use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::path::Path;

/// A live Richmark session discovered via its per-process IPC endpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredSession {
    pub endpoint: ProcessEndpoint,
    pub info: SessionInfo,
}

/// Sends a single [`RpcRequest`] to `endpoint` and returns the decoded [`RpcResponse`].
pub fn send_request(
    endpoint: &ProcessEndpoint,
    request: &RpcRequest,
) -> Result<RpcResponse, String> {
    let name = endpoint.to_socket_name()?;
    let mut stream = Stream::connect(name).map_err(|error| {
        format!(
            "could not connect to Richmark session at '{}': {error}",
            endpoint.display
        )
    })?;

    let encoded = serde_json::to_string(request)
        .map_err(|error| format!("failed to serialize RPC request: {error}"))?;
    writeln!(stream, "{encoded}")
        .map_err(|error| format!("failed to send RPC request: {error}"))?;
    stream
        .flush()
        .map_err(|error| format!("failed to flush RPC request: {error}"))?;

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let bytes_read = (&mut reader)
        .take(MAX_RPC_LINE_BYTES + 1)
        .read_line(&mut line)
        .map_err(|error| format!("failed to read RPC response: {error}"))?;
    if bytes_read == 0 {
        return Err("Richmark session closed connection without replying".to_owned());
    }
    if (bytes_read as u64) > MAX_RPC_LINE_BYTES {
        return Err(format!(
            "RPC response exceeded {MAX_RPC_LINE_BYTES} byte limit"
        ));
    }

    serde_json::from_str::<RpcResponse>(line.trim())
        .map_err(|error| format!("invalid RPC response JSON: {error}"))
}

/// Discovers all live Richmark sessions in the default runtime directory, cleaning up stale files.
pub fn list_live_sessions() -> Result<Vec<DiscoveredSession>, String> {
    let candidates = discover_endpoints()?;
    probe_endpoints(candidates)
}

/// Discovers all live Richmark sessions inside an explicit `directory`, cleaning up stale files.
pub fn list_live_sessions_in_dir(directory: &Path) -> Result<Vec<DiscoveredSession>, String> {
    let candidates = discover_endpoints_in_dir(directory)?;
    probe_endpoints(candidates)
}

/// Resolves `target` (falling back to env overrides and single-session auto-discovery).
pub fn resolve_target_endpoint(target: &EndpointTarget) -> Result<ProcessEndpoint, String> {
    match target {
        EndpointTarget::Explicit(raw) => Ok(ProcessEndpoint::from_explicit(raw.clone())),
        EndpointTarget::Pid(pid) => ProcessEndpoint::for_pid(*pid),
        EndpointTarget::Auto => {
            if let Some(env_target) = env_target_override()? {
                return resolve_target_endpoint(&env_target);
            }
            let sessions = list_live_sessions()?;
            select_single_session(sessions)
        }
    }
}

/// Selects the unique live session or produces an actionable error listing active sessions.
pub fn select_single_session(sessions: Vec<DiscoveredSession>) -> Result<ProcessEndpoint, String> {
    match sessions.len() {
        0 => Err("no running richmark sessions found".to_owned()),
        1 => {
            let Some(only) = sessions.into_iter().next() else {
                return Err("no running richmark sessions found".to_owned());
            };
            Ok(only.endpoint)
        }
        _ => {
            let mut lines = vec![
                "multiple richmark sessions are running; specify --pid <PID> or --socket <PATH>:"
                    .to_owned(),
            ];
            for session in sessions {
                lines.push(format!(
                    "  pid {}  ({} tabs)  {}",
                    session.info.pid, session.info.tab_count, session.info.active_title
                ));
            }
            Err(lines.join("\n"))
        }
    }
}

fn probe_endpoints(candidates: Vec<ProcessEndpoint>) -> Result<Vec<DiscoveredSession>, String> {
    let mut live = Vec::new();
    for endpoint in candidates {
        match probe_endpoint(&endpoint) {
            ProbeOutcome::Live(info) => live.push(DiscoveredSession { endpoint, info }),
            ProbeOutcome::Stale => endpoint.cleanup(),
            ProbeOutcome::TransientError => {}
        }
    }
    Ok(live)
}

enum ProbeOutcome {
    Live(SessionInfo),
    Stale,
    TransientError,
}

fn probe_endpoint(endpoint: &ProcessEndpoint) -> ProbeOutcome {
    let Ok(name) = endpoint.to_socket_name() else {
        return ProbeOutcome::TransientError;
    };
    let mut stream = match Stream::connect(name) {
        Ok(stream) => stream,
        Err(error) => {
            return if is_stale_connect_error(&error) {
                ProbeOutcome::Stale
            } else {
                ProbeOutcome::TransientError
            };
        }
    };

    let Ok(encoded) = serde_json::to_string(&RpcRequest::Ping) else {
        return ProbeOutcome::TransientError;
    };
    if writeln!(stream, "{encoded}").is_err() || stream.flush().is_err() {
        return ProbeOutcome::TransientError;
    }

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if (&mut reader)
        .take(MAX_RPC_LINE_BYTES + 1)
        .read_line(&mut line)
        .is_err()
    {
        return ProbeOutcome::TransientError;
    }

    match serde_json::from_str::<RpcResponse>(line.trim()) {
        Ok(RpcResponse::Ok { data }) => match serde_json::from_value::<SessionInfo>(data) {
            Ok(info) => ProbeOutcome::Live(info),
            Err(_) => ProbeOutcome::TransientError,
        },
        _ => ProbeOutcome::TransientError,
    }
}

fn is_stale_connect_error(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
    )
}
