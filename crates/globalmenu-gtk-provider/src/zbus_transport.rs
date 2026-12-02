//! Synchronous zbus transport for GTK's exported menu interface.
//!
//! This adapter deliberately does not activate actions. It only subscribes to
//! menu groups, fetches the current menu records, and releases subscriptions.
use crate::protocol::{GtkAttribute, GtkMenuTransport, GtkWireItem, GtkWireMenu};
use std::collections::BTreeMap;
use std::error::Error;
use zbus::blocking::proxy::SignalIterator;
use zbus::blocking::{Connection, Proxy};
use zbus::message::Message;
use zbus::zvariant::OwnedValue;

const GTK_MENUS_INTERFACE: &str = "org.gtk.Menus";

/// Shared connection handle for managed menu-change monitor shutdown.
pub type ZbusConnection = Connection;

type TransportResult<T> = Result<T, Box<dyn Error + Send + Sync>>;
type GtkWireAttributes = BTreeMap<String, OwnedValue>;
type GtkWireResponse = Vec<(u32, u32, Vec<GtkWireAttributes>)>;

/// Verified GTK application-level menu export discovered from the standard
/// GApplication bus name and object-path convention.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GtkApplicationExport {
    pub destination: String,
    pub application_object_path: String,
    pub menu_object_path: String,
}

/// A session-bus client bound to one GTK application's exported menu object.
pub struct ZbusGtkMenuTransport {
    connection: Connection,
    destination: String,
    object_path: String,
}

impl ZbusGtkMenuTransport {
    /// Connect to the user's session bus and bind to the application's menu object.
    pub fn session(
        destination: impl Into<String>,
        object_path: impl Into<String>,
    ) -> TransportResult<Self> {
        Ok(Self {
            connection: Connection::session()?,
            destination: destination.into(),
            object_path: object_path.into(),
        })
    }

    /// Discover an application-level GTK menu using the documented
    /// GApplication bus-name/object-path convention. This works without X11
    /// properties when the compositor's application ID is also the GTK
    /// application's well-known session-bus name. Window-specific actions
    /// still require a separately verified window action object path.
    pub fn discover_application(
        application_id: &str,
    ) -> TransportResult<Option<GtkApplicationExport>> {
        let components = application_id.split('.').collect::<Vec<_>>();
        if application_id.len() > 255
            || components.len() < 2
            || components.iter().any(|component| {
                component.is_empty()
                    || !component
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
                    || !component
                        .as_bytes()
                        .first()
                        .is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_')
            })
        {
            return Ok(None);
        }
        // GLib's GApplication path conversion replaces dots with slashes and
        // hyphens with underscores (application_path_from_appid).
        let application_object_path = format!(
            "/{}",
            components
                .iter()
                .map(|component| component.replace('-', "_"))
                .collect::<Vec<_>>()
                .join("/")
        );
        let connection = Connection::session()?;
        let bus = Proxy::new(
            &connection,
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
        )?;
        let destination: String = match bus.call("GetNameOwner", &(application_id,)) {
            Ok(owner) => owner,
            Err(_) => return Ok(None),
        };

        for menu_name in ["MenuBar", "AppMenu", "menubar", "appmenu"] {
            let menu_object_path = format!("{application_object_path}/menus/{menu_name}");
            let Ok(mut transport) = Self::session(destination.clone(), menu_object_path.clone())
            else {
                continue;
            };
            let started = transport.start(&[0]);
            let has_root = started
                .as_ref()
                .is_ok_and(|menus| menus.iter().any(|menu| menu.group == 0 && menu.id == 0));
            let _ = transport.end(&[0]);
            if has_root {
                return Ok(Some(GtkApplicationExport {
                    destination,
                    application_object_path,
                    menu_object_path,
                }));
            }
        }
        Ok(None)
    }

    /// Clone the underlying connection so a blocking menu-change stream can be stopped.
    pub fn connection_handle(&self) -> ZbusConnection {
        self.connection.clone()
    }

    /// Subscribe to structural changes in the exported GTK menu graph.
    pub fn receive_changed(&self) -> TransportResult<SignalIterator<'static>> {
        Ok(self.proxy()?.receive_signal("Changed")?)
    }
    fn proxy(&self) -> TransportResult<Proxy<'_>> {
        Ok(Proxy::new(
            &self.connection,
            self.destination.as_str(),
            self.object_path.as_str(),
            GTK_MENUS_INTERFACE,
        )?)
    }
}

