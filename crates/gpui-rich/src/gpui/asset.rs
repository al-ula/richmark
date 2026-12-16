//! Asynchronous [`AssetProvider`] contract and built-in loaders for decoding inline images
//! into GPUI [`RenderImage`] handles painted via `window.paint_image`.
//!
//! Linked images are fetched through the host's provider. Bundled data URIs are decoded locally.

use crate::model::inline::{ImageAssetId, ImageAssetSource};
use base64::Engine as _;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use gpui_kit::{Image, ImageFormat, RenderImage, SvgRenderer};
use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

mod dimensions;
mod providers;

pub(crate) use dimensions::probe_local_file_dimensions;
pub use dimensions::{
    INITIAL_PROBE_BYTES, ImageDimensions, MAX_PROBE_BYTES, probe_bundled_image_dimensions,
    probe_image_dimensions_from_bytes,
};
pub use providers::{FileAssetProvider, MemoryAssetProvider};

/// Structured failure returned by [`AssetProvider::load_image`] and [`decode_image_asset`].
#[derive(Clone, Debug)]
pub enum ImageAssetError {
    /// The requested asset does not exist in the configured provider.
    NotFound {
        asset_id: ImageAssetId,
        cause: Option<Arc<dyn Error + Send + Sync>>,
    },
    /// The provider encountered an I/O, network, permission, or backend failure.
    Provider {
        asset_id: ImageAssetId,
        message: String,
        cause: Option<Arc<dyn Error + Send + Sync>>,
    },
    /// The fetched asset bytes or format could not be decoded into a GPUI [`RenderImage`].
    Decode {
        asset_id: ImageAssetId,
        message: String,
        cause: Option<Arc<dyn Error + Send + Sync>>,
    },
}

impl ImageAssetError {
    /// Constructs a missing-asset error without an inner cause.
    pub fn not_found(asset_id: ImageAssetId) -> Self {
        Self::NotFound {
            asset_id,
            cause: None,
        }
    }

    /// Constructs a missing-asset error retaining its underlying cause.
    pub fn not_found_with_cause(
        asset_id: ImageAssetId,
        cause: impl Error + Send + Sync + 'static,
    ) -> Self {
        Self::NotFound {
            asset_id,
            cause: Some(Arc::new(cause)),
        }
    }

    /// Constructs a provider failure without an inner cause.
    pub fn provider(asset_id: ImageAssetId, message: impl Into<String>) -> Self {
        Self::Provider {
            asset_id,
            message: message.into(),
            cause: None,
        }
    }

    /// Constructs a provider failure retaining its underlying cause.
    pub fn provider_with_cause(
        asset_id: ImageAssetId,
        message: impl Into<String>,
        cause: impl Error + Send + Sync + 'static,
    ) -> Self {
        Self::Provider {
            asset_id,
            message: message.into(),
            cause: Some(Arc::new(cause)),
        }
    }

    /// Constructs a decode failure without an inner cause.
    pub fn decode(asset_id: ImageAssetId, message: impl Into<String>) -> Self {
        Self::Decode {
            asset_id,
            message: message.into(),
            cause: None,
        }
    }

    /// Constructs a decode failure retaining its underlying cause.
    pub fn decode_with_cause(
        asset_id: ImageAssetId,
        message: impl Into<String>,
        cause: impl Error + Send + Sync + 'static,
    ) -> Self {
        Self::Decode {
            asset_id,
            message: message.into(),
            cause: Some(Arc::new(cause)),
        }
    }

    /// Returns the [`ImageAssetId`] associated with this failure.
    pub fn asset_id(&self) -> &ImageAssetId {
        match self {
            Self::NotFound { asset_id, .. }
            | Self::Provider { asset_id, .. }
            | Self::Decode { asset_id, .. } => asset_id,
        }
    }
}

impl fmt::Display for ImageAssetError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound { asset_id, .. } => {
                write!(formatter, "image asset not found: {asset_id}")
            }
            Self::Provider {
                asset_id, message, ..
            } => write!(
                formatter,
                "failed to load image asset '{asset_id}': {message}"
            ),
            Self::Decode {
                asset_id, message, ..
            } => write!(
                formatter,
                "failed to decode image asset '{asset_id}': {message}"
            ),
        }
    }
}

impl Error for ImageAssetError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::NotFound { cause, .. }
            | Self::Provider { cause, .. }
            | Self::Decode { cause, .. } => cause
                .as_deref()
                .map(|error| error as &(dyn Error + 'static)),
        }
    }
}

