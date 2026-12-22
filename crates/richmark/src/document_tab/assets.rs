//! Document image [`AssetProvider`] for Richmark tabs across native desktop, WebStorage VFS,
//! and future remote [`crate::storage::DirectoryBackend`] workspaces.

use crate::book::BookIndexHandle;
use crate::markdown::codec::decode_wikilink_image_asset_id;
use crate::storage::{
    ActiveDirectoryHandle, DirectoryBackend, DocumentLocation, StorageError, VfsPath,
};
#[cfg(not(target_family = "wasm"))]
use gpui_rich::gpui::asset::INITIAL_PROBE_BYTES;
use gpui_rich::gpui::asset::{
    AssetProvider, ImageAssetData, ImageAssetError, ImageDimensions, infer_image_format,
    infer_image_format_from_bytes, infer_image_format_from_media_type,
    probe_image_dimensions_from_bytes,
};
use gpui_rich::model::inline::ImageAssetId;
use std::future::Future;
#[cfg(not(target_family = "wasm"))]
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

/// Resolves linked inline images for a Richmark document tab across HTTP(S), active directory
/// storage backends (Native, WebStorage VFS, Memory, future remote), and standalone native files.
pub(crate) struct RichmarkAssetProvider {
    document_location: Option<DocumentLocation>,
    book_index: BookIndexHandle,
    active_directory: ActiveDirectoryHandle,
}

impl RichmarkAssetProvider {
    /// Creates an asset provider rooted at a standalone native document path (for tests/standalone).
    #[allow(dead_code)]
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn for_document_path(document_path: Option<&Path>) -> Self {
        Self::for_document_with_context(
            document_path.map(|path| DocumentLocation::standalone_native(path.to_path_buf())),
            BookIndexHandle::new(),
            ActiveDirectoryHandle::new(),
        )
    }

    /// Creates an asset provider wired to the document location, active book index, and mounted
    /// directory backend.
    pub(crate) fn for_document_with_context(
        document_location: Option<DocumentLocation>,
        book_index: BookIndexHandle,
        active_directory: ActiveDirectoryHandle,
    ) -> Self {
        Self {
            document_location,
            book_index,
            active_directory,
        }
    }

    fn resolve_backend_asset(
        &self,
        asset_id: &ImageAssetId,
    ) -> Option<(Arc<dyn DirectoryBackend>, VfsPath)> {
        let backend = self.active_directory.get()?;
        let active_vfs = self
            .document_location
            .as_ref()
            .and_then(|loc| loc.relative_to(backend.location()));

        if let Some(wiki_target) = decode_wikilink_image_asset_id(asset_id.as_str()) {
            if let Some(index) = self.book_index.get()
                && let Some(entry) = index.resolve_wikilink_image(wiki_target, active_vfs.as_ref())
            {
                return Some((backend, entry.path.clone()));
            }
            let cleaned = strip_query_and_fragment(wiki_target);
            if let Some(resolved) = resolve_vfs_image_path(cleaned, active_vfs.as_ref()) {
                return Some((backend, resolved));
            }
            return None;
        }

        let raw = asset_id.as_str().trim();
        if is_http_url(raw) || has_uri_scheme(raw) {
            return None;
        }
        let cleaned = percent_decode(strip_query_and_fragment(raw));
        let vfs_path = resolve_vfs_image_path(&cleaned, active_vfs.as_ref())?;
        Some((backend, vfs_path))
    }

    #[cfg(not(target_family = "wasm"))]
    fn standalone_native_base_dir(&self) -> PathBuf {
        self.document_location
            .as_ref()
            .and_then(DocumentLocation::native_path)
            .and_then(|path| {
                path.parent()
                    .filter(|dir| !dir.as_os_str().is_empty())
                    .map(Path::to_path_buf)
            })
            .or_else(|| {
                self.active_directory
                    .location()
                    .and_then(|loc| loc.native_root().map(Path::to_path_buf))
            })
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default()
    }
}

