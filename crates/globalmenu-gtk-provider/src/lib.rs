//! Transport-independent normalization of GTK exported menu model data.
//!
//! The D-Bus adapter is intentionally separate: this crate only converts already
//! retrieved menu/action descriptions into the canonical model. It never guesses
//! action availability or invokes application actions.

pub mod protocol;
pub mod zbus_actions;
pub mod zbus_transport;
use globalmenu_core::{
    ActionRef, MODEL_SCHEMA_VERSION, MenuCompleteness, MenuIcon, MenuItem, MenuItemKind,
    MenuProvenance, MenuSnapshot, MenuSource, ToggleState,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// GTK menu link semantics. Sections group peers; submenus create nested menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GtkLinkKind {
    Section,
    Submenu,
}

/// Already-decoded attributes for one GTK menu item.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GtkMenuEntry {
    /// Stable source-local ID from the menu transport adapter.
    pub id: String,
    pub label: Option<String>,
    /// Fully qualified GTK action name, e.g. app.open or win.close.
    pub action: Option<String>,
    /// Optional boolean-state action used to signal that a dynamic submenu is opening/closing.
    pub submenu_action: Option<String>,
    pub target: Option<Value>,
    /// State from org.gtk.Actions Describe/DescribeAll, if available.
    pub action_enabled: Option<bool>,
    pub action_state: Option<Value>,
    /// GTK accelerator string, if exported.
    pub accelerator: Option<String>,
    /// Theme icon metadata when GTK exposes it as a string attribute.
    pub icon: Option<MenuIcon>,
    /// GTK hidden-when semantics already evaluated by the adapter.
    pub visible: bool,
    /// Optional link and its children.
    pub link: Option<GtkLinkKind>,
    pub children: Vec<GtkMenuEntry>,
}

/// Decode an action namespace without changing the provider-owned action name.
pub fn action_namespace(action: &str) -> Option<&'static str> {
    if action.starts_with("app.") {
        Some("app")
    } else if action.starts_with("win.") {
        Some("win")
    } else {
        None
    }
}

/// Metadata decoded from one exported GTK action description.
///
/// Keys in the metadata map must use the fully-qualified menu action name
/// (for example `app.save` or `win.close`). Keeping the namespace in the key
/// prevents collisions between application and window action groups.
#[derive(Clone, Debug, PartialEq)]
pub struct GtkActionMetadata {
    pub enabled: bool,
    pub state: Option<Value>,
}

/// Attach exported action metadata to matching entries, including descendants.
///
/// Entries without a matching action description are left unchanged. This is
/// intentionally a pure merge step: callers decide which app/window action
/// group belongs to the active window and provide a qualified-name map.
pub fn apply_action_metadata(
    entries: &mut [GtkMenuEntry],
    metadata: &BTreeMap<String, GtkActionMetadata>,
) -> usize {
    fn apply(
        entries: &mut [GtkMenuEntry],
        metadata: &BTreeMap<String, GtkActionMetadata>,
    ) -> usize {
        let mut matched = 0;
        for entry in entries {
            if let Some(action) = entry.action.as_ref()
                && let Some(description) = metadata.get(action)
            {
                entry.action_enabled = Some(description.enabled);
                entry.action_state = description.state.clone();
                matched += 1;
            }
            matched += apply(&mut entry.children, metadata);
        }
        matched
    }
    apply(entries, metadata)
}

/// Convert decoded GTK menu entries to the provider-independent snapshot.
pub fn normalize_menu(
    application_id: Option<String>,
    application_name: Option<String>,
    entries: &[GtkMenuEntry],
    complete: bool,
) -> MenuSnapshot {
    MenuSnapshot {
        schema_version: MODEL_SCHEMA_VERSION,
        application: globalmenu_core::ApplicationIdentity {
            app_id: application_id,
            name: application_name,
            pid: None,
        },
        window: None,
        source: MenuSource {
            provider: "gtk_menus".into(),
            provenance: MenuProvenance::NativeExport,
            completeness: if complete {
                MenuCompleteness::Complete
            } else {
                MenuCompleteness::Partial
            },
            note: None,
        },
        captured_at_unix_ms: None,
        items: entries.iter().map(normalize_entry).collect(),
    }
}

