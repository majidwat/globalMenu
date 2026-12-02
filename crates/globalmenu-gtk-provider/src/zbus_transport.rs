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
    if let Ok(value) = bool::try_from(value) {
        return Some(GtkAttribute::Bool(value));
    }
    None
}
