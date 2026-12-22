//! Singular browser `localStorage` virtual filesystem backend and cross-tab `storage` watcher.

pub mod store;

pub use self::store::{
    DEFAULT_WEB_STORAGE_QUOTA_BYTES, KeyValueError, KeyValueStorage, VFS_BLOB_PREFIX,
    VFS_MANIFEST_KEY, WebStorageBackend,
};

#[cfg(target_family = "wasm")]
mod browser {
    use super::{
        DEFAULT_WEB_STORAGE_QUOTA_BYTES, KeyValueError, KeyValueStorage, VFS_MANIFEST_KEY,
        WebStorageBackend,
    };
    use crate::storage::MountError;
    use std::sync::{Arc, OnceLock};
    use wasm_bindgen::JsCast as _;
    use wasm_bindgen::closure::Closure;
    use web_sys::{Storage, StorageEvent};

    /// Zero-sized adapter reading and writing `window.localStorage` on WebAssembly targets.
    #[derive(Clone, Copy, Debug, Default)]
    pub struct BrowserLocalStorage;

    fn get_local_storage() -> Result<Storage, KeyValueError> {
        let window = web_sys::window()
            .ok_or_else(|| KeyValueError::Unavailable("browser window unavailable".to_owned()))?;
        match window.local_storage() {
            Ok(Some(storage)) => Ok(storage),
            Ok(None) => Err(KeyValueError::Unavailable(
                "localStorage is unavailable".to_owned(),
            )),
            Err(error) => Err(KeyValueError::Unavailable(format!(
                "localStorage access denied: {error:?}"
            ))),
        }
    }

    fn is_quota_error(error: &wasm_bindgen::JsValue) -> bool {
        if let Ok(name) = js_sys::Reflect::get(error, &wasm_bindgen::JsValue::from_str("name"))
            && let Some(name_str) = name.as_string()
            && (name_str == "QuotaExceededError" || name_str == "NS_ERROR_DOM_QUOTA_REACHED")
        {
            return true;
        }
        if let Ok(code) = js_sys::Reflect::get(error, &wasm_bindgen::JsValue::from_str("code"))
            && let Some(number) = code.as_f64()
            && (number == 22.0 || number == 1014.0)
        {
            return true;
        }
        false
    }

    impl KeyValueStorage for BrowserLocalStorage {
        fn get_item(&self, key: &str) -> Result<Option<String>, KeyValueError> {
            let storage = get_local_storage()?;
            storage
                .get_item(key)
                .map_err(|error| KeyValueError::Unavailable(format!("getItem failed: {error:?}")))
        }

        fn set_item(&self, key: &str, value: &str) -> Result<(), KeyValueError> {
            let storage = get_local_storage()?;
            storage.set_item(key, value).map_err(|error| {
                if is_quota_error(&error) {
                    KeyValueError::QuotaExceeded
                } else {
                    KeyValueError::Unavailable(format!("setItem failed: {error:?}"))
                }
            })
        }

        fn remove_item(&self, key: &str) -> Result<(), KeyValueError> {
            let storage = get_local_storage()?;
            storage.remove_item(key).map_err(|error| {
                KeyValueError::Unavailable(format!("removeItem failed: {error:?}"))
            })
        }

        fn keys(&self) -> Result<Vec<String>, KeyValueError> {
            let storage = get_local_storage()?;
            let length = storage.length().map_err(|error| {
                KeyValueError::Unavailable(format!("storage.length failed: {error:?}"))
            })?;
            let mut result = Vec::with_capacity(length as usize);
            for index in 0..length {
                if let Ok(Some(key)) = storage.key(index) {
                    result.push(key);
                }
            }
            Ok(result)
        }
    }

    static BROWSER_BACKEND: OnceLock<Arc<WebStorageBackend<BrowserLocalStorage>>> = OnceLock::new();

    /// Opens (or reuses) the singular browser `localStorage` VFS backend and registers the
    /// cross-tab `storage` event listener once per browser window.
    pub fn open_browser_web_storage()
    -> Result<Arc<WebStorageBackend<BrowserLocalStorage>>, MountError> {
        if let Some(existing) = BROWSER_BACKEND.get() {
            return Ok(Arc::clone(existing));
        }
        let backend = Arc::new(
            WebStorageBackend::new(BrowserLocalStorage, Some(DEFAULT_WEB_STORAGE_QUOTA_BYTES))
                .map_err(|error| MountError::Io(error.to_string()))?,
        );
        install_storage_event_listener(Arc::clone(&backend));
        if BROWSER_BACKEND.set(Arc::clone(&backend)).is_err()
            && let Some(existing) = BROWSER_BACKEND.get()
        {
            return Ok(Arc::clone(existing));
        }
        Ok(backend)
    }

    fn install_storage_event_listener(backend: Arc<WebStorageBackend<BrowserLocalStorage>>) {
        let Some(window) = web_sys::window() else {
            return;
        };
        let closure = Closure::<dyn FnMut(StorageEvent)>::new(move |event: StorageEvent| {
            let relevant = match event.key() {
                None => true,
                Some(key) => key == VFS_MANIFEST_KEY,
            };
            if relevant {
                backend.notify_external_storage_change();
            }
        });
        if let Err(error) =
            window.add_event_listener_with_callback("storage", closure.as_ref().unchecked_ref())
        {
            log::warn!("richmark: failed to attach browser storage listener: {error:?}");
        } else {
            closure.forget();
        }
    }
}

#[cfg(target_family = "wasm")]
pub use self::browser::{BrowserLocalStorage, open_browser_web_storage};
