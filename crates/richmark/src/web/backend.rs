//! Adapts browser callbacks to the Send storage interface without sharing JS handles with workers.

use crate::storage::{
    BoxFuture, DeleteMode, DirEntry, DirectoryBackend, EntryKind, EntryMetadata, ReadFileResult,
    Revision, StorageCapabilities, StorageError, StorageKind, StorageLocation, StorageMultiplicity,
    StorageResult, VfsPath, WalkEntry, WalkOptions, WatchCapability, WriteCondition, WriteResult,
    sort_dir_entries,
};
use gpui_kit::SharedString;
use js_sys::{Function, Promise, Reflect, Uint8Array};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::collections::{HashSet, VecDeque};
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};

#[derive(Clone)]
pub(super) struct HostBackend {
    location: StorageLocation,
    requests: async_channel::Sender<Request>,
}

struct Request {
    body: Value,
    bytes: Option<Vec<u8>>,
    reply: async_channel::Sender<StorageResult<Response>>,
}

struct Response {
    value: String,
    bytes: Option<Vec<u8>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    kind: EntryKind,
    size: u64,
    read_only: bool,
    revision: Option<String>,
}

impl From<Metadata> for EntryMetadata {
    fn from(metadata: Metadata) -> Self {
        Self {
            kind: metadata.kind,
            size: metadata.size,
            read_only: metadata.read_only,
            revision: metadata.revision.map(Revision),
            entry_id: None,
        }
    }
}

#[derive(Deserialize)]
struct ListedEntry {
    name: String,
    kind: EntryKind,
    size: u64,
}

#[derive(Deserialize)]
#[serde(tag = "status", rename_all = "camelCase")]
enum Written {
    Saved { revision: String },
    Conflict { revision: Option<String> },
    AlreadyExists,
}

impl HostBackend {
    pub(super) fn new(name: String, callback: Function) -> Self {
        let (requests, receiver) = async_channel::unbounded::<Request>();
        spawn_local(async move {
            while let Ok(request) = receiver.recv().await {
                let callback = callback.clone();
                spawn_local(async move {
                    let result = invoke(&callback, request.body, request.bytes).await;
                    if request.reply.try_send(result).is_err() {
                        log::debug!("richmark: host storage request was cancelled");
                    }
                });
            }
        });
        Self {
            location: StorageLocation::Host { id: name },
            requests,
        }
    }

    async fn request(&self, body: Value, bytes: Option<Vec<u8>>) -> StorageResult<Response> {
        let (reply, response) = async_channel::bounded(1);
        self.requests
            .send(Request { body, bytes, reply })
            .await
            .map_err(|_| StorageError::Offline)?;
        response.recv().await.map_err(|_| StorageError::Offline)?
    }

    async fn list(&self, path: &VfsPath) -> StorageResult<Vec<(DirEntry, u64)>> {
        let response = self
            .request(json!({ "operation":"list", "path": path }), None)
            .await?;
        let items: Vec<ListedEntry> = response.decode()?;
        let mut names = HashSet::new();
        items
            .into_iter()
            .map(|item| {
                let entry_path = path.join_segment(&item.name)?;
                if !names.insert(entry_path.clone()) {
                    return Err(StorageError::Io(format!(
                        "duplicate entry: {}",
                        entry_path.as_str()
                    )));
                }
                Ok((
                    DirEntry {
                        path: entry_path,
                        is_hidden: item.name.starts_with('.'),
                        name: item.name.into(),
                        kind: item.kind,
                        entry_id: None,
                    },
                    item.size,
                ))
            })
            .collect()
    }

    fn mutate(&self, body: Value) -> BoxFuture<'static, StorageResult<()>> {
        let backend = self.clone();
        Box::pin(async move {
            backend.request(body, None).await?;
            Ok(())
        })
    }
}

impl Response {
    fn decode<T: DeserializeOwned>(&self) -> StorageResult<T> {
        serde_json::from_str(&self.value)
            .map_err(|error| StorageError::Io(format!("invalid host response: {error}")))
    }
}

async fn invoke(
    callback: &Function,
    body: Value,
    bytes: Option<Vec<u8>>,
) -> StorageResult<Response> {
    let bytes = bytes.map_or(JsValue::UNDEFINED, |bytes| {
        Uint8Array::from(bytes.as_slice()).into()
    });
    let response = callback
        .call2(
            &JsValue::UNDEFINED,
            &JsValue::from_str(&body.to_string()),
            &bytes,
        )
        .map_err(provider_error)?;
    let value = JsFuture::from(Promise::resolve(&response))
        .await
        .map_err(provider_error)?;
    let json = Reflect::get(&value, &JsValue::from_str("value"))
        .map_err(provider_error)?
        .as_string()
        .ok_or_else(|| StorageError::Io("missing host response".to_owned()))?;
    let bytes = Reflect::get(&value, &JsValue::from_str("bytes")).map_err(provider_error)?;
    let bytes = if bytes.is_undefined() {
        None
    } else {
        Some(
            bytes
                .dyn_into::<Uint8Array>()
                .map_err(|_| StorageError::Io("expected host file bytes as Uint8Array".to_owned()))?
                .to_vec(),
        )
    };
    Ok(Response { value: json, bytes })
}

fn provider_error(error: JsValue) -> StorageError {
    let message = error
        .as_string()
        .or_else(|| {
            error
                .dyn_ref::<js_sys::Error>()
                .map(|error| String::from(error.message()))
        })
        .unwrap_or_else(|| "host storage request failed".to_owned());
    StorageError::Io(message)
}