fn resolve_vfs_image_path(cleaned_target: &str, active_vfs: Option<&VfsPath>) -> Option<VfsPath> {
    let trimmed = cleaned_target.trim().replace('\\', "/");
    if trimmed.is_empty() {
        return None;
    }
    if let Some(stripped) = trimmed.strip_prefix('/') {
        return VfsPath::parse(stripped.trim_matches('/'))
            .ok()
            .filter(|path| !path.is_root());
    }
    if let Some(doc_vfs) = active_vfs {
        return doc_vfs.resolve_relative_link(&trimmed);
    }
    VfsPath::parse_user_input(&trimmed)
        .ok()
        .filter(|path| !path.is_root())
}

fn strip_query_and_fragment(raw: &str) -> &str {
    raw.split(['?', '#']).next().unwrap_or(raw).trim()
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && let Some(hex) = bytes.get(index + 1..index + 3)
            && let (Some(high), Some(low)) = (hex_nibble(hex[0]), hex_nibble(hex[1]))
        {
            decoded.push((high << 4) | low);
            index += 3;
            continue;
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(decoded).unwrap_or_else(|_| input.to_owned())
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn is_http_url(value: &str) -> bool {
    let trimmed = value.trim();
    trimmed
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
        || trimmed
            .get(..8)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
}

fn has_uri_scheme(value: &str) -> bool {
    let Some((scheme, rest)) = value.split_once(':') else {
        return false;
    };
    !scheme.is_empty()
        && !rest.is_empty()
        && scheme
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
}

async fn load_image_from_backend(
    backend: Arc<dyn DirectoryBackend>,
    vfs_path: VfsPath,
    asset_id: ImageAssetId,
) -> Result<ImageAssetData, ImageAssetError> {
    let read = backend
        .read_file(&vfs_path)
        .await
        .map_err(|error| match error {
            StorageError::NotFound(_) => ImageAssetError::not_found(asset_id.clone()),
            other => ImageAssetError::provider(asset_id.clone(), other.to_string()),
        })?;
    let format = infer_image_format_from_bytes(&read.bytes)
        .or_else(|| infer_image_format(vfs_path.as_str()))
        .ok_or_else(|| {
            ImageAssetError::decode(
                asset_id,
                format!("unsupported image format for '{}'", vfs_path.as_str()),
            )
        })?;
    Ok(ImageAssetData::encoded(format, read.bytes))
}

async fn probe_dimensions_from_backend(
    backend: Arc<dyn DirectoryBackend>,
    vfs_path: VfsPath,
    asset_id: ImageAssetId,
) -> Result<Option<ImageDimensions>, ImageAssetError> {
    let read = backend
        .read_file(&vfs_path)
        .await
        .map_err(|error| match error {
            StorageError::NotFound(_) => ImageAssetError::not_found(asset_id.clone()),
            other => ImageAssetError::provider(asset_id.clone(), other.to_string()),
        })?;
    let format_hint = infer_image_format_from_bytes(&read.bytes)
        .or_else(|| infer_image_format(vfs_path.as_str()));
    Ok(probe_image_dimensions_from_bytes(format_hint, &read.bytes))
}

#[cfg(not(target_family = "wasm"))]
fn http_fetch_agent() -> &'static ureq::Agent {
    use std::sync::OnceLock;
    use std::time::Duration;

    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(15)))
            .build();
        ureq::Agent::new_with_config(config)
    })
}

#[cfg(not(target_family = "wasm"))]
fn http_probe_agent() -> &'static ureq::Agent {
    use std::sync::OnceLock;
    use std::time::Duration;

    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(10)))
            .build();
        ureq::Agent::new_with_config(config)
    })
}

