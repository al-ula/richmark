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

    let (launch_config, foreground) = match richmark::cli::parse_invocation_from_env() {
        Ok(richmark::cli::CliInvocation::Launch { config, foreground }) => (config, foreground),
        Ok(richmark::cli::CliInvocation::Control(ctl_args)) => {
            if let Err(error) = richmark::cli::ctl::run_ctl(ctl_args) {
                eprintln!("richmark: {error}");
                std::process::exit(1);
            }
            return;
        }
        Err(error) => {
            eprintln!("richmark: {error}");
            std::process::exit(1);
        }
    };
    if !foreground {
        if let Err(error) = richmark::cli::detach::spawn_detached(&launch_config) {
            eprintln!("richmark: {error}");
            std::process::exit(1);
        }
        return;
    }
    let mut launch_config = Some(launch_config);

    gpui_kit::application()
        .with_assets(DesktopAssets)
        .run(move |context: &mut App| {
            gpui_kit::init(context);
            richmark::register_bundled_themes(context);
            let initial_settings = richmark::app::persistence::load_settings();
            let initial_keymap = richmark::app::persistence::load_keymap();
            let session_lock = richmark::app::persistence::try_acquire_session_lock();
            let initial_state = richmark::app::persistence::load_state();
            richmark::app::persistence::apply_persisted_themes_and_settings(
                &initial_settings,
                context,
            );
            Theme::set_scrollbar_mode(ScrollbarMode::Hover, context);
            richmark::init_keymap(initial_keymap, context);
            richmark::register_app_menus(context);

            let window_bounds = initial_state
                .window
                .and_then(richmark::app::persistence::WindowState::to_window_bounds)
                .unwrap_or_else(|| {
                    WindowBounds::Windowed(Bounds::centered(
                        None,
                        size(px(1080.0), px(780.0)),
                        context,
                    ))
                });
            #[cfg(target_os = "linux")]
            let window_decorations = Some(initial_settings.window_decorations.to_gpui());
            let options = WindowOptions {
                window_bounds: Some(window_bounds),
                app_id: Some("io.github.al_ula.Richmark".to_owned()),
                #[cfg(target_os = "linux")]
                window_decorations,
                ..TitleBar::window_options()
            };

            let config = launch_config.take().unwrap_or_default();
            let mut session_lock = session_lock;
            match gpui_kit::open_window(options, context, |window, context| {
                context.new(|view_context| {
                    RichmarkApp::from_launch_config_with_persistence(
                        config,
                        initial_settings,
                        initial_state,
                        session_lock.take(),
                        window,
                        view_context,
                    )
                })
            }) {
                Ok((window_handle, entity)) => {
                    match richmark::ipc::bind_app_ipc_server(window_handle, entity.clone(), context)
                    {
                        Ok((guard, task)) => {
                            entity.update(context, |app, _context| {
                                app.attach_ipc_server(guard, task);
                            });
                        }
                        Err(error) => {
                            eprintln!("richmark: failed to start IPC server: {error}");
                        }
                    }
                    context.activate(true);
                }
                Err(error) => eprintln!("richmark: failed to open window: {error}"),
            }
        });
}

#[cfg(target_family = "wasm")]
fn main() {}
