use super::*;

impl RichmarkApp {
    /// Evaluates a read-only query against the current app and editor state.
    pub fn query<Q: AppQuery>(&self, query: Q, context: &App) -> Q::Output {
        query.execute(self, context)
    }

    pub(crate) fn tabs(&self) -> &[DocumentTab] {
        &self.tabs
    }

    pub(crate) fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    pub(crate) fn active_tab_index(&self) -> usize {
        self.active_tab_index
    }

    pub(crate) fn active_tab_id(&self) -> Option<u64> {
        self.active_tab().map(DocumentTab::id)
    }

    pub(crate) fn active_window_title(&self, context: &App) -> SharedString {
        self.active_tab()
            .map(|tab| tab.window_title(context))
            .unwrap_or_else(|| SharedString::from("Untitled - Richmark"))
    }

    pub(crate) fn sidebar_open(&self) -> bool {
        self.sidebar_open
    }

    pub(crate) fn footer_visible(&self) -> bool {
        self.footer_visible
    }

    pub(crate) fn soft_breaks_visible(&self) -> bool {
        self.soft_breaks_visible
    }

    pub(crate) fn hard_break_markers_visible(&self) -> bool {
        self.hard_break_markers_visible
    }

    pub(crate) fn status_metric(&self) -> StatusMetric {
        self.status_metric
    }

    pub(crate) fn tab_scroll_handle(&self) -> &ScrollHandle {
        &self.tab_scroll_handle
    }

    pub(crate) fn active_document_stats(&self, context: &App) -> DocumentStats {
        self.active_tab()
            .map(|tab| tab.stats(context))
            .unwrap_or_default()
    }

    pub(crate) fn active_outline_headings(&self, context: &App) -> Vec<OutlineHeading> {
        self.active_tab()
            .map(|tab| tab.outline_headings(context))
            .unwrap_or_default()
    }

    pub(crate) fn active_external_change_pending(&self) -> bool {
        self.active_tab()
            .is_some_and(DocumentTab::has_external_change)
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn matching_watched_tabs(
        &self,
        changed_paths: &std::collections::HashSet<PathBuf>,
    ) -> Vec<(u64, PathBuf, u64)> {
        self.file_watcher
            .as_ref()
            .map(|watcher| watcher.matching_tabs(changed_paths))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(tab_id, path)| {
                let tab = self.tabs.iter().find(|tab| tab.id() == tab_id)?;
                Some((tab_id, path, tab.save_generation()))
            })
            .collect()
    }

    pub(crate) fn active_cursor_byte_offset(&self, context: &App) -> usize {
        self.active_tab()
            .map(|tab| tab.cursor_byte_offset(context))
            .unwrap_or(0)
    }

    pub(crate) fn editor<'a>(&self, context: &'a App) -> Option<&'a RichDocumentView> {
        self.active_tab()
            .map(|tab| tab.document_view().read(context))
    }

    pub(super) fn active_tab(&self) -> Option<&DocumentTab> {
        self.tabs.get(self.active_tab_index)
    }

    pub(super) fn allocate_tab_id(&mut self) -> u64 {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        id
    }

    pub(super) fn new_untitled_tab(
        &mut self,
        title: impl Into<SharedString>,
        context: &mut Context<Self>,
    ) -> DocumentTab {
        let tab = DocumentTab::new_untitled(
            self.allocate_tab_id(),
            title,
            String::new(),
            self.soft_breaks_visible,
            context,
        );
        tab.set_hard_break_markers_visible(self.hard_break_markers_visible, context);
        tab
    }

    pub(super) fn open_document(
        &mut self,
        title: impl Into<SharedString>,
        path: Option<PathBuf>,
        source: String,
        context: &mut Context<Self>,
    ) {
        let id = self.allocate_tab_id();
        #[cfg(not(target_family = "wasm"))]
        if let (Some(watcher), Some(watch_path)) = (self.file_watcher.as_mut(), path.as_deref())
            && let Err(error) = watcher.watch_tab(id, watch_path)
        {
            eprintln!(
                "richmark: failed to watch {}: {error}",
                watch_path.display()
            );
        }
        let tab = DocumentTab::new(id, title, path, source, self.soft_breaks_visible, context);
        tab.set_hard_break_markers_visible(self.hard_break_markers_visible, context);
        if let [existing] = self.tabs.as_mut_slice()
            && existing.is_empty_untitled(context)
        {
            *existing = tab;
        } else {
            self.tabs.push(tab);
        }
        self.active_tab_index = self.tabs.len() - 1;
        context.notify();
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    pub(super) fn focus_active_editor(&self, window: &mut Window, context: &mut Context<Self>) {
        if let Some(tab) = self.active_tab() {
            let focus_handle = tab.document_view().read(context).focus_handle.clone();
            window.focus(&focus_handle, context);
        }
    }
}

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
            .track_focus(&self.focus_handle)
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
