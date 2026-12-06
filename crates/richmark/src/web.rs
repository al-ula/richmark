//! WebAssembly browser entrypoint for Richmark.
//!
//! The hosted page exposes the command API as `window.richmark` once the Wasm
//! module is loaded. Calls throw until the editor window opens.
//!
//! ```js
//! richmark.dispatchCommand({ SetSourceRevealed: true }); // "executed" or "noOp"
//! richmark.query("SourceRevealed");                      // true
//! richmark.dispatchCommand({ Editor: { InsertText: "# Heading" } });
//! richmark.query({ Editor: "ToolbarState" });
//! ```
//!
//! Theme commands use gpui-kit's theme set format and `light` / `dark` modes:
//! ```js
//! richmark.dispatchCommand({ ImportThemeJson: themeFileText });
//! richmark.dispatchCommand({ AssignTheme: { mode: "dark", name: "Default Dark" } });
//! richmark.dispatchCommand({ SetThemeSelection: "auto" }); // or "light" / "dark"
//! richmark.query("ThemeSettings");
//! ```
//!
//! `Editor` takes the serialized form of `gpui-rich`'s `RichCommand`. Rust-only
//! typed extension invocations cannot be deserialized. Dispatch returns a
//! camelCase outcome string, including policy rejections; invalid requests throw.

use crate::RichmarkApp;
use crate::app::commands::{
    ActiveDocumentStats, ActiveExternalChangePending, ActiveTabIndex, ActiveTabIsBinary,
    ActiveWindowTitle, AppCommand, CollapsibleHeadings, EditorQuery, FooterVisible,
    HardBreakMarkersVisible, KeymapSettings, SidebarOpen, SoftBreaksVisible, SourceRevealed,
    TabCount, ThemeSettings,
};
use crate::chrome::RichmarkIcons;
use gpui_kit::component::scroll::ScrollbarMode;
use gpui_kit::component::{Theme, TitleBar};
use gpui_kit::web::{CanvasFontFallback, WebBackendPreference, WebPlatform};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Application, AssetSource, AsyncApp, Entity, SharedString,
};
use gpui_rich::gpui::{shaper::clear_font_resolution_cache, view::ToolbarState};
use gpui_rich::model::command::CommandOutcome;
use serde::Deserialize;
use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(catch, js_namespace = ["window", "richmark"], js_name = downloadDocument)]
    pub(crate) fn download_document(name: &str, source: &str) -> Result<(), JsValue>;
}

type WebApp = (AsyncApp, AnyWindowHandle, Entity<RichmarkApp>);

thread_local! {
    static WEB_APP: RefCell<Option<WebApp>> = const { RefCell::new(None) };
}

#[derive(Deserialize)]
enum WebQuery {
    SourceRevealed,
    SoftBreaksVisible,
    HardBreakMarkersVisible,
    CollapsibleHeadings,
    TabCount,
    ActiveTabIndex,
    ActiveTabIsBinary,
    ActiveWindowTitle,
    SidebarOpen,
    FooterVisible,
    ActiveDocumentStats,
    ActiveExternalChangePending,
    ThemeSettings,
    KeymapSettings,
    Editor(WebEditorQuery),
}

#[derive(Deserialize)]
enum WebEditorQuery {
    ToolbarState,
}

fn js_error(error: impl std::fmt::Display) -> JsValue {
    js_sys::Error::new(&error.to_string()).into()
}

fn web_app() -> Result<WebApp, JsValue> {
    WEB_APP
        .with(|app| app.borrow().clone())
        .ok_or_else(|| js_error("Richmark editor is not ready"))
}

/// Dispatches a JSON-encoded app command and returns its camelCase outcome name.
#[wasm_bindgen]
pub fn dispatch_command_json(command: &str) -> Result<String, JsValue> {
    let command = serde_json::from_str::<AppCommand>(command).map_err(js_error)?;
    let (mut context, window, app) = web_app()?;
    let outcome = context
        .update_window(window, |_, window, context| {
            app.update(context, |app, context| {
                app.dispatch_command_in_window(command, window, context)
            })
        })
        .map_err(js_error)?;

    Ok(match outcome {
        CommandOutcome::Executed => "executed",
        CommandOutcome::NoOp => "noOp",
        CommandOutcome::RejectedReadOnly => "rejectedReadOnly",
        CommandOutcome::RejectedByPolicy => "rejectedByPolicy",
        CommandOutcome::Cancelled => "cancelled",
        CommandOutcome::Unsupported => "unsupported",
        CommandOutcome::UnregisteredCommand => "unregisteredCommand",
        CommandOutcome::MismatchedCommandType => "mismatchedCommandType",
        CommandOutcome::TargetHidden => "targetHidden",
        _ => {
            return Err(js_error(format!(
                "Unknown editor command outcome: {outcome:?}"
            )));
        }
    }
    .into())
}

