//! Subcommand child catalogs, inline argument parsers, and root-level query matching.

use super::actions::{LauncherAction, SubcommandId};
use crate::RichmarkApp;
use crate::app::commands::{
    ActiveOutlineHeadings, ActiveTabIsBinary, ActiveTabIsReadOnly, ThemeSelection, ThemeSettings,
};
#[cfg(not(target_family = "wasm"))]
use crate::app::commands::{RecentDirectories, RecentFiles};
use crate::pickers::table::parse_table_dimensions;
use crate::slash_commands::COMMON_CODE_LANGUAGES;
use gpui_kit::App;
#[cfg(not(target_family = "wasm"))]
use gpui_kit::SharedString;
use gpui_kit::assets::IconName;
use gpui_kit::component::command::{CommandGroup, CommandItem};
use gpui_kit::component::{Disableable as _, ThemeMode};
#[cfg(not(target_family = "wasm"))]
use std::path::Path;

const TABLE_PRESETS: &[(usize, usize)] = &[(2, 2), (3, 3), (4, 3), (4, 4)];

/// A searchable entry that can appear either inside a sub-page or resolved directly from root.
pub(super) struct SubcommandEntry {
    pub group: &'static str,
    pub label: String,
    pub search_terms: Vec<String>,
    pub icon: IconName,
    pub checked: bool,
    pub disabled: bool,
    pub action: LauncherAction,
}

impl SubcommandEntry {
    pub(super) fn to_command_item(&self, parent_prefix: Option<&str>) -> CommandItem {
        let display_label = match parent_prefix {
            Some(parent) => format!("{parent} › {}", self.label),
            None => self.label.clone(),
        };
        CommandItem::new()
            .label(display_label)
            .icon(self.icon)
            .checked(self.checked)
            .disabled(self.disabled)
    }
}

/// Returns whether every whitespace-separated token in `query` matches `label` or `terms`.
pub(super) fn matches_all_tokens(query: &str, label: &str, terms: &[String]) -> bool {
    let query = query.trim();
    if query.is_empty() {
        return true;
    }

    let label_lower = label.to_lowercase();
    let terms_lower: Vec<String> = terms.iter().map(|term| term.to_lowercase()).collect();

    query.split_whitespace().all(|token| {
        let token = token.to_lowercase();
        label_lower.contains(&token) || terms_lower.iter().any(|term| term.contains(&token))
    })
}

/// Strips a leading parent alias token from `query` when it matches `subcommand`.
///
/// For example, `split_parent_query("theme mocha", SubcommandId::SwitchTheme)` returns `Some("mocha")`.
pub(super) fn split_parent_query(query: &str, subcommand: SubcommandId) -> Option<&str> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }

    let (first, rest) = match trimmed.split_once(char::is_whitespace) {
        Some((first, rest)) => (first, rest.trim()),
        None => (trimmed, ""),
    };
    let first_lower = first.to_lowercase();
    let title_lower = subcommand.title().to_lowercase();

    let matches_parent = subcommand
        .parent_aliases()
        .iter()
        .any(|alias| alias.starts_with(&first_lower) || first_lower == *alias)
        || title_lower.contains(&first_lower);

    matches_parent.then_some(rest)
}

/// Validates a freeform fenced code block language tag.
pub(super) fn normalize_code_language_tag(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 32 {
        return None;
    }
    let valid = trimmed.chars().all(|character| {
        character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '+' | '#')
    });
    valid.then(|| trimmed.to_ascii_lowercase())
}

/// Builds the filtered groups and actions for a dedicated subcommand page.
pub(super) fn build_subcommand_page(
    subcommand: SubcommandId,
    app: &RichmarkApp,
    query: &str,
    context: &App,
) -> (Vec<CommandGroup>, Vec<Vec<LauncherAction>>) {
    let entries = collect_subcommand_entries(subcommand, app, query, context)
        .into_iter()
        .filter(|entry| entry.action.allowed(app))
        .collect();
    group_entries(entries, None)
}

