//! Native Files panel tree, inline create/rename input, and right-click context menus.

use super::context_menu::{
    build_file_context_menu, build_folder_context_menu, build_root_context_menu,
};
use crate::RichmarkApp;
use crate::app::commands::AppCommand;
use crate::app::directory::DirectoryEditKind;
use crate::directory_tree::DirectoryEntryKind;
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClickEvent, Context, Entity, FontWeight, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ParentElement as _, Styled as _, div, px,
};

/// Renders the native Files sidebar panel with root header, directory rows, inline edit input,
/// and right-click context menus.
pub(super) fn render_files_panel(
    app: &RichmarkApp,
    context: &mut Context<RichmarkApp>,
) -> AnyElement {
    let foreground = context.theme().foreground;
    let muted_foreground = context.theme().muted_foreground;
    let secondary_foreground = context.theme().secondary_foreground;
    let radius = context.theme().radius;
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
                    .text_color(muted_foreground)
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

    let root_path = directory.root().to_path_buf();
    let folder_name = directory.display_name().clone();
    let active_canonical_path = app.active_tab_canonical_path();
    let rows = directory.visible_rows();
    let app_entity = context.entity().downgrade();
    let active_edit = app
        .directory_edit
        .as_ref()
        .map(|edit| (edit.kind.clone(), edit.input.clone()));

    let mut items: Vec<AnyElement> = Vec::with_capacity(rows.len() + 1);

    if let Some((
        DirectoryEditKind::NewFile { parent } | DirectoryEditKind::NewFolder { parent },
        input,
    )) = active_edit.as_ref()
        && *parent == root_path
    {
        let icon = match active_edit.as_ref().map(|(kind, _)| kind) {
            Some(DirectoryEditKind::NewFolder { .. }) => IconName::Folder,
            _ => IconName::File,
        };
        items.push(render_inline_edit_row(0, icon, input, context));
    }

    if rows.is_empty() && items.is_empty() {
        items.push(
            div()
                .flex_shrink_0()
                .px_2()
                .py_1()
                .text_xs()
                .text_color(muted_foreground)
                .child("Empty folder")
                .into_any_element(),
        );
    } else {
        for (index, row) in rows.iter().enumerate() {
            let is_renaming = matches!(
                active_edit.as_ref(),
                Some((DirectoryEditKind::Rename { path, .. }, _)) if *path == row.path
            );

            if is_renaming && let Some((_, input)) = active_edit.as_ref() {
                let icon = match row.kind {
                    DirectoryEntryKind::Directory => IconName::Folder,
                    DirectoryEntryKind::File => IconName::File,
                };
                items.push(render_inline_edit_row(row.depth, icon, input, context));
            } else {
                let row_path = row.path.clone();
                let is_selected = row.kind == DirectoryEntryKind::File
                    && active_canonical_path.as_deref() == Some(row.path.as_path());
                let indent = px(6.0 + row.depth as f32 * 14.0);
                let text_color = if is_selected {
                    secondary_foreground
                } else if row.is_hidden {
                    muted_foreground.opacity(0.7)
                } else {
                    foreground
                };
                let icon_color = if row.is_hidden {
                    muted_foreground.opacity(0.6)
                } else {
                    muted_foreground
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
                    .rounded(radius)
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

                let context_path = row_path.clone();
                let context_kind = row.kind;
                let context_app = app_entity.clone();
                let fallback_parent = root_path.clone();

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

                let wrapped = div()
                    .id(("dir-entry-ctx", index))
                    .flex_shrink_0()
                    .w_full()
                    .child(item)
                    .context_menu(move |menu, _window, _context| match context_kind {
                        DirectoryEntryKind::File => {
                            let parent = context_path
                                .parent()
                                .map(std::path::Path::to_path_buf)
                                .unwrap_or_else(|| fallback_parent.clone());
                            build_file_context_menu(
                                menu,
                                context_path.clone(),
                                parent,
                                context_app.clone(),
                            )
                        }
                        DirectoryEntryKind::Directory => build_folder_context_menu(
                            menu,
                            context_path.clone(),
                            context_app.clone(),
                        ),
                    });
                items.push(wrapped.into_any_element());
            }

            if row.kind == DirectoryEntryKind::Directory
                && let Some((
                    DirectoryEditKind::NewFile { parent } | DirectoryEditKind::NewFolder { parent },
                    input,
                )) = active_edit.as_ref()
                && *parent == row.path
            {
                let icon = match active_edit.as_ref().map(|(kind, _)| kind) {
                    Some(DirectoryEditKind::NewFolder { .. }) => IconName::Folder,
                    _ => IconName::File,
                };
                items.push(render_inline_edit_row(row.depth + 1, icon, input, context));
            }
        }
    }

    let header_root = root_path.clone();
    let header_app = app_entity.clone();
    let tree_root = root_path;
    let tree_app = app_entity;

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .child(
            div()
                .id("sidebar-root-header")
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
                        .text_color(muted_foreground)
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
                )
                .context_menu(move |menu, _window, _context| {
                    build_root_context_menu(menu, header_root.clone(), header_app.clone())
                }),
        )
        .child(
            div()
                .id("directory-tree-area")
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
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
                .context_menu(move |menu, _window, _context| {
                    build_root_context_menu(menu, tree_root.clone(), tree_app.clone())
                }),
        )
        .into_any_element()
}

fn render_inline_edit_row(
    depth: usize,
    icon: IconName,
    input: &Entity<InputState>,
    context: &mut Context<RichmarkApp>,
) -> AnyElement {
    let theme = context.theme();
    let indent = px(6.0 + depth as f32 * 14.0);

    div()
        .id("dir-inline-edit-row")
        .flex_shrink_0()
        .w_full()
        .pl(indent)
        .pr_2()
        .py_0p5()
        .flex()
        .items_center()
        .gap_1()
        .on_key_down(
            context.listener(|this, event: &KeyDownEvent, _window, context| {
                if event.keystroke.key == "escape" {
                    this.cancel_directory_edit(context);
                }
            }),
        )
        .child(div().w(px(12.0)).h(px(12.0)).flex_shrink_0())
        .child(Icon::new(icon).xsmall().text_color(theme.muted_foreground))
        .child(div().flex_1().min_w_0().child(Input::new(input).xsmall()))
        .into_any_element()
}