fn normalize_entry(entry: &GtkMenuEntry) -> MenuItem {
    let kind = match entry.link {
        Some(GtkLinkKind::Section) => MenuItemKind::Section,
        Some(GtkLinkKind::Submenu) => MenuItemKind::Submenu,
        None if entry.action.is_some() => MenuItemKind::Action,
        None => MenuItemKind::Unknown,
    };
    let toggle = match &entry.action_state {
        Some(Value::Bool(checked)) => ToggleState::Check { checked: *checked },
        _ => ToggleState::None,
    };
    MenuItem {
        id: entry.id.clone(),
        kind,
        label: entry.label.clone().unwrap_or_default(),
        enabled: entry.action_enabled.unwrap_or(entry.link.is_some()),
        visible: entry.visible,
        accelerator: entry.accelerator.clone(),
        icon: entry.icon.clone(),
        toggle,
        action: entry.action.as_ref().map(|action| ActionRef {
            provider: "gtk_menus".into(),
            action_id: action.clone(),
            target: entry.target.clone(),
        }),
        children: entry.children.iter().map(normalize_entry).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use globalmenu_core::validate_snapshot;

    #[test]
    fn preserves_nested_menu_sections_actions_and_targets() {
        let entries = vec![GtkMenuEntry {
            id: "file".into(),
            label: Some("File".into()),
            visible: true,
            link: Some(GtkLinkKind::Submenu),
            children: vec![
                GtkMenuEntry {
                    id: "open".into(),
                    label: Some("Open".into()),
                    action: Some("app.open".into()),
                    target: Some(serde_json::json!("document")),
                    action_enabled: Some(true),
                    accelerator: Some("<Primary>o".into()),
                    visible: true,
                    ..GtkMenuEntry::default()
                },
                GtkMenuEntry {
                    id: "recent-section".into(),
                    label: None,
                    visible: true,
                    link: Some(GtkLinkKind::Section),
                    children: vec![GtkMenuEntry {
                        id: "close".into(),
                        label: Some("Close".into()),
                        action: Some("win.close".into()),
                        action_enabled: Some(false),
                        visible: true,
                        ..GtkMenuEntry::default()
                    }],
                    ..GtkMenuEntry::default()
                },
            ],
            ..GtkMenuEntry::default()
        }];
        let snapshot = normalize_menu(
            Some("org.example.Editor".into()),
            Some("Editor".into()),
            &entries,
            false,
        );
        assert_eq!(snapshot.source.completeness, MenuCompleteness::Partial);
        assert_eq!(snapshot.items[0].kind, MenuItemKind::Submenu);
        assert_eq!(
            snapshot.items[0].children[0]
                .action
                .as_ref()
                .unwrap()
                .action_id,
            "app.open"
        );
        assert_eq!(
            snapshot.items[0].children[0]
                .action
                .as_ref()
                .unwrap()
                .target,
            Some(serde_json::json!("document"))
        );
        assert_eq!(snapshot.items[0].children[1].kind, MenuItemKind::Section);
        assert!(!snapshot.items[0].children[1].children[0].enabled);
        assert!(validate_snapshot(&snapshot).is_ok());
    }

    #[test]
    fn action_metadata_merges_recursively_using_qualified_names() {
        let mut entries = vec![GtkMenuEntry {
            id: "file".into(),
            visible: true,
            children: vec![
                GtkMenuEntry {
                    id: "save".into(),
                    action: Some("app.save".into()),
                    visible: true,
                    ..GtkMenuEntry::default()
                },
                GtkMenuEntry {
                    id: "close".into(),
                    action: Some("win.close".into()),
                    visible: true,
                    ..GtkMenuEntry::default()
                },
                GtkMenuEntry {
                    id: "unknown".into(),
                    action: Some("app.unknown".into()),
                    visible: true,
                    ..GtkMenuEntry::default()
                },
            ],
            ..GtkMenuEntry::default()
        }];
        let metadata = BTreeMap::from([
            (
                "app.save".into(),
                GtkActionMetadata {
                    enabled: true,
                    state: Some(Value::Bool(true)),
                },
            ),
            (
                "win.close".into(),
                GtkActionMetadata {
                    enabled: false,
                    state: None,
                },
            ),
        ]);

        assert_eq!(apply_action_metadata(&mut entries, &metadata), 2);
        assert_eq!(entries[0].children[0].action_enabled, Some(true));
        assert_eq!(entries[0].children[0].action_state, Some(Value::Bool(true)));
        assert_eq!(entries[0].children[1].action_enabled, Some(false));
        assert_eq!(entries[0].children[1].action_state, None);
        assert_eq!(entries[0].children[2].action_enabled, None);
    }

    #[test]
    fn action_metadata_does_not_cross_namespace_or_overwrite_unmatched_entries() {
        let mut entries = vec![GtkMenuEntry {
            id: "item".into(),
            action: Some("app.open".into()),
            action_enabled: Some(false),
            visible: true,
            ..GtkMenuEntry::default()
        }];
        let metadata = BTreeMap::from([(
            "win.open".into(),
            GtkActionMetadata {
                enabled: true,
                state: None,
            },
        )]);
        assert_eq!(apply_action_metadata(&mut entries, &metadata), 0);
        assert_eq!(entries[0].action_enabled, Some(false));
    }

    #[test]
    fn action_namespaces_are_explicit_and_unmodified() {
        assert_eq!(action_namespace("app.save"), Some("app"));
        assert_eq!(action_namespace("win.close"), Some("win"));
        assert_eq!(action_namespace("save"), None);
        assert_eq!(action_namespace("other.save"), None);
    }

    #[test]
    fn preserves_visibility_accelerator_and_toggle_state() {
        let entries = vec![GtkMenuEntry {
            id: "bold".into(),
            label: Some("Bold".into()),
            action: Some("app.bold".into()),
            action_enabled: Some(true),
            action_state: Some(Value::Bool(true)),
            accelerator: Some("<Primary>b".into()),
            visible: false,
            ..GtkMenuEntry::default()
        }];
        let snapshot = normalize_menu(None, None, &entries, true);
        let item = &snapshot.items[0];
        assert!(!item.visible);
        assert_eq!(item.accelerator.as_deref(), Some("<Primary>b"));
        assert_eq!(item.toggle, ToggleState::Check { checked: true });
    }

    #[test]
    fn does_not_invent_an_action_for_plain_items() {
        let snapshot = normalize_menu(
            None,
            None,
            &[GtkMenuEntry {
                id: "header".into(),
                label: Some("Tools".into()),
                visible: true,
                ..GtkMenuEntry::default()
            }],
            true,
        );
        assert_eq!(snapshot.items[0].kind, MenuItemKind::Unknown);
        assert!(snapshot.items[0].action.is_none());
    }
}
