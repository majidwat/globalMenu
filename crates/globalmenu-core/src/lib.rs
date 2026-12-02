//! Provider-independent data model for application menus.
//!
//! Menu acquisition and activation live in provider adapters. This crate keeps
//! provider-specific action identifiers opaque and carries source provenance so
//! native menus are not confused with heuristic/fallback entries.

pub mod identity;
pub mod ipc;
pub mod lifecycle;
pub mod provider_error;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

/// Version of the serialized menu-model contract.
pub const MODEL_SCHEMA_VERSION: u32 = 1;

/// Application identity information available from the active provider.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplicationIdentity {
    /// Desktop/application identifier, when available.
    pub app_id: Option<String>,
    /// Human-readable application name.
    pub name: Option<String>,
    /// Process ID, if discovered from a trusted source.
    pub pid: Option<u32>,
}

/// Window identity is opaque and scoped to the tracker that supplied it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowIdentity {
    /// Tracker name, e.g. wlr-foreign-toplevel or hyprland-ipc.
    pub tracker: String,
    /// Opaque ID. Do not assume it survives compositor restarts.
    pub id: String,
    /// Window title at capture time.
    pub title: Option<String>,
    /// Whether this window was reported activated/focused.
    pub activated: bool,
}

/// Provenance of a menu source.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MenuProvenance {
    /// Application-exported menu protocol/model.
    NativeExport,
    /// Menu reconstructed from accessibility roles/actions.
    Accessibility,
    /// Curated app-specific shortcuts; not an app-native menu.
    CuratedFallback,
    /// Window/session actions supplied by the shell/backend.
    WindowFallback,
    /// Provenance has not been determined.
    #[default]
    Unknown,
}

/// How complete the provider believes its snapshot to be.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MenuCompleteness {
    Complete,
    Partial,
    #[default]
    Unknown,
}

/// Metadata identifying the provider and reliability of a snapshot.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuSource {
    /// Provider identifier, such as atspi, gtk_menus, or dbusmenu.
    pub provider: String,
    /// Source provenance.
    pub provenance: MenuProvenance,
    /// Completeness claim, never inferred merely from a non-empty tree.
    pub completeness: MenuCompleteness,
    /// Optional provider-specific note explaining gaps or limitations.
    pub note: Option<String>,
}

/// A complete menu snapshot for one application/window.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MenuSnapshot {
    /// Serialized model contract version.
    pub schema_version: u32,
    /// Application associated with the menu.
    pub application: ApplicationIdentity,
    /// Window associated with the menu, if known.
    pub window: Option<WindowIdentity>,
    /// Provider and provenance metadata.
    pub source: MenuSource,
    /// Snapshot capture time in Unix milliseconds, if supplied.
    pub captured_at_unix_ms: Option<u64>,
    /// Top-level menu entries.
    pub items: Vec<MenuItem>,
}

/// Kind of normalized menu entry.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MenuItemKind {
    Submenu,
    Action,
    Separator,
    Section,
    Link,
    #[default]
    Unknown,
}

/// Check/radio state of a menu entry.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToggleState {
    #[default]
    None,
    Check {
        checked: bool,
    },
    Radio {
        checked: bool,
        group_id: Option<String>,
    },
}

/// Opaque action descriptor. The UI must not interpret or construct it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActionRef {
    /// Provider that owns this action reference.
    pub provider: String,
    /// Opaque provider-scoped action key.
    pub action_id: String,
    /// Optional typed action target (e.g. a GVariant/DBus target represented as JSON).
    pub target: Option<Value>,
}

/// Optional icon metadata preserved from a native menu exporter.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuIcon {
    /// Theme icon name, when supplied by the provider.
    pub name: Option<String>,
    /// Raw icon bytes, when supplied by the provider (usually PNG data).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Vec<u8>>,
}

