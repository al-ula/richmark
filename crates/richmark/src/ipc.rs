//! Per-process local IPC server and CLI client for controlling live Richmark sessions.
//!
//! Each native Richmark process binds a per-PID local socket (Unix domain socket on Unix,
//! Windows named pipe on Windows) so subsequent CLI invocations (`richmark ctl ...`) can
//! discover sessions, open files, query state, and dispatch [`crate::app::commands::AppCommand`]s.

pub mod client;
pub mod endpoint;
pub mod server;

pub use client::{DiscoveredSession, list_live_sessions, resolve_target_endpoint, send_request};
pub use endpoint::{EndpointTarget, ProcessEndpoint, runtime_dir};
pub use server::{IpcServerGuard, PendingRpcRequest, bind_app_ipc_server, start_ipc_listener};

#[cfg(test)]
mod tests {
    use super::client::{list_live_sessions_in_dir, select_single_session, send_request};
    use super::endpoint::ProcessEndpoint;
    use super::server::start_ipc_listener;
    use crate::app::rpc::{RpcRequest, RpcResponse, SessionInfo};
    use std::fs;
    use std::thread;

    #[test]
    fn round_trips_requests_discovers_live_session_and_cleans_stale_endpoint() {
        let temp_dir = tempfile::tempdir().expect("create temp runtime dir");
        let live_pid = std::process::id();
        let endpoint = ProcessEndpoint::for_pid_in_dir(live_pid, temp_dir.path());
        let (guard, receiver) = start_ipc_listener(endpoint.clone()).expect("bind IPC listener");

        let stale_pid = live_pid.saturating_add(99_999);
        let stale_endpoint = ProcessEndpoint::for_pid_in_dir(stale_pid, temp_dir.path());
        fs::write(&stale_endpoint.display, b"").expect("create stale socket marker");

        let server_thread = thread::spawn(move || {
            while let Ok(pending) = receiver.recv_blocking() {
                let response = match pending.request {
                    RpcRequest::Ping => RpcResponse::ok(SessionInfo {
                        pid: live_pid,
                        version: "0.1.0".to_owned(),
                        active_title: "notes.md".to_owned(),
                        open_directory: None,
                        tab_count: 2,
                        active_tab_index: 1,
                    }),
                    RpcRequest::Focus => RpcResponse::ok(serde_json::json!({ "focused": true })),
                    _ => RpcResponse::error("unsupported", "not handled in test"),
                };
                if pending.reply.send_blocking(response).is_err() {
                    break;
                }
            }
        });

        let sessions = list_live_sessions_in_dir(temp_dir.path()).expect("discover sessions");
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].info.pid, live_pid);
        assert_eq!(sessions[0].info.active_title, "notes.md");
        assert!(
            !std::path::Path::new(&stale_endpoint.display).exists(),
            "stale socket should be removed during discovery"
        );

        let selected = select_single_session(sessions).expect("select unique session");
        assert_eq!(selected, endpoint);

        let focus_reply = send_request(&selected, &RpcRequest::Focus).expect("send focus");
        match focus_reply {
            RpcResponse::Ok { data } => assert_eq!(data["focused"], serde_json::json!(true)),
            RpcResponse::Error { code, message } => panic!("unexpected error {code}: {message}"),
        }

        drop(guard);
        server_thread.join().expect("join test server thread");

        #[cfg(not(windows))]
        assert!(
            !std::path::Path::new(&endpoint.display).exists(),
            "socket file should be removed when guard drops"
        );
    }
}
