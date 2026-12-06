//! In-process local IPC server bridging per-process connections to the GPUI foreground thread.

use super::endpoint::ProcessEndpoint;
use crate::RichmarkApp;
use crate::app::rpc::{RpcRequest, RpcResponse, execute_rpc_request};
use gpui_kit::{AnyWindowHandle, App, AppContext as _, Entity, Task};
use interprocess::local_socket::{ListenerOptions, Stream, prelude::*};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};

/// Maximum UTF-8 JSON request line accepted from an IPC client (16 MiB).
pub const MAX_RPC_LINE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_CONCURRENT_CLIENTS: usize = 16;
const REQUEST_QUEUE_CAPACITY: usize = 64;

/// A decoded RPC request waiting to be executed on the application foreground thread.
pub struct PendingRpcRequest {
    pub request: RpcRequest,
    pub reply: async_channel::Sender<RpcResponse>,
}

/// Lifecycle guard that owns the background IPC listener thread and cleans up the endpoint on drop.
pub struct IpcServerGuard {
    endpoint: ProcessEndpoint,
    shutdown: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
}

impl IpcServerGuard {
    /// Returns the per-process endpoint this server is listening on.
    pub fn endpoint(&self) -> &ProcessEndpoint {
        &self.endpoint
    }
}

impl Drop for IpcServerGuard {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        if let Ok(name) = self.endpoint.to_socket_name() {
            // Wake the blocking accept loop so the thread exits promptly without polling.
            match Stream::connect(name) {
                Ok(_stream) => {}
                Err(_error) => {}
            }
        }
        if let Some(handle) = self.accept_thread.take()
            && let Err(error) = handle.join()
        {
            eprintln!("richmark: IPC listener thread panicked during shutdown: {error:?}");
        }
        self.endpoint.cleanup();
    }
}

/// Binds a local socket listener on `endpoint` and returns the guard plus incoming request receiver.
pub fn start_ipc_listener(
    endpoint: ProcessEndpoint,
) -> Result<(IpcServerGuard, async_channel::Receiver<PendingRpcRequest>), String> {
    endpoint.prepare_for_bind()?;
    let socket_name = endpoint.to_socket_name()?;
    let listener = ListenerOptions::new()
        .name(socket_name)
        .create_sync()
        .map_err(|error| {
            endpoint.cleanup();
            format!(
                "failed to bind IPC endpoint '{}': {error}",
                endpoint.display
            )
        })?;

    let (request_sender, request_receiver) =
        async_channel::bounded::<PendingRpcRequest>(REQUEST_QUEUE_CAPACITY);
    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_for_thread = Arc::clone(&shutdown);
    let active_clients = Arc::new(AtomicUsize::new(0));

    let accept_thread = thread::Builder::new()
        .name("richmark-ipc".to_owned())
        .spawn(move || {
            for connection in listener.incoming() {
                if shutdown_for_thread.load(Ordering::SeqCst) {
                    break;
                }
                let stream = match connection {
                    Ok(stream) => stream,
                    Err(error) => {
                        if !shutdown_for_thread.load(Ordering::SeqCst) {
                            eprintln!("richmark: IPC accept error: {error}");
                        }
                        continue;
                    }
                };

                let previous = active_clients.fetch_add(1, Ordering::AcqRel);
                if previous >= MAX_CONCURRENT_CLIENTS {
                    active_clients.fetch_sub(1, Ordering::AcqRel);
                    let mut stream = stream;
                    write_response(
                        &mut stream,
                        &RpcResponse::error(
                            "too_many_clients",
                            "too many concurrent IPC clients connected",
                        ),
                    );
                    continue;
                }

                let sender = request_sender.clone();
                let clients_counter = Arc::clone(&active_clients);
                let spawn_result = thread::Builder::new()
                    .name("richmark-ipc-client".to_owned())
                    .spawn(move || {
                        handle_client_stream(stream, &sender);
                        clients_counter.fetch_sub(1, Ordering::AcqRel);
                    });
                if let Err(error) = spawn_result {
                    active_clients.fetch_sub(1, Ordering::AcqRel);
                    eprintln!("richmark: failed to spawn IPC client thread: {error}");
                }
            }
        })
        .map_err(|error| {
            endpoint.cleanup();
            format!("failed to spawn IPC listener thread: {error}")
        })?;

    Ok((
        IpcServerGuard {
            endpoint,
            shutdown,
            accept_thread: Some(accept_thread),
        },
        request_receiver,
    ))
}