/// Normalized menu entry. IDs must be unique within a snapshot and must not
/// depend on localized display labels or path strings.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MenuItem {
    /// Stable, provider-scoped ID.
    pub id: String,
    /// Entry kind.
    pub kind: MenuItemKind,
    /// Display label.
    pub label: String,
    /// Whether the item can be activated.
    pub enabled: bool,
    /// Whether the item should be displayed.
    pub visible: bool,
    /// Accelerator text, if available.
    pub accelerator: Option<String>,
    /// Optional native icon metadata.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<MenuIcon>,
    /// Toggle state, if applicable.
    pub toggle: ToggleState,
    /// Opaque activation descriptor, if applicable.
    pub action: Option<ActionRef>,
    /// Recursive submenu/section children.
    pub children: Vec<MenuItem>,
}

/// Validate basic invariants of a snapshot.
///
/// This intentionally does not enforce provider-specific constraints; adapters
/// validate their own action semantics before converting to this model.
pub fn validate_snapshot(snapshot: &MenuSnapshot) -> Result<(), Vec<String>> {
    let mut ids = HashSet::new();
    let mut errors = Vec::new();
    validate_items(&snapshot.items, "items", &mut ids, &mut errors);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn validate_items(
    items: &[MenuItem],
    parent_path: &str,
    ids: &mut HashSet<String>,
    errors: &mut Vec<String>,
) {
    for (index, item) in items.iter().enumerate() {
        let path = format!("{parent_path}[{index}]");
        if item.id.trim().is_empty() {
            errors.push(format!("{path}: item ID must not be empty"));
        } else if !ids.insert(item.id.clone()) {
            errors.push(format!("{path}: duplicate item ID `{}`", item.id));
        }
        if item.kind == MenuItemKind::Action && item.action.is_none() {
            errors.push(format!(
                "{path}: action item is missing its action reference"
            ));
        }
        if item.kind == MenuItemKind::Separator && !item.children.is_empty() {
            errors.push(format!("{path}: separator must not have children"));
        }
        validate_items(&item.children, &path, ids, errors);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action_item(id: &str, label: &str) -> MenuItem {
        MenuItem {
            id: id.into(),
            kind: MenuItemKind::Action,
            label: label.into(),
            enabled: true,
            visible: true,
            accelerator: None,
            icon: None,
            toggle: ToggleState::None,
            action: Some(ActionRef {
                provider: "atspi".into(),
                action_id: "click".into(),
                target: None,
            }),
            children: Vec::new(),
        }
    }

    #[test]
    fn validates_nested_items_with_unique_ids() {
        let snapshot = MenuSnapshot {
            schema_version: MODEL_SCHEMA_VERSION,
            application: ApplicationIdentity {
                app_id: Some("org.example.App".into()),
                name: Some("Example".into()),
                pid: Some(1234),
            },
            window: Some(WindowIdentity {
                tracker: "wlr-foreign-toplevel".into(),
                id: "opaque-window-1".into(),
                title: Some("Example window".into()),
                activated: true,
            }),
            source: MenuSource {
                provider: "atspi".into(),
                provenance: MenuProvenance::Accessibility,
                completeness: MenuCompleteness::Partial,
                note: Some("Example fixture".into()),
            },
            captured_at_unix_ms: None,
            items: vec![MenuItem {
                id: "file".into(),
                kind: MenuItemKind::Submenu,
                label: "File".into(),
                enabled: true,
                visible: true,
                accelerator: None,
                icon: None,
                toggle: ToggleState::None,
                action: None,
                children: vec![action_item("open", "Open")],
            }],
        };
        assert_eq!(validate_snapshot(&snapshot), Ok(()));
    }

    #[test]
    fn labels_are_not_identity_and_unicode_rtl_text_is_preserved() {
        let snapshot = MenuSnapshot {
            schema_version: MODEL_SCHEMA_VERSION,
            items: vec![
                action_item("first-open", "Open"),
                action_item("second-open", "Open"),
                action_item("arabic", "فتح الملف"),
                action_item("persian", "باز کردن پرونده"),
                action_item("cjk", "ファイルを開く"),
                action_item("emoji", "🗂️ Open"),
            ],
            ..MenuSnapshot::default()
        };

        assert_eq!(validate_snapshot(&snapshot), Ok(()));
        assert_eq!(snapshot.items[2].label, "فتح الملف");
        assert_eq!(snapshot.items[3].label, "باز کردن پرونده");
        assert_eq!(snapshot.items[4].label, "ファイルを開く");
        assert_eq!(snapshot.items[5].label, "🗂️ Open");
    }

    #[test]
    fn rejects_duplicate_ids_across_nested_sections() {
        let snapshot = MenuSnapshot {
            schema_version: MODEL_SCHEMA_VERSION,
            items: vec![MenuItem {
                id: "file".into(),
                kind: MenuItemKind::Submenu,
                label: "ملف".into(),
                children: vec![
                    MenuItem {
                        id: "recent".into(),
                        kind: MenuItemKind::Section,
                        label: "Recent".into(),
                        children: vec![action_item("shared-id", "فتح")],
                        ..MenuItem::default()
                    },
                    action_item("shared-id", "Open another"),
                ],
                ..MenuItem::default()
            }],
            ..MenuSnapshot::default()
        };

        let errors = validate_snapshot(&snapshot).unwrap_err();
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("duplicate item ID"));
        assert!(errors[0].contains("items[0][1]"));
    }

    #[test]
    fn old_menu_snapshots_deserialize_without_icon_metadata() {
        let item: MenuItem = serde_json::from_value(serde_json::json!({
            "id": "legacy",
            "kind": "action",
            "label": "Open",
            "enabled": true,
            "visible": true,
            "accelerator": null,
            "toggle": "none",
            "action": {
                "provider": "legacy",
                "action_id": "open",
                "target": null
            },
            "children": []
        }))
        .expect("legacy menu item remains compatible");
        assert!(item.icon.is_none());
    }

    #[test]
    fn rejects_empty_and_duplicate_ids() {
        let snapshot = MenuSnapshot {
            schema_version: MODEL_SCHEMA_VERSION,
            items: vec![
                action_item("duplicate", "Open"),
                action_item("duplicate", "Open another"),
                action_item("", "Missing ID"),
            ],
            ..MenuSnapshot::default()
        };
        let errors = validate_snapshot(&snapshot).unwrap_err();
        assert_eq!(errors.len(), 2);
        assert!(errors.iter().any(|e| e.contains("duplicate item ID")));
        assert!(errors.iter().any(|e| e.contains("must not be empty")));
    }

    #[test]
    fn rejects_action_without_reference_and_separator_children() {
        let snapshot = MenuSnapshot {
            schema_version: MODEL_SCHEMA_VERSION,
            items: vec![
                MenuItem {
                    id: "action".into(),
                    kind: MenuItemKind::Action,
                    label: "Broken action".into(),
                    ..MenuItem::default()
                },
                MenuItem {
                    id: "separator".into(),
                    kind: MenuItemKind::Separator,
                    label: String::new(),
                    children: vec![action_item("child", "Invalid child")],
                    ..MenuItem::default()
                },
            ],
            ..MenuSnapshot::default()
        };
        let errors = validate_snapshot(&snapshot).unwrap_err();
        assert_eq!(errors.len(), 2);
    }

    #[test]
    fn serde_round_trip_preserves_toggle_and_action_target() {
        let mut item = action_item("save", "Save");
        item.toggle = ToggleState::Check { checked: true };
        item.icon = Some(MenuIcon {
            name: Some("document-save".into()),
            data: Some(vec![137, 80, 78, 71]),
        });
        item.action.as_mut().unwrap().target = Some(serde_json::json!({"format": "native"}));
        let snapshot = MenuSnapshot {
            schema_version: MODEL_SCHEMA_VERSION,
            source: MenuSource {
                provider: "gtk_menus".into(),
                provenance: MenuProvenance::NativeExport,
                completeness: MenuCompleteness::Complete,
                note: None,
            },
            items: vec![item],
            ..MenuSnapshot::default()
        };
        let encoded = serde_json::to_string(&snapshot).expect("serialize snapshot");
        let decoded: MenuSnapshot = serde_json::from_str(&encoded).expect("deserialize snapshot");
        assert_eq!(decoded, snapshot);
    }
}
