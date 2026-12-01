#[cfg(not(target_family = "wasm"))]
use super::commands::SaveAs;
use super::commands::{AppCommand, RICHMARK_KEY_CONTEXT, Save};
use crate::RichmarkApp;
use crate::chrome::{
    render_external_change_ribbon, render_footer_bar, render_sidebar, render_tab_bar,
    render_title_bar,
};
use gpui_kit::base::FocusableExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, Window,
    div,
};
use gpui_rich::gpui::view::RichEditor;

impl Render for RichmarkApp {
    fn render(&mut self, _window: &mut Window, context: &mut Context<Self>) -> impl IntoElement {
        let title_bar = render_title_bar(self, context);
        let tab_bar = render_tab_bar(self, context);
        let sidebar = render_sidebar(self, context);
        let external_change_ribbon = render_external_change_ribbon(self, context);
        let footer_bar = render_footer_bar(self, context);
        let active_editor = self
            .active_tab()
            .map(|tab| RichEditor::new(tab.document_view()).focus_ring(false));
        let background = context.theme().background;
        let foreground = context.theme().foreground;

        let root = div()
            .key_context(RICHMARK_KEY_CONTEXT)
            .track_focus(&self.focus_handle())
            .on_action(context.listener(|this, _: &Save, _window, context| {
                this.dispatch_command(AppCommand::SaveDocument, context);
            }));
        #[cfg(not(target_family = "wasm"))]
        let root = root.on_action(context.listener(|this, _: &SaveAs, _window, context| {
            this.dispatch_command(AppCommand::SaveDocumentAs, context);
        }));

        root.flex()
            .flex_col()
            .size_full()
            .bg(background)
            .text_color(foreground)
            .child(title_bar)
            .when_some(tab_bar, |container, bar| container.child(bar))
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
                            .children(active_editor),
                    ),
            )
            .when_some(external_change_ribbon, |container, ribbon| {
                container.child(ribbon)
            })
            .when_some(footer_bar, |container, bar| container.child(bar))
    }
}