impl GtkMenuTransport for ZbusGtkMenuTransport {
    type Error = Box<dyn Error + Send + Sync>;

    fn start(&mut self, groups: &[u32]) -> Result<Vec<GtkWireMenu>, Self::Error> {
        let proxy = self.proxy()?;
        let wire: GtkWireResponse = proxy.call("Start", &(groups,))?;
        wire.into_iter()
            .map(|(group, id, items)| {
                let items = items
                    .into_iter()
                    .map(|attributes| GtkWireItem {
                        attributes: attributes
                            .into_iter()
                            .filter_map(|(name, value)| {
                                decode_attribute(&name, value).map(|v| (name, v))
                            })
                            .collect(),
                    })
                    .collect();
                Ok(GtkWireMenu { group, id, items })
            })
            .collect()
    }

    fn end(&mut self, groups: &[u32]) -> Result<(), Self::Error> {
        let proxy = self.proxy()?;
        proxy.call::<_, _, ()>("End", &(groups,))?;
        Ok(())
    }
}

/// One GTK menu structural delta: group, menu, position, removed count, inserted items.
pub type GtkMenuChange = (u32, u32, u32, u32, Vec<BTreeMap<String, OwnedValue>>);

/// Decode the org.gtk.Menus Changed signal payload.
pub fn decode_menu_changed(message: &Message) -> TransportResult<Vec<GtkMenuChange>> {
    Ok(message.body().deserialize()?)
}

/// Apply decoded GTK menu-model deltas to a cached exported menu graph.
///
/// GTK identifies the changed menu by its subscription group and menu ID, then
/// supplies an item position, removal count, and replacement item attributes.
/// Unknown menus or out-of-range edits invalidate the cache instead of
/// synthesizing nodes or silently dropping structural changes.
pub fn apply_menu_changes(
    menus: &mut [GtkWireMenu],
    changes: Vec<GtkMenuChange>,
) -> Result<(), String> {
    for (group, menu_id, position, removed, added) in changes {
        let menu = menus
            .iter_mut()
            .find(|menu| menu.group == group && menu.id == menu_id)
            .ok_or_else(|| format!("GTK change references unknown menu {group}:{menu_id}"))?;
        let start = usize::try_from(position)
            .map_err(|_| "GTK menu change position is out of range".to_owned())?;
        let remove_count = usize::try_from(removed)
            .map_err(|_| "GTK menu removal count is out of range".to_owned())?;
        let end = start
            .checked_add(remove_count)
            .ok_or_else(|| "GTK menu change range overflowed".to_owned())?;
        if start > menu.items.len() || end > menu.items.len() {
            return Err(format!(
                "GTK menu change range {start}..{end} exceeds menu {group}:{menu_id} length {}",
                menu.items.len()
            ));
        }

        let mut inserted = Vec::with_capacity(added.len());
        for attributes in added {
            let mut decoded = BTreeMap::new();
            for (name, value) in attributes {
                match decode_attribute(&name, value) {
                    Some(attribute) => {
                        decoded.insert(name, attribute);
                    }
                    None if name == ":submenu" || name == ":section" => {
                        return Err(format!("GTK menu delta contains malformed link {name}"));
                    }
                    None => {}
                }
            }
            inserted.push(GtkWireItem {
                attributes: decoded,
            });
        }
        menu.items.splice(start..end, inserted);
    }
    Ok(())
}

