use crate::RichmarkApp;
use crate::app::commands::{
    ActiveDocumentStats, ActiveExternalChangePending, ActiveStatusNotice, ActiveTabIndex,
    ActiveTabIsBinary, ActiveTabIsReadOnly, AlwaysShowTabBar, AppCommand, EditorQuery,
    FooterVisible, SourceRevealed,
};
use crate::document_tab::DocumentTab;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::separator::Separator;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClickEvent, Context, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Styled as _, div, px,
};
use gpui_rich::gpui::view::ViewState;
use gpui_rich::model::command::RichCommand;

const ZOOM_MIN: f32 = 0.5;
const ZOOM_MAX: f32 = 2.0;
const ZOOM_STEP: f32 = 0.1;
const ZOOM_EPSILON: f32 = 0.001;

pub(crate) fn render_empty_workspace(
    app: &RichmarkApp,
    context: &mut Context<RichmarkApp>,
) -> AnyElement {
    let can_create = app.policy.allows_user_command(&AppCommand::NewTab);
    let can_open = app.policy.allows_local_open();
    #[cfg(not(target_family = "wasm"))]
    let open_label = "Open File…";
    #[cfg(target_family = "wasm")]
    let open_label = "Import File…";

    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .flex_wrap()
        .content_center()
        .gap_2()
        .when(can_create, |pane| {
            pane.child(
                Button::new("empty-workspace-new-tab")
                    .label("New Tab")
                    .primary()
                    .on_click(context.listener(|app, _, window, context| {
                        app.dispatch_user_command_in_window(AppCommand::NewTab, window, context);
                    })),
            )
        })
        .when(can_open, |pane| {
            pane.child(
                Button::new("empty-workspace-open-file")
                    .label(open_label)
                    .outline()
                    .on_click(context.listener(|app, _, window, context| {
                        app.prompt_open_document(window, context);
                    })),
            )
        })
        .when(!can_create && !can_open, |pane| {
            pane.child("No document open")
        })
        .into_any_element()
}

/// Renders the centered notice pane shown when an unsupported binary file tab is active.
pub fn render_binary_notice(tab: &DocumentTab, context: &mut Context<RichmarkApp>) -> AnyElement {
    let theme = context.theme();
    #[cfg(not(target_family = "wasm"))]
    let path = tab.native_path();
    #[cfg(target_family = "wasm")]
    let _ = tab;

    let container = div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .px_6()
        .bg(theme.background)
        .child(
            div()
                .text_lg()
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.foreground)
                .child("Could not open file"),
        )
        .child(
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child("Binary files are not supported"),
        );

    #[cfg(not(target_family = "wasm"))]
    let container = container.when_some(path, |pane, target_path| {
        pane.child(
            div().pt_2().child(
                Button::new("open-in-default-app")
                    .outline()
                    .small()
                    .label("Open in Default App")
                    .on_click(context.listener(move |this, _event, _window, context| {
                        this.dispatch_user_command(
                            AppCommand::OpenInDefaultApp(target_path.clone()),
                            context,
                        );
                    })),
            ),
        )
    });

    container.into_any_element()
}

/// Renders the warning ribbon above the footer when the active document changed on disk
/// while local unsaved edits exist.
pub fn render_external_change_ribbon(
    app: &RichmarkApp,
    context: &mut Context<RichmarkApp>,
) -> Option<AnyElement> {
    if !app.query(ActiveExternalChangePending, context) {
        return None;
    }

    let tab_id = app.active_tab_id()?;
    let theme = context.theme();

    let notice_text = if app
        .active_tab()
        .and_then(DocumentTab::native_path)
        .is_some()
    {
        "File changed on disk."
    } else {
        "File changed externally."
    };

    Some(
        StatusBar::new()
            .bg(theme.warning.opacity(0.12))
            .border_color(theme.warning.opacity(0.35))
            .text_color(theme.foreground)
            .left(
                Icon::new(IconName::TriangleAlert)
                    .small()
                    .text_color(theme.warning),
            )
            .left(notice_text)
            .right(
                Button::new("external-change-reload")
                    .warning()
                    .xsmall()
                    .icon(IconName::RefreshCw)
                    .label("Reload")
                    .on_click(context.listener(move |this, _event, window, context| {
                        this.dispatch_user_command_in_window(
                            AppCommand::ReloadFromDisk(tab_id),
                            window,
                            context,
                        );
                    })),
            )
            .right(
                Button::new("external-change-keep")
                    .ghost()
                    .xsmall()
                    .label("Keep")
                    .on_click(context.listener(move |this, _event, _window, context| {
                        this.dispatch_user_command(
                            AppCommand::DismissExternalChange(tab_id),
                            context,
                        );
                    })),
            )
            .into_any_element(),
    )
}