#[cfg(not(target_family = "wasm"))]
fn spawn_blocking_result<T: Send + 'static>(
    asset_id: ImageAssetId,
    work: impl FnOnce() -> Result<T, ImageAssetError> + Send + 'static,
) -> Pin<Box<dyn Future<Output = Result<T, ImageAssetError>> + Send + 'static>> {
    let (sender, receiver) = async_channel::bounded(1);
    if let Err(error) = std::thread::Builder::new()
        .name("richmark-http-asset".to_owned())
        .spawn(move || {
            let result = work();
            if sender.send_blocking(result).is_err() {
                // Caller dropped the image future before the fetch completed.
            }
        })
    {
        return Box::pin(async move {
            Err(ImageAssetError::provider_with_cause(
                asset_id,
                format!("failed to spawn HTTP asset thread: {error}"),
                error,
            ))
        });
    }
    Box::pin(async move {
        receiver.recv().await.unwrap_or_else(|_| {
            Err(ImageAssetError::provider(
                asset_id,
                "HTTP asset worker cancelled",
            ))
        })
    })
}

#[cfg(not(target_family = "wasm"))]
fn fetch_http_image(asset_id: &ImageAssetId, url: &str) -> Result<ImageAssetData, ImageAssetError> {
    const MAX_REMOTE_IMAGE_BYTES: u64 = 20 * 1024 * 1024;

    let agent = http_fetch_agent();
    let response = agent.get(url).call().map_err(|error| match error {
        ureq::Error::StatusCode(404) => ImageAssetError::not_found(asset_id.clone()),
        ureq::Error::StatusCode(code) => {
            ImageAssetError::provider(asset_id.clone(), format!("HTTP {code}"))
        }
        other => ImageAssetError::provider_with_cause(
            asset_id.clone(),
            format!("HTTP request failed: {other}"),
            other,
        ),
    })?;

    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);

    let bytes = response
        .into_body()
        .with_config()
        .limit(MAX_REMOTE_IMAGE_BYTES)
        .read_to_vec()
        .map_err(|error| {
            ImageAssetError::provider_with_cause(
                asset_id.clone(),
                format!("failed to read HTTP response body: {error}"),
                error,
            )
        })?;

    let Some(format) = infer_image_format_from_bytes(&bytes)
        .or_else(|| {
            content_type
                .as_deref()
                .and_then(infer_image_format_from_media_type)
        })
        .or_else(|| infer_image_format(url))
    else {
        return Err(ImageAssetError::decode(
            asset_id.clone(),
            format!("unsupported image format for '{url}'"),
        ));
    };

    Ok(ImageAssetData::encoded(format, bytes))
}

#[cfg(not(target_family = "wasm"))]
fn probe_http_image_dimensions(
    asset_id: &ImageAssetId,
    url: &str,
) -> Result<Option<ImageDimensions>, ImageAssetError> {
    use std::io::Read as _;

    const EXPANDED_PROBE_BYTES: usize = 256 * 1024;

    let agent = http_probe_agent();
    let fetch_prefix = |range_end: Option<usize>,
                        max_read: usize|
     -> Result<(u16, Option<String>, Vec<u8>), ImageAssetError> {
        let mut request = agent.get(url);
        if let Some(end) = range_end {
            request = request.header("Range", &format!("bytes=0-{end}"));
        }
        let response = request.call().map_err(|error| match error {
            ureq::Error::StatusCode(404) => ImageAssetError::not_found(asset_id.clone()),
            ureq::Error::StatusCode(code) => {
                ImageAssetError::provider(asset_id.clone(), format!("HTTP {code}"))
            }
            other => ImageAssetError::provider_with_cause(
                asset_id.clone(),
                format!("HTTP dimension probe failed: {other}"),
                other,
            ),
        })?;
        let status = response.status().as_u16();
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let mut bytes = Vec::with_capacity(max_read.min(16 * 1024));
        response
            .into_body()
            .into_reader()
            .take(max_read as u64)
            .read_to_end(&mut bytes)
            .map_err(|error| {
                ImageAssetError::provider_with_cause(
                    asset_id.clone(),
                    format!("failed to read HTTP probe prefix: {error}"),
                    error,
                )
            })?;
        Ok((status, content_type, bytes))
    };

    let (status, content_type, bytes) = match fetch_prefix(
        Some(INITIAL_PROBE_BYTES.saturating_sub(1)),
        INITIAL_PROBE_BYTES,
    ) {
        Ok(result) => result,
        Err(ImageAssetError::Provider { message, .. }) if message == "HTTP 416" => {
            fetch_prefix(None, INITIAL_PROBE_BYTES)?
        }
        Err(error) => return Err(error),
    };

    let format_hint = content_type
        .as_deref()
        .and_then(infer_image_format_from_media_type)
        .or_else(|| infer_image_format(url));

    if let Some(dimensions) = probe_image_dimensions_from_bytes(format_hint, &bytes) {
        return Ok(Some(dimensions));
    }

    if bytes.len() >= INITIAL_PROBE_BYTES {
        let range = (status == 206).then_some(EXPANDED_PROBE_BYTES.saturating_sub(1));
        if let Ok((_, expanded_type, expanded_bytes)) = fetch_prefix(range, EXPANDED_PROBE_BYTES) {
            let expanded_hint = expanded_type
                .as_deref()
                .and_then(infer_image_format_from_media_type)
                .or(format_hint);
            return Ok(probe_image_dimensions_from_bytes(
                expanded_hint,
                &expanded_bytes,
            ));
        }
    }

    Ok(None)
}

