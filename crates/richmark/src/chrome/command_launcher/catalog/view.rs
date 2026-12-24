//! View commands and display preferences in the command launcher.

use super::{LauncherAction, LauncherCatalog, RootGroupBuilder};
use crate::RichmarkApp;
use crate::app::commands::{
    ActiveFrontmatterDisplay, ActiveFrontmatterView, ActivePresentationSettings,
    ActiveSidebarPanel, ActiveStatusMetric, ActiveTabIsBinary, AlwaysShowTabBar,
    CollapsibleHeadings, FooterVisible, HardBreakMarkersVisible, SidebarOpen, SidebarPanel,
    SoftBreaksVisible, SourceRevealed, ToggleSidebar, ToggleSourceMode,
};
#[cfg(target_os = "linux")]
use crate::app::commands::{ActiveWindowDecorations, WindowDecorationsMode};
use crate::app::presentation::{DocumentLayoutMode, MarginPreset, PageSizePreset};
use crate::document_tab::StatusMetric;
use crate::frontmatter::{FrontmatterCardView, FrontmatterDisplayMode};
use gpui_kit::App;
use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::command::CommandItem;
use gpui_rich::gpui::view::{ZoomIn, ZoomOut, ZoomReset};
use gpui_rich::model::command::RichCommand;
use gpui_rich::model::style::TextAlign;