/// Renders the compact footer status bar when visible.
pub fn render_footer_bar(
    app: &RichmarkApp,
    context: &mut Context<RichmarkApp>,
) -> Option<AnyElement> {
    if app.active_tab().is_none() || !app.query(FooterVisible, context) {
        return None;
    }

    if app.query(ActiveTabIsBinary, context) {
        return Some(StatusBar::new().right("Binary").into_any_element());
    }

    let footer_ui = app.policy.ui.footer;
    let theme = context.theme();
    let source_revealed = app.query(SourceRevealed, context).unwrap_or(false);
    let read_only = app.query(ActiveTabIsReadOnly, context);
    let stats = app.query(ActiveDocumentStats, context);
    let status_notice = app.query(ActiveStatusNotice, context);
    let zoom = app
        .query(EditorQuery(ViewState), context)
        .map_or(1.0, |snapshot| snapshot.zoom);
    let zoom_percent = (zoom * 100.0).round() as u32;
    let zoom_label = format!("{zoom_percent}%");
    let is_default_zoom = (zoom - 1.0).abs() < ZOOM_EPSILON;
    let metric_label = app.status_metric().format(stats);
    let cursor_label = format!("Ln {}, Col {}", stats.line, stats.column);

    let mut left_items: Vec<AnyElement> = Vec::new();
    if footer_ui.source_toggle {
        let can_toggle_source = app
            .policy
            .allows_user_command(&AppCommand::SetSourceRevealed(!source_revealed));
        left_items.push(
            Button::new("footer-toggle-source")
                .disabled(!can_toggle_source)
                .ghost()
                .xsmall()
                .icon(IconName::Code)
                .label(if source_revealed { "Source" } else { "Rich" })
                .when(source_revealed, |button| {
                    button
                        .bg(theme.secondary)
                        .text_color(theme.secondary_foreground)
                })
                .on_click(context.listener(move |this, _event, _window, context| {
                    this.dispatch_user_command(
                        AppCommand::SetSourceRevealed(!source_revealed),
                        context,
                    );
                }))
                .into_any_element(),
        );
    }
    if footer_ui.cursor_position {
        left_items.push(div().child(cursor_label).into_any_element());
    }
    if let Some(notice) = status_notice {
        left_items.push(
            div()
                .flex()
                .items_center()
                .gap(px(5.0))
                .text_color(theme.muted_foreground)
                .child(Spinner::new().xsmall().color(theme.muted_foreground))
                .child(notice.label)
                .into_any_element(),
        );
    }

    let mut right_items: Vec<AnyElement> = Vec::new();
    if footer_ui.status_metric {
        let can_cycle_metric = app
            .policy
            .allows_user_command(&AppCommand::CycleStatusMetric);
        right_items.push(
            Button::new("footer-stats")
                .ghost()
                .xsmall()
                .label(metric_label)
                .disabled(!can_cycle_metric)
                .when(can_cycle_metric, |button| button.tooltip("Switch metric"))
                .on_click(context.listener(|this, _event, _window, context| {
                    this.dispatch_user_command(AppCommand::CycleStatusMetric, context);
                }))
                .into_any_element(),
        );
    }
    if read_only {
        let can_unlock = app
            .policy
            .allows_user_command(&AppCommand::SetReadOnly(false));
        right_items.push(
            Button::new("footer-read-only")
                .ghost()
                .xsmall()
                .icon(IconName::Lock)
                .label("Read-only")
                .disabled(!can_unlock)
                .when(can_unlock, |button| button.tooltip("Unlock"))
                .on_click(context.listener(|this, _event, _window, context| {
                    this.dispatch_user_command(AppCommand::SetReadOnly(false), context);
                }))
                .into_any_element(),
        );
    }
    if footer_ui.encoding {
        right_items.push(div().child("UTF-8").into_any_element());
    }
    if footer_ui.zoom {
        let can_adjust_zoom = app.policy.allows_user_command_id("rich.view.adjust_zoom");
        let can_reset_zoom = app.policy.allows_user_command_id("rich.view.reset_zoom");
        right_items.push(
            div()
                .flex()
                .items_center()
                .gap(px(2.0))
                .child(
                    Button::new("footer-zoom-out")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Minus)
                        .disabled(!can_adjust_zoom || zoom <= ZOOM_MIN + ZOOM_EPSILON)
                        .on_click(context.listener(|this, _event, _window, context| {
                            this.dispatch_user_command(
                                AppCommand::Editor(RichCommand::AdjustZoom(-ZOOM_STEP)),
                                context,
                            );
                        })),
                )
                .child(
                    Button::new("footer-zoom-reset")
                        .ghost()
                        .xsmall()
                        .min_w(px(40.0))
                        .label(zoom_label)
                        .disabled(!can_reset_zoom)
                        .when(can_reset_zoom && !is_default_zoom, |button| {
                            button.tooltip("Reset zoom")
                        })
                        .on_click(context.listener(|this, _event, _window, context| {
                            this.dispatch_user_command(
                                AppCommand::Editor(RichCommand::ResetZoom),
                                context,
                            );
                        })),
                )
                .child(
                    Button::new("footer-zoom-in")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Plus)
                        .disabled(!can_adjust_zoom || zoom >= ZOOM_MAX - ZOOM_EPSILON)
                        .on_click(context.listener(|this, _event, _window, context| {
                            this.dispatch_user_command(
                                AppCommand::Editor(RichCommand::AdjustZoom(ZOOM_STEP)),
                                context,
                            );
                        })),
                )
                .into_any_element(),
        );
    }

    let mut status_bar = StatusBar::new();
    for (index, item) in left_items.into_iter().enumerate() {
        if index > 0 {
            status_bar = status_bar.left(Separator::vertical().h(px(12.0)));
        }
        status_bar = status_bar.left(item);
    }
    for (index, item) in right_items.into_iter().enumerate() {
        if index > 0 {
            status_bar = status_bar.right(Separator::vertical().h(px(12.0)));
        }
        status_bar = status_bar.right(item);
    }
    Some(status_bar.into_any_element())
}