#[cfg(target_family = "wasm")]
async fn fetch_web_image(
    asset_id: &ImageAssetId,
    url: &str,
) -> Result<ImageAssetData, ImageAssetError> {
    use wasm_bindgen::JsCast as _;

    let Some(window) = web_sys::window() else {
        return Err(ImageAssetError::provider(
            asset_id.clone(),
            "browser window is unavailable",
        ));
    };

    let response_value = wasm_bindgen_futures::JsFuture::from(window.fetch_with_str(url))
        .await
        .map_err(|error| {
            ImageAssetError::provider(asset_id.clone(), format!("fetch failed: {error:?}"))
        })?;
    let response: web_sys::Response = response_value.dyn_into().map_err(|_| {
        ImageAssetError::provider(asset_id.clone(), "fetch did not return a Response")
    })?;

    if !response.ok() {
        let status = response.status();
        return Err(if status == 404 {
            ImageAssetError::not_found(asset_id.clone())
        } else {
            ImageAssetError::provider(asset_id.clone(), format!("HTTP {status}"))
        });
    }

    let content_type = response.headers().get("content-type").ok().flatten();
    let buffer_promise = response.array_buffer().map_err(|error| {
        ImageAssetError::provider(
            asset_id.clone(),
            format!("failed to read response buffer: {error:?}"),
        )
    })?;
    let buffer = wasm_bindgen_futures::JsFuture::from(buffer_promise)
        .await
        .map_err(|error| {
            ImageAssetError::provider(
                asset_id.clone(),
                format!("failed to resolve response buffer: {error:?}"),
            )
        })?;
    let bytes = js_sys::Uint8Array::new(&buffer).to_vec();

    let Some(format) = infer_image_format_from_bytes(&bytes)
        .or_else(|| {
            content_type
                .as_deref()
                .and_then(infer_image_format_from_media_type)
        })
        .or_else(|| infer_image_format(url))
    else {
        return Err(ImageAssetError::decode(
            asset_id.clone(),
            format!("unsupported image format for '{url}'"),
        ));
    };

    Ok(ImageAssetData::encoded(format, bytes))
}

