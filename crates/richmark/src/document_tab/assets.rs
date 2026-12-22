//! Document image [`AssetProvider`] for Richmark tabs on native desktop and WebAssembly.

#[cfg(not(target_family = "wasm"))]
use crate::book::BookIndexHandle;
use crate::markdown::codec::decode_wikilink_image_asset_id;
#[cfg(not(target_family = "wasm"))]
use gpui_rich::gpui::asset::INITIAL_PROBE_BYTES;
use gpui_rich::gpui::asset::{
    AssetProvider, ImageAssetData, ImageAssetError, ImageDimensions, infer_image_format,
    infer_image_format_from_bytes, infer_image_format_from_media_type,
    probe_image_dimensions_from_bytes,
};
use gpui_rich::model::inline::ImageAssetId;
use std::future::Future;
use std::path::Path;
#[cfg(not(target_family = "wasm"))]
use std::path::PathBuf;
use std::pin::Pin;

/// Resolves linked inline images for a Richmark document tab.
///
/// On native targets, `http://` and `https://` URLs are fetched over HTTP(S), and local paths
/// or `file://` URIs are loaded relative to the document's directory (falling back to the
/// current working directory for untitled documents). On WebAssembly targets, image URLs are
/// fetched through the browser's `fetch` API.
pub(crate) struct RichmarkAssetProvider {
    #[cfg(not(target_family = "wasm"))]
    base_dir: Option<PathBuf>,
    #[cfg(not(target_family = "wasm"))]
    document_path: Option<PathBuf>,
    #[cfg(not(target_family = "wasm"))]
    book_index: BookIndexHandle,
}

impl RichmarkAssetProvider {
    /// Creates an asset provider rooted at the parent directory of `document_path`, if any.
    #[allow(dead_code)]
    pub(crate) fn for_document_path(document_path: Option<&Path>) -> Self {
        Self::for_document_with_book(document_path, BookIndexHandle::new())
    }

    /// Creates an asset provider with both document-relative resolution and book-wide wikilink
    /// image resolution.
    pub(crate) fn for_document_with_book(
        document_path: Option<&Path>,
        book_index: BookIndexHandle,
    ) -> Self {
        #[cfg(not(target_family = "wasm"))]
        {
            let base_dir = document_path
                .and_then(Path::parent)
                .filter(|dir| !dir.as_os_str().is_empty())
                .map(Path::to_path_buf);
            Self {
                base_dir,
                document_path: document_path.map(Path::to_path_buf),
                book_index,
            }
        }
        #[cfg(target_family = "wasm")]
        {
            let _ = (document_path, book_index);
            Self {}
        }
    }

    #[cfg(not(target_family = "wasm"))]
    fn resolve_file_asset_target(&self, asset_id: &ImageAssetId) -> (PathBuf, ImageAssetId) {
        let base_dir = self
            .base_dir
            .clone()
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default();
        if let Some(wiki_target) = decode_wikilink_image_asset_id(asset_id.as_str()) {
            if let Some(index) = self.book_index.get()
                && let Some(entry) =
                    index.resolve_wikilink_image(wiki_target, self.document_path.as_deref())
                && let Some(path_str) = entry.absolute_path.to_str()
                && let Ok(resolved_id) = ImageAssetId::new(path_str)
            {
                return (base_dir, resolved_id);
            }
            if let Ok(fallback_id) = ImageAssetId::new(wiki_target) {
                return (base_dir, fallback_id);
            }
        }
        (base_dir, asset_id.clone())
    }
}

#[cfg(not(target_family = "wasm"))]
fn is_http_url(value: &str) -> bool {
    let trimmed = value.trim();
    trimmed
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
        || trimmed
            .get(..8)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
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
                // Caller dropped the asset future before the HTTP request finished.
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

#[cfg(not(target_family = "wasm"))]
impl AssetProvider for RichmarkAssetProvider {
    fn load_image(
        &self,
        asset_id: &ImageAssetId,
    ) -> Pin<Box<dyn Future<Output = Result<ImageAssetData, ImageAssetError>> + Send + 'static>>
    {
        let raw = asset_id.as_str().trim();
        let raw = decode_wikilink_image_asset_id(raw).unwrap_or(raw).trim();
        if is_http_url(raw) {
            let requested_id = asset_id.clone();
            let fallback_id = asset_id.clone();
            let url = raw.to_owned();
            return spawn_blocking_result(fallback_id, move || {
                fetch_http_image(&requested_id, &url)
            });
        }

        let (base_dir, resolved_id) = self.resolve_file_asset_target(asset_id);
        gpui_rich::gpui::asset::FileAssetProvider::new(base_dir).load_image(&resolved_id)
    }

    fn probe_image_dimensions(
        &self,
        asset_id: &ImageAssetId,
    ) -> Pin<
        Box<dyn Future<Output = Result<Option<ImageDimensions>, ImageAssetError>> + Send + 'static>,
    > {
        let raw = asset_id.as_str().trim();
        let raw = decode_wikilink_image_asset_id(raw).unwrap_or(raw).trim();
        if is_http_url(raw) {
            let requested_id = asset_id.clone();
            let fallback_id = asset_id.clone();
            let url = raw.to_owned();
            return spawn_blocking_result(fallback_id, move || {
                probe_http_image_dimensions(&requested_id, &url)
            });
        }

        let (base_dir, resolved_id) = self.resolve_file_asset_target(asset_id);
        gpui_rich::gpui::asset::FileAssetProvider::new(base_dir)
            .probe_image_dimensions(&resolved_id)
    }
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

#[cfg(target_family = "wasm")]
impl AssetProvider for RichmarkAssetProvider {
    fn load_image(
        &self,
        asset_id: &ImageAssetId,
    ) -> Pin<Box<dyn Future<Output = Result<ImageAssetData, ImageAssetError>> + Send + 'static>>
    {
        let raw = asset_id.as_str().trim();
        let raw = decode_wikilink_image_asset_id(raw).unwrap_or(raw).trim();
        if raw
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

        let (sender, receiver) = async_channel::bounded(1);
        let requested_id = asset_id.clone();
        let fallback_id = asset_id.clone();
        let url = raw.to_owned();
        wasm_bindgen_futures::spawn_local(async move {
            let result = fetch_web_image(&requested_id, &url).await;
            if sender.send(result).await.is_err() {
                log::debug!("richmark: image fetch receiver dropped before completion");
            }
        });

        Box::pin(async move {
            match receiver.recv().await {
                Ok(result) => result,
                Err(_) => Err(ImageAssetError::provider(
                    fallback_id,
                    "browser image fetch cancelled",
                )),
            }
        })
    }

    fn probe_image_dimensions(
        &self,
        asset_id: &ImageAssetId,
    ) -> Pin<
        Box<dyn Future<Output = Result<Option<ImageDimensions>, ImageAssetError>> + Send + 'static>,
    > {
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

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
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
    fn probes_local_and_http_range_image_dimensions_without_full_body() {
        use std::io::{Read as _, Write as _};
        use std::net::TcpListener;

        let mut png_header = Vec::new();
        png_header.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        png_header.extend_from_slice(&13u32.to_be_bytes());
        png_header.extend_from_slice(b"IHDR");
        png_header.extend_from_slice(&720u32.to_be_bytes());
        png_header.extend_from_slice(&360u32.to_be_bytes());

        // Local file probe.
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

        // Remote HTTP range probe.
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
