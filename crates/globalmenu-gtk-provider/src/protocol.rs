//! Typed boundary for the GTK org.gtk.Menus wire protocol.
//!
//! The transport implementation owns the session-bus connection and maps the
//! D-Bus Start/End calls to these types. This module resolves the returned
//! group/menu graph without assuming menu IDs are contiguous or acyclic.
use crate::{GtkLinkKind, GtkMenuEntry, normalize_menu};
use globalmenu_core::MenuIcon;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum GtkAttribute {
    String(String),
    Bool(bool),
    Json(Value),
    Link { group: u32, menu: u32 },
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GtkWireItem {
    pub attributes: BTreeMap<String, GtkAttribute>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GtkWireMenu {
    pub group: u32,
    pub id: u32,
    pub items: Vec<GtkWireItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GtkProtocolError {
    DuplicateMenu { group: u32, menu: u32 },
    MissingMenu { group: u32, menu: u32 },
    CyclicLink { group: u32, menu: u32 },
    InvalidLink(String),
}
impl fmt::Display for GtkProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateMenu { group, menu } => write!(f, "duplicate GTK menu {group}:{menu}"),
            Self::MissingMenu { group, menu } => {
                write!(f, "GTK menu {group}:{menu} was not returned by Start")
            }
            Self::CyclicLink { group, menu } => write!(f, "cyclic GTK menu link at {group}:{menu}"),
            Self::InvalidLink(key) => write!(f, "invalid GTK menu link attribute {key}"),
        }
    }
}
impl std::error::Error for GtkProtocolError {}

/// Transport boundary. Start subscribes groups and returns current records;
/// End releases those subscriptions. No fabricated entries are permitted.
pub trait GtkMenuTransport {
    type Error;
    fn start(&mut self, groups: &[u32]) -> Result<Vec<GtkWireMenu>, Self::Error>;
    fn end(&mut self, groups: &[u32]) -> Result<(), Self::Error>;
}

/// Resolve a GTK menu graph returned by one successful Start call.
pub fn decode_menu_graph(
    menus: &[GtkWireMenu],
    root_group: u32,
    root_menu: u32,
) -> Result<Vec<GtkMenuEntry>, GtkProtocolError> {
    let mut index = HashMap::new();
    for menu in menus {
        if index.insert((menu.group, menu.id), menu).is_some() {
            return Err(GtkProtocolError::DuplicateMenu {
                group: menu.group,
                menu: menu.id,
            });
        }
    }
    decode_one(&index, (root_group, root_menu), &mut HashSet::new())
}

fn decode_one(
    menus: &HashMap<(u32, u32), &GtkWireMenu>,
    key: (u32, u32),
    active: &mut HashSet<(u32, u32)>,
) -> Result<Vec<GtkMenuEntry>, GtkProtocolError> {
    let menu = menus.get(&key).ok_or(GtkProtocolError::MissingMenu {
        group: key.0,
        menu: key.1,
    })?;
    if !active.insert(key) {
        return Err(GtkProtocolError::CyclicLink {
            group: key.0,
            menu: key.1,
        });
    }
    let mut entries = Vec::with_capacity(menu.items.len());
    for (index, wire) in menu.items.iter().enumerate() {
        let attrs = &wire.attributes;
        let id = format!("gtk:{}:{}:{}", menu.group, menu.id, index);
        let label = string_attr(attrs, "label");
        let action = string_attr(attrs, "action");
        let submenu_action = string_attr(attrs, "submenu-action");
        let target = match attrs.get("target") {
            Some(GtkAttribute::Json(v)) => Some(v.clone()),
            Some(GtkAttribute::String(v)) => Some(Value::String(v.clone())),
            _ => None,
        };
        let accelerator = string_attr(attrs, "accel");
        let icon = string_attr(attrs, "icon-name")
            .or_else(|| string_attr(attrs, "icon"))
            .map(|name| MenuIcon {
                name: Some(name),
                data: None,
            });
        let visible = !matches!(attrs.get("visible"), Some(GtkAttribute::Bool(false)));
        if let Some((kind, target_key)) = link_attr(attrs)? {
            let children = decode_one(menus, target_key, active)?;
            entries.push(GtkMenuEntry {
                id,
                label,
                action,
                submenu_action,
                target,
                accelerator,
                icon,
                visible,
                link: Some(kind),
                children,
                ..GtkMenuEntry::default()
            });
        } else {
            entries.push(GtkMenuEntry {
                id,
                label,
                action,
                target,
                accelerator,
                icon,
                visible,
                ..GtkMenuEntry::default()
            });
        }
    }
    active.remove(&key);
    Ok(entries)
}

fn string_attr(attrs: &BTreeMap<String, GtkAttribute>, name: &str) -> Option<String> {
    match attrs.get(name) {
        Some(GtkAttribute::String(v)) => Some(v.clone()),
        _ => None,
    }
}
type GtkMenuKey = (u32, u32);
type GtkMenuLink = (GtkLinkKind, GtkMenuKey);