fn build_document_tab_bar(app: &RichmarkApp, context: &mut Context<RichmarkApp>) -> Option<TabBar> {
    if app.tabs().is_empty() {
        return None;
    }
    match app.policy.ui.tab_bar {
        crate::TabBarMode::Hidden => return None,
        crate::TabBarMode::Auto
            if app.tabs().len() <= 1 && !app.query(AlwaysShowTabBar, context) =>
        {
            return None;
        }
        crate::TabBarMode::Auto | crate::TabBarMode::Always => {}
    }

    let theme = context.theme();
    let active_index = app.query(ActiveTabIndex, context);
    let allow_close_tab = app.policy.allows_user_command(&AppCommand::CloseTab(0));

    let tabs: Vec<Tab> = app
        .tabs()
        .iter()
        .map(|tab| {
            let tab_id = tab.id();
            let label = tab.display_title(context);
            let is_preview = tab.is_preview(context);
            let is_read_only = tab.is_read_only();
            Tab::new()
                .label(label)
                .when(is_read_only, |tab_item| {
                    tab_item.prefix(
                        Icon::new(IconName::Lock)
                            .xsmall()
                            .text_color(theme.muted_foreground),
                    )
                })
                .when(is_preview, |tab_item| tab_item.italic())
                .when(is_preview, |tab_item| {
                    tab_item.on_click(context.listener(
                        move |this, event: &ClickEvent, window, context| {
                            if event.click_count() >= 2 {
                                this.dispatch_user_command_in_window(
                                    AppCommand::PromotePreviewTab(tab_id),
                                    window,
                                    context,
                                );
                            }
                        },
                    ))
                })
                .when(allow_close_tab, |tab_item| {
                    tab_item
                        .on_mouse_down(
                            MouseButton::Middle,
                            context.listener(move |this, _event, window, context| {
                                context.stop_propagation();
                                this.dispatch_user_command_in_window(
                                    AppCommand::CloseTab(tab_id),
                                    window,
                                    context,
                                );
                            }),
                        )
                        .suffix(
                            div()
                                .pl_1()
                                .on_mouse_down(MouseButton::Left, |_event, _window, application| {
                                    application.stop_propagation();
                                })
                                .child(
                                    Button::new(("close-tab", tab_id))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::X)
                                        .on_click(context.listener(
                                            move |this, _event, window, context| {
                                                this.dispatch_user_command_in_window(
                                                    AppCommand::CloseTab(tab_id),
                                                    window,
                                                    context,
                                                );
                                            },
                                        )),
                                ),
                        )
                })
        })
        .collect();

    Some(
        TabBar::new("document-tabs")
            .segmented()
            .small()
            .max_width(px(200.0))
            .track_scroll(app.tab_scroll_handle())
            .selected_index(active_index)
            .on_click(context.listener(|this, index: &usize, window, context| {
                this.dispatch_user_command_in_window(
                    AppCommand::SelectTab(*index),
                    window,
                    context,
                );
            }))
            .children(tabs),
    )
}