/// Starts the per-process IPC server and spawns the GPUI foreground task that serves requests.
pub fn bind_app_ipc_server(
    window: AnyWindowHandle,
    app: Entity<RichmarkApp>,
    context: &mut App,
) -> Result<(IpcServerGuard, Task<()>), String> {
    let endpoint = ProcessEndpoint::for_current_process()?;
    let (guard, receiver) = start_ipc_listener(endpoint)?;

    let task = context.spawn(async move |async_app| {
        while let Ok(pending) = receiver.recv().await {
            let mut pending_request = Some(pending.request);
            let update_result = async_app.update_window(window, |_root, window, application| {
                let Some(request) = pending_request.take() else {
                    return RpcResponse::error("internal_error", "missing RPC request payload");
                };
                app.update(application, |app, view_context| {
                    execute_rpc_request(request, app, window, view_context)
                })
            });

            let response = match update_result {
                Ok(response) => response,
                Err(error) => RpcResponse::error(
                    "window_unavailable",
                    format!("Richmark window is no longer available: {error}"),
                ),
            };
            if let Err(error) = pending.reply.send(response).await {
                eprintln!("richmark: IPC client disconnected before response: {error}");
            }
        }
    });

    Ok((guard, task))
}

fn handle_client_stream(stream: Stream, request_sender: &async_channel::Sender<PendingRpcRequest>) {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let read_result = (&mut reader)
        .take(MAX_RPC_LINE_BYTES + 1)
        .read_line(&mut line);
    let mut stream = reader.into_inner();

    let response = match read_result {
        Ok(0) => return,
        Ok(bytes_read) if (bytes_read as u64) > MAX_RPC_LINE_BYTES => RpcResponse::error(
            "request_too_large",
            format!("RPC request exceeded {MAX_RPC_LINE_BYTES} byte limit"),
        ),
        Ok(_) => match serde_json::from_str::<RpcRequest>(line.trim()) {
            Ok(request) => dispatch_to_foreground(request, request_sender),
            Err(error) => {
                RpcResponse::error("invalid_request", format!("malformed RPC JSON: {error}"))
            }
        },
        Err(error) => RpcResponse::error("read_error", format!("failed to read request: {error}")),
    };

    write_response(&mut stream, &response);
}

fn dispatch_to_foreground(
    request: RpcRequest,
    request_sender: &async_channel::Sender<PendingRpcRequest>,
) -> RpcResponse {
    let (reply_sender, reply_receiver) = async_channel::bounded::<RpcResponse>(1);
    if let Err(error) = request_sender.send_blocking(PendingRpcRequest {
        request,
        reply: reply_sender,
    }) {
        return RpcResponse::error(
            "server_shutting_down",
            format!("Richmark session is shutting down: {error}"),
        );
    }

    match reply_receiver.recv_blocking() {
        Ok(response) => response,
        Err(error) => RpcResponse::error(
            "no_response",
            format!("Richmark session closed before replying: {error}"),
        ),
    }
}

fn write_response(stream: &mut Stream, response: &RpcResponse) {
    let encoded = match serde_json::to_string(response) {
        Ok(json) => json,
        Err(error) => {
            eprintln!("richmark: failed to encode IPC response: {error}");
            return;
        }
    };
    if let Err(error) = writeln!(stream, "{encoded}") {
        eprintln!("richmark: failed to write IPC response: {error}");
        return;
    }
    if let Err(error) = stream.flush() {
        eprintln!("richmark: failed to flush IPC response: {error}");
    }
}
