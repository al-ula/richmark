//! Async mount registry mapping [`StorageLocation`] values to concrete [`DirectoryBackend`]s.

use super::{
    BoxFuture, DirectoryBackend, MemoryDirectoryBackend, MountError, StorageKind, StorageLocation,
};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

/// Resolves and mounts [`StorageLocation`] descriptors onto live [`DirectoryBackend`] instances.
#[derive(Clone, Default)]
pub struct StorageRegistry {
    memory_workspaces: Arc<RwLock<HashMap<String, Arc<MemoryDirectoryBackend>>>>,
}

impl StorageRegistry {
    /// Creates a new storage registry with default platform providers.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a pre-populated [`MemoryDirectoryBackend`] under its workspace ID.
    pub fn register_memory(&self, backend: Arc<MemoryDirectoryBackend>) {
        if let StorageLocation::Memory { id } = backend.location()
            && let Ok(mut guard) = self.memory_workspaces.write()
        {
            guard.insert(id.clone(), backend);
        }
    }

    /// Returns the storage kinds available on the current build target.
    pub fn available_storage_kinds(&self) -> Vec<StorageKind> {
        #[cfg(not(target_family = "wasm"))]
        {
            vec![StorageKind::Native]
        }
        #[cfg(target_family = "wasm")]
        {
            vec![StorageKind::WebStorage]
        }
    }

    /// Returns the default storage root that should be mounted automatically on startup, if any.
    pub fn default_startup_location(&self) -> Option<StorageLocation> {
        #[cfg(not(target_family = "wasm"))]
        {
            None
        }
        #[cfg(target_family = "wasm")]
        {
            Some(StorageLocation::WebStorage)
        }
    }

    /// Mounts `location` asynchronously into an object-safe [`DirectoryBackend`].
    pub fn open(
        &self,
        location: StorageLocation,
    ) -> BoxFuture<'static, Result<Arc<dyn DirectoryBackend>, MountError>> {
        let memory_workspaces = Arc::clone(&self.memory_workspaces);
        Box::pin(async move {
            match location {
                StorageLocation::Memory { id } => {
                    let existing = memory_workspaces
                        .read()
                        .ok()
                        .and_then(|guard| guard.get(&id).cloned());
                    if let Some(backend) = existing {
                        return Ok(backend as Arc<dyn DirectoryBackend>);
                    }
                    let backend = Arc::new(MemoryDirectoryBackend::new(id.clone()));
                    if let Ok(mut guard) = memory_workspaces.write() {
                        guard.insert(id, Arc::clone(&backend));
                    }
                    Ok(backend as Arc<dyn DirectoryBackend>)
                }
                #[cfg(not(target_family = "wasm"))]
                StorageLocation::Native { path } => {
                    let backend = super::NativeDirectoryBackend::open(path)?;
                    Ok(Arc::new(backend) as Arc<dyn DirectoryBackend>)
                }
                #[cfg(target_family = "wasm")]
                StorageLocation::Native { path } => Err(MountError::Unsupported(format!(
                    "native filesystem is unavailable on WebAssembly: {}",
                    path.display()
                ))),
                #[cfg(target_family = "wasm")]
                StorageLocation::WebStorage => {
                    let backend = super::web_storage::open_browser_web_storage()?;
                    Ok(backend as Arc<dyn DirectoryBackend>)
                }
                #[cfg(not(target_family = "wasm"))]
                StorageLocation::WebStorage => Err(MountError::Unsupported(
                    "browser WebStorage is only available on WebAssembly targets".to_owned(),
                )),
            }
        })
    }
}