/// Resolves direct inline argument matches from a root query (e.g. `table 3x4`, `code zig`).
pub(super) fn resolve_inline_argument_entries(
    app: &RichmarkApp,
    query: &str,
    context: &App,
) -> Vec<(SubcommandId, SubcommandEntry)> {
    let active_is_binary = app.query(ActiveTabIsBinary, context);
    let active_read_only = app.query(ActiveTabIsReadOnly, context);
    let edit_disabled = active_is_binary || active_read_only;
    if edit_disabled {
        return Vec::new();
    }

    let mut resolved = Vec::new();

    if let Some(arg) = split_parent_query(query, SubcommandId::InsertTable)
        && let Some((rows, columns)) = parse_table_dimensions(arg)
    {
        resolved.push((
            SubcommandId::InsertTable,
            SubcommandEntry {
                group: "Insert Table",
                label: format!("{rows} × {columns} Table (with header)"),
                search_terms: vec![format!("{rows}x{columns}"), "table".into()],
                icon: IconName::Plus,
                checked: false,
                disabled: false,
                action: LauncherAction::InsertTable { rows, columns },
            },
        ));
    }

    if let Some(arg) = split_parent_query(query, SubcommandId::InsertCodeBlock)
        && !arg.is_empty()
        && let Some(tag) = normalize_code_language_tag(arg)
        && !COMMON_CODE_LANGUAGES
            .iter()
            .any(|(id, name)| *id == tag || name.eq_ignore_ascii_case(&tag))
    {
        resolved.push((
            SubcommandId::InsertCodeBlock,
            SubcommandEntry {
                group: "Insert Code Block",
                label: format!("{tag} (custom language)"),
                search_terms: vec![tag.clone(), "code".into()],
                icon: IconName::Code,
                checked: false,
                disabled: false,
                action: LauncherAction::InsertCodeBlock(Some(tag)),
            },
        ));
    }

    resolved
}

/// Resolves lower-level subcommand children matching a non-empty root `query`.
pub(super) fn resolve_subcommand_children_for_root(
    app: &RichmarkApp,
    query: &str,
    context: &App,
) -> Vec<(SubcommandId, SubcommandEntry)> {
    let subcommands = [
        SubcommandId::SwitchTheme,
        SubcommandId::InsertTable,
        SubcommandId::InsertCodeBlock,
        SubcommandId::SwitchTab,
        SubcommandId::GoToHeading,
        #[cfg(not(target_family = "wasm"))]
        SubcommandId::OpenRecent,
    ];

    let mut matches = Vec::new();
    for subcommand in subcommands {
        let effective_query = match split_parent_query(query, subcommand) {
            Some(rest) if !rest.is_empty() => rest,
            Some(_) => "",
            None => query,
        };
        let parent_matched = split_parent_query(query, subcommand).is_some();
        if subcommand == SubcommandId::InsertTable
            && parent_matched
            && parse_table_dimensions(effective_query).is_some()
        {
            continue;
        }
        let entries = collect_subcommand_entries(subcommand, app, effective_query, context);

        // When only the parent matched (e.g. "theme"), cap child previews to keep root scannable.
        let limit = if parent_matched && effective_query.is_empty() {
            4
        } else {
            usize::MAX
        };

        for entry in entries.into_iter().take(limit) {
            if subcommand == SubcommandId::InsertCodeBlock
                && parent_matched
                && entry.group == "Custom Language"
            {
                continue;
            }
            if !entry.disabled {
                matches.push((subcommand, entry));
            }
        }
    }

    matches
}

fn collect_subcommand_entries(
    subcommand: SubcommandId,
    app: &RichmarkApp,
    query: &str,
    context: &App,
) -> Vec<SubcommandEntry> {
    match subcommand {
        SubcommandId::SwitchTheme => collect_theme_entries(app, query, context),
        SubcommandId::InsertTable => collect_table_entries(app, query, context),
        SubcommandId::InsertCodeBlock => collect_code_block_entries(app, query, context),
        SubcommandId::SwitchTab => collect_tab_entries(app, query, context),
        SubcommandId::GoToHeading => collect_heading_entries(app, query, context),
        #[cfg(not(target_family = "wasm"))]
        SubcommandId::OpenRecent => collect_recent_entries(app, query, context),
    }
}

fn collect_theme_entries(app: &RichmarkApp, query: &str, context: &App) -> Vec<SubcommandEntry> {
    let settings = app.query(ThemeSettings, context);
    let mut entries = vec![
        SubcommandEntry {
            group: "Mode",
            label: "System (Auto)".into(),
            search_terms: vec!["auto".into(), "system".into(), "mode".into()],
            icon: IconName::Monitor,
            checked: settings.selection == ThemeSelection::Auto,
            disabled: false,
            action: LauncherAction::SetThemeSelection(ThemeSelection::Auto),
        },
        SubcommandEntry {
            group: "Mode",
            label: "Light".into(),
            search_terms: vec!["light".into(), "bright".into(), "mode".into()],
            icon: IconName::Sun,
            checked: settings.selection == ThemeSelection::Light,
            disabled: false,
            action: LauncherAction::SetThemeSelection(ThemeSelection::Light),
        },
        SubcommandEntry {
            group: "Mode",
            label: "Dark".into(),
            search_terms: vec!["dark".into(), "night".into(), "mode".into()],
            icon: IconName::Moon,
            checked: settings.selection == ThemeSelection::Dark,
            disabled: false,
            action: LauncherAction::SetThemeSelection(ThemeSelection::Dark),
        },
    ];

    for choice in &settings.available {
        let is_active = settings.mode == choice.mode
            && match choice.mode {
                ThemeMode::Light => settings.light == choice.name,
                ThemeMode::Dark => settings.dark == choice.name,
            };
        let mode_term = match choice.mode {
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        };
        entries.push(SubcommandEntry {
            group: "Themes",
            label: choice.name.to_string(),
            search_terms: vec!["theme".into(), mode_term.into()],
            icon: IconName::Palette,
            checked: is_active,
            disabled: false,
            action: LauncherAction::ApplyTheme {
                mode: choice.mode,
                name: choice.name.to_string(),
                switch_selection: settings.mode != choice.mode,
            },
        });
    }

    entries
        .into_iter()
        .filter(|entry| matches_all_tokens(query, &entry.label, &entry.search_terms))
        .collect()
}

