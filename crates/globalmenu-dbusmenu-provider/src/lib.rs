//! DBusMenu layout normalization.
//!
//! The protocol transport is kept separate from this module. This crate turns
//! an already-decoded DBusMenu tree into the canonical menu snapshot without
//! inventing missing labels, actions, or state.

pub mod zbus_transport;

use globalmenu_core::{
    ActionRef, ApplicationIdentity, MODEL_SCHEMA_VERSION, MenuCompleteness, MenuIcon, MenuItem,
    MenuItemKind, MenuProvenance, MenuSnapshot, MenuSource, ToggleState,
};
use serde_json::Value;

/// One decoded DBusMenu layout node.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DbusMenuNode {
    pub id: i32,
    pub properties: Value,
    pub children: Vec<DbusMenuNode>,
}

/// Result of applying a DBusMenu ItemsPropertiesUpdated notification.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PropertyUpdateResult {
    pub updated_nodes: usize,
    pub removed_properties: usize,
    pub unknown_nodes: usize,
}

/// Merge decoded property updates into a cached DBusMenu tree. Unknown IDs
/// are counted, never synthesized; normalize the tree after applying a batch.
pub fn apply_property_updates(
    root_children: &mut [DbusMenuNode],
    updates: &[(i32, Value)],
    removals: &[(i32, Vec<String>)],
) -> PropertyUpdateResult {
    let mut result = PropertyUpdateResult::default();
    for (id, properties) in updates {
        if let Some(node) = find_node_mut(root_children, *id) {
            if let (Some(existing), Some(incoming)) =
                (node.properties.as_object_mut(), properties.as_object())
            {
                for (key, value) in incoming {
                    existing.insert(key.clone(), value.clone());
                }
                result.updated_nodes += 1;
            }
        } else {
            result.unknown_nodes += 1;
        }
    }
    for (id, keys) in removals {
        if let Some(node) = find_node_mut(root_children, *id) {
            if let Some(properties) = node.properties.as_object_mut() {
                for key in keys {
                    if properties.remove(key).is_some() {
                        result.removed_properties += 1;
                    }
                }
            }
        } else {
            result.unknown_nodes += 1;
        }
    }
    result
}

fn find_node_mut(nodes: &mut [DbusMenuNode], id: i32) -> Option<&mut DbusMenuNode> {
    for node in nodes {
        if node.id == id {
            return Some(node);
        }
        if let Some(found) = find_node_mut(&mut node.children, id) {
            return Some(found);
        }
    }
    None
}

/// Cached DBusMenu tree with revision tracking and explicit refresh state.
///
/// This cache deliberately requests a full layout after any layout
/// invalidation. Partial subtree replacement is not implemented yet.
#[derive(Clone, Debug, PartialEq)]
pub struct DbusMenuCache {
    application_id: Option<String>,
    application_name: Option<String>,
    root_children: Vec<DbusMenuNode>,
    revision: u32,
    complete: bool,
    refresh_required: bool,
}

impl DbusMenuCache {
    pub fn new(
        application_id: Option<String>,
        application_name: Option<String>,
        root_children: Vec<DbusMenuNode>,
        revision: u32,
        complete: bool,
    ) -> Self {
        Self {
            application_id,
            application_name,
            root_children,
            revision,
            complete,
            refresh_required: false,
        }
    }

    pub fn revision(&self) -> u32 {
        self.revision
    }

    pub fn refresh_required(&self) -> bool {
        self.refresh_required
    }

    /// Mark cached data unusable until the caller obtains a fresh layout.
    pub fn mark_stale(&mut self) {
        self.refresh_required = true;
    }

    /// Decode and apply a live ItemsPropertiesUpdated D-Bus signal message.
    pub fn apply_items_properties_signal_message(
        &mut self,
        message: &zbus::message::Message,
    ) -> Result<PropertyUpdateResult, Box<dyn std::error::Error + Send + Sync>> {
        let signal = zbus_transport::decode_items_properties_updated(message)?;
        Ok(self.apply_property_signal(&signal))
    }

    /// Decode a live LayoutUpdated D-Bus signal and invalidate the cached layout.
    pub fn apply_layout_signal_message(
        &mut self,
        message: &zbus::message::Message,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        let signal = zbus_transport::decode_layout_updated(message)?;
        Ok(self.apply_layout_invalidation(signal))
    }

