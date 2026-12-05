//! Native desktop entrypoint for Richmark.

#[cfg(not(target_family = "wasm"))]
fn main() {
    use gpui_kit::assets::Assets;
    use gpui_kit::component::scroll::ScrollbarMode;
    use gpui_kit::component::{Theme, TitleBar};
    use gpui_kit::{
        App, AppContext as _, AssetSource, Bounds, SharedString, WindowBounds, WindowOptions, px,
        size,
    };
    use gpui_rich::gpui::view::register_default_keybindings;
    use richmark::RichmarkApp;
    use richmark::chrome::RichmarkIcons;
    use std::borrow::Cow;

    struct DesktopAssets;

    impl AssetSource for DesktopAssets {
        fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
            if let Some(icon) = RichmarkIcons.load(path)? {
                return Ok(Some(icon));
            }
            Assets.load(path)
        }

        fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
            let mut entries = RichmarkIcons.list(path)?;
            entries.extend(Assets.list(path)?);
            Ok(entries)
        }
    }

    let launch_config = match richmark::cli::parse_from_env() {
        Ok(config) => config,
        Err(error) => {
            eprintln!("richmark: {error}");
            std::process::exit(1);
        }
    };
    let mut launch_config = Some(launch_config);

    gpui_kit::application()
        .with_assets(DesktopAssets)
        .run(move |context: &mut App| {
            gpui_kit::init(context);
            richmark::register_bundled_themes(context);
            Theme::set_scrollbar_mode(ScrollbarMode::Hover, context);
            register_default_keybindings(context);
            richmark::register_keybindings(context);

            let bounds = Bounds::centered(None, size(px(1080.0), px(780.0)), context);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..TitleBar::window_options()
            };

            let config = launch_config.take().unwrap_or_default();
            match gpui_kit::open_window(options, context, |window, context| {
                context.new(|view_context| {
                    RichmarkApp::from_launch_config(config, window, view_context)
                })
            }) {
                Ok(_) => context.activate(true),
                Err(error) => eprintln!("richmark: failed to open window: {error}"),
            }
        });
}

#[cfg(target_family = "wasm")]
fn main() {}