impl DirectoryBackend for HostBackend {
    fn location(&self) -> &StorageLocation {
        &self.location
    }

    fn display_name(&self) -> SharedString {
        self.location.default_display_name()
    }

    fn capabilities(&self) -> StorageCapabilities {
        StorageCapabilities {
            kind: StorageKind::Host,
            multiplicity: StorageMultiplicity::Configured,
            watch: WatchCapability::ManualOnly,
            supports_read_only_detection: true,
            is_remote: true,
            ..StorageCapabilities::memory()
        }
    }

    fn list_dir(&self, path: &VfsPath) -> BoxFuture<'static, StorageResult<Vec<DirEntry>>> {
        let backend = self.clone();
        let path = path.clone();
        Box::pin(async move {
            let mut entries: Vec<_> = backend
                .list(&path)
                .await?
                .into_iter()
                .map(|(entry, _)| entry)
                .collect();
            sort_dir_entries(&mut entries);
            Ok(entries)
        })
    }

    fn walk_entries(
        &self,
        options: WalkOptions,
    ) -> BoxFuture<'static, StorageResult<Vec<WalkEntry>>> {
        let backend = self.clone();
        Box::pin(async move {
            let mut entries = Vec::new();
            let mut pending = VecDeque::from([VfsPath::root()]);
            while entries.len() < options.max_entries {
                let Some(path) = pending.pop_front() else {
                    break;
                };
                for (entry, size) in backend.list(&path).await? {
                    if (options.skip_hidden && entry.is_hidden)
                        || (entry.kind == EntryKind::Directory
                            && options.skip_dir_names.contains(&entry.name.as_ref()))
                    {
                        continue;
                    }
                    if entry.kind == EntryKind::Directory {
                        pending.push_back(entry.path.clone());
                    }
                    entries.push(WalkEntry {
                        path: entry.path,
                        kind: entry.kind,
                        size,
                    });
                    if entries.len() == options.max_entries {
                        return Ok(entries);
                    }
                }
            }
            Ok(entries)
        })
    }

    fn stat(&self, path: &VfsPath) -> BoxFuture<'static, StorageResult<EntryMetadata>> {
        let backend = self.clone();
        let path = path.clone();
        Box::pin(async move {
            let request = json!({ "operation":"stat", "path":path });
            let metadata: Option<Metadata> = backend.request(request, None).await?.decode()?;
            metadata
                .map(EntryMetadata::from)
                .ok_or(StorageError::NotFound(path))
        })
    }

    fn read_file(&self, path: &VfsPath) -> BoxFuture<'static, StorageResult<ReadFileResult>> {
        let backend = self.clone();
        let request = json!({ "operation":"read", "path": path });
        Box::pin(async move {
            let response = backend.request(request, None).await?;
            let metadata: Metadata = response.decode()?;
            if metadata.kind != EntryKind::File {
                return Err(StorageError::Io(
                    "host read did not return a file".to_owned(),
                ));
            }
            if !metadata.read_only && metadata.revision.as_ref().is_none_or(String::is_empty) {
                return Err(StorageError::Io(
                    "writable book files must have a revision".to_owned(),
                ));
            }
            let bytes = response
                .bytes
                .ok_or_else(|| StorageError::Io("missing host file bytes".to_owned()))?;
            Ok(ReadFileResult {
                bytes,
                metadata: metadata.into(),
            })
        })
    }

    fn write_file(
        &self,
        path: &VfsPath,
        bytes: Vec<u8>,
        condition: WriteCondition,
    ) -> BoxFuture<'static, StorageResult<WriteResult>> {
        let backend = self.clone();
        let path = path.clone();
        Box::pin(async move {
            let condition = match condition {
                WriteCondition::IfRevisionMatches(Revision(revision)) => {
                    json!({ "kind":"revision", "revision":revision })
                }
                WriteCondition::CreateNew => json!({ "kind":"createNew" }),
                _ => {
                    return Err(StorageError::Unsupported(
                        "host writes require a revision or create-new condition",
                    ));
                }
            };
            let response = backend
                .request(
                    json!({ "operation":"write", "path":path, "condition":condition }),
                    Some(bytes),
                )
                .await?;
            match response.decode()? {
                Written::Saved { revision } if !revision.is_empty() => Ok(WriteResult {
                    revision: Some(Revision(revision)),
                    unchanged: false,
                }),
                Written::Saved { .. } => Err(StorageError::Io(
                    "host write did not return a revision".to_owned(),
                )),
                Written::AlreadyExists => Err(StorageError::AlreadyExists(path)),
                Written::Conflict { revision } => Err(StorageError::Conflict {
                    path,
                    current_bytes: response.bytes,
                    current_revision: revision.map(Revision),
                }),
            }
        })
    }

    fn create_dir(&self, path: &VfsPath, recursive: bool) -> BoxFuture<'static, StorageResult<()>> {
        self.mutate(json!({ "operation":"createDirectory", "path":path, "recursive":recursive }))
    }

    fn rename(&self, from: &VfsPath, to: &VfsPath) -> BoxFuture<'static, StorageResult<()>> {
        self.mutate(json!({ "operation":"rename", "from":from, "to":to }))
    }

    fn copy_file(&self, from: &VfsPath, to: &VfsPath) -> BoxFuture<'static, StorageResult<()>> {
        self.mutate(json!({ "operation":"copy", "from":from, "to":to }))
    }

    fn delete(&self, path: &VfsPath, _mode: DeleteMode) -> BoxFuture<'static, StorageResult<()>> {
        self.mutate(json!({ "operation":"delete", "path":path }))
    }
}
