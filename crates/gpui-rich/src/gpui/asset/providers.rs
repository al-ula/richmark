//! Built-in [`AssetProvider`] implementations for in-memory and local filesystem assets.

use super::{
    AssetProvider, ImageAssetData, ImageAssetError, ImageDimensions, infer_image_format,
    infer_image_format_from_bytes, probe_image_dimensions_from_bytes, probe_local_file_dimensions,
    resolve_local_file_candidates,
};
use crate::model::inline::ImageAssetId;
use gpui_kit::{ImageFormat, RenderImage};
use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, RwLock};

/// Thread-safe in-memory provider for host-supplied linked assets.
#[derive(Default)]
pub struct MemoryAssetProvider {
    entries: RwLock<HashMap<ImageAssetId, ImageAssetData>>,
}

impl MemoryAssetProvider {
    /// Creates an empty in-memory asset provider.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts encoded image bytes for `asset_id`.
    pub fn insert_encoded(
        &self,
        asset_id: ImageAssetId,
        format: ImageFormat,
        bytes: impl Into<Vec<u8>>,
    ) {
        if let Ok(mut guard) = self.entries.write() {
            guard.insert(asset_id, ImageAssetData::encoded(format, bytes));
        }
    }

    /// Inserts a pre-decoded [`RenderImage`] for `asset_id`.
    pub fn insert_decoded(&self, asset_id: ImageAssetId, image: Arc<RenderImage>) {
        if let Ok(mut guard) = self.entries.write() {
            guard.insert(asset_id, ImageAssetData::decoded(image));
        }
    }

    /// Removes `asset_id` from the in-memory store.
    pub fn remove(&self, asset_id: &ImageAssetId) -> bool {
        self.entries
            .write()
            .map(|mut guard| guard.remove(asset_id).is_some())
            .unwrap_or(false)
    }
}

impl AssetProvider for MemoryAssetProvider {
    fn load_image(
        &self,
        asset_id: &ImageAssetId,
    ) -> Pin<Box<dyn Future<Output = Result<ImageAssetData, ImageAssetError>> + Send + 'static>>
    {
        let requested_id = asset_id.clone();
        let result = self
            .entries
            .read()
            .map_err(|_| {
                ImageAssetError::provider(requested_id.clone(), "memory asset lock poisoned")
            })
            .and_then(|guard| {
                guard
                    .get(&requested_id)
                    .cloned()
                    .ok_or_else(|| ImageAssetError::not_found(requested_id.clone()))
            });
        Box::pin(async move { result })
    }

    fn probe_image_dimensions(
        &self,
        asset_id: &ImageAssetId,
    ) -> Pin<
        Box<dyn Future<Output = Result<Option<ImageDimensions>, ImageAssetError>> + Send + 'static>,
    > {
        let requested_id = asset_id.clone();
        let result = self
            .entries
            .read()
            .map_err(|_| {
                ImageAssetError::provider(requested_id.clone(), "memory asset lock poisoned")
            })
            .and_then(|guard| {
                let data = guard
                    .get(&requested_id)
                    .ok_or_else(|| ImageAssetError::not_found(requested_id.clone()))?;
                Ok(match data {
                    ImageAssetData::Decoded(image) => {
                        let native = image.size(0);
                        ImageDimensions::new(native.width.0 as f32, native.height.0 as f32)
                    }
                    ImageAssetData::Encoded { format, bytes } => {
                        probe_image_dimensions_from_bytes(Some(*format), bytes)
                    }
                })
            });
        Box::pin(async move { result })
    }
}

/// Local filesystem [`AssetProvider`] resolving `asset_id` relative to a base directory.
///
/// Browser and WebAssembly environments do not provide direct filesystem access; use
/// [`MemoryAssetProvider`] or a custom [`AssetProvider`] on `wasm32` targets.
pub struct FileAssetProvider {
    base_dir: PathBuf,
}

impl FileAssetProvider {
    /// Creates a filesystem asset loader rooted at `base_dir`.
    pub fn new(base_dir: impl Into<PathBuf>) -> Self {
        Self {
            base_dir: base_dir.into(),
        }
    }
}

impl AssetProvider for FileAssetProvider {
    fn load_image(
        &self,
        asset_id: &ImageAssetId,
    ) -> Pin<Box<dyn Future<Output = Result<ImageAssetData, ImageAssetError>> + Send + 'static>>
    {
        let requested_id = asset_id.clone();
        let raw_id = asset_id.as_str().to_owned();
        let lower = raw_id.trim().to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") {
            return Box::pin(async move {
                Err(ImageAssetError::provider(
                    requested_id,
                    "remote HTTP(S) URLs are not supported by FileAssetProvider",
                ))
            });
        }

        let candidates = resolve_local_file_candidates(&self.base_dir, &raw_id);
        let inferred_from_path = infer_image_format(&raw_id);

        Box::pin(async move {
            let mut last_error: Option<(PathBuf, std::io::Error)> = None;
            let mut loaded: Option<(PathBuf, Vec<u8>)> = None;
            for path in candidates {
                match std::fs::read(&path) {
                    Ok(bytes) => {
                        loaded = Some((path, bytes));
                        break;
                    }
                    Err(error) => {
                        let is_not_found = error.kind() == std::io::ErrorKind::NotFound;
                        last_error = Some((path, error));
                        if !is_not_found {
                            break;
                        }
                    }
                }
            }

            let (full_path, bytes) = match loaded {
                Some(entry) => entry,
                None => {
                    return Err(match last_error {
                        Some((_, error)) if error.kind() == std::io::ErrorKind::NotFound => {
                            ImageAssetError::not_found_with_cause(requested_id, error)
                        }
                        Some((path, error)) => ImageAssetError::provider_with_cause(
                            requested_id,
                            format!("failed to read {}", path.display()),
                            error,
                        ),
                        None => ImageAssetError::not_found(requested_id),
                    });
                }
            };

            let Some(format) = infer_image_format_from_bytes(&bytes).or(inferred_from_path) else {
                return Err(ImageAssetError::decode(
                    requested_id,
                    format!("unsupported image format: {}", full_path.display()),
                ));
            };
            Ok(ImageAssetData::Encoded { format, bytes })
        })
    }

    fn probe_image_dimensions(
        &self,
        asset_id: &ImageAssetId,
    ) -> Pin<
        Box<dyn Future<Output = Result<Option<ImageDimensions>, ImageAssetError>> + Send + 'static>,
    > {
        let requested_id = asset_id.clone();
        let raw_id = asset_id.as_str().trim();
        if raw_id
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
            || raw_id
                .get(..8)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
        {
            return Box::pin(async move {
                Err(ImageAssetError::provider(
                    requested_id,
                    "remote HTTP(S) URLs are not supported by FileAssetProvider",
                ))
            });
        }
        let base_dir = self.base_dir.clone();
        Box::pin(async move { probe_local_file_dimensions(&base_dir, &requested_id) })
    }
}