    pub fn apply_property_signal(
        &mut self,
        signal: &zbus_transport::ItemsPropertiesUpdated,
    ) -> PropertyUpdateResult {
        let result =
            apply_property_updates(&mut self.root_children, &signal.updated, &signal.removed);
        // A delta for an unknown item means our cached tree and the server's
        // tree have diverged. Do not present the cache as complete; the caller
        // must fetch a fresh layout before relying on it.
        if result.unknown_nodes > 0 {
            self.refresh_required = true;
        }
        result
    }

    /// Mark the cache stale when the server announces a new layout revision.
    /// Returns true when callers should fetch a fresh layout.
    pub fn apply_layout_invalidation(&mut self, signal: zbus_transport::LayoutUpdated) -> bool {
        if signal.revision == self.revision {
            return self.refresh_required;
        }
        self.refresh_required = true;
        true
    }

    /// Replace only the children of the subtree named by a LayoutUpdated signal.
    ///
    /// The caller must fetch the exact parent node from the service. A mismatched
    /// node ID or an unknown parent invalidates the cache and requires a full resync.
    pub fn replace_subtree(
        &mut self,
        parent_id: i32,
        subtree: DbusMenuNode,
        revision: u32,
        complete: bool,
    ) -> bool {
        if parent_id < 0 || subtree.id != parent_id {
            self.refresh_required = true;
            return false;
        }
        let replaced = if parent_id == 0 {
            self.root_children = subtree.children;
            true
        } else {
            replace_node_children(&mut self.root_children, parent_id, subtree.children)
        };
        if !replaced {
            self.refresh_required = true;
            return false;
        }
        self.revision = revision;
        self.complete = complete;
        self.refresh_required = false;
        true
    }

    /// Replace the entire cached tree after a full GetLayout resynchronization.
    pub fn replace_layout(
        &mut self,
        root_children: Vec<DbusMenuNode>,
        revision: u32,
        complete: bool,
    ) {
        self.root_children = root_children;
        self.revision = revision;
        self.complete = complete;
        self.refresh_required = false;
    }

    pub fn snapshot(&self) -> MenuSnapshot {
        normalize_layout(
            self.application_id.clone(),
            self.application_name.clone(),
            &self.root_children,
            self.revision,
            self.complete && !self.refresh_required,
        )
    }
}

fn replace_node_children(nodes: &mut [DbusMenuNode], id: i32, children: Vec<DbusMenuNode>) -> bool {
    for node in nodes {
        if node.id == id {
            node.children = children;
            return true;
        }
        if replace_node_children(&mut node.children, id, children.clone()) {
            return true;
        }
    }
    false
}

/// Normalize a DBusMenu root's children into the shared menu model.
pub fn normalize_layout(
    application_id: Option<String>,
    application_name: Option<String>,
    root_children: &[DbusMenuNode],
    revision: u32,
    complete: bool,
) -> MenuSnapshot {
    MenuSnapshot {
        schema_version: MODEL_SCHEMA_VERSION,
        application: ApplicationIdentity {
            app_id: application_id,
            name: application_name,
            pid: None,
        },
        window: None,
        source: MenuSource {
            provider: "dbusmenu".into(),
            provenance: MenuProvenance::NativeExport,
            completeness: if complete {
                MenuCompleteness::Complete
            } else {
                MenuCompleteness::Partial
            },
            note: Some(format!("DBusMenu layout revision {revision}")),
        },
        captured_at_unix_ms: None,
        items: root_children.iter().map(normalize_node).collect(),
    }
}

