#[cfg(target_family = "wasm")]
use super::commands::ExportDocument;
#[cfg(not(target_family = "wasm"))]
use super::commands::OpenFolder;
use super::commands::{
    ActiveWindowTitle, AppCommand, CloseTab, NewTab, OpenCommandLauncher, OpenFile, OpenKeymap,
    OpenSettings, RICHMARK_KEY_CONTEXT, RefreshDirectory, Save, SaveAs, SidebarOpen,
    SourceRevealed, ToggleSidebar, ToggleSourceMode,
};
use crate::RichmarkApp;
use crate::chrome::{
    build_editor_context_menu, render_binary_notice, render_empty_workspace,
    render_external_change_ribbon, render_footer_bar, render_sidebar, render_tab_bar,
    render_title_bar, uses_server_decorations,
};
use gpui_kit::base::FocusableExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div,
};
use gpui_rich::gpui::view::RichEditor;

impl Render for RichmarkApp {
    fn render(&mut self, window: &mut Window, context: &mut Context<Self>) -> impl IntoElement {
        let font_family = context.theme().font_family.clone();
        let font_size = context.theme().font_size;
        window.set_rem_size(font_size);
        let window_title = self.query(ActiveWindowTitle, context);
        if self.last_window_title != window_title {
            window.set_window_title(&window_title);
            self.last_window_title = window_title;
        }
        #[cfg(target_os = "linux")]
        {
            let desired_decorations = self.window_decorations();
            if self.last_requested_decorations != desired_decorations {
                window.request_decorations(desired_decorations.to_gpui());
                self.last_requested_decorations = desired_decorations;
            }
        }
        let title_bar = render_title_bar(self, window, context);
        let tabs_in_title_bar = self.policy.ui.title_bar.visible && uses_server_decorations(window);
        let tab_bar = (!tabs_in_title_bar)
            .then(|| render_tab_bar(self, context))
            .flatten();
        let sidebar = render_sidebar(self, context);
        let external_change_ribbon = render_external_change_ribbon(self, context);
        let footer_bar = render_footer_bar(self, context);
        let active_pane: Option<AnyElement> = self.active_tab().map(|tab| {
            if let Some(view) = tab.document_view() {
                let editor = div()
                    .size_full()
                    .child(RichEditor::new(view).focus_ring(false));
                if self.policy.ui.context_menu {
                    let menu_view = view.clone();
                    editor
                        .context_menu(move |menu, window, application| {
                            build_editor_context_menu(menu, &menu_view, window, application)
                        })
                        .into_any_element()
                } else {
                    editor.into_any_element()
                }
            } else {
                render_binary_notice(tab, context)
            }
        });
        let active_pane = active_pane.unwrap_or_else(|| render_empty_workspace(self, context));
        let background = context.theme().background;
        let foreground = context.theme().foreground;

        let root = div()
            .key_context(RICHMARK_KEY_CONTEXT)
            .track_focus(&self.focus_handle())
            .on_action(context.listener(|this, _: &NewTab, window, context| {
                this.dispatch_user_command_in_window(AppCommand::NewTab, window, context);
            }))
            .on_action(context.listener(|this, _: &OpenFile, window, context| {
                this.prompt_open_document(window, context);
            }))
            .on_action(context.listener(|this, _: &CloseTab, window, context| {
                if let Some(tab_id) = this.active_tab_id() {
                    this.dispatch_user_command_in_window(
                        AppCommand::CloseTab(tab_id),
                        window,
                        context,
                    );
                }
            }))
            .on_action(context.listener(|this, _: &Save, window, context| {
                this.dispatch_user_command_in_window(AppCommand::SaveDocument, window, context);
            }))
            .on_action(context.listener(|this, _: &SaveAs, window, context| {
                this.dispatch_user_command_in_window(AppCommand::SaveDocumentAs, window, context);
            }))
            .on_action(
                context.listener(|this, _: &RefreshDirectory, window, context| {
                    this.dispatch_user_command_in_window(
                        AppCommand::RefreshDirectory,
                        window,
                        context,
                    );
                }),
            )
            .on_action(
                context.listener(|this, _: &ToggleSourceMode, _window, context| {
                    if let Some(revealed) = this.query(SourceRevealed, context) {
                        this.dispatch_user_command(
                            AppCommand::SetSourceRevealed(!revealed),
                            context,
                        );
                    }
                }),
            )
            .on_action(
                context.listener(|this, _: &ToggleSidebar, _window, context| {
                    let open = this.query(SidebarOpen, context);
                    this.dispatch_user_command(AppCommand::SetSidebarOpen(!open), context);
                }),
            )
            .on_action(context.listener(|this, _: &OpenSettings, window, context| {
                this.open_settings(window, context);
            }))
            .on_action(context.listener(|this, _: &OpenKeymap, window, context| {
                this.open_keymap(window, context);
            }))
            .on_action(
                context.listener(|this, _: &OpenCommandLauncher, window, context| {
                    this.open_command_launcher(window, context);
                }),
            );
        #[cfg(not(target_family = "wasm"))]
        let root = root.on_action(context.listener(|this, _: &OpenFolder, window, context| {
            this.prompt_open_directory(window, context);
        }));
        #[cfg(target_family = "wasm")]
        let root = root.on_action(
            context.listener(|this, _: &ExportDocument, window, context| {
                this.dispatch_user_command_in_window(AppCommand::ExportDocument, window, context);
            }),
        );

        root.flex()
            .flex_col()
            .size_full()
            .bg(background)
            .text_color(foreground)
            .font_family(font_family)
            .text_size(font_size)
            .when_some(title_bar, |container, bar| container.child(bar))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_row()
                    .when_some(sidebar, |row, panel| row.child(panel))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .size_full()
                            .flex()
                            .flex_col()
                            .when_some(tab_bar, |column, bar| column.child(bar))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .min_h_0()
                                    .w_full()
                                    .child(active_pane),
                            ),
                    ),
            )
            .when_some(external_change_ribbon, |container, ribbon| {
                container.child(ribbon)
            })
            .when_some(footer_bar, |container, bar| container.child(bar))
    }
}
