use crate::RichmarkApp;
use crate::app::commands::{
    ActiveDocumentStats, ActiveExternalChangePending, ActiveStatusNotice, AppCommand,
    FooterVisible, SourceRevealed,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::separator::Separator;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement as _, Styled as _, div, px};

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
            .left("File changed on disk while you have unsaved edits.")
            .right(
                Button::new("external-change-reload")
                    .warning()
                    .xsmall()
                    .icon(IconName::RefreshCw)
                    .label("Reload")
                    .tooltip("Discard local edits and reload from disk")
                    .on_click(context.listener(move |this, _event, window, context| {
                        this.dispatch_command_in_window(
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
                    .label("Keep changes")
                    .tooltip("Dismiss warning and keep local edits")
                    .on_click(context.listener(move |this, _event, _window, context| {
                        this.dispatch_command(AppCommand::DismissExternalChange(tab_id), context);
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
    if !app.query(FooterVisible, context) {
        return None;
    }

    let theme = context.theme();
    let source_revealed = app.query(SourceRevealed, context).unwrap_or(false);
    let stats = app.query(ActiveDocumentStats, context);
    let status_notice = app.query(ActiveStatusNotice, context);
    let metric_label = app.status_metric().format(stats);
    let cursor_label = format!("Ln {}, Col {}", stats.line, stats.column);

    Some(
        StatusBar::new()
            .left(
                Button::new("footer-toggle-source")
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
                        this.dispatch_command(
                            AppCommand::SetSourceRevealed(!source_revealed),
                            context,
                        );
                    })),
            )
            .left(Separator::vertical().h(px(12.0)))
            .left(cursor_label)
            .when_some(status_notice, |bar, notice| {
                bar.left(Separator::vertical().h(px(12.0))).left(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .text_color(theme.muted_foreground)
                        .child(Spinner::new().xsmall().color(theme.muted_foreground))
                        .child(notice.label),
                )
            })
            .right(
                Button::new("footer-stats")
                    .ghost()
                    .xsmall()
                    .label(metric_label)
                    .tooltip("Click to switch metric")
                    .on_click(context.listener(|this, _event, _window, context| {
                        this.dispatch_command(AppCommand::CycleStatusMetric, context);
                    })),
            )
            .right(Separator::vertical().h(px(12.0)))
            .right("UTF-8")
            .into_any_element(),
    )
}
