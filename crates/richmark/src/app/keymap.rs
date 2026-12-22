//! Runtime keymap catalog, override application, conflict detection, and snapshot queries.
//!
//! Combines Richmark shell actions (`Richmark` context) and `gpui-rich` editor actions
//! (`RichDocument` context), persisting only sparse user overrides in `keymap.json`
//! (or `localStorage` on web).

#[cfg(target_family = "wasm")]
use super::commands::ExportDocument;
#[cfg(not(target_family = "wasm"))]
use super::commands::OpenFolder;
use super::commands::{
    CloseTab, NewTab, OpenCommandLauncher, OpenFile, OpenKeymap, OpenSettings,
    RICHMARK_KEY_CONTEXT, RefreshDirectory, Save, SaveAs, ToggleSidebar, ToggleSourceMode,
};
use super::persistence::KeymapConfig;
use gpui_kit::{
    Action, App, Global, KeyBinding, KeyBindingContextPredicate, Keystroke, NoAction,
    OperatingSystem,
};
use gpui_rich::gpui::view::{RICH_DOCUMENT_KEY_CONTEXT, default_keybinding_specs};
use gpui_rich::model::command::CommandOutcome;
use std::collections::HashMap;
use std::rc::Rc;

/// Read-only snapshot of all managed keybindings, overrides, and conflicts.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct KeymapSnapshot {
    pub entries: Vec<KeymapEntrySnapshot>,
    pub has_modifications: bool,
    pub conflict_count: usize,
}

/// Read-only snapshot of a single keybinding entry in the Keymap dialog.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct KeymapEntrySnapshot {
    pub action_id: &'static str,
    pub label: &'static str,
    pub category: &'static str,
    pub section: &'static str,
    pub context_name: &'static str,
    pub keys: Vec<String>,
    pub default_keys: Vec<String>,
    pub modified: bool,
    pub conflict_with: Vec<String>,
}

struct ManagedBindingSpec {
    action_id: &'static str,
    label: &'static str,
    category: &'static str,
    section: &'static str,
    context_name: &'static str,
    default_keys: &'static [&'static str],
    build_action: fn() -> Box<dyn Action>,
}

