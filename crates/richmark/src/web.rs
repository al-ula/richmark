//! Browser session entry point. The host supplies fonts and optional workspace UI callbacks.

mod backend;

use crate::app::commands::AppCommand;
use crate::app::rpc::{RemoteQuery, command_outcome_name, execute_remote_query};
use crate::chrome::RichmarkIcons;
use crate::storage::VfsPath;
use crate::{
    BookActions, EditableSetting, PreparedRichmarkOptions, RichmarkApp, RichmarkOptions, UiPatch,
    WorkspaceOptions,
};
use gpui_kit::component::scroll::ScrollbarMode;
use gpui_kit::component::{Theme, TitleBar};
use gpui_kit::web::{CanvasFontFallback, WebBackendPreference, WebPlatform};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Application, ApplicationHandle, AssetSource, AsyncApp,
    Entity, Global, Platform, SharedString, Window, font,
};
use gpui_rich::gpui::shaper::clear_font_resolution_cache;
use js_sys::{Function, Object, Reflect, Uint8Array};
use serde::Deserialize;
use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::prelude::*;

pub(crate) struct HostCallbacks {
    pub upload: Option<Function>,
    pub download: Option<Function>,
}

impl Global for HostCallbacks {}

thread_local! {
    static SESSION_ACTIVE: Cell<bool> = const { Cell::new(false) };
}

struct SessionSlot;

impl SessionSlot {
    fn acquire() -> Result<Self, JsValue> {
        if SESSION_ACTIVE.with(|active| active.replace(true)) {
            return Err(js_error(
                "A Richmark session is already active in this document",
            ));
        }
        Ok(Self)
    }
}

impl Drop for SessionSlot {
    fn drop(&mut self) {
        SESSION_ACTIVE.with(|active| active.set(false));
    }
}

fn js_error(error: impl std::fmt::Display) -> JsValue {
    js_sys::Error::new(&error.to_string()).into()
}

struct RunningSession {
    context: AsyncApp,
    window: AnyWindowHandle,
    app: Entity<RichmarkApp>,
    _application: ApplicationHandle,
    _slot: SessionSlot,
}

#[wasm_bindgen]
pub struct WebSession(Option<RunningSession>);

impl WebSession {
    fn update<T>(
        &self,
        update: impl FnOnce(&Entity<RichmarkApp>, &mut Window, &mut App) -> T,
    ) -> Result<T, JsValue> {
        let session = self
            .0
            .as_ref()
            .ok_or_else(|| js_error("Richmark session is disposed"))?;
        session
            .context
            .clone()
            .update_window(session.window, |_, window, context| {
                update(&session.app, window, context)
            })
            .map_err(js_error)
    }
}

#[wasm_bindgen]
impl WebSession {
    /// Reads the live Markdown source of the active tab.
    pub fn get_markdown(&self) -> Result<String, JsValue> {
        self.update(|app, _, context| {
            app.read(context)
                .active_tab()
                .and_then(|tab| tab.source(context))
                .map(str::to_owned)
                .ok_or_else(|| js_error("The active tab has no Markdown source"))
        })?
    }

    /// Dispatches a JSON-encoded app command through the window command router.
    pub fn dispatch(&self, command: &str) -> Result<String, JsValue> {
        let command = serde_json::from_str::<AppCommand>(command).map_err(js_error)?;
        let outcome = self.update(|app, window, context| {
            app.update(context, |app, context| {
                app.dispatch_command_in_window(command, window, context)
            })
        })?;
        command_outcome_name(outcome)
            .map(str::to_owned)
            .map_err(js_error)
    }

    /// Evaluates a JSON-encoded app query.
    pub fn query(&self, query: &str) -> Result<String, JsValue> {
        let query = serde_json::from_str::<RemoteQuery>(query).map_err(js_error)?;
        let value = self
            .update(|app, _, context| execute_remote_query(query, app.read(context), context))?
            .map_err(js_error)?;
        serde_json::to_string(&value).map_err(js_error)
    }

