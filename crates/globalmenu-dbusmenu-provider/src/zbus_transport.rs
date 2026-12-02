//! Blocking zbus client for the `com.canonical.dbusmenu` interface.

use crate::DbusMenuNode;
use std::collections::BTreeMap;
use std::error::Error;
use std::io::{Error as IoError, ErrorKind};
use zbus::blocking::proxy::SignalIterator;
use zbus::blocking::{Connection, Proxy};
use zbus::message::Message;
use zbus::zvariant::{Dict, OwnedValue, Structure, Value};

/// Public handle type for coordinating the lifetime of blocking signal streams.
pub type ZbusConnection = Connection;

const DBUSMENU_INTERFACE: &str = "com.canonical.dbusmenu";
const APPMENU_REGISTRAR_NAME: &str = "com.canonical.AppMenu.Registrar";
const APPMENU_REGISTRAR_PATH: &str = "/com/canonical/AppMenu/Registrar";
const APPMENU_REGISTRAR_INTERFACE: &str = "com.canonical.AppMenu.Registrar";

type TransportResult<T> = Result<T, Box<dyn Error + Send + Sync>>;
type WireProperties = BTreeMap<String, OwnedValue>;
type WirePropertyUpdates = Vec<(i32, WireProperties)>;
type WirePropertyRemovals = Vec<(i32, Vec<String>)>;
type WireNode = (i32, WireProperties, Vec<OwnedValue>);
type WireLayout = (u32, WireNode);

/// Layout invalidation emitted by DBusMenu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutUpdated {
    pub revision: u32,
    /// Zero means the whole layout is invalidated.
    pub parent_id: i32,
}

/// Fine-grained DBusMenu item property changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemsPropertiesUpdated {
    pub updated: Vec<(i32, serde_json::Value)>,
    pub removed: Vec<(i32, Vec<String>)>,
}

/// Server-requested activation of a menu item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemActivationRequested {
    pub item_id: i32,
    pub timestamp: u32,
}

/// A decoded DBusMenu signal from the bound service and object path.
#[derive(Clone, Debug, PartialEq)]
pub enum DbusMenuSignal {
    LayoutUpdated(LayoutUpdated),
    ItemsPropertiesUpdated(ItemsPropertiesUpdated),
    ItemActivationRequested(ItemActivationRequested),
    /// Synthetic monitor lifecycle event; not a wire-level DBusMenu signal.
    /// Callers must discard their cache and fetch a fresh root layout.
    ResyncRequired,
}

/// Protocol-defined DBusMenu event names. Keeping this typed prevents callers
/// from accidentally sending misspelled or implementation-specific event strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DbusMenuEvent {
    Clicked,
    Hovered,
    Opened,
    Closed,
}

impl DbusMenuEvent {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Clicked => "clicked",
            Self::Hovered => "hovered",
            Self::Opened => "opened",
            Self::Closed => "closed",
        }
    }
}

fn is_unknown_method_or_signature(error: &zbus::Error) -> bool {
    match error {
        zbus::Error::MethodError(name, message, _) => {
            name.as_str() == "org.freedesktop.DBus.Error.UnknownMethod"
                || name.as_str() == "org.freedesktop.DBus.Error.InvalidArgs"
                || message.as_deref().is_some_and(|message| {
                    message.contains("signature") || message.contains("argument")
                })
        }
        _ => false,
    }
}

/// A DBusMenu client bound to a discovered service and object path.
///
/// Service discovery/registrar integration is intentionally outside this
/// transport: callers must supply a verified bus name and object path.
pub struct ZbusDbusMenuTransport {
    connection: Connection,
    destination: String,
    object_path: String,
}

impl ZbusDbusMenuTransport {
    /// Connect to the session bus and bind to a known DBusMenu object.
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

    /// Clone the underlying connection for coordinated signal-monitor shutdown.
    pub fn connection_handle(&self) -> ZbusConnection {
        self.connection.clone()
    }