/// Renders the document tab strip inside a bordered container for embedding in the SSD top bar.
pub(crate) fn render_inline_tab_bar(
    app: &RichmarkApp,
    context: &mut Context<RichmarkApp>,
) -> Option<AnyElement> {
    let tab_bar = build_document_tab_bar(app, context)?;
    let theme = context.theme();
    let allow_new_tab = app.policy.allows_user_command(&AppCommand::NewTab);

    Some(
        div()
            .flex_1()
            .min_w_0()
            .mx_2()
            .px(px(3.0))
            .py(px(2.0))
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .flex()
            .items_center()
            .gap_1()
            .on_mouse_down(MouseButton::Left, |_event, _window, application| {
                application.stop_propagation();
            })
            .on_mouse_up(MouseButton::Left, |_event, _window, application| {
                application.stop_propagation();
            })
            .child(div().min_w_0().child(tab_bar))
            .when(allow_new_tab, |bar| {
                bar.child(
                    Button::new("new-tab")
                        .ghost()
                        .small()
                        .icon(IconName::Plus)
                        .on_click(context.listener(|this, _event, window, context| {
                            this.dispatch_user_command_in_window(
                                AppCommand::NewTab,
                                window,
                                context,
                            );
                        })),
                )
            })
            .into_any_element(),
    )
}

/// Renders the document tab strip and new-tab button when multiple tabs are open or the tab bar is
/// configured to stay visible with a single tab.
pub fn render_tab_bar(app: &RichmarkApp, context: &mut Context<RichmarkApp>) -> Option<AnyElement> {
    let tab_bar = build_document_tab_bar(app, context)?;
    let theme = context.theme();

    Some(
        div()
            .w_full()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.background)
            .px_2()
            .py_1()
            .flex()
            .items_center()
            .gap_1()
            .child(div().min_w_0().child(tab_bar))
            .when(app.policy.allows_user_command(&AppCommand::NewTab), |bar| {
                bar.child(
                    Button::new("new-tab")
                        .ghost()
                        .small()
                        .icon(IconName::Plus)
                        .on_click(context.listener(|this, _event, window, context| {
                            this.dispatch_user_command_in_window(
                                AppCommand::NewTab,
                                window,
                                context,
                            );
                        })),
                )
            })
            .into_any_element(),
    )
}
