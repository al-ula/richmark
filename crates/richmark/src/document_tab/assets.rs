//! Document image [`AssetProvider`] for Richmark tabs on native desktop and WebAssembly.

use gpui_rich::gpui::asset::{
    AssetProvider, ImageAssetData, ImageAssetError, infer_image_format,
    infer_image_format_from_bytes, infer_image_format_from_media_type,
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
}

impl RichmarkAssetProvider {
    /// Creates an asset provider rooted at the parent directory of `document_path`, if any.
    pub(crate) fn for_document_path(document_path: Option<&Path>) -> Self {
        #[cfg(not(target_family = "wasm"))]
        {
            let base_dir = document_path
                .and_then(Path::parent)
                .filter(|dir| !dir.as_os_str().is_empty())
                .map(Path::to_path_buf);
            Self { base_dir }
        }
        #[cfg(target_family = "wasm")]
        {
            let _ = document_path;
            Self {}
        }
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
fn fetch_http_image(asset_id: &ImageAssetId, url: &str) -> Result<ImageAssetData, ImageAssetError> {
    use std::time::Duration;

    const MAX_REMOTE_IMAGE_BYTES: u64 = 20 * 1024 * 1024;
    const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

    let config = ureq::Agent::config_builder()
        .timeout_global(Some(REQUEST_TIMEOUT))
        .build();
    let agent = ureq::Agent::new_with_config(config);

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
impl AssetProvider for RichmarkAssetProvider {
    fn load_image(
        &self,
        asset_id: &ImageAssetId,
    ) -> Pin<Box<dyn Future<Output = Result<ImageAssetData, ImageAssetError>> + Send + 'static>>
    {
        let raw = asset_id.as_str().trim();
        if is_http_url(raw) {
            let requested_id = asset_id.clone();
            let url = raw.to_owned();
            return Box::pin(async move { fetch_http_image(&requested_id, &url) });
        }

        let base_dir = self
            .base_dir
            .clone()
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default();
        gpui_rich::gpui::asset::FileAssetProvider::new(base_dir).load_image(asset_id)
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
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use gpui_kit::ImageFormat;
    use std::task::{Context, Poll, Waker};

    fn poll_ready<T>(mut future: Pin<Box<dyn Future<Output = T> + Send>>) -> T {
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        match future.as_mut().poll(&mut context) {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("expected synchronous file load future to resolve immediately"),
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
}