    fn proxy(&self) -> TransportResult<Proxy<'_>> {
        Ok(Proxy::new(
            &self.connection,
            self.destination.as_str(),
            self.object_path.as_str(),
            DBUSMENU_INTERFACE,
        )?)
    }

    /// Resolve an X11 window ID through the canonical AppMenu registrar.
    ///
    /// This API is intentionally X11-only: the registrar keys registrations by
    /// XWindow IDs and cannot map Wayland surface handles or compositor app IDs.
    /// The returned service name and object path are the registrar's authoritative
    /// endpoint; callers should still validate them before persisting configuration.
    pub fn discover_x11_window(window_id: u32) -> TransportResult<(String, String)> {
        if window_id == 0 {
            return Err(Box::new(IoError::new(
                ErrorKind::InvalidInput,
                "X11 window ID must be non-zero",
            )));
        }
        let connection = Connection::session()?;
        let registrar = Proxy::new(
            &connection,
            APPMENU_REGISTRAR_NAME,
            APPMENU_REGISTRAR_PATH,
            APPMENU_REGISTRAR_INTERFACE,
        )?;
        let (service, object_path): (String, zbus::zvariant::OwnedObjectPath) =
            registrar.call("GetMenuForWindow", &(window_id,))?;
        Ok((service, object_path.to_string()))
    }

    /// Fetch a recursive layout. Use parent id 0 for the complete menu.
    pub fn get_layout(
        &self,
        parent_id: i32,
        recursion_depth: i32,
        property_names: &[String],
        known_revision: u32,
    ) -> TransportResult<(u32, DbusMenuNode)> {
        let proxy = self.proxy()?;
        // Current DBusMenu exporters use the canonical four-argument method
        // (including the known revision). Older Qt/KDE exporters implement the
        // pre-revision three-argument form but return the same (revision, layout)
        // result tuple. Try the canonical form first and fall back only when the
        // method signature is not supported.
        let wire: WireLayout = match proxy.call(
            "GetLayout",
            &(parent_id, recursion_depth, property_names, known_revision),
        ) {
            Ok(wire) => wire,
            Err(error) if is_unknown_method_or_signature(&error) => proxy.call(
                "GetLayout",
                &(parent_id, recursion_depth, property_names),
            )?,
            Err(error) => return Err(Box::new(error)),
        };
        Ok((wire.0, decode_node(wire.1)?))
    }

    /// Ask the application to prepare a submenu before it is displayed.
    pub fn about_to_show(&self, item_id: i32) -> TransportResult<bool> {
        Ok(self.proxy()?.call("AboutToShow", &(item_id,))?)
    }

    /// Batch submenu preparation requests.
    pub fn about_to_show_group(&self, item_ids: &[i32]) -> TransportResult<(Vec<i32>, Vec<i32>)> {
        Ok(self.proxy()?.call("AboutToShowGroup", &(item_ids,))?)
    }

    /// Fetch properties for selected item IDs; an empty ID list requests all items.
    pub fn get_group_properties(
        &self,
        item_ids: &[i32],
        property_names: &[String],
    ) -> TransportResult<Vec<(i32, serde_json::Value)>> {
        let wire: WirePropertyUpdates = self
            .proxy()?
            .call("GetGroupProperties", &(item_ids, property_names))?;
        wire.into_iter()
            .map(|(id, properties)| Ok((id, decode_properties(properties))))
            .collect()
    }

    /// Dispatch a protocol-defined DBusMenu event.
    ///
    /// Timestamp is the originating input-event timestamp in milliseconds.
    /// Pass zero when the caller does not have a native input timestamp.
    pub fn event(
        &self,
        item_id: i32,
        event: DbusMenuEvent,
        data: OwnedValue,
        timestamp: u32,
    ) -> TransportResult<()> {
        if item_id < 0 {
            return Err(Box::new(IoError::new(
                ErrorKind::InvalidInput,
                "DBusMenu item ID must not be negative",
            )));
        }
        self.proxy()?
            .call::<_, _, ()>("Event", &(item_id, event.as_str(), data, timestamp))?;
        Ok(())
    }

    /// Subscribe to full or subtree layout invalidation notifications.
    pub fn receive_layout_updated(&self) -> TransportResult<SignalIterator<'static>> {
        Ok(self.proxy()?.receive_signal("LayoutUpdated")?)
    }

    /// Subscribe to fine-grained item property changes.
    pub fn receive_items_properties_updated(&self) -> TransportResult<SignalIterator<'static>> {
        Ok(self.proxy()?.receive_signal("ItemsPropertiesUpdated")?)
    }

    /// Subscribe to server-requested menu item activation.
    pub fn receive_item_activation_requested(&self) -> TransportResult<SignalIterator<'static>> {
        Ok(self.proxy()?.receive_signal("ItemActivationRequested")?)
    }

    /// Subscribe to all signals emitted by this DBusMenu object.
    pub fn receive_all_signals(&self) -> TransportResult<SignalIterator<'static>> {
        Ok(self.proxy()?.receive_all_signals()?)
    }
}

/// Decode a known DBusMenu signal by its D-Bus member name.
pub fn decode_signal(message: &Message) -> TransportResult<Option<DbusMenuSignal>> {
    match message.header().member().map(|member| member.as_str()) {
        Some("LayoutUpdated") => Ok(Some(DbusMenuSignal::LayoutUpdated(decode_layout_updated(
            message,
        )?))),
        Some("ItemsPropertiesUpdated") => Ok(Some(DbusMenuSignal::ItemsPropertiesUpdated(
            decode_items_properties_updated(message)?,
        ))),
        Some("ItemActivationRequested") => Ok(Some(DbusMenuSignal::ItemActivationRequested(
            decode_item_activation_requested(message)?,
        ))),
        _ => Ok(None),
    }
}

/// Decode a DBusMenu LayoutUpdated signal message.
pub fn decode_layout_updated(message: &Message) -> TransportResult<LayoutUpdated> {
    let (revision, parent_id): (u32, i32) = message.body().deserialize()?;
    Ok(LayoutUpdated {
        revision,
        parent_id,
    })
}

