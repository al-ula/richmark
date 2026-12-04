//! Collapsible sidebar hosting the app-level Files tree and active-tab Outline view.

use crate::RichmarkApp;
use crate::app::commands::{
    ActiveOutlineHeadings, ActiveSidebarPanel, AppCommand, SidebarOpen, SidebarPanel,
};
#[cfg(not(target_family = "wasm"))]
use crate::directory_tree::DirectoryEntryKind;
#[cfg(not(target_family = "wasm"))]
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
#[cfg(not(target_family = "wasm"))]
use gpui_kit::component::button::{Button, ButtonVariants as _};
#[cfg(not(target_family = "wasm"))]
use gpui_kit::component::list::ListItem;
use gpui_kit::component::scroll::ScrollableElement as _;
#[cfg(not(target_family = "wasm"))]
use gpui_kit::component::tab::{Tab, TabBar};
#[cfg(not(target_family = "wasm"))]
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};
#[cfg(not(target_family = "wasm"))]
use gpui_kit::{ClickEvent, MouseButton};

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
        .text_color(context.theme().muted_foreground)
        .child("Outline")
        .into_any_element();

    #[cfg(not(target_family = "wasm"))]
    let body = match active_panel {
        SidebarPanel::Files => render_files_panel(app, context),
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

#[cfg(not(target_family = "wasm"))]
fn render_files_panel(app: &RichmarkApp, context: &mut Context<RichmarkApp>) -> AnyElement {
    let theme = context.theme();
    let Some(directory) = app.open_directory() else {
        return div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .px_4()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("No folder open"),
            )
            .child(
                Button::new("sidebar-open-folder")
                    .outline()
                    .small()
                    .icon(IconName::FolderOpen)
                    .label("Open Folder…")
                    .on_click(context.listener(|this, _event, window, context| {
                        this.prompt_open_directory(window, context);
                    })),
            )
            .into_any_element();
    };

    let folder_name = directory.display_name().clone();
    let active_canonical_path = app.active_tab_canonical_path();
    let rows = directory.visible_rows();

    let items: Vec<AnyElement> = if rows.is_empty() {
        vec![
            div()
                .flex_shrink_0()
                .px_2()
                .py_1()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("Empty folder")
                .into_any_element(),
        ]
    } else {
        rows.iter()
            .enumerate()
            .map(|(index, row)| {
                let row_path = row.path.clone();
                let is_selected = row.kind == DirectoryEntryKind::File
                    && active_canonical_path.as_deref() == Some(row.path.as_path());
                let indent = px(6.0 + row.depth as f32 * 14.0);
                let text_color = if is_selected {
                    theme.secondary_foreground
                } else if row.is_hidden {
                    theme.muted_foreground.opacity(0.7)
                } else {
                    theme.foreground
                };
                let icon_color = if row.is_hidden {
                    theme.muted_foreground.opacity(0.6)
                } else {
                    theme.muted_foreground
                };

                let entry_icon = match row.kind {
                    DirectoryEntryKind::Directory => IconName::Folder,
                    DirectoryEntryKind::File => IconName::File,
                };
                let chevron = match row.kind {
                    DirectoryEntryKind::Directory => Some(if row.is_expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    }),
                    DirectoryEntryKind::File => None,
                };

                let mut item = ListItem::new(("dir-entry", index))
                    .flex_shrink_0()
                    .w_full()
                    .pl(indent)
                    .pr_2()
                    .py_1()
                    .rounded(theme.radius)
                    .selected(is_selected)
                    .accessibility_label(row.name.clone())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .w_full()
                            .overflow_hidden()
                            .child(
                                div()
                                    .w(px(12.0))
                                    .h(px(12.0))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when_some(chevron, |slot, chevron_icon| {
                                        slot.child(
                                            Icon::new(chevron_icon).xsmall().text_color(icon_color),
                                        )
                                    }),
                            )
                            .child(Icon::new(entry_icon).xsmall().text_color(icon_color))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(text_color)
                                    .when(is_selected, |label| {
                                        label.font_weight(FontWeight::MEDIUM)
                                    })
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(row.name.clone()),
                            ),
                    );

                match row.kind {
                    DirectoryEntryKind::Directory => {
                        item = item.on_click(context.listener(
                            move |this, _event, _window, context| {
                                this.dispatch_command(
                                    AppCommand::ToggleDirectoryEntry(row_path.clone()),
                                    context,
                                );
                            },
                        ));
                    }
                    DirectoryEntryKind::File => {
                        let middle_path = row_path.clone();
                        item = item
                            .on_click(context.listener(
                                move |this, event: &ClickEvent, window, context| {
                                    let preview = event.click_count() < 2;
                                    this.dispatch_command_in_window(
                                        AppCommand::OpenFilePath {
                                            path: row_path.clone(),
                                            preview,
                                        },
                                        window,
                                        context,
                                    );
                                },
                            ))
                            .on_mouse_down(
                                MouseButton::Middle,
                                context.listener(move |this, _event, window, context| {
                                    this.dispatch_command_in_window(
                                        AppCommand::OpenFilePath {
                                            path: middle_path.clone(),
                                            preview: false,
                                        },
                                        window,
                                        context,
                                    );
                                }),
                            );
                    }
                }

                item.into_any_element()
            })
            .collect()
    };

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_between()
                .gap_1()
                .pl_3()
                .pr_2()
                .pt_2()
                .pb_1()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.muted_foreground)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(folder_name),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_0p5()
                        .child(
                            Button::new("sidebar-refresh-dir")
                                .ghost()
                                .xsmall()
                                .icon(IconName::RefreshCw)
                                .tooltip("Refresh folder")
                                .on_click(context.listener(|this, _event, _window, context| {
                                    this.dispatch_command(AppCommand::RefreshDirectory, context);
                                })),
                        )
                        .child(
                            Button::new("sidebar-close-dir")
                                .ghost()
                                .xsmall()
                                .icon(IconName::X)
                                .tooltip("Close folder")
                                .on_click(context.listener(|this, _event, _window, context| {
                                    this.dispatch_command(AppCommand::CloseDirectory, context);
                                })),
                        ),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .gap_0p5()
                .px_1p5()
                .pb_2()
                .overflow_y_scrollbar()
                .id("directory-tree-list")
                .children(items),
        )
        .into_any_element()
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
                .text_color(theme.muted_foreground)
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
                        row.bg(theme.secondary)
                            .text_color(theme.secondary_foreground)
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .when(!is_active, |row| {
                        row.text_color(theme.muted_foreground)
                            .hover(|style| style.bg(theme.secondary).text_color(theme.foreground))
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