fn collect_table_entries(app: &RichmarkApp, query: &str, context: &App) -> Vec<SubcommandEntry> {
    let disabled = app.query(ActiveTabIsBinary, context) || app.query(ActiveTabIsReadOnly, context);
    let trimmed = query.trim();

    if let Some((rows, columns)) = parse_table_dimensions(trimmed) {
        return vec![SubcommandEntry {
            group: "Dimensions",
            label: format!("Insert {rows} × {columns} Table (with header)"),
            search_terms: vec![format!("{rows}x{columns}"), "table".into()],
            icon: IconName::Plus,
            checked: false,
            disabled,
            action: LauncherAction::InsertTable { rows, columns },
        }];
    }

    TABLE_PRESETS
        .iter()
        .map(|&(rows, columns)| SubcommandEntry {
            group: "Presets",
            label: format!("{rows} × {columns} Table"),
            search_terms: vec![format!("{rows}x{columns}"), "table".into()],
            icon: IconName::Plus,
            checked: false,
            disabled,
            action: LauncherAction::InsertTable { rows, columns },
        })
        .filter(|entry| matches_all_tokens(trimmed, &entry.label, &entry.search_terms))
        .collect()
}

fn collect_code_block_entries(
    app: &RichmarkApp,
    query: &str,
    context: &App,
) -> Vec<SubcommandEntry> {
    let disabled = app.query(ActiveTabIsBinary, context) || app.query(ActiveTabIsReadOnly, context);
    let trimmed = query.trim();

    let mut entries = Vec::with_capacity(COMMON_CODE_LANGUAGES.len() + 2);
    entries.push(SubcommandEntry {
        group: "Languages",
        label: "Plain Text".into(),
        search_terms: vec!["plain".into(), "text".into(), "none".into()],
        icon: IconName::Code,
        checked: false,
        disabled,
        action: LauncherAction::InsertCodeBlock(None),
    });

    for &(language_id, display_name) in COMMON_CODE_LANGUAGES {
        entries.push(SubcommandEntry {
            group: "Languages",
            label: display_name.into(),
            search_terms: vec![language_id.into(), display_name.to_lowercase()],
            icon: IconName::Code,
            checked: false,
            disabled,
            action: LauncherAction::InsertCodeBlock(Some(language_id.into())),
        });
    }

    let mut matched: Vec<SubcommandEntry> = entries
        .into_iter()
        .filter(|entry| matches_all_tokens(trimmed, &entry.label, &entry.search_terms))
        .collect();

    if let Some(tag) = normalize_code_language_tag(trimmed)
        && !COMMON_CODE_LANGUAGES
            .iter()
            .any(|(id, name)| *id == tag || name.eq_ignore_ascii_case(&tag))
    {
        matched.insert(
            0,
            SubcommandEntry {
                group: "Custom Language",
                label: format!("Insert code block: {tag}"),
                search_terms: vec![tag.clone()],
                icon: IconName::Code,
                checked: false,
                disabled,
                action: LauncherAction::InsertCodeBlock(Some(tag)),
            },
        );
    }

    matched
}

fn collect_tab_entries(app: &RichmarkApp, query: &str, context: &App) -> Vec<SubcommandEntry> {
    let active_index = app.active_tab_index();
    app.tabs()
        .iter()
        .enumerate()
        .map(|(index, tab)| {
            let title = tab.display_title(context).to_string();
            SubcommandEntry {
                group: "Open Tabs",
                label: title,
                search_terms: vec!["tab".into(), "document".into()],
                icon: IconName::File,
                checked: index == active_index,
                disabled: false,
                action: LauncherAction::SelectTab(index),
            }
        })
        .filter(|entry| matches_all_tokens(query, &entry.label, &entry.search_terms))
        .collect()
}