struct KeymapGlobal {
    config: KeymapConfig,
    /// `(chord, context_name)` pairs currently registered by Richmark + RichDocument.
    applied_bindings: Vec<(String, &'static str)>,
}

impl Global for KeymapGlobal {}

fn app_keybinding_specs(is_mac: bool) -> Vec<ManagedBindingSpec> {
    macro_rules! app_spec {
        ($action:ident, $label:expr, $section:expr, $mac:expr, $other:expr) => {
            ManagedBindingSpec {
                action_id: concat!("richmark::", stringify!($action)),
                label: $label,
                category: "Application",
                section: $section,
                context_name: RICHMARK_KEY_CONTEXT,
                default_keys: if is_mac { $mac } else { $other },
                build_action: || Box::new($action),
            }
        };
    }

    vec![
        app_spec!(NewTab, "New Tab", "File & Tabs", &["cmd-n"], &["ctrl-n"]),
        app_spec!(
            OpenFile,
            "Open File",
            "File & Tabs",
            &["cmd-o"],
            &["ctrl-o"]
        ),
        #[cfg(not(target_family = "wasm"))]
        app_spec!(OpenFolder, "Open Folder", "File & Tabs", &[], &[]),
        app_spec!(Save, "Save", "File & Tabs", &["cmd-s"], &["ctrl-s"]),
        app_spec!(
            SaveAs,
            "Save As",
            "File & Tabs",
            &["cmd-shift-s"],
            &["ctrl-shift-s"]
        ),
        #[cfg(target_family = "wasm")]
        app_spec!(ExportDocument, "Download Markdown", "File & Tabs", &[], &[]),
        app_spec!(RefreshDirectory, "Refresh Folder", "File & Tabs", &[], &[]),
        app_spec!(
            CloseTab,
            "Close Tab",
            "File & Tabs",
            &["cmd-w"],
            &["ctrl-w"]
        ),
        app_spec!(
            ToggleSidebar,
            "Toggle Sidebar",
            "View & Chrome",
            &["cmd-shift-b"],
            &["ctrl-shift-b"]
        ),
        app_spec!(
            ToggleSourceMode,
            "Toggle Source Mode",
            "View & Chrome",
            &["cmd-/"],
            &["ctrl-/"]
        ),
        app_spec!(
            OpenCommandLauncher,
            "Command Palette",
            "View & Chrome",
            &["cmd-shift-p"],
            &["ctrl-shift-p"]
        ),
        app_spec!(
            OpenSettings,
            "Settings",
            "View & Chrome",
            &["cmd-,"],
            &["ctrl-,"]
        ),
        app_spec!(
            OpenKeymap,
            "Keymap",
            "View & Chrome",
            &["cmd-k cmd-s"],
            &["ctrl-k ctrl-s"]
        ),
    ]
}

fn all_binding_specs(is_mac: bool) -> Vec<ManagedBindingSpec> {
    let mut specs = app_keybinding_specs(is_mac);
    specs.extend(
        default_keybinding_specs(is_mac)
            .into_iter()
            .map(|spec| ManagedBindingSpec {
                action_id: spec.action_id,
                label: spec.label,
                category: spec.group,
                section: spec.section,
                context_name: RICH_DOCUMENT_KEY_CONTEXT,
                default_keys: spec.default_keys,
                build_action: spec.build_action,
            }),
    );
    specs
}

/// Parses and canonicalizes a keybinding chord (one or more space-separated GPUI keystrokes).
pub fn normalize_chord(raw: &str, os: OperatingSystem) -> Option<String> {
    let mut normalized = Vec::new();
    for token in raw.split_whitespace() {
        let parsed = Keystroke::parse_with_os(token, os).ok()?;
        normalized.push(parsed.unparse(os));
    }
    if normalized.is_empty() {
        None
    } else {
        Some(normalized.join(" "))
    }
}

/// Converts a captured GPUI [`Keystroke`] into a canonical keystroke string,
/// returning `None` for lone modifier keys.
pub fn format_recorded_keystroke(keystroke: &Keystroke, os: OperatingSystem) -> Option<String> {
    let key = keystroke.key.trim().to_ascii_lowercase();
    if key.is_empty()
        || matches!(
            key.as_str(),
            "control" | "ctrl" | "shift" | "alt" | "option" | "meta" | "super" | "cmd" | "command"
        )
    {
        return None;
    }
    let clean = Keystroke {
        modifiers: keystroke.modifiers,
        key,
        key_char: None,
    };
    normalize_chord(&clean.unparse(os), os)
}

/// Initializes the managed keymap on `context` using persisted `config`.
pub fn init_keymap(config: KeymapConfig, context: &mut App) {
    if !context.has_global::<KeymapGlobal>() {
        context.set_global(KeymapGlobal {
            config: KeymapConfig::default(),
            applied_bindings: Vec::new(),
        });
    }
    apply_keymap(config, context);
}

/// Replaces the active keymap overrides and updates GPUI keybindings live without clearing
/// `gpui-kit` widget bindings.
pub fn apply_keymap(config: KeymapConfig, context: &mut App) {
    if !context.has_global::<KeymapGlobal>() {
        context.set_global(KeymapGlobal {
            config: KeymapConfig::default(),
            applied_bindings: Vec::new(),
        });
    }

    let os = context.platform_info().os;
    let is_mac = os == OperatingSystem::Mac;
    let specs = all_binding_specs(is_mac);
    let previous_bindings = context.global::<KeymapGlobal>().applied_bindings.clone();

    let mut context_predicates: HashMap<&'static str, Option<Rc<KeyBindingContextPredicate>>> =
        HashMap::new();
    for context_name in [RICHMARK_KEY_CONTEXT, RICH_DOCUMENT_KEY_CONTEXT] {
        let predicate = KeyBindingContextPredicate::parse(context_name)
            .ok()
            .map(Rc::new);
        context_predicates.insert(context_name, predicate);
    }

    let mut bindings_to_bind = Vec::new();

    // Cancel all previously managed bindings so removed or overridden defaults stop matching
    // both dispatch and `bindings_for_action` menu labels.
    for (chord, context_name) in &previous_bindings {
        let predicate = context_predicates
            .get(context_name)
            .cloned()
            .unwrap_or(None);
        if let Ok(binding) =
            KeyBinding::load(chord, Box::new(NoAction), predicate, false, None, context)
        {
            bindings_to_bind.push(binding);
        }
    }

    let mut next_applied = Vec::new();
    for spec in &specs {
        let effective_keys = resolve_effective_keys(spec, &config, os);
        let predicate = context_predicates
            .get(spec.context_name)
            .cloned()
            .unwrap_or(None);
        for chord in effective_keys {
            if let Ok(binding) = KeyBinding::load(
                &chord,
                (spec.build_action)(),
                predicate.clone(),
                false,
                None,
                context,
            ) {
                bindings_to_bind.push(binding);
                next_applied.push((chord, spec.context_name));
            }
        }
    }

    context.bind_keys(bindings_to_bind);
    context.set_global(KeymapGlobal {
        config,
        applied_bindings: next_applied,
    });
}

/// Sets the keystroke list for `action_id` (empty list unbinds), applying changes live.
pub fn set_action_bindings(
    action_id: &str,
    keys: Vec<String>,
    context: &mut App,
) -> CommandOutcome {
    let os = context.platform_info().os;
    let is_mac = os == OperatingSystem::Mac;
    let specs = all_binding_specs(is_mac);
    let Some(spec) = specs.iter().find(|spec| spec.action_id == action_id) else {
        return CommandOutcome::Unsupported;
    };

    let mut normalized_keys = Vec::with_capacity(keys.len());
    for raw in keys {
        let Some(chord) = normalize_chord(&raw, os) else {
            return CommandOutcome::RejectedByPolicy;
        };
        if !normalized_keys.contains(&chord) {
            normalized_keys.push(chord);
        }
    }

    let mut next_config = current_config(context);
    let defaults = normalized_defaults(spec, os);
    if normalized_keys == defaults {
        if next_config.bindings.remove(action_id).is_none() {
            return CommandOutcome::NoOp;
        }
    } else {
        if next_config.bindings.get(action_id) == Some(&normalized_keys) {
            return CommandOutcome::NoOp;
        }
        next_config
            .bindings
            .insert(action_id.to_owned(), normalized_keys);
    }

    apply_keymap(next_config, context);
    CommandOutcome::Executed
}

/// Resets a single action's override back to its platform default.
pub fn reset_action_binding(action_id: &str, context: &mut App) -> CommandOutcome {
    let mut next_config = current_config(context);
    if next_config.bindings.remove(action_id).is_none() {
        return CommandOutcome::NoOp;
    }
    apply_keymap(next_config, context);
    CommandOutcome::Executed
}

/// Resets all user keymap overrides back to platform defaults.
pub fn reset_all_bindings(context: &mut App) -> CommandOutcome {
    let current = current_config(context);
    if current.bindings.is_empty() {
        return CommandOutcome::NoOp;
    }
    apply_keymap(KeymapConfig::default(), context);
    CommandOutcome::Executed
}

/// Returns the current sparse [`KeymapConfig`] stored in app globals.
pub fn current_config(context: &App) -> KeymapConfig {
    if context.has_global::<KeymapGlobal>() {
        context.global::<KeymapGlobal>().config.clone()
    } else {
        KeymapConfig::default()
    }
}

/// Produces a complete read-only [`KeymapSnapshot`] for UI rendering and queries.
pub fn snapshot(context: &App) -> KeymapSnapshot {
    let os = context.platform_info().os;
    let is_mac = os == OperatingSystem::Mac;
    let config = current_config(context);
    build_snapshot(&all_binding_specs(is_mac), &config, os)
}

fn normalized_defaults(spec: &ManagedBindingSpec, os: OperatingSystem) -> Vec<String> {
    spec.default_keys
        .iter()
        .filter_map(|raw| normalize_chord(raw, os))
        .collect()
}

fn resolve_effective_keys(
    spec: &ManagedBindingSpec,
    config: &KeymapConfig,
    os: OperatingSystem,
) -> Vec<String> {
    if let Some(override_keys) = config.bindings.get(spec.action_id) {
        override_keys
            .iter()
            .filter_map(|raw| normalize_chord(raw, os))
            .collect()
    } else {
        normalized_defaults(spec, os)
    }
}

fn build_snapshot(
    specs: &[ManagedBindingSpec],
    config: &KeymapConfig,
    os: OperatingSystem,
) -> KeymapSnapshot {
    let mut chord_owners: HashMap<String, Vec<(&'static str, &'static str)>> = HashMap::new();
    let mut resolved: Vec<(Vec<String>, Vec<String>)> = Vec::with_capacity(specs.len());

    for spec in specs {
        let default_keys = normalized_defaults(spec, os);
        let effective_keys = resolve_effective_keys(spec, config, os);
        for chord in &effective_keys {
            chord_owners
                .entry(chord.clone())
                .or_default()
                .push((spec.action_id, spec.label));
        }
        resolved.push((effective_keys, default_keys));
    }

    let mut entries = Vec::with_capacity(specs.len());
    let mut has_modifications = false;
    let mut conflict_count = 0usize;

    for (spec, (keys, default_keys)) in specs.iter().zip(resolved) {
        let modified = keys != default_keys;
        if modified {
            has_modifications = true;
        }

        let mut conflict_with = Vec::new();
        for chord in &keys {
            if let Some(owners) = chord_owners.get(chord)
                && owners.len() > 1
            {
                for &(other_id, other_label) in owners {
                    if other_id != spec.action_id
                        && !conflict_with.iter().any(|existing| existing == other_label)
                    {
                        conflict_with.push(other_label.to_owned());
                    }
                }
            }
        }
        if !conflict_with.is_empty() {
            conflict_count += 1;
        }

        entries.push(KeymapEntrySnapshot {
            action_id: spec.action_id,
            label: spec.label,
            category: spec.category,
            section: spec.section,
            context_name: spec.context_name,
            keys,
            default_keys,
            modified,
            conflict_with,
        });
    }

    KeymapSnapshot {
        entries,
        has_modifications,
        conflict_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_chord_canonicalizes_single_and_multi_strokes() {
        let os = OperatingSystem::Linux;
        assert_eq!(
            normalize_chord("ctrl-k ctrl-s", os).as_deref(),
            Some("ctrl-k ctrl-s")
        );
        assert_eq!(
            normalize_chord("  ctrl-shift-b  ", os).as_deref(),
            Some("ctrl-shift-b")
        );
        assert!(normalize_chord("   ", os).is_none());
    }

    #[test]
    fn snapshot_detects_modifications_unbindings_and_conflicts() {
        let os = OperatingSystem::Linux;
        let specs = all_binding_specs(false);
        let mut config = KeymapConfig::default();
        config.bindings.insert(
            "richmark::ToggleSidebar".to_owned(),
            vec!["ctrl-b".to_owned()],
        );
        config
            .bindings
            .insert("rich_document::ToggleInlineCode".to_owned(), Vec::new());

        let snap = build_snapshot(&specs, &config, os);
        assert!(snap.has_modifications);
        assert!(snap.conflict_count >= 2);

        let sidebar = snap
            .entries
            .iter()
            .find(|entry| entry.action_id == "richmark::ToggleSidebar")
            .expect("sidebar entry");
        assert!(sidebar.modified);
        assert_eq!(sidebar.keys, vec!["ctrl-b".to_owned()]);
        assert!(sidebar.conflict_with.contains(&"Bold".to_owned()));

        let inline_code = snap
            .entries
            .iter()
            .find(|entry| entry.action_id == "rich_document::ToggleInlineCode")
            .expect("inline code entry");
        assert!(inline_code.modified);
        assert!(inline_code.keys.is_empty());
    }
}