fn normalize_node(node: &DbusMenuNode) -> MenuItem {
    let properties = &node.properties;
    let item_type = string_property(properties, "type");
    let children_display = string_property(properties, "children-display");
    let is_separator = item_type.as_deref() == Some("separator");
    let has_children = !node.children.is_empty();
    let is_submenu =
        !is_separator && (has_children || children_display.as_deref() == Some("submenu"));
    let kind = if is_separator {
        MenuItemKind::Separator
    } else if is_submenu {
        MenuItemKind::Submenu
    } else {
        MenuItemKind::Action
    };

    let toggle = match string_property(properties, "toggle-type").as_deref() {
        Some("checkmark") => ToggleState::Check {
            checked: integer_property(properties, "toggle-state") == Some(1),
        },
        Some("radio") => ToggleState::Radio {
            checked: integer_property(properties, "toggle-state") == Some(1),
            group_id: string_property(properties, "x-canonical-group"),
        },
        _ => ToggleState::None,
    };

    let action = if kind == MenuItemKind::Action {
        Some(ActionRef {
            provider: "dbusmenu".into(),
            action_id: node.id.to_string(),
            target: None,
        })
    } else {
        None
    };

    MenuItem {
        id: format!("dbusmenu:{}", node.id),
        kind,
        label: string_property(properties, "label")
            .map(|label| decode_label(&label))
            .unwrap_or_default(),
        enabled: bool_property(properties, "enabled").unwrap_or(true),
        visible: bool_property(properties, "visible").unwrap_or(true),
        accelerator: shortcut_property(properties),
        icon: menu_icon_property(properties),
        toggle,
        action,
        children: node.children.iter().map(normalize_node).collect(),
    }
}

fn menu_icon_property(properties: &Value) -> Option<MenuIcon> {
    let name = string_property(properties, "icon-name");
    let data = properties
        .get("icon-data")
        .and_then(Value::as_array)
        .filter(|bytes| !bytes.is_empty() && bytes.len() <= 256 * 1024)
        .and_then(|bytes| {
            bytes
                .iter()
                .map(|byte| byte.as_u64().and_then(|value| u8::try_from(value).ok()))
                .collect::<Option<Vec<_>>>()
        });
    if name.is_none() && data.is_none() {
        None
    } else {
        Some(MenuIcon { name, data })
    }
}

fn string_property(properties: &Value, name: &str) -> Option<String> {
    properties.get(name)?.as_str().map(ToOwned::to_owned)
}

fn bool_property(properties: &Value, name: &str) -> Option<bool> {
    properties.get(name)?.as_bool()
}

fn integer_property(properties: &Value, name: &str) -> Option<i64> {
    properties.get(name)?.as_i64()
}

fn shortcut_property(properties: &Value) -> Option<String> {
    let shortcut = properties.get("shortcut")?.as_array()?;
    let first = shortcut.first()?.as_array()?;
    let parts: Option<Vec<&str>> = first.iter().map(Value::as_str).collect();
    parts
        .map(|parts| parts.join("+"))
        .filter(|value| !value.is_empty())
}