fn collect_heading_entries(app: &RichmarkApp, query: &str, context: &App) -> Vec<SubcommandEntry> {
    app.query(ActiveOutlineHeadings, context)
        .into_iter()
        .map(|heading| {
            let level = heading.level.clamp(1, 6);
            let hashes = "#".repeat(usize::from(level));
            SubcommandEntry {
                group: "Headings",
                label: format!("{hashes} {}", heading.text),
                search_terms: vec![heading.text.to_string(), format!("h{level}")],
                icon: IconName::Hash,
                checked: false,
                disabled: false,
                action: LauncherAction::JumpToOffset(heading.content_offset),
            }
        })
        .filter(|entry| matches_all_tokens(query, &entry.label, &entry.search_terms))
        .collect()
}

#[cfg(not(target_family = "wasm"))]
fn collect_recent_entries(app: &RichmarkApp, query: &str, context: &App) -> Vec<SubcommandEntry> {
    let mut entries = Vec::new();
    for path in app.query(RecentFiles, context) {
        let label = path_display_name(&path).to_string();
        let full_path = path.display().to_string();
        entries.push(SubcommandEntry {
            group: "Recent Files",
            label,
            search_terms: vec![full_path, "file".into(), "recent".into()],
            icon: IconName::File,
            checked: false,
            disabled: false,
            action: LauncherAction::OpenRecentFile(path),
        });
    }
    for path in app.query(RecentDirectories, context) {
        let label = format!("{}/", path_display_name(&path));
        let full_path = path.display().to_string();
        entries.push(SubcommandEntry {
            group: "Recent Folders",
            label,
            search_terms: vec![
                full_path,
                "folder".into(),
                "directory".into(),
                "recent".into(),
            ],
            icon: IconName::Folder,
            checked: false,
            disabled: false,
            action: LauncherAction::OpenRecentDirectory(path),
        });
    }
    entries
        .into_iter()
        .filter(|entry| matches_all_tokens(query, &entry.label, &entry.search_terms))
        .collect()
}

#[cfg(not(target_family = "wasm"))]
fn path_display_name(path: &Path) -> SharedString {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| path.display().to_string())
        .into()
}

fn group_entries(
    entries: Vec<SubcommandEntry>,
    parent_prefix: Option<&str>,
) -> (Vec<CommandGroup>, Vec<Vec<LauncherAction>>) {
    let mut groups: Vec<(&'static str, CommandGroup, Vec<LauncherAction>)> = Vec::new();

    for entry in entries {
        let item = entry.to_command_item(parent_prefix);
        if let Some((_, group, actions)) =
            groups.iter_mut().find(|(name, _, _)| *name == entry.group)
        {
            *group = std::mem::replace(group, CommandGroup::new()).item(item);
            actions.push(entry.action);
        } else {
            groups.push((
                entry.group,
                CommandGroup::new().label(entry.group).item(item),
                vec![entry.action],
            ));
        }
    }

    let mut command_groups = Vec::with_capacity(groups.len());
    let mut actions = Vec::with_capacity(groups.len());
    for (_, group, group_actions) in groups {
        command_groups.push(group);
        actions.push(group_actions);
    }
    (command_groups, actions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_parent_query_extracts_argument_and_child_filters() {
        assert_eq!(
            split_parent_query("theme mocha", SubcommandId::SwitchTheme),
            Some("mocha")
        );
        assert_eq!(
            split_parent_query("table 3x4", SubcommandId::InsertTable),
            Some("3x4")
        );
        assert_eq!(
            split_parent_query("code zig", SubcommandId::InsertCodeBlock),
            Some("zig")
        );
        assert_eq!(
            split_parent_query("theme", SubcommandId::SwitchTheme),
            Some("")
        );
        assert_eq!(split_parent_query("mocha", SubcommandId::SwitchTheme), None);
    }

    #[test]
    fn matches_all_tokens_supports_case_insensitive_multi_token_search() {
        let terms = vec!["markdown".into(), "raw".into(), "preview".into()];
        assert!(matches_all_tokens("source", "Toggle Source Mode", &terms));
        assert!(matches_all_tokens("tog raw", "Toggle Source Mode", &terms));
        assert!(!matches_all_tokens(
            "tog table",
            "Toggle Source Mode",
            &terms
        ));
    }

    #[test]
    fn normalize_code_language_tag_accepts_valid_tags_and_rejects_spaces() {
        assert_eq!(normalize_code_language_tag("Zig"), Some("zig".into()));
        assert_eq!(normalize_code_language_tag("c++"), Some("c++".into()));
        assert_eq!(normalize_code_language_tag("c#"), Some("c#".into()));
        assert_eq!(normalize_code_language_tag("two words"), None);
        assert_eq!(normalize_code_language_tag(""), None);
    }
}
