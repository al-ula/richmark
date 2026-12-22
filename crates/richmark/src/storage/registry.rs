//! Async mount registry mapping [`StorageLocation`] values to concrete [`DirectoryBackend`]s.

use super::{
    BoxFuture, DirectoryBackend, MemoryDirectoryBackend, MountError, StorageKind, StorageLocation,
};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

/// Resolves and mounts [`StorageLocation`] descriptors onto live [`DirectoryBackend`] instances.
#[derive(Clone, Default)]
pub struct StorageRegistry {
    bound: Option<Arc<dyn DirectoryBackend>>,
    memory_only: bool,
    memory_workspaces: Arc<RwLock<HashMap<String, Arc<MemoryDirectoryBackend>>>>,
}

impl StorageRegistry {
    /// Creates a new storage registry with default platform providers.
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn memory_only() -> Self {
        Self {
            memory_only: true,
            ..Self::default()
        }
    }

    pub(crate) fn bound(backend: Arc<dyn DirectoryBackend>) -> Self {
        Self {
            bound: Some(backend),
            ..Self::default()
        }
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
        if let Some(backend) = &self.bound {
            return vec![backend.location().kind()];
        }
        if self.memory_only {
            return vec![StorageKind::Memory];
        }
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
        if let Some(backend) = &self.bound {
            return Some(backend.location().clone());
        }
        #[cfg(not(target_family = "wasm"))]
        {
            None
        }
        #[cfg(target_family = "wasm")]
        {
            (!self.memory_only).then_some(StorageLocation::WebStorage)
        }
    }

    /// Mounts `location` asynchronously into an object-safe [`DirectoryBackend`].
    pub fn open(
        &self,
        location: StorageLocation,
    ) -> BoxFuture<'static, Result<Arc<dyn DirectoryBackend>, MountError>> {
        if let Some(backend) = &self.bound {
            let backend = Arc::clone(backend);
            return Box::pin(async move {
                if backend.location() == &location {
                    Ok(backend)
                } else {
                    Err(MountError::Unsupported(
                        "this session is bound to one book".to_owned(),
                    ))
                }
            });
        }
        if self.memory_only && location.kind() != StorageKind::Memory {
            return Box::pin(async {
                Err(MountError::Unsupported(
                    "this workspace uses in-memory storage".to_owned(),
                ))
            });
        }
        let memory_workspaces = Arc::clone(&self.memory_workspaces);
        Box::pin(async move {
            match location {
                StorageLocation::Host { .. } => Err(MountError::Unsupported(
                    "host books must be supplied when creating the session".to_owned(),
                )),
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