fn decode_attribute(name: &str, value: OwnedValue) -> Option<GtkAttribute> {
    if name == ":submenu" || name == ":section" {
        if let Ok((group, menu)) = <(u32, u32)>::try_from(value) {
            return Some(GtkAttribute::Link { group, menu });
        }
        return None;
    }
    if let Ok(value) = String::try_from(value.clone()) {
        return Some(GtkAttribute::String(value));
    }
    if let Ok(value) = bool::try_from(value.clone()) {
        return Some(GtkAttribute::Bool(value));
    }
    if let Ok(value) = i32::try_from(value.clone()) {
        return Some(GtkAttribute::Json(serde_json::json!(value)));
    }
    if let Ok(value) = i64::try_from(value.clone()) {
        return Some(GtkAttribute::Json(serde_json::json!(value)));
    }
    if let Ok(value) = u32::try_from(value.clone()) {
        return Some(GtkAttribute::Json(serde_json::json!(value)));
    }
    if let Ok(value) = u64::try_from(value.clone()) {
        return Some(GtkAttribute::Json(serde_json::json!(value)));
    }
    if let Ok(value) = f64::try_from(value.clone()) {
        return Some(GtkAttribute::Json(serde_json::json!(value)));
    }
    if let Ok(value) = Vec::<String>::try_from(value.clone()) {
        return Some(GtkAttribute::Json(serde_json::json!(value)));
    }
    if let Ok(value) = Vec::<bool>::try_from(value.clone()) {
        return Some(GtkAttribute::Json(serde_json::json!(value)));
    }
    if let Ok(value) = Vec::<i32>::try_from(value.clone()) {
        return Some(GtkAttribute::Json(serde_json::json!(value)));
    }
    if let Ok(value) = Vec::<u32>::try_from(value.clone()) {
        return Some(GtkAttribute::Json(serde_json::json!(value)));
    }
    if let Ok(value) = Vec::<i64>::try_from(value.clone()) {
        return Some(GtkAttribute::Json(serde_json::json!(value)));
    }
    if let Ok(value) = Vec::<u64>::try_from(value.clone()) {
        return Some(GtkAttribute::Json(serde_json::json!(value)));
    }
    if let Ok(value) = Vec::<f64>::try_from(value.clone()) {
        return Some(GtkAttribute::Json(serde_json::json!(value)));
    }
    if let Ok(value) = Vec::<u8>::try_from(value.clone()) {
        return Some(GtkAttribute::Json(serde_json::json!(value)));
    }
    serde_json::to_value(value).ok().map(GtkAttribute::Json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::GtkAttribute;
    use zbus::zvariant::Value;

    fn item(label: &str) -> GtkWireItem {
        GtkWireItem {
            attributes: BTreeMap::from([("label".into(), GtkAttribute::String(label.into()))]),
        }
    }

    #[test]
    fn applies_gtk_menu_insert_replace_and_remove_deltas() {
        let mut menus = vec![GtkWireMenu {
            group: 2,
            id: 7,
            items: vec![item("One"), item("Two")],
        }];
        let added = BTreeMap::from([(
            "label".into(),
            Value::new("Inserted".to_owned()).try_into_owned().unwrap(),
        )]);
        apply_menu_changes(&mut menus, vec![(2, 7, 1, 1, vec![added])]).unwrap();
        let labels = menus[0]
            .items
            .iter()
            .map(|item| match item.attributes.get("label") {
                Some(GtkAttribute::String(label)) => label.as_str(),
                _ => "",
            })
            .collect::<Vec<_>>();
        assert_eq!(labels, vec!["One", "Inserted"]);

        apply_menu_changes(&mut menus, vec![(2, 7, 1, 1, Vec::new())]).unwrap();
        assert_eq!(menus[0].items.len(), 1);
        assert_eq!(
            menus[0].items[0].attributes.get("label"),
            Some(&GtkAttribute::String("One".into()))
        );
    }

    #[test]
    fn decodes_numeric_and_array_gvariant_targets_to_json() {
        let integer = Value::new(42_i32).try_into_owned().unwrap();
        assert_eq!(
            decode_attribute("target", integer),
            Some(GtkAttribute::Json(serde_json::json!(42)))
        );
        let strings = Value::new(vec!["one".to_owned(), "two".to_owned()])
            .try_into_owned()
            .unwrap();
        assert_eq!(
            decode_attribute("target", strings),
            Some(GtkAttribute::Json(serde_json::json!(["one", "two"])))
        );
        let integers = Value::new(vec![-1_i32, 2_i32])
            .try_into_owned()
            .unwrap();
        assert_eq!(
            decode_attribute("target", integers),
            Some(GtkAttribute::Json(serde_json::json!([-1, 2])))
        );
    }

    #[test]
    fn rejects_deltas_for_unknown_menus_and_out_of_bounds_ranges() {
        let mut menus = vec![GtkWireMenu {
            group: 2,
            id: 7,
            items: vec![item("One")],
        }];
        assert!(apply_menu_changes(&mut menus, vec![(3, 7, 0, 0, Vec::new())]).is_err());
        assert!(apply_menu_changes(&mut menus, vec![(2, 7, 2, 0, Vec::new())]).is_err());
    }
}