    /// Updates built-in chrome visibility and feature customization at runtime.
    pub fn set_ui(&self, ui: &str) -> Result<(), JsValue> {
        let patch = serde_json::from_str::<UiPatch>(ui).map_err(js_error)?;
        self.update(|app, _, context| {
            app.update(context, |app, context| app.update_ui(patch, context));
        })
    }

    /// Replaces the list of command identifiers disabled for user input at runtime.
    pub fn set_disabled_commands(&self, commands: &str) -> Result<(), JsValue> {
        let commands = serde_json::from_str::<Vec<String>>(commands).map_err(js_error)?;
        self.update(|app, _, context| {
            app.update(context, |app, context| {
                app.set_disabled_commands(commands, context)
            });
        })
    }

    /// Imports a file into the current workspace using the browser app's import flow.
    pub fn import_file(&self, name: String, bytes: Vec<u8>) -> Result<String, JsValue> {
        let outcome = self.update(|app, _, context| {
            app.update(context, |app, context| {
                app.import_uploaded_file(name, bytes, context)
            })
        })?;
        command_outcome_name(outcome)
            .map(str::to_owned)
            .map_err(js_error)
    }

    /// Flushes pending workspace state. Browser hosts can call this on pagehide.
    pub fn flush(&self) -> Result<(), JsValue> {
        self.update(|app, _, context| {
            app.update(context, |app, context| app.persist_state_now(context));
        })
    }

    /// Closes the GPUI window and releases the app and its platform resources.
    pub fn dispose(&mut self) -> Result<(), JsValue> {
        if self.0.is_some() {
            let result = self.update(|app, window, context| {
                app.update(context, |app, context| app.persist_state_now(context));
                window.remove_window();
            });
            self.0.take();
            result?;
        }
        Ok(())
    }
}

struct HostFontAssetSource {
    sans: Arc<[u8]>,
    mono: Arc<[u8]>,
}

impl AssetSource for HostFontAssetSource {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if let Some(icon) = RichmarkIcons.load(path)? {
            return Ok(Some(icon));
        }
        let bytes = match path {
            "fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf" => Some(self.sans.as_ref()),
            "fonts/lilex/Lilex-Regular.ttf" => Some(self.mono.as_ref()),
            _ => None,
        };
        Ok(bytes.map(|slice| Cow::Owned(slice.to_vec())))
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut entries = RichmarkIcons.list(path)?;
        entries.push(SharedString::from(
            "fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf",
        ));
        entries.push(SharedString::from("fonts/lilex/Lilex-Regular.ttf"));
        Ok(entries)
    }
}

fn load_fonts(fonts: &Object) -> Result<(HostFontAssetSource, Vec<Cow<'static, [u8]>>), JsValue> {
    const SANS: &str = "IBMPlexSans-Regular.ttf";
    const MONO: &str = "IBMPlexMono-Regular.ttf";

    let mut sans = None;
    let mut mono = None;
    let mut blobs = Vec::new();
    for key in Object::keys(fonts).iter() {
        let name = key.as_string().unwrap_or_default();
        let bytes = Reflect::get(fonts, &key)?
            .dyn_into::<Uint8Array>()
            .map_err(|_| js_error(format!("Expected Uint8Array for font {name}")))?
            .to_vec();
        match name.as_str() {
            SANS => sans = Some(Arc::from(bytes.as_slice())),
            MONO => mono = Some(Arc::from(bytes.as_slice())),
            _ => {}
        }
        blobs.push(Cow::Owned(bytes));
    }
    let sans = sans.ok_or_else(|| js_error(format!("Missing required font {SANS}")))?;
    let mono = mono.unwrap_or_else(|| Arc::clone(&sans));
    Ok((HostFontAssetSource { sans, mono }, blobs))
}