/// Image payload returned by an [`AssetProvider`].
#[derive(Clone)]
pub enum ImageAssetData {
    /// Encoded image bytes decoded on a background thread via GPUI's native image/SVG decoders.
    Encoded { format: ImageFormat, bytes: Vec<u8> },
    /// Pre-decoded GPUI [`RenderImage`] ready for immediate painting.
    Decoded(Arc<RenderImage>),
}

impl ImageAssetData {
    /// Constructs an encoded image payload from `format` and raw bytes.
    pub fn encoded(format: ImageFormat, bytes: impl Into<Vec<u8>>) -> Self {
        Self::Encoded {
            format,
            bytes: bytes.into(),
        }
    }

    /// Wraps an already-decoded GPUI [`RenderImage`].
    pub fn decoded(image: Arc<RenderImage>) -> Self {
        Self::Decoded(image)
    }
}

/// Cached load state for one [`ImageAssetId`].
#[derive(Clone, Debug)]
pub enum LoadedAsset {
    Loading,
    Ready(Arc<RenderImage>),
    Failed(ImageAssetError),
}

/// Returns `true` when `asset_id` failed to load or is a linked image without a host provider.
pub(crate) fn is_image_unavailable(
    asset_id: &ImageAssetId,
    asset_cache: &HashMap<ImageAssetId, LoadedAsset>,
    has_asset_provider: bool,
) -> bool {
    match asset_cache.get(asset_id) {
        Some(LoadedAsset::Failed(_)) => true,
        Some(LoadedAsset::Ready(_) | LoadedAsset::Loading) => false,
        None => matches!(asset_id.source(), ImageAssetSource::Linked(_)) && !has_asset_provider,
    }
}

/// Asynchronous resolver supplied by the host for linked inline image paths and URIs.
///
/// Resolving an asset never mutates [`crate::model::block::Document`] or changes undo history.
pub trait AssetProvider: Send + Sync + 'static {
    /// Fetches raw or pre-decoded image data for a linked `asset_id`. Bundled data URIs never
    /// reach the provider. Both this method and its future run on GPUI's background executor.
    fn load_image(
        &self,
        asset_id: &ImageAssetId,
    ) -> Pin<Box<dyn Future<Output = Result<ImageAssetData, ImageAssetError>> + Send + 'static>>;

    /// Probes intrinsic logical pixel dimensions for a linked `asset_id` without full pixel
    /// decoding or GPU texture upload.
    ///
    /// Returns `Ok(None)` when dimensions cannot be determined cheaply without a full load.
    fn probe_image_dimensions(
        &self,
        asset_id: &ImageAssetId,
    ) -> Pin<
        Box<dyn Future<Output = Result<Option<ImageDimensions>, ImageAssetError>> + Send + 'static>,
    > {
        let _ = asset_id;
        Box::pin(async { Ok(None) })
    }
}

/// Decodes up to `max_bytes` of an inline `data:image/...` bundled URI without decoding the
/// entire payload, returning `(format, bytes, truncated)` for header-only dimension probing.
pub(crate) fn decode_bundled_image_prefix(
    asset_id: &ImageAssetId,
    max_bytes: usize,
) -> Result<(ImageFormat, Vec<u8>, bool), ImageAssetError> {
    const BASE64: GeneralPurpose = GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );

    let invalid_uri = || {
        ImageAssetError::decode(
            asset_id.clone(),
            "expected an image data URI (data:image/<format>[;base64],...)",
        )
    };
    let ImageAssetSource::Bundled(uri) = asset_id.source() else {
        return Err(invalid_uri());
    };
    let (metadata, payload) = uri
        .get(5..)
        .and_then(|body| body.split_once(','))
        .ok_or_else(invalid_uri)?;
    if payload.is_empty() {
        return Err(invalid_uri());
    }

    let mut parts = metadata.split(';');
    let media_type = parts.next().unwrap_or_default().trim();
    let is_base64 = parts.any(|param| param.trim().eq_ignore_ascii_case("base64"));

    let (bytes, truncated) = if is_base64 {
        // Round up to a 4-character base64 quantum boundary so partial prefix decoding is exact.
        let max_b64_chars = max_bytes.div_ceil(3).saturating_mul(4);
        let mut prefix = Vec::with_capacity(max_b64_chars.min(payload.len()));
        let mut truncated = false;
        for byte in payload.bytes() {
            if byte.is_ascii_whitespace() {
                continue;
            }
            if prefix.len() >= max_b64_chars {
                truncated = true;
                break;
            }
            prefix.push(byte);
        }
        if truncated {
            let aligned = prefix.len() - (prefix.len() % 4);
            prefix.truncate(aligned);
        }
        let decoded = BASE64.decode(&prefix).map_err(|error| {
            ImageAssetError::decode_with_cause(
                asset_id.clone(),
                "invalid base64 image payload",
                error,
            )
        })?;
        (decoded, truncated)
    } else {
        let mut truncated = false;
        let slice = if payload.len() > max_bytes.saturating_mul(3) {
            truncated = true;
            let mut end = max_bytes.saturating_mul(3).min(payload.len());
            while end > 0 && !payload.is_char_boundary(end) {
                end -= 1;
            }
            &payload[..end]
        } else {
            payload
        };
        (percent_decode_bytes(slice), truncated)
    };

    let format = infer_image_format_from_media_type(media_type)
        .or_else(|| infer_image_format_from_bytes(&bytes))
        .ok_or_else(|| {
            ImageAssetError::decode(asset_id.clone(), "unsupported bundled image media type")
        })?;
    Ok((format, bytes, truncated))
}

