//! Read-only zbus transport for GTK's exported action groups.
//!
//! Action activation is intentionally not exposed yet: callers must validate
//! the action's declared parameter type and construct a matching GVariant.
use std::collections::BTreeMap;
use std::error::Error;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::OwnedValue;

const GTK_ACTIONS_INTERFACE: &str = "org.gtk.Actions";

type TransportResult<T> = Result<T, Box<dyn Error + Send + Sync>>;
type WireActionDescription = (bool, String, Vec<OwnedValue>);
type WireActionDescriptions = BTreeMap<String, WireActionDescription>;

/// Description of one exported GTK action.
///
/// The raw state values are retained as D-Bus variants; the provider does not
/// guess their JSON representation or discard values it cannot interpret.
pub struct GtkActionDescription {
    pub enabled: bool,
    pub parameter_type: Option<String>,
    pub state: Vec<OwnedValue>,
}

/// A session-bus client bound to one GTK application's exported action group.
pub struct ZbusGtkActionsTransport {
    connection: Connection,
    destination: String,
    object_path: String,
}

impl ZbusGtkActionsTransport {
    /// Connect to the user's session bus and bind to the action-group object.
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

    fn proxy(&self) -> TransportResult<Proxy<'_>> {
        Ok(Proxy::new(
            &self.connection,
            self.destination.as_str(),
            self.object_path.as_str(),
            GTK_ACTIONS_INTERFACE,
        )?)
    }

    /// Return the action names exported at this object path.
    pub fn list(&self) -> TransportResult<Vec<String>> {
        Ok(self.proxy()?.call("List", &())?)
    }

    /// Fetch the description for one named action.
    pub fn describe(&self, action_name: &str) -> TransportResult<GtkActionDescription> {
        let wire: WireActionDescription = self.proxy()?.call("Describe", &(action_name,))?;
        Ok(decode_description(wire))
    }

    /// Fetch enabled state, parameter type, and optional state for all actions.
    pub fn describe_all(&self) -> TransportResult<BTreeMap<String, GtkActionDescription>> {
        let wire: WireActionDescriptions = self.proxy()?.call("DescribeAll", &())?;
        Ok(wire
            .into_iter()
            .map(|(name, description)| (name, decode_description(description)))
            .collect())
    }
}

fn decode_description(
    (enabled, parameter_type, state): WireActionDescription,
) -> GtkActionDescription {
    GtkActionDescription {
        enabled,
        parameter_type: (!parameter_type.is_empty()).then_some(parameter_type),
        state,
    }
}