/// Launches GPUI and resolves after Richmark opens its editor window.
#[wasm_bindgen]
pub async fn create_session(
    fonts: Object,
    config: &str,
    upload: Option<Function>,
    download: Option<Function>,
    provider: Option<Function>,
) -> Result<WebSession, JsValue> {
    web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.body())
        .ok_or_else(|| js_error("Richmark requires a browser document with a body"))?;
    let (assets, fonts) = load_fonts(&fonts)?;
    let slot = SessionSlot::acquire()?;
    let config: BrowserConfig = serde_json::from_str(config).map_err(js_error)?;
    let mut options = config
        .into_options(provider)?
        .prepare()
        .await
        .map_err(js_error)?;
    options
        .policy
        .set_host_callbacks(upload.is_some(), download.is_some());
    gpui_kit::platform::web_init();
    let platform = Rc::new(WebPlatform::new_with_backend_and_font_fallback(
        false,
        WebBackendPreference::Auto,
        CanvasFontFallback::EmojiAndCjk,
    ));
    let text_system = platform.text_system();
    text_system.add_fonts(fonts).map_err(js_error)?;
    text_system
        .font_id(&font("IBM Plex Sans"))
        .map_err(js_error)?;
    clear_font_resolution_cache();

    let (ready, launched) = async_channel::bounded(1);
    let application = Application::with_platform(platform)
        .with_assets(assets)
        .run_embedded(move |context| {
            let result = launch(context, options, HostCallbacks { upload, download });
            if ready.try_send(result).is_err() {
                log::warn!("richmark: startup receiver closed");
            }
        });
    // GPUI drops its launch callback if both graphics backends fail.
    let (context, window, app) = launched
        .recv()
        .await
        .map_err(|_| js_error("Could not initialize browser graphics for Richmark"))??;
    Ok(WebSession(Some(RunningSession {
        context,
        window,
        app,
        _application: application,
        _slot: slot,
    })))
}

fn launch(
    context: &mut App,
    options: PreparedRichmarkOptions,
    callbacks: HostCallbacks,
) -> Result<(AsyncApp, AnyWindowHandle, Entity<RichmarkApp>), JsValue> {
    gpui_kit::init(context);
    crate::register_bundled_themes(context);
    context.set_global(callbacks);
    let keymap = if matches!(
        options.workspace,
        crate::options::PreparedWorkspace::Standalone
    ) {
        crate::app::persistence::load_keymap()
    } else {
        Default::default()
    };
    Theme::set_scrollbar_mode(ScrollbarMode::Hover, context);
    crate::init_keymap(keymap, context);

    let (window, app) =
        gpui_kit::open_window(TitleBar::window_options(), context, |window, context| {
            context.new(|context| RichmarkApp::new_configured(options, window, context))
        })
        .map_err(js_error)?;
    context.activate(true);
    Ok((context.to_async(), window, app))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BrowserConfig {
    workspace: BrowserWorkspace,
    #[serde(default)]
    ui: UiPatch,
    editable_settings: Option<Vec<EditableSetting>>,
    #[serde(default)]
    initial_settings: Vec<AppCommand>,
    #[serde(default)]
    disabled_commands: Vec<String>,
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum BrowserWorkspace {
    Browser,
    Memory,
    Host {
        name: String,
        initial_path: Option<VfsPath>,
        #[serde(default)]
        actions: BookActions,
    },
}

impl BrowserConfig {
    fn into_options(self, provider: Option<Function>) -> Result<RichmarkOptions, JsValue> {
        let (workspace, book_actions) = match self.workspace {
            BrowserWorkspace::Browser => (WorkspaceOptions::Standalone, BookActions::default()),
            BrowserWorkspace::Memory => (WorkspaceOptions::Memory, BookActions::default()),
            BrowserWorkspace::Host {
                name,
                initial_path,
                actions,
            } => {
                if name.trim().is_empty() {
                    return Err(js_error("A host book requires a name"));
                }
                let provider = provider.ok_or_else(|| js_error("Missing host book provider"))?;
                let backend = Arc::new(backend::HostBackend::new(name, provider));
                (
                    WorkspaceOptions::Bound {
                        backend,
                        initial_path,
                    },
                    actions,
                )
            }
        };
        Ok(RichmarkOptions {
            workspace,
            book_actions,
            editable_settings: self.editable_settings,
            initial_settings: self.initial_settings,
            ui: self.ui,
            disabled_commands: self.disabled_commands,
        })
    }
}