/// Decodes an inline `data:image/...` bundled URI into raw [`ImageAssetData`].
pub fn decode_bundled_image(asset_id: &ImageAssetId) -> Result<ImageAssetData, ImageAssetError> {
    const BASE64: GeneralPurpose = GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );

    let invalid_uri = || {
        ImageAssetError::decode(
            asset_id.clone(),
            "expected an image data URI (data:image/<format>[;base64],...)",
        )
    };
    let ImageAssetSource::Bundled(uri) = asset_id.source() else {
        return Err(invalid_uri());
    };
    let (metadata, payload) = uri
        .get(5..)
        .and_then(|body| body.split_once(','))
        .ok_or_else(invalid_uri)?;
    if payload.is_empty() {
        return Err(invalid_uri());
    }

    let mut parts = metadata.split(';');
    let media_type = parts.next().unwrap_or_default().trim();
    let is_base64 = parts.any(|param| param.trim().eq_ignore_ascii_case("base64"));

    let bytes = if is_base64 {
        let cleaned: std::borrow::Cow<'_, str> =
            if payload.bytes().any(|byte| byte.is_ascii_whitespace()) {
                std::borrow::Cow::Owned(
                    payload
                        .bytes()
                        .filter(|byte| !byte.is_ascii_whitespace())
                        .map(char::from)
                        .collect(),
                )
            } else {
                std::borrow::Cow::Borrowed(payload)
            };
        BASE64.decode(cleaned.as_bytes()).map_err(|error| {
            ImageAssetError::decode_with_cause(
                asset_id.clone(),
                "invalid base64 image payload",
                error,
            )
        })?
    } else {
        percent_decode_bytes(payload)
    };

    let format = infer_image_format_from_media_type(media_type)
        .or_else(|| infer_image_format_from_bytes(&bytes))
        .ok_or_else(|| {
            ImageAssetError::decode(asset_id.clone(), "unsupported bundled image media type")
        })?;
    Ok(ImageAssetData::Encoded { format, bytes })
}

/// Decodes [`ImageAssetData`] into a GPUI [`RenderImage`] (safe to run on a background thread).
pub fn decode_image_asset(
    asset_id: &ImageAssetId,
    data: ImageAssetData,
    svg_renderer: SvgRenderer,
) -> Result<Arc<RenderImage>, ImageAssetError> {
    match data {
        ImageAssetData::Decoded(image) => Ok(image),
        ImageAssetData::Encoded { format, bytes } => Image::from_bytes(format, bytes)
            .to_image_data(svg_renderer)
            .map_err(|error| {
                let message = error.to_string();
                let boxed: Box<dyn Error + Send + Sync + 'static> = error.into();
                ImageAssetError::Decode {
                    asset_id: asset_id.clone(),
                    message,
                    cause: Some(Arc::from(boxed)),
                }
            }),
    }
}

/// Infers a GPUI [`ImageFormat`] from a file extension or asset identifier suffix.
pub fn infer_image_format(path_or_id: &str) -> Option<ImageFormat> {
    let without_query = strip_query_and_fragment(path_or_id);
    let extension = Path::new(without_query)
        .extension()
        .and_then(|ext| ext.to_str())?
        .to_ascii_lowercase();
    match extension.as_str() {
        "png" => Some(ImageFormat::Png),
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
        "webp" => Some(ImageFormat::Webp),
        "gif" => Some(ImageFormat::Gif),
        "svg" => Some(ImageFormat::Svg),
        "bmp" => Some(ImageFormat::Bmp),
        "tif" | "tiff" => Some(ImageFormat::Tiff),
        "ico" => Some(ImageFormat::Ico),
        "pnm" | "ppm" | "pgm" | "pbm" => Some(ImageFormat::Pnm),
        _ => None,
    }
}