/// Decode a DBusMenu ItemsPropertiesUpdated signal message.
pub fn decode_items_properties_updated(
    message: &Message,
) -> TransportResult<ItemsPropertiesUpdated> {
    let (updated, removed): (WirePropertyUpdates, WirePropertyRemovals) =
        message.body().deserialize()?;
    Ok(ItemsPropertiesUpdated {
        updated: updated
            .into_iter()
            .map(|(id, properties)| (id, decode_properties(properties)))
            .collect(),
        removed,
    })
}

/// Decode a DBusMenu ItemActivationRequested signal message.
pub fn decode_item_activation_requested(
    message: &Message,
) -> TransportResult<ItemActivationRequested> {
    let (item_id, timestamp): (i32, u32) = message.body().deserialize()?;
    Ok(ItemActivationRequested { item_id, timestamp })
}

fn decode_properties(properties: WireProperties) -> serde_json::Value {
    let mut decoded = serde_json::Map::new();
    for (name, value) in properties {
        if let Ok(value) = String::try_from(value.clone()) {
            decoded.insert(name, value.into());
        } else if let Ok(value) = bool::try_from(value.clone()) {
            decoded.insert(name, value.into());
        } else if let Ok(value) = i32::try_from(value.clone()) {
            decoded.insert(name, value.into());
        } else if let Ok(value) = i64::try_from(value.clone()) {
            decoded.insert(name, value.into());
        } else if let Ok(value) = Vec::<Vec<String>>::try_from(value.clone()) {
            decoded.insert(name, serde_json::json!(value));
        } else if let Ok(value) = Vec::<u8>::try_from(value) {
            decoded.insert(name, serde_json::json!(value));
        }
    }
    decoded.into()
}

fn decode_node((id, properties, children): WireNode) -> TransportResult<DbusMenuNode> {
    let decoded = decode_properties(properties);

    let children = children
        .into_iter()
        .map(|child| decode_node(decode_wire_node(child)?))
        .collect::<TransportResult<Vec<_>>>()?;

    Ok(DbusMenuNode {
        id,
        properties: decoded,
        children,
    })
}

fn decode_wire_node(value: OwnedValue) -> TransportResult<WireNode> {
    let value: Value<'static> = value.into();
    let structure = Structure::try_from(value)?;
    let mut fields = structure.into_fields();
    if fields.len() != 3 {
        return Err(Box::new(IoError::new(
            ErrorKind::InvalidData,
            "DBusMenu child node must contain exactly three fields",
        )));
    }

    let id = i32::try_from(OwnedValue::try_from(fields.remove(0))?)?;
    let properties = Dict::try_from(OwnedValue::try_from(fields.remove(0))?)?
        .into_iter()
        .map(|(key, value)| {
            let key = String::try_from(OwnedValue::try_from(key)?)?;
            let value = match value {
                Value::Value(inner) => *inner,
                value => value,
            };
            let value = OwnedValue::try_from(value)?;
            Ok((key, value))
        })
        .collect::<TransportResult<BTreeMap<_, _>>>()?;
    let children = Vec::<OwnedValue>::try_from(OwnedValue::try_from(fields.remove(0))?)?;
    Ok((id, properties, children))
}

#[cfg(test)]
mod event_tests {
    use super::DbusMenuEvent;

    #[test]
    fn exposes_only_protocol_defined_event_names() {
        assert_eq!(DbusMenuEvent::Clicked.as_str(), "clicked");
        assert_eq!(DbusMenuEvent::Hovered.as_str(), "hovered");
        assert_eq!(DbusMenuEvent::Opened.as_str(), "opened");
        assert_eq!(DbusMenuEvent::Closed.as_str(), "closed");
    }
}

#[cfg(test)]
mod registrar_tests {
    use super::ZbusDbusMenuTransport;

    #[test]
    fn registrar_lookup_rejects_zero_x11_window_id_before_bus_access() {
        let error = ZbusDbusMenuTransport::discover_x11_window(0).unwrap_err();
        assert_eq!(error.to_string(), "X11 window ID must be non-zero");
    }
}

#[cfg(test)]
mod property_value_tests {
    use super::*;
    use zbus::zvariant::Value;

    #[test]
    fn decodes_dbusmenu_shortcuts_icon_data_and_wide_integers() {
        let shortcut = Value::new(vec![vec!["CTRL".to_owned(), "O".to_owned()]])
            .try_into_owned()
            .unwrap();
        let icon_data = Value::new(vec![0_u8, 127, 255]).try_into_owned().unwrap();
        let wide_integer = OwnedValue::from(4_294_967_296_i64);
        let properties = BTreeMap::from([
            ("shortcut".to_owned(), shortcut),
            ("icon-data".to_owned(), icon_data),
            ("custom-counter".to_owned(), wide_integer),
        ]);

        let decoded = decode_properties(properties);
        assert_eq!(decoded["shortcut"], serde_json::json!([["CTRL", "O"]]));
        assert_eq!(decoded["icon-data"], serde_json::json!([0, 127, 255]));
        assert_eq!(
            decoded["custom-counter"],
            serde_json::json!(4_294_967_296_i64)
        );
    }
}