pub(super) fn append_view_group(
    catalog: &mut LauncherCatalog,
    app: &RichmarkApp,
    query: &str,
    context: &App,
) {
    let source_revealed = app.query(SourceRevealed, context);
    let sidebar_open = app.query(SidebarOpen, context);
    let sidebar_panel = app.query(ActiveSidebarPanel, context);
    let footer_visible = app.query(FooterVisible, context);
    let always_show_tab_bar = app.query(AlwaysShowTabBar, context);
    #[cfg(target_os = "linux")]
    let window_decorations = app.query(ActiveWindowDecorations, context);
    let collapsible_headings = app.query(CollapsibleHeadings, context);
    let frontmatter_display = app.query(ActiveFrontmatterDisplay, context);
    let frontmatter_view = app.query(ActiveFrontmatterView, context);
    let soft_breaks_visible = app.query(SoftBreaksVisible, context);
    let hard_break_markers_visible = app.query(HardBreakMarkersVisible, context);
    let status_metric = app.query(ActiveStatusMetric, context);
    let presentation = app.query(ActivePresentationSettings, context);
    let active_is_binary = app.query(ActiveTabIsBinary, context);

    let mut group = RootGroupBuilder::new("View");

    group.push(
        "Toggle Source Mode",
        CommandItem::new()
            .label("Toggle Source Mode")
            .icon(IconName::Code)
            .action(Box::new(ToggleSourceMode))
            .disabled(source_revealed.is_none()),
        &["markdown", "raw", "rich", "syntax", "preview"],
        LauncherAction::SetSourceRevealed(!source_revealed.unwrap_or(false)),
    );

    group.push(
        "Toggle Sidebar",
        CommandItem::new()
            .label("Toggle Sidebar")
            .icon(if sidebar_open {
                IconName::PanelLeftClose
            } else {
                IconName::PanelLeftOpen
            })
            .action(Box::new(ToggleSidebar)),
        &["outline", "files", "panel", "drawer"],
        LauncherAction::SetSidebarOpen(!sidebar_open),
    );

    group.push(
        "Show Outline Panel",
        CommandItem::new()
            .label("Show Outline Panel")
            .icon(IconName::PanelLeft)
            .checked(sidebar_open && sidebar_panel == SidebarPanel::Outline),
        &["headings", "toc", "sidebar", "navigation"],
        LauncherAction::ShowSidebarPanel(SidebarPanel::Outline),
    );

    group.push(
        "Show Files Panel",
        CommandItem::new()
            .label("Show Files Panel")
            .icon(IconName::Folder)
            .checked(sidebar_open && sidebar_panel == SidebarPanel::Files),
        &["directory", "tree", "sidebar", "explorer"],
        LauncherAction::ShowSidebarPanel(SidebarPanel::Files),
    );

    group.push(
        "Toggle Status Bar",
        CommandItem::new()
            .label("Toggle Status Bar")
            .icon(IconName::Minus)
            .checked(footer_visible),
        &["footer", "word count", "metrics"],
        LauncherAction::SetFooterVisible(!footer_visible),
    );

    group.push(
        "Toggle Always Show Tab Bar",
        CommandItem::new()
            .label("Toggle Always Show Tab Bar")
            .icon(IconName::Minus)
            .checked(always_show_tab_bar),
        &["tab", "tabs", "tab bar", "strip", "single", "persist"],
        LauncherAction::SetAlwaysShowTabBar(!always_show_tab_bar),
    );

    #[cfg(target_os = "linux")]
    {
        group.push(
            "Window Decorations: System (SSD)",
            CommandItem::new()
                .label("Window Decorations: System (SSD)")
                .icon(IconName::Monitor)
                .checked(window_decorations == WindowDecorationsMode::Server),
            &[
                "window",
                "decorations",
                "ssd",
                "server",
                "native",
                "title bar",
            ],
            LauncherAction::SetWindowDecorations(WindowDecorationsMode::Server),
        );
        group.push(
            "Window Decorations: Client (CSD)",
            CommandItem::new()
                .label("Window Decorations: Client (CSD)")
                .icon(IconName::Monitor)
                .checked(window_decorations == WindowDecorationsMode::Client),
            &[
                "window",
                "decorations",
                "csd",
                "client",
                "custom",
                "title bar",
            ],
            LauncherAction::SetWindowDecorations(WindowDecorationsMode::Client),
        );
    }

    group.push(
        "Cycle Status Bar Metric",
        CommandItem::new()
            .label("Cycle Status Bar Metric")
            .icon(IconName::Search),
        &["words", "characters", "lines", "reading time", "footer"],
        LauncherAction::CycleStatusMetric,
    );

    for (metric, label, keyword) in [
        (StatusMetric::Words, "Status Bar Metric: Words", "words"),
        (
            StatusMetric::Characters,
            "Status Bar Metric: Characters",
            "characters",
        ),
        (
            StatusMetric::WordsAndCharacters,
            "Status Bar Metric: Words & Characters",
            "both",
        ),
    ] {
        group.push(
            label,
            CommandItem::new()
                .label(label)
                .icon(IconName::Search)
                .checked(status_metric == metric),
            &["status", "footer", "count", "metric", keyword],
            LauncherAction::SetStatusMetric(metric),
        );
    }

    for mode in [
        DocumentLayoutMode::Fill,
        DocumentLayoutMode::PaperContinuous,
        DocumentLayoutMode::PaperPaged,
    ] {
        let label = format!("Layout: {}", mode.label());
        group.push(
            &label,
            CommandItem::new()
                .label(label.clone())
                .icon(IconName::Monitor)
                .checked(presentation.layout_mode == mode),
            &["layout", "page", "paper", "fill", "paged", "continuous"],
            LauncherAction::SetLayoutMode(mode),
        );
    }

    let is_fill = presentation.layout_mode == DocumentLayoutMode::Fill;
    for preset in PageSizePreset::ALL {
        let label = format!("Page Size: {}", preset.label());
        group.push(
            &label,
            CommandItem::new()
                .label(label.clone())
                .icon(IconName::File)
                .checked(presentation.page_size == preset)
                .disabled(is_fill),
            &["page", "paper", "size", "print", "letter", "a4", "legal"],
            LauncherAction::SetPageSize(preset),
        );
    }

    let active_margin_preset = MarginPreset::from_edges(presentation.margins_pt);
    for preset in MarginPreset::NAMED {
        if let Some(edges) = preset.edges_pt() {
            let label = format!("Margins: {}", preset.label());
            group.push(
                &label,
                CommandItem::new()
                    .label(label.clone())
                    .icon(IconName::Minus)
                    .checked(active_margin_preset == preset),
                &[
                    "margins", "padding", "page", "narrow", "moderate", "normal", "wide",
                ],
                LauncherAction::SetMargins(edges),
            );
        }
    }

    for (align, align_label) in [
        (TextAlign::Left, "Left"),
        (TextAlign::Center, "Center"),
        (TextAlign::Right, "Right"),
        (TextAlign::Justify, "Justify"),
    ] {
        let label = format!("Paragraph Alignment: {align_label}");
        group.push(
            &label,
            CommandItem::new()
                .label(label.clone())
                .icon(IconName::Minus)
                .checked(presentation.paragraph_align == align),
            &[
                "align",
                "paragraph",
                "text",
                "left",
                "center",
                "right",
                "justify",
            ],
            LauncherAction::SetParagraphAlign(align),
        );
    }

    group.push(
        "Toggle Collapsible Headings",
        CommandItem::new()
            .label("Toggle Collapsible Headings")
            .icon(IconName::ChevronDown)
            .checked(collapsible_headings),
        &["fold", "collapse", "headings"],
        LauncherAction::SetCollapsibleHeadings(!collapsible_headings),
    );

    let (label, icon, next_display) = if frontmatter_display == FrontmatterDisplayMode::Hidden {
        (
            "Frontmatter: Show",
            IconName::Eye,
            FrontmatterDisplayMode::Expanded,
        )
    } else {
        (
            "Frontmatter: Hide",
            IconName::EyeOff,
            FrontmatterDisplayMode::Hidden,
        )
    };
    group.push(
        label,
        CommandItem::new().label(label).icon(icon),
        &[
            "toggle",
            "visibility",
            "hidden",
            "yaml",
            "toml",
            "properties",
            "metadata",
        ],
        LauncherAction::SetFrontmatterDisplay(next_display),
    );

    for mode in [
        FrontmatterDisplayMode::Expanded,
        FrontmatterDisplayMode::Collapsed,
    ] {
        let label = format!("Frontmatter: {}", mode.label());
        group.push(
            &label,
            CommandItem::new()
                .label(label.clone())
                .icon(IconName::ChevronRight)
                .checked(frontmatter_display == mode),
            &["yaml", "toml", "properties", "metadata"],
            LauncherAction::SetFrontmatterDisplay(mode),
        );
    }

    for card_view in FrontmatterCardView::ALL {
        let label = format!("Frontmatter View: {}", card_view.label());
        group.push(
            &label,
            CommandItem::new()
                .label(label.clone())
                .icon(IconName::Code)
                .checked(frontmatter_view == card_view),
            &[
                "frontmatter",
                "yaml",
                "toml",
                "properties",
                "fields",
                "source",
            ],
            LauncherAction::SetFrontmatterView(card_view),
        );
    }

    group.push(
        "Toggle Soft Breaks",
        CommandItem::new()
            .label("Toggle Soft Breaks")
            .icon(IconName::Check)
            .checked(soft_breaks_visible),
        &["line breaks", "wrap", "newline"],
        LauncherAction::SetSoftBreaksVisible(!soft_breaks_visible),
    );

    group.push(
        "Toggle Hard Break Markers",
        CommandItem::new()
            .label("Toggle Hard Break Markers")
            .icon(IconName::Check)
            .checked(hard_break_markers_visible),
        &["line breaks", "markers", "whitespace"],
        LauncherAction::SetHardBreakMarkersVisible(!hard_break_markers_visible),
    );

    group.push(
        "Zoom In",
        CommandItem::new()
            .label("Zoom In")
            .icon(IconName::Plus)
            .action(Box::new(ZoomIn))
            .disabled(active_is_binary),
        &["scale", "font", "larger", "magnify"],
        LauncherAction::Editor(RichCommand::AdjustZoom(0.1)),
    );

    group.push(
        "Zoom Out",
        CommandItem::new()
            .label("Zoom Out")
            .icon(IconName::Minus)
            .action(Box::new(ZoomOut))
            .disabled(active_is_binary),
        &["scale", "font", "smaller"],
        LauncherAction::Editor(RichCommand::AdjustZoom(-0.1)),
    );

    group.push(
        "Reset Zoom",
        CommandItem::new()
            .label("Reset Zoom")
            .icon(IconName::RefreshCw)
            .action(Box::new(ZoomReset))
            .disabled(active_is_binary),
        &["scale", "100%", "default"],
        LauncherAction::Editor(RichCommand::ResetZoom),
    );

    group.finish(app, query, catalog);
}