/// Infers a GPUI [`ImageFormat`] from a MIME media type (such as a `Content-Type` header).
pub fn infer_image_format_from_media_type(media_type: &str) -> Option<ImageFormat> {
    let base = media_type
        .split_once(';')
        .map_or(media_type, |(prefix, _)| prefix)
        .trim();
    [
        ("image/png", ImageFormat::Png),
        ("image/jpeg", ImageFormat::Jpeg),
        ("image/jpg", ImageFormat::Jpeg),
        ("image/webp", ImageFormat::Webp),
        ("image/gif", ImageFormat::Gif),
        ("image/svg+xml", ImageFormat::Svg),
        ("image/bmp", ImageFormat::Bmp),
        ("image/x-ms-bmp", ImageFormat::Bmp),
        ("image/tiff", ImageFormat::Tiff),
        ("image/x-icon", ImageFormat::Ico),
        ("image/vnd.microsoft.icon", ImageFormat::Ico),
        ("image/x-portable-anymap", ImageFormat::Pnm),
        ("image/x-portable-bitmap", ImageFormat::Pnm),
        ("image/x-portable-graymap", ImageFormat::Pnm),
        ("image/x-portable-pixmap", ImageFormat::Pnm),
    ]
    .into_iter()
    .find_map(|(name, format)| name.eq_ignore_ascii_case(base).then_some(format))
}

/// Infers a GPUI [`ImageFormat`] by inspecting magic bytes at the start of `bytes`.
pub fn infer_image_format_from_bytes(bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(ImageFormat::Png);
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(ImageFormat::Jpeg);
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some(ImageFormat::Gif);
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return Some(ImageFormat::Webp);
    }
    if bytes.len() >= 14 && bytes.starts_with(b"BM") {
        return Some(ImageFormat::Bmp);
    }
    if bytes.starts_with(b"II\x2A\x00") || bytes.starts_with(b"MM\x00\x2A") {
        return Some(ImageFormat::Tiff);
    }
    if bytes.len() >= 6 && bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        return Some(ImageFormat::Ico);
    }
    if bytes.len() >= 3
        && bytes[0] == b'P'
        && matches!(bytes[1], b'1'..=b'6')
        && bytes[2].is_ascii_whitespace()
    {
        return Some(ImageFormat::Pnm);
    }
    let trimmed = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let prefix = std::str::from_utf8(trimmed.get(..trimmed.len().min(4096)).unwrap_or(trimmed))
        .ok()?
        .trim_start();
    let lower = prefix.to_ascii_lowercase();
    if lower.starts_with("<svg")
        || ((lower.starts_with("<?xml")
            || lower.starts_with("<!doctype svg")
            || lower.starts_with("<!--"))
            && lower.contains("<svg"))
    {
        return Some(ImageFormat::Svg);
    }
    None
}

fn strip_query_and_fragment(input: &str) -> &str {
    input.split(['?', '#']).next().unwrap_or(input)
}

fn percent_decode_bytes(input: &str) -> Vec<u8> {
    let raw = input.as_bytes();
    let mut output = Vec::with_capacity(raw.len());
    let mut index = 0;
    while index < raw.len() {
        if raw[index] == b'%'
            && let (Some(&high), Some(&low)) = (raw.get(index + 1), raw.get(index + 2))
            && let (Some(high_val), Some(low_val)) = (hex_value(high), hex_value(low))
        {
            output.push((high_val << 4) | low_val);
            index += 3;
            continue;
        }
        output.push(raw[index]);
        index += 1;
    }
    output
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub(crate) fn resolve_local_file_candidates(base_dir: &Path, raw_id: &str) -> Vec<PathBuf> {
    let trimmed = strip_query_and_fragment(raw_id.trim());
    let stripped = if let Some(rest) = trimmed
        .strip_prefix("file://")
        .or_else(|| trimmed.strip_prefix("FILE://"))
    {
        rest.strip_prefix("localhost").unwrap_or(rest)
    } else {
        trimmed
    };

    let push_candidate = |paths: &mut Vec<PathBuf>, text: &str| {
        let candidate = Path::new(text);
        let resolved = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            base_dir.join(candidate)
        };
        if !paths.contains(&resolved) {
            paths.push(resolved);
        }
    };

    let mut candidates = Vec::with_capacity(2);
    if stripped.contains('%')
        && let Ok(decoded) = String::from_utf8(percent_decode_bytes(stripped))
    {
        push_candidate(&mut candidates, &decoded);
    }
    push_candidate(&mut candidates, stripped);
    candidates
}

#[cfg(test)]
mod tests;