fn link_attr(
    attrs: &BTreeMap<String, GtkAttribute>,
) -> Result<Option<GtkMenuLink>, GtkProtocolError> {
    for (name, kind) in [
        (":submenu", GtkLinkKind::Submenu),
        (":section", GtkLinkKind::Section),
    ] {
        if let Some(value) = attrs.get(name) {
            return match value {
                GtkAttribute::Link { group, menu } => Ok(Some((kind, (*group, *menu)))),
                _ => Err(GtkProtocolError::InvalidLink(name.to_owned())),
            };
        }
    }
    Ok(None)
}

/// Convert a resolved GTK graph into the canonical menu snapshot.
pub fn snapshot_from_graph(
    menus: &[GtkWireMenu],
    root_group: u32,
    root_menu: u32,
    application_id: Option<String>,
    application_name: Option<String>,
) -> Result<globalmenu_core::MenuSnapshot, GtkProtocolError> {
    let entries = decode_menu_graph(menus, root_group, root_menu)?;
    Ok(normalize_menu(
        application_id,
        application_name,
        &entries,
        true,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn item(pairs: &[(&str, GtkAttribute)]) -> GtkWireItem {
        GtkWireItem {
            attributes: pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
        }
    }

    #[test]
    fn decodes_and_normalizes_theme_icon_name_attribute() {
        let menus = vec![GtkWireMenu {
            group: 1,
            id: 0,
            items: vec![item(&[
                ("label", GtkAttribute::String("Save".into())),
                ("action", GtkAttribute::String("app.save".into())),
                ("icon-name", GtkAttribute::String("document-save".into())),
            ])],
        }];
        let snapshot = snapshot_from_graph(
            &menus,
            1,
            0,
            Some("org.example.App".into()),
            None,
        )
        .unwrap();
        assert_eq!(
            snapshot.items[0].icon.as_ref().and_then(|icon| icon.name.as_deref()),
            Some("document-save")
        );
    }

    #[test]
    fn resolves_nested_links_across_menu_groups() {
        let menus = vec![
            GtkWireMenu {
                group: 0,
                id: 0,
                items: vec![item(&[
                    ("label", GtkAttribute::String("File".into())),
                    (":submenu", GtkAttribute::Link { group: 0, menu: 8 }),
                ])],
            },
            GtkWireMenu {
                group: 0,
                id: 8,
                items: vec![
                    item(&[
                        ("label", GtkAttribute::String("Open".into())),
                        ("action", GtkAttribute::String("app.open".into())),
                        ("accel", GtkAttribute::String("<Primary>o".into())),
                    ]),
                    item(&[(":section", GtkAttribute::Link { group: 2, menu: 4 })]),
                ],
            },
            GtkWireMenu {
                group: 2,
                id: 4,
                items: vec![item(&[
                    ("label", GtkAttribute::String("Close".into())),
                    ("action", GtkAttribute::String("win.close".into())),
                ])],
            },
        ];
        let entries = decode_menu_graph(&menus, 0, 0).unwrap();
        assert_eq!(entries[0].link, Some(GtkLinkKind::Submenu));
        assert_eq!(entries[0].children[0].action.as_deref(), Some("app.open"));
        assert_eq!(
            entries[0].children[0].accelerator.as_deref(),
            Some("<Primary>o")
        );
        assert_eq!(entries[0].children[1].link, Some(GtkLinkKind::Section));
        assert_eq!(
            entries[0].children[1].children[0].action.as_deref(),
            Some("win.close")
        );
    }

    #[test]
    fn rejects_missing_and_cyclic_links() {
        let missing = vec![GtkWireMenu {
            group: 0,
            id: 0,
            items: vec![item(&[(
                ":submenu",
                GtkAttribute::Link { group: 1, menu: 9 },
            )])],
        }];
        assert!(matches!(
            decode_menu_graph(&missing, 0, 0),
            Err(GtkProtocolError::MissingMenu { .. })
        ));
        let cycle = vec![GtkWireMenu {
            group: 0,
            id: 0,
            items: vec![item(&[(
                ":submenu",
                GtkAttribute::Link { group: 0, menu: 0 },
            )])],
        }];
        assert!(matches!(
            decode_menu_graph(&cycle, 0, 0),
            Err(GtkProtocolError::CyclicLink { .. })
        ));
    }

    #[test]
    fn rejects_duplicate_menu_records_and_malformed_links() {
        let duplicate = vec![
            GtkWireMenu {
                group: 0,
                id: 0,
                ..GtkWireMenu::default()
            },
            GtkWireMenu {
                group: 0,
                id: 0,
                ..GtkWireMenu::default()
            },
        ];
        assert!(matches!(
            decode_menu_graph(&duplicate, 0, 0),
            Err(GtkProtocolError::DuplicateMenu { .. })
        ));
        let malformed = vec![GtkWireMenu {
            group: 0,
            id: 0,
            items: vec![item(&[(
                ":section",
                GtkAttribute::String("not a link".into()),
            )])],
        }];
        assert!(matches!(
            decode_menu_graph(&malformed, 0, 0),
            Err(GtkProtocolError::InvalidLink(_))
        ));
    }
}