impl AssetProvider for RichmarkAssetProvider {
    fn load_image(
        &self,
        asset_id: &ImageAssetId,
    ) -> Pin<Box<dyn Future<Output = Result<ImageAssetData, ImageAssetError>> + Send + 'static>>
    {
        let raw = asset_id.as_str().trim();
        let unwrapped = decode_wikilink_image_asset_id(raw).unwrap_or(raw).trim();

        if is_http_url(unwrapped) {
            #[cfg(not(target_family = "wasm"))]
            {
                let requested_id = asset_id.clone();
                let fallback_id = asset_id.clone();
                let url = unwrapped.to_owned();
                return spawn_blocking_result(fallback_id, move || {
                    fetch_http_image(&requested_id, &url)
                });
            }
            #[cfg(target_family = "wasm")]
            {
                let (sender, receiver) = async_channel::bounded(1);
                let requested_id = asset_id.clone();
                let fallback_id = asset_id.clone();
                let url = unwrapped.to_owned();
                wasm_bindgen_futures::spawn_local(async move {
                    let result = fetch_web_image(&requested_id, &url).await;
                    if sender.send(result).await.is_err() {
                        // Caller dropped the image future before the fetch completed.
                    }
                });
                return Box::pin(async move {
                    receiver.recv().await.unwrap_or_else(|_| {
                        Err(ImageAssetError::provider(
                            fallback_id,
                            "browser image fetch cancelled",
                        ))
                    })
                });
            }
        }

        if let Some((backend, vfs_path)) = self.resolve_backend_asset(asset_id) {
            let requested_id = asset_id.clone();
            return Box::pin(load_image_from_backend(backend, vfs_path, requested_id));
        }

        #[cfg(not(target_family = "wasm"))]
        {
            let base_dir = self.standalone_native_base_dir();
            let resolved_id = decode_wikilink_image_asset_id(raw)
                .and_then(|target| ImageAssetId::new(target).ok())
                .unwrap_or_else(|| asset_id.clone());
            gpui_rich::gpui::asset::FileAssetProvider::new(base_dir).load_image(&resolved_id)
        }

        #[cfg(target_family = "wasm")]
        {
            if unwrapped
                .get(..7)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file://"))
            {
                let requested_id = asset_id.clone();
                return Box::pin(async move {
                    Err(ImageAssetError::provider(
                        requested_id,
                        "local file:// URLs cannot be loaded in the browser",
                    ))
                });
            }
            if decode_wikilink_image_asset_id(raw).is_some() {
                let requested_id = asset_id.clone();
                return Box::pin(async move { Err(ImageAssetError::not_found(requested_id)) });
            }
            let (sender, receiver) = async_channel::bounded(1);
            let requested_id = asset_id.clone();
            let fallback_id = asset_id.clone();
            let url = unwrapped.to_owned();
            wasm_bindgen_futures::spawn_local(async move {
                let result = fetch_web_image(&requested_id, &url).await;
                if sender.send(result).await.is_err() {
                    // Caller dropped the image future before the fetch completed.
                }
            });
            Box::pin(async move {
                receiver.recv().await.unwrap_or_else(|_| {
                    Err(ImageAssetError::provider(
                        fallback_id,
                        "browser image fetch cancelled",
                    ))
                })
            })
        }
    }