/// DBusMenu labels use underscore mnemonic markers; doubled underscores escape.
fn decode_label(label: &str) -> String {
    let mut output = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '_' {
            if chars.peek() == Some(&'_') {
                output.push('_');
                chars.next();
            }
        } else {
            output.push(ch);
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use globalmenu_core::validate_snapshot;
    use serde_json::json;

    #[test]
    fn replaces_only_the_subtree_named_by_layout_update() {
        let root = vec![DbusMenuNode {
            id: 1,
            properties: json!({"label": "File"}),
            children: vec![DbusMenuNode {
                id: 2,
                properties: json!({"label": "Old child"}),
                children: vec![],
            }],
        }];
        let mut cache = DbusMenuCache::new(None, None, root, 4, true);
        let replaced = cache.replace_subtree(
            1,
            DbusMenuNode {
                id: 1,
                properties: json!({"label": "File"}),
                children: vec![DbusMenuNode {
                    id: 3,
                    properties: json!({"label": "New child"}),
                    children: vec![],
                }],
            },
            5,
            true,
        );
        assert!(replaced);
        assert_eq!(cache.revision(), 5);
        assert_eq!(cache.snapshot().items[0].children[0].id, "dbusmenu:3");
        assert!(!cache.refresh_required());
    }

    #[test]
    fn invalid_subtree_parent_forces_full_resynchronization() {
        let mut cache = DbusMenuCache::new(
            None,
            None,
            vec![DbusMenuNode {
                id: 1,
                properties: json!({"label": "File"}),
                children: vec![],
            }],
            4,
            true,
        );
        assert!(!cache.replace_subtree(
            99,
            DbusMenuNode {
                id: 99,
                properties: json!({}),
                children: vec![],
            },
            5,
            true,
        ));
        assert!(cache.refresh_required());
        assert_eq!(
            cache.snapshot().source.completeness,
            MenuCompleteness::Partial
        );
    }

    #[test]
    fn cache_tracks_property_signals_and_layout_revision_refreshes() {
        let root = vec![DbusMenuNode {
            id: 4,
            properties: json!({"label": "Before"}),
            children: vec![],
        }];
        let mut cache = DbusMenuCache::new(
            Some("org.example.App".into()),
            Some("Example".into()),
            root,
            7,
            true,
        );
        let signal = zbus_transport::ItemsPropertiesUpdated {
            updated: vec![(4, json!({"label": "After"}))],
            removed: vec![],
        };
        assert_eq!(cache.apply_property_signal(&signal).updated_nodes, 1);
        assert_eq!(cache.snapshot().items[0].label, "After");
        assert!(!cache.refresh_required());

        assert!(
            cache.apply_layout_invalidation(zbus_transport::LayoutUpdated {
                revision: 8,
                parent_id: 0,
            })
        );
        assert!(cache.refresh_required());
        assert_eq!(
            cache.snapshot().source.completeness,
            MenuCompleteness::Partial
        );

        cache.replace_layout(
            vec![DbusMenuNode {
                id: 4,
                properties: json!({"label": "Fresh"}),
                children: vec![],
            }],
            8,
            true,
        );
        assert!(!cache.refresh_required());
        assert_eq!(cache.revision(), 8);
        assert_eq!(cache.snapshot().items[0].label, "Fresh");
        assert_eq!(
            cache.snapshot().source.completeness,
            MenuCompleteness::Complete
        );
    }

    #[test]
    fn unknown_property_signal_item_marks_cache_stale() {
        let mut cache = DbusMenuCache::new(
            None,
            None,
            vec![DbusMenuNode {
                id: 1,
                properties: json!({"label": "Known"}),
                children: vec![],
            }],
            3,
            true,
        );
        let signal = zbus_transport::ItemsPropertiesUpdated {
            updated: vec![(99, json!({"label": "Unknown"}))],
            removed: vec![],
        };
        let result = cache.apply_property_signal(&signal);
        assert_eq!(result.unknown_nodes, 1);
        assert!(cache.refresh_required());
        assert_eq!(
            cache.snapshot().source.completeness,
            MenuCompleteness::Partial
        );
    }

    #[test]
    fn applies_nested_property_updates_and_removals_without_rebuilding_tree() {
        let mut nodes = vec![DbusMenuNode {
            id: 1,
            properties: json!({"label": "_File"}),
            children: vec![DbusMenuNode {
                id: 2,
                properties: json!({"label": "_Open", "enabled": true, "visible": true}),
                children: vec![],
            }],
        }];
        let result = apply_property_updates(
            &mut nodes,
            &[(2, json!({"label": "_Open Recent", "enabled": false}))],
            &[(2, vec!["visible".into(), "missing".into()])],
        );
        assert_eq!(
            result,
            PropertyUpdateResult {
                updated_nodes: 1,
                removed_properties: 1,
                unknown_nodes: 0,
            }
        );
        let snapshot = normalize_layout(None, None, &nodes, 5, true);
        let item = &snapshot.items[0].children[0];
        assert_eq!(item.label, "Open Recent");
        assert!(!item.enabled);
        assert!(item.visible);
    }

    #[test]
    fn counts_unknown_nodes_and_ignores_non_object_payloads() {
        let mut nodes = vec![DbusMenuNode {
            id: 1,
            properties: json!({"label": "Known"}),
            children: vec![],
        }];
        let result = apply_property_updates(
            &mut nodes,
            &[(1, json!("invalid")), (99, json!({"label": "invented"}))],
            &[(100, vec!["label".into()])],
        );
        assert_eq!(result.updated_nodes, 0);
        assert_eq!(result.removed_properties, 0);
        assert_eq!(result.unknown_nodes, 2);
        assert_eq!(nodes[0].properties["label"], "Known");
    }

    #[test]
    fn normalizes_nested_submenus_actions_and_separators() {
        let nodes = vec![DbusMenuNode {
            id: 1,
            properties: json!({"label": "_File", "children-display": "submenu"}),
            children: vec![
                DbusMenuNode {
                    id: 2,
                    properties: json!({
                        "label": "_Open",
                        "enabled": true,
                        "visible": true,
                        "shortcut": [["CTRL", "O"]]
                    }),
                    children: vec![],
                },
                DbusMenuNode {
                    id: 3,
                    properties: json!({"type": "separator"}),
                    children: vec![],
                },
            ],
        }];
        let snapshot = normalize_layout(
            Some("org.example.Editor".into()),
            Some("Editor".into()),
            &nodes,
            42,
            true,
        );

        assert_eq!(snapshot.source.completeness, MenuCompleteness::Complete);
        assert_eq!(
            snapshot.source.note.as_deref(),
            Some("DBusMenu layout revision 42")
        );
        assert_eq!(snapshot.items[0].kind, MenuItemKind::Submenu);
        assert_eq!(snapshot.items[0].label, "File");
        assert_eq!(snapshot.items[0].children[0].kind, MenuItemKind::Action);
        assert_eq!(snapshot.items[0].children[0].label, "Open");
        assert_eq!(
            snapshot.items[0].children[0].accelerator.as_deref(),
            Some("CTRL+O")
        );
        assert_eq!(snapshot.items[0].children[1].kind, MenuItemKind::Separator);
        assert!(snapshot.items[0].children[1].action.is_none());
        assert_eq!(validate_snapshot(&snapshot), Ok(()));
    }

    #[test]
    fn preserves_icon_name_and_bounded_icon_data() {
        let node = DbusMenuNode {
            id: 11,
            properties: serde_json::json!({
                "label": "Save",
                "icon-name": "document-save",
                "icon-data": [137, 80, 78, 71]
            }),
            children: Vec::new(),
        };
        let item = normalize_node(&node);
        let icon = item.icon.expect("native icon metadata");
        assert_eq!(icon.name.as_deref(), Some("document-save"));
        assert_eq!(icon.data, Some(vec![137, 80, 78, 71]));

        let oversized = DbusMenuNode {
            id: 12,
            properties: serde_json::json!({
                "label": "Large",
                "icon-data": vec![0; 256 * 1024 + 1]
            }),
            children: Vec::new(),
        };
        assert!(normalize_node(&oversized).icon.is_none());
    }

    #[test]
    fn preserves_check_and_radio_toggle_state() {
        let nodes = vec![
            DbusMenuNode {
                id: 7,
                properties: json!({
                    "label": "Show Toolbar",
                    "toggle-type": "checkmark",
                    "toggle-state": 1
                }),
                children: vec![],
            },
            DbusMenuNode {
                id: 8,
                properties: json!({
                    "label": "Mode",
                    "toggle-type": "radio",
                    "toggle-state": 0,
                    "x-canonical-group": "mode"
                }),
                children: vec![],
            },
        ];
        let snapshot = normalize_layout(None, None, &nodes, 1, false);
        assert_eq!(
            snapshot.items[0].toggle,
            ToggleState::Check { checked: true }
        );
        assert_eq!(
            snapshot.items[1].toggle,
            ToggleState::Radio {
                checked: false,
                group_id: Some("mode".into())
            }
        );
    }

    #[test]
    fn handles_mnemonic_escaping_and_missing_optional_properties() {
        let nodes = vec![DbusMenuNode {
            id: 9,
            properties: json!({"label": "Save __As"}),
            children: vec![],
        }];
        let snapshot = normalize_layout(None, None, &nodes, 3, false);
        assert_eq!(snapshot.items[0].label, "Save _As");
        assert!(snapshot.items[0].enabled);
        assert!(snapshot.items[0].visible);
        assert!(snapshot.items[0].accelerator.is_none());
        assert_eq!(snapshot.items[0].action.as_ref().unwrap().action_id, "9");
    }

    #[test]
    fn hides_disabled_or_invisible_entries_without_losing_them() {
        let nodes = vec![DbusMenuNode {
            id: 10,
            properties: json!({"label": "Unavailable", "enabled": false, "visible": false}),
            children: vec![],
        }];
        let snapshot = normalize_layout(None, None, &nodes, 0, true);
        assert!(!snapshot.items[0].enabled);
        assert!(!snapshot.items[0].visible);
    }
}
