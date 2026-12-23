//! Files panel tree, inline create/rename input, and capability-aware context menus across
//! native desktop, browser WebStorage VFS, and future storage backends.

use super::context_menu::{
    build_file_context_menu, build_folder_context_menu, build_root_context_menu,
};
use crate::RichmarkApp;
use crate::app::commands::AppCommand;
use crate::app::directory::DirectoryEditKind;
use crate::directory_tree::DirectoryEntryKind;
use crate::storage::{StorageMultiplicity, VfsPath};
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClickEvent, Context, Entity, FontWeight, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ParentElement as _, Styled as _, div, px, uniform_list,
};
use std::ops::Range;

/// Renders the Files sidebar panel with root header, directory rows, inline edit input,
/// and right-click context menus driven by the active backend's [`crate::storage::StorageCapabilities`].
pub(super) fn render_files_panel(
    app: &RichmarkApp,
    context: &mut Context<RichmarkApp>,
) -> AnyElement {
    let foreground = context.theme().foreground;
    let muted_foreground = context.theme().muted_foreground;
    let secondary_foreground = context.theme().secondary_foreground;
    let radius = context.theme().radius;

    let Some(directory) = app.open_directory() else {
        #[cfg(not(target_family = "wasm"))]
        let action_button = app.policy.allows_open_folder().then(|| {
            Button::new("sidebar-open-folder")
                .outline()
                .small()
                .icon(IconName::FolderOpen)
                .label("Open Folder…")
                .on_click(context.listener(|this, _event, window, context| {
                    this.prompt_open_directory(window, context);
                }))
        });
        #[cfg(target_family = "wasm")]
        let action_button: Option<Button> = None;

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
            .when_some(action_button, |container, button| container.child(button))
            .into_any_element();
    };

    let capabilities = directory.capabilities();
    let policy = app.policy.clone();
    let can_close = capabilities.multiplicity != StorageMultiplicity::Singular
        && policy.allows_user_command(&AppCommand::CloseDirectory);
    let can_create_file = policy.allows_user_command(&AppCommand::CreateDirectoryFile {
        parent: VfsPath::root(),
        name: String::new(),
    });
    let can_refresh = policy.allows_user_command(&AppCommand::RefreshDirectory);
    let folder_name = directory.display_name().clone();
    let active_vfs_path = app.active_tab_vfs_path();
    let rows = directory.visible_rows();
    let row_count = rows.len();
    let app_entity = context.entity().downgrade();
    let active_edit = app
        .directory_edit
        .as_ref()
        .map(|edit| (edit.kind.clone(), edit.input.clone()));

    let inline_insert = match active_edit.as_ref() {
        Some((
            DirectoryEditKind::NewFile { parent } | DirectoryEditKind::NewFolder { parent },
            input,
        )) => {
            let icon = match active_edit.as_ref().map(|(kind, _)| kind) {
                Some(DirectoryEditKind::NewFolder { .. }) => IconName::Folder,
                _ => IconName::File,
            };
            if parent.is_root() {
                Some((0usize, 0usize, icon, input.clone()))
            } else {
                rows.iter()
                    .enumerate()
                    .find(|(_, row)| {
                        row.kind == DirectoryEntryKind::Directory && row.path == *parent
                    })
                    .map(|(position, row)| (position + 1, row.depth + 1, icon, input.clone()))
            }
        }
        _ => None,
    };

    let total_items = row_count + usize::from(inline_insert.is_some());
    let scroll_handle = app.files_scroll_handle.clone();
    let header_app = app_entity.clone();
    let tree_app = app_entity.clone();
    let list_policy = policy.clone();
    let header_policy = policy.clone();
    let tree_policy = policy;

    let list_body: AnyElement = if total_items == 0 {
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .px_1p5()
            .pb_2()
            .child(
                div()
                    .flex_shrink_0()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .text_color(muted_foreground)
                    .child("Empty folder"),
            )
            .into_any_element()
    } else {
        let list_app = app_entity;
        let list_active_path = active_vfs_path;
        let list_active_edit = active_edit;
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                uniform_list(
                    "directory-tree-list",
                    total_items,
                    context.processor(move |this, range: Range<usize>, _window, context| {
                        let Some(directory) = this.open_directory() else {
                            return Vec::new();
                        };
                        let rows = directory.visible_rows();
                        let row_capabilities = directory.capabilities();
                        let mut rendered = Vec::with_capacity(range.len());
                        for item_index in range {
                            if let Some((insert_at, depth, icon, ref input)) = inline_insert
                                && item_index == insert_at
                            {
                                rendered.push(render_inline_edit_row(depth, icon, input, context));
                                continue;
                            }
                            let row_index = match &inline_insert {
                                Some((insert_at, ..)) if item_index > *insert_at => item_index - 1,
                                _ => item_index,
                            };
                            let Some(row) = rows.get(row_index) else {
                                continue;
                            };

                            let is_renaming = matches!(
                                list_active_edit.as_ref(),
                                Some((DirectoryEditKind::Rename { path, .. }, _))
                                    if *path == row.path
                            );
                            if is_renaming && let Some((_, input)) = list_active_edit.as_ref() {
                                let icon = match row.kind {
                                    DirectoryEntryKind::Directory => IconName::Folder,
                                    DirectoryEntryKind::File => IconName::File,
                                };
                                rendered
                                    .push(render_inline_edit_row(row.depth, icon, input, context));
                                continue;
                            }

                            let row_path = row.path.clone();
                            let is_selected = row.kind == DirectoryEntryKind::File
                                && list_active_path.as_ref() == Some(&row.path);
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

                            let mut item = ListItem::new(("dir-entry", row_index))
                                .flex_shrink_0()
                                .w_full()
                                .h(px(24.0))
                                .pl(indent)
                                .pr_2()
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
                                                        Icon::new(chevron_icon)
                                                            .xsmall()
                                                            .text_color(icon_color),
                                                    )
                                                }),
                                        )
                                        .child(
                                            Icon::new(entry_icon).xsmall().text_color(icon_color),
                                        )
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
                            let context_app = list_app.clone();

                            match row.kind {
                                DirectoryEntryKind::Directory => {
                                    item = item.on_click(context.listener(
                                        move |this, _event, _window, context| {
                                            this.dispatch_user_command(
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
                                                this.dispatch_user_command_in_window(
                                                    AppCommand::OpenEntry {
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
                                            context.listener(
                                                move |this, _event, window, context| {
                                                    this.dispatch_user_command_in_window(
                                                        AppCommand::OpenEntry {
                                                            path: middle_path.clone(),
                                                            preview: false,
                                                        },
                                                        window,
                                                        context,
                                                    );
                                                },
                                            ),
                                        );
                                }
                            }

                            let row_policy = list_policy.clone();
                            let wrapped = div()
                                .id(("dir-entry-ctx", row_index))
                                .w_full()
                                .pb_0p5()
                                .child(item)
                                .context_menu(move |menu, _window, _context| match context_kind {
                                    DirectoryEntryKind::File => {
                                        let parent =
                                            context_path.parent().unwrap_or_else(VfsPath::root);
                                        build_file_context_menu(
                                            menu,
                                            context_path.clone(),
                                            parent,
                                            row_capabilities,
                                            &row_policy,
                                            context_app.clone(),
                                        )
                                    }
                                    DirectoryEntryKind::Directory => build_folder_context_menu(
                                        menu,
                                        context_path.clone(),
                                        row_capabilities,
                                        &row_policy,
                                        context_app.clone(),
                                    ),
                                });
                            rendered.push(wrapped.into_any_element());
                        }
                        rendered
                    }),
                )
                .track_scroll(&scroll_handle)
                .size_full()
                .px_1p5()
                .pb_2(),
            )
            .child(Scrollbar::vertical(&scroll_handle).viewport_from_layout())
            .into_any_element()
    };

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
                        .when(can_create_file, |actions| {
                            actions.child(
                                Button::new("sidebar-new-file")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::FilePlus)
                                    .on_click(context.listener(|this, _event, window, context| {
                                        this.begin_new_directory_file(
                                            VfsPath::root(),
                                            window,
                                            context,
                                        );
                                    })),
                            )
                        })
                        .when(can_refresh, |actions| {
                            actions.child(
                                Button::new("sidebar-refresh-dir")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::RefreshCw)
                                    .on_click(context.listener(
                                        |this, _event, _window, context| {
                                            this.dispatch_user_command(
                                                AppCommand::RefreshDirectory,
                                                context,
                                            );
                                        },
                                    )),
                            )
                        })
                        .when(can_close, |actions| {
                            actions.child(
                                Button::new("sidebar-close-dir")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::X)
                                    .on_click(context.listener(
                                        |this, _event, _window, context| {
                                            this.dispatch_user_command(
                                                AppCommand::CloseDirectory,
                                                context,
                                            );
                                        },
                                    )),
                            )
                        }),
                )
                .context_menu(move |menu, _window, _context| {
                    build_root_context_menu(menu, capabilities, &header_policy, header_app.clone())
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
                .child(list_body)
                .context_menu(move |menu, _window, _context| {
                    build_root_context_menu(menu, capabilities, &tree_policy, tree_app.clone())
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
        .h(px(26.0))
        .pl(indent)
        .pr_2()
        .pb_0p5()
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