/// Evaluates a JSON-encoded app query and returns its JSON-encoded result.
#[wasm_bindgen]
pub fn query_json(query: &str) -> Result<String, JsValue> {
    let query = serde_json::from_str(query).map_err(js_error)?;
    let (mut context, window, app) = web_app()?;
    context
        .update_window(window, |_, _, context| {
            let app = app.read(context);
            match query {
                WebQuery::SourceRevealed => {
                    serde_json::to_string(&app.query(SourceRevealed, context))
                }
                WebQuery::SoftBreaksVisible => {
                    serde_json::to_string(&app.query(SoftBreaksVisible, context))
                }
                WebQuery::HardBreakMarkersVisible => {
                    serde_json::to_string(&app.query(HardBreakMarkersVisible, context))
                }
                WebQuery::CollapsibleHeadings => {
                    serde_json::to_string(&app.query(CollapsibleHeadings, context))
                }
                WebQuery::TabCount => serde_json::to_string(&app.query(TabCount, context)),
                WebQuery::ActiveTabIndex => {
                    serde_json::to_string(&app.query(ActiveTabIndex, context))
                }
                WebQuery::ActiveTabIsBinary => {
                    serde_json::to_string(&app.query(ActiveTabIsBinary, context))
                }
                WebQuery::ActiveWindowTitle => {
                    serde_json::to_string(app.query(ActiveWindowTitle, context).as_ref())
                }
                WebQuery::SidebarOpen => serde_json::to_string(&app.query(SidebarOpen, context)),
                WebQuery::FooterVisible => {
                    serde_json::to_string(&app.query(FooterVisible, context))
                }
                WebQuery::ActiveDocumentStats => {
                    serde_json::to_string(&app.query(ActiveDocumentStats, context))
                }
                WebQuery::ActiveExternalChangePending => {
                    serde_json::to_string(&app.query(ActiveExternalChangePending, context))
                }
                WebQuery::ThemeSettings => {
                    serde_json::to_string(&app.query(ThemeSettings, context))
                }
                WebQuery::KeymapSettings => {
                    serde_json::to_string(&app.query(KeymapSettings, context))
                }
                WebQuery::Editor(WebEditorQuery::ToolbarState) => {
                    serde_json::to_string(&app.query(EditorQuery(ToolbarState), context))
                }
            }
        })
        .map_err(js_error)?
        .map_err(js_error)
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

fn hide_loading_overlay() {
    if let Some(window) = web_sys::window()
        && let Some(document) = window.document()
        && let Some(loading_element) = document.get_element_by_id("loading")
    {
        loading_element.remove();
    }
}

fn show_error_overlay(message: &str) {
    if let Some(window) = web_sys::window()
        && let Some(document) = window.document()
        && let Some(status_element) = document.get_element_by_id("loading-status")
    {
        status_element.set_text_content(Some(message));
    }
}

fn install_beforeunload_flush() {
    let Some(browser_window) = web_sys::window() else {
        return;
    };
    let closure = Closure::<dyn FnMut()>::new(|| {
        if let Ok((mut context, window, app)) = web_app()
            && let Err(error) = context.update_window(window, |_, _, context| {
                app.update(context, |app, context| {
                    app.persist_state_now(context);
                });
            })
        {
            log::warn!("richmark: failed to flush workspace state before unload: {error}");
        }
    });
    browser_window.set_onbeforeunload(Some(closure.as_ref().unchecked_ref()));
    closure.forget();
}

/// Starts the Richmark web application using font binaries fetched by the host page.
///
/// The `fonts` array must contain `Uint8Array` entries starting with `IBM Plex Sans`, which
/// GPUI uses for `.SystemUIFont` fallback on WebAssembly.
#[wasm_bindgen]
pub fn start(fonts: js_sys::Array) -> Result<(), JsValue> {
    gpui_kit::platform::web_init();

    let mut font_blobs: Vec<Cow<'static, [u8]>> = Vec::with_capacity(fonts.length() as usize);
    for index in 0..fonts.length() {
        let entry = fonts.get(index);
        let bytes = entry.dyn_into::<js_sys::Uint8Array>().map_err(|_| {
            JsValue::from_str(&format!(
                "expected Uint8Array for font entry at index {index}"
            ))
        })?;
        font_blobs.push(Cow::Owned(bytes.to_vec()));
    }

    let Some(primary_font) = font_blobs.first() else {
        return Err(JsValue::from_str(
            "at least one font (IBM Plex Sans) must be loaded before starting GPUI on web",
        ));
    };

    let sans_asset: Arc<[u8]> = Arc::from(primary_font.as_ref());
    // `web/index.html` places IBMPlexMono-Regular at index 9 when available.
    let mono_asset: Arc<[u8]> = font_blobs
        .get(9)
        .map(|blob| Arc::from(blob.as_ref()))
        .unwrap_or_else(|| Arc::clone(&sans_asset));

    let platform = Rc::new(WebPlatform::new_with_backend_and_font_fallback(
        false,
        WebBackendPreference::Auto,
        CanvasFontFallback::EmojiAndCjk,
    ));
    let application = Application::with_platform(platform).with_assets(HostFontAssetSource {
        sans: sans_asset,
        mono: mono_asset,
    });

    application.run(move |context: &mut App| {
        gpui_kit::init(context);
        crate::register_bundled_themes(context);
        let initial_settings = crate::app::persistence::load_settings();
        let initial_keymap = crate::app::persistence::load_keymap();
        let initial_state = crate::app::persistence::load_state();
        crate::app::persistence::apply_persisted_themes_and_settings(&initial_settings, context);
        Theme::set_scrollbar_mode(ScrollbarMode::Hover, context);
        crate::init_keymap(initial_keymap, context);

        if let Err(error) = context.text_system().add_fonts(font_blobs) {
            log::error!("richmark: failed to register web fonts: {error}");
        }
        clear_font_resolution_cache();

        match gpui_kit::open_window(TitleBar::window_options(), context, |window, context| {
            context.new(|view_context| {
                RichmarkApp::new_persisted(initial_settings, initial_state, window, view_context)
            })
        }) {
            Ok((window, app)) => {
                WEB_APP.with(|state| *state.borrow_mut() = Some((context.to_async(), window, app)));
                install_beforeunload_flush();
                hide_loading_overlay();
                context.activate(true);
            }
            Err(error) => {
                log::error!("richmark: failed to open window: {error}");
                show_error_overlay(&format!("Failed to open GPUI window: {error}"));
            }
        }
    });

    Ok(())
}
