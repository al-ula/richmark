//! Collapsible sidebar hosting the app-level Files tree and active-tab Outline view.

#[cfg(not(target_family = "wasm"))]
mod context_menu;
#[cfg(not(target_family = "wasm"))]
mod files;

use crate::RichmarkApp;
use crate::app::commands::{
    ActiveOutlineHeadings, ActiveSidebarPanel, AppCommand, SidebarOpen, SidebarPanel,
};
use gpui_kit::component::ActiveTheme as _;
#[cfg(not(target_family = "wasm"))]
use gpui_kit::component::Sizable as _;
use gpui_kit::component::scroll::ScrollableElement as _;
#[cfg(not(target_family = "wasm"))]
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

/// Renders the collapsible sidebar when open, remembering the last active panel.
pub fn render_sidebar(app: &RichmarkApp, context: &mut Context<RichmarkApp>) -> Option<AnyElement> {
    if !app.query(SidebarOpen, context) {
        return None;
    }

    let border_color = context.theme().border;
    let sidebar_bg = context.theme().sidebar;
    let active_panel = app.query(ActiveSidebarPanel, context);

    #[cfg(not(target_family = "wasm"))]
    let header = {
        let selected_index = match active_panel {
            SidebarPanel::Files => 0,
            SidebarPanel::Outline => 1,
        };
        div()
            .flex_shrink_0()
            .px_2()
            .pt_2()
            .pb_2()
            .border_b_1()
            .border_color(border_color)
            .child(
                TabBar::new("sidebar-panel-switcher")
                    .segmented()
                    .xsmall()
                    .w_full()
                    .selected_index(selected_index)
                    .on_click(context.listener(|this, index: &usize, _window, context| {
                        let panel = if *index == 0 {
                            SidebarPanel::Files
                        } else {
                            SidebarPanel::Outline
                        };
                        this.dispatch_command(AppCommand::SetSidebarPanel(panel), context);
                    }))
                    .child(Tab::new().label("Files").flex_1())
                    .child(Tab::new().label("Outline").flex_1()),
            )
            .into_any_element()
    };

    #[cfg(target_family = "wasm")]
    let header = div()
        .flex_shrink_0()
        .px_4()
        .pt_3()
        .pb_2()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(context.theme().sidebar_foreground)
        .child("Outline")
        .into_any_element();

    #[cfg(not(target_family = "wasm"))]
    let body = match active_panel {
        SidebarPanel::Files => files::render_files_panel(app, context),
        SidebarPanel::Outline => render_outline_panel(app, context),
    };

    #[cfg(target_family = "wasm")]
    let body = {
        let _ = active_panel;
        render_outline_panel(app, context)
    };

    Some(
        div()
            .w(px(232.0))
            .h_full()
            .min_h_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(sidebar_bg)
            .border_r_1()
            .border_color(border_color)
            .child(header)
            .child(body)
            .into_any_element(),
    )
}

fn render_outline_panel(app: &RichmarkApp, context: &mut Context<RichmarkApp>) -> AnyElement {
    let theme = context.theme();
    let headings = app.query(ActiveOutlineHeadings, context);
    let cursor_offset = app.active_cursor_byte_offset(context);
    let active_heading_index = headings
        .iter()
        .rposition(|heading| heading.line_offset <= cursor_offset);

    let items: Vec<AnyElement> = if headings.is_empty() {
        vec![
            div()
                .flex_shrink_0()
                .px_2()
                .py_1()
                .text_xs()
                .text_color(theme.sidebar_foreground.opacity(0.7))
                .child("No headings yet")
                .into_any_element(),
        ]
    } else {
        headings
            .into_iter()
            .enumerate()
            .map(|(index, heading)| {
                let is_active = active_heading_index == Some(index);
                let indent = px(8.0 + f32::from(heading.level.saturating_sub(1)) * 12.0);
                let target_offset = heading.content_offset;

                div()
                    .id(("outline-heading", index))
                    .flex_shrink_0()
                    .w_full()
                    .pl(indent)
                    .pr_2()
                    .py_1()
                    .rounded(theme.radius)
                    .text_xs()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .when(is_active, |row| {
                        row.bg(theme.sidebar_accent)
                            .text_color(theme.sidebar_accent_foreground)
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .when(!is_active, |row| {
                        row.text_color(theme.sidebar_foreground).hover(|style| {
                            style
                                .bg(theme.sidebar_accent)
                                .text_color(theme.sidebar_accent_foreground)
                        })
                    })
                    .on_click(context.listener(move |this, _event, window, context| {
                        this.dispatch_command_in_window(
                            AppCommand::JumpToOffset(target_offset),
                            window,
                            context,
                        );
                    }))
                    .child(heading.text)
                    .into_any_element()
            })
            .collect()
    };

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .gap_1()
        .px_2()
        .pt_2()
        .pb_2()
        .overflow_y_scrollbar()
        .id("outline-list")
        .children(items)
        .into_any_element()
}