    fn probe_image_dimensions(
        &self,
        asset_id: &ImageAssetId,
    ) -> Pin<
        Box<dyn Future<Output = Result<Option<ImageDimensions>, ImageAssetError>> + Send + 'static>,
    > {
        let raw = asset_id.as_str().trim();
        let unwrapped = decode_wikilink_image_asset_id(raw).unwrap_or(raw).trim();

        if is_http_url(unwrapped) {
            #[cfg(not(target_family = "wasm"))]
            {
                let requested_id = asset_id.clone();
                let fallback_id = asset_id.clone();
                let url = unwrapped.to_owned();
                return spawn_blocking_result(fallback_id, move || {
                    probe_http_image_dimensions(&requested_id, &url)
                });
            }
            #[cfg(target_family = "wasm")]
            {
                let load_future = self.load_image(asset_id);
                return Box::pin(async move {
                    match load_future.await? {
                        ImageAssetData::Encoded { format, bytes } => {
                            Ok(probe_image_dimensions_from_bytes(Some(format), &bytes))
                        }
                        ImageAssetData::Decoded(image) => {
                            let native = image.size(0);
                            Ok(ImageDimensions::new(
                                native.width.0 as f32,
                                native.height.0 as f32,
                            ))
                        }
                    }
                });
            }
        }

        if let Some((backend, vfs_path)) = self.resolve_backend_asset(asset_id) {
            let requested_id = asset_id.clone();
            return Box::pin(probe_dimensions_from_backend(
                backend,
                vfs_path,
                requested_id,
            ));
        }

        #[cfg(not(target_family = "wasm"))]
        {
            let base_dir = self.standalone_native_base_dir();
            let resolved_id = decode_wikilink_image_asset_id(raw)
                .and_then(|target| ImageAssetId::new(target).ok())
                .unwrap_or_else(|| asset_id.clone());
            gpui_rich::gpui::asset::FileAssetProvider::new(base_dir)
                .probe_image_dimensions(&resolved_id)
        }

        #[cfg(target_family = "wasm")]
        {
            let load_future = self.load_image(asset_id);
            Box::pin(async move {
                match load_future.await? {
                    ImageAssetData::Encoded { format, bytes } => {
                        Ok(probe_image_dimensions_from_bytes(Some(format), &bytes))
                    }
                    ImageAssetData::Decoded(image) => {
                        let native = image.size(0);
                        Ok(ImageDimensions::new(
                            native.width.0 as f32,
                            native.height.0 as f32,
                        ))
                    }
                }
            })
        }
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use crate::book::BookIndex;
    use crate::markdown::codec::encode_wikilink_image_asset_id;
    use crate::storage::MemoryDirectoryBackend;
    use gpui_kit::ImageFormat;
    use std::task::{Context, Poll, Waker};

    fn poll_ready<T>(mut future: Pin<Box<dyn Future<Output = T> + Send>>) -> T {
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        loop {
            match future.as_mut().poll(&mut context) {
                Poll::Ready(value) => return value,
                Poll::Pending => std::thread::sleep(std::time::Duration::from_millis(1)),
            }
        }
    }

    #[test]
    fn resolves_relative_percent_encoded_and_extensionless_images() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let images_dir = temp_dir.path().join("images");
        std::fs::create_dir_all(&images_dir).expect("create images dir");

        let png_bytes = b"\x89PNG\r\n\x1a\nfake-png-body";
        std::fs::write(images_dir.join("my photo.png"), png_bytes).expect("write spaced image");
        std::fs::write(images_dir.join("raw-asset"), png_bytes).expect("write extensionless image");

        let doc_path = temp_dir.path().join("notes.md");
        let provider = RichmarkAssetProvider::for_document_path(Some(&doc_path));

        let spaced_id = ImageAssetId::new("images/my%20photo.png?v=1").expect("spaced asset id");
        match poll_ready(provider.load_image(&spaced_id)).expect("load spaced image") {
            ImageAssetData::Encoded { format, bytes } => {
                assert_eq!(format, ImageFormat::Png);
                assert_eq!(bytes, png_bytes);
            }
            ImageAssetData::Decoded(_) => panic!("expected encoded bytes"),
        }

        let extensionless_id = ImageAssetId::new("images/raw-asset").expect("extensionless id");
        match poll_ready(provider.load_image(&extensionless_id)).expect("load extensionless image")
        {
            ImageAssetData::Encoded { format, bytes } => {
                assert_eq!(format, ImageFormat::Png);
                assert_eq!(bytes, png_bytes);
            }
            ImageAssetData::Decoded(_) => panic!("expected encoded bytes"),
        }

        let missing_id = ImageAssetId::new("images/missing.png").expect("missing asset id");
        assert!(matches!(
            poll_ready(provider.load_image(&missing_id)),
            Err(ImageAssetError::NotFound { .. })
        ));
    }

    #[test]
    fn resolves_vfs_relative_and_wikilink_images_from_active_backend() {
        let mut png_header = Vec::new();
        png_header.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        png_header.extend_from_slice(&13u32.to_be_bytes());
        png_header.extend_from_slice(b"IHDR");
        png_header.extend_from_slice(&320u32.to_be_bytes());
        png_header.extend_from_slice(&160u32.to_be_bytes());

        let memory = Arc::new(MemoryDirectoryBackend::new("vfs-assets"));
        let image_path = VfsPath::parse("assets/diagram.png").unwrap();
        let note_path = VfsPath::parse("chapters/intro.md").unwrap();
        memory.seed_file(&image_path, png_header.clone()).unwrap();
        memory.seed_file(&note_path, "# Intro\n").unwrap();

        let active_dir = ActiveDirectoryHandle::new();
        active_dir.set(Some(Arc::clone(&memory) as Arc<dyn DirectoryBackend>));

        let book_index = BookIndexHandle::new();
        let index = BookIndex::from_sources_with_images(
            memory.location().clone(),
            vec![(note_path.clone(), "# Intro\n".to_owned())],
            vec![image_path],
        );
        book_index.set(Some(Arc::new(index)));

        let doc_loc = DocumentLocation::entry(memory.location().clone(), note_path);
        let provider =
            RichmarkAssetProvider::for_document_with_context(Some(doc_loc), book_index, active_dir);

        let relative_id = ImageAssetId::new("../assets/diagram.png").unwrap();
        assert_eq!(
            poll_ready(provider.probe_image_dimensions(&relative_id)).unwrap(),
            Some(ImageDimensions {
                width: 320.0,
                height: 160.0
            })
        );

        let wiki_id = ImageAssetId::new(&encode_wikilink_image_asset_id("diagram.png")).unwrap();
        match poll_ready(provider.load_image(&wiki_id)).unwrap() {
            ImageAssetData::Encoded { format, bytes } => {
                assert_eq!(format, ImageFormat::Png);
                assert_eq!(bytes, png_header);
            }
            ImageAssetData::Decoded(_) => panic!("expected encoded bytes"),
        }
    }

    #[test]
    fn probes_local_and_http_range_image_dimensions_without_full_body() {
        use std::io::{Read as _, Write as _};
        use std::net::TcpListener;

        let mut png_header = Vec::new();
        png_header.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        png_header.extend_from_slice(&13u32.to_be_bytes());
        png_header.extend_from_slice(b"IHDR");
        png_header.extend_from_slice(&720u32.to_be_bytes());
        png_header.extend_from_slice(&360u32.to_be_bytes());

        let temp_dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(temp_dir.path().join("photo.png"), &png_header).expect("write png header");
        let doc_path = temp_dir.path().join("notes.md");
        let provider = RichmarkAssetProvider::for_document_path(Some(&doc_path));
        let local_id = ImageAssetId::new("photo.png").expect("local id");
        assert_eq!(
            poll_ready(provider.probe_image_dimensions(&local_id)).expect("probe local"),
            Some(ImageDimensions {
                width: 720.0,
                height: 360.0
            })
        );

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind probe listener");
        let address = listener.local_addr().expect("listener address");
        let payload = png_header.clone();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept probe request");
            let mut request_buf = [0u8; 1024];
            let read_len = stream.read(&mut request_buf).expect("read request");
            let request = String::from_utf8_lossy(&request_buf[..read_len]);
            assert!(
                request.to_ascii_lowercase().contains("range: bytes=0-"),
                "expected Range header in HTTP dimension probe: {request}"
            );
            let header = format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Type: image/png\r\nContent-Range: bytes 0-{}/1000000\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len() - 1,
                payload.len()
            );
            stream.write_all(header.as_bytes()).expect("write header");
            stream.write_all(&payload).expect("write payload");
        });

        let remote_id =
            ImageAssetId::new(&format!("http://{address}/hero.png")).expect("remote id");
        assert_eq!(
            poll_ready(provider.probe_image_dimensions(&remote_id)).expect("probe remote"),
            Some(ImageDimensions {
                width: 720.0,
                height: 360.0
            })
        );
        server.join().expect("server thread");
    }
}
