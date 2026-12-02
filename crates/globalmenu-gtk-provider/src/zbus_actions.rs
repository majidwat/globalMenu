//! zbus transport for GTK's exported action groups.
//!
//! List/Describe calls expose action metadata. Activate and SetState perform
//! preflight checks before forwarding the requested operation to the app.
use std::collections::BTreeMap;
use std::error::Error;
use std::io::{Error as IoError, ErrorKind};
use zbus::blocking::proxy::SignalIterator;
use zbus::blocking::{Connection, Proxy};
use zbus::message::Message;
use zbus::zvariant::OwnedValue;

const GTK_ACTIONS_INTERFACE: &str = "org.gtk.Actions";

/// Shared connection handle for managed action-change monitor shutdown.
pub type ZbusConnection = Connection;

type TransportResult<T> = Result<T, Box<dyn Error + Send + Sync>>;
type WireActionDescription = (bool, String, Vec<OwnedValue>);
type WireActionDescriptions = BTreeMap<String, WireActionDescription>;
type WireChanged = (
    Vec<String>,
    BTreeMap<String, bool>,
    BTreeMap<String, OwnedValue>,
    WireActionDescriptions,
);

/// Decoded payload of the GTK `org.gtk.Actions.Changed` signal.
#[derive(Default)]
pub struct GtkActionsChanged {
    pub removed: Vec<String>,
    pub enabled: BTreeMap<String, bool>,
    pub state: BTreeMap<String, OwnedValue>,
    pub descriptions: BTreeMap<String, GtkActionDescription>,
}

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

    /// Clone the underlying connection so a blocking signal stream can be stopped.
    pub fn connection_handle(&self) -> ZbusConnection {
        self.connection.clone()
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

    /// Activate an exported action after checking its declared parameter arity.
    ///
    /// GTK actions accept either no parameter or one parameter value. The
    /// supplied value is sent as the sole member of the D-Bus `av` argument.
    /// The application-side action group remains responsible for validating
    /// the concrete GVariant type against its declared signature.
    pub fn activate(
        &self,
        action_name: &str,
        parameter: Option<OwnedValue>,
        platform_data: BTreeMap<String, OwnedValue>,
    ) -> TransportResult<()> {
        let description = self.describe(action_name)?;
        if description.parameter_type.is_some() != parameter.is_some() {
            return Err(Box::new(IoError::new(
                ErrorKind::InvalidInput,
                format!(
                    "action '{action_name}' parameter presence does not match its declared type"
                ),
            )));
        }
        let parameters = parameter.into_iter().collect::<Vec<_>>();
        let _: () = self
            .proxy()?
            .call("Activate", &(action_name, parameters, platform_data))?;
        Ok(())
    }

    /// Set a boolean-state action. Used by GTK's documented submenu-action
    /// convention to signal that a dynamic submenu is opening or closing.
    pub fn set_boolean_state(&self, action_name: &str, state: bool) -> TransportResult<()> {
        let description = self.describe(action_name)?;
        let is_boolean_state = description.parameter_type.is_none()
            && description.state.len() == 1
            && bool::try_from(description.state[0].clone()).is_ok();
        if !is_boolean_state {
            return Err(Box::new(IoError::new(
                ErrorKind::InvalidInput,
                format!("submenu action '{action_name}' must expose exactly one boolean state"),
            )));
        }
        let state = zbus::zvariant::Value::new(state).try_into_owned()?;
        let _: () = self.proxy()?.call(
            "SetState",
            &(action_name, state, BTreeMap::<String, OwnedValue>::new()),
        )?;
        Ok(())
    }

    /// Change the state of an exported stateful action.
    ///
    /// The action must advertise a state in its current description. The
    /// application validates the new variant against its declared state type.
    pub fn set_state(
        &self,
        action_name: &str,
        state: OwnedValue,
        platform_data: BTreeMap<String, OwnedValue>,
    ) -> TransportResult<()> {
        let description = self.describe(action_name)?;
        if description.state.is_empty() {
            return Err(Box::new(IoError::new(
                ErrorKind::InvalidInput,
                format!("action '{action_name}' does not expose state"),
            )));
        }
        let _: () = self
            .proxy()?
            .call("SetState", &(action_name, state, platform_data))?;
        Ok(())
    }

    /// Subscribe to GTK action-group change notifications.
    ///
    /// The returned iterator owns its D-Bus match subscription; dropping it
    /// unregisters the listener. Signal payloads can be decoded with
    /// [`decode_changed`].
    pub fn receive_changed(&self) -> TransportResult<SignalIterator<'static>> {
        Ok(self.proxy()?.receive_signal("Changed")?)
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

/// Decode one `org.gtk.Actions.Changed` message into typed update categories.
pub fn decode_changed(message: &Message) -> TransportResult<GtkActionsChanged> {
    let (removed, enabled, state, descriptions): WireChanged = message.body().deserialize()?;
    Ok(decode_changed_parts(removed, enabled, state, descriptions))
}

fn decode_changed_parts(
    removed: Vec<String>,
    enabled: BTreeMap<String, bool>,
    state: BTreeMap<String, OwnedValue>,
    descriptions: WireActionDescriptions,
) -> GtkActionsChanged {
    GtkActionsChanged {
        removed,
        enabled,
        state,
        descriptions: descriptions
            .into_iter()
            .map(|(name, description)| (name, decode_description(description)))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_payload_keeps_removals_enabled_updates_and_descriptions() {
        let changed = decode_changed_parts(
            vec!["old_action".into()],
            BTreeMap::from([("save".into(), true), ("close".into(), false)]),
            BTreeMap::new(),
            BTreeMap::from([("open".into(), (true, "s".into(), Vec::new()))]),
        );

        assert_eq!(changed.removed, vec!["old_action"]);
        assert_eq!(changed.enabled.get("save"), Some(&true));
        assert_eq!(changed.enabled.get("close"), Some(&false));
        assert!(changed.state.is_empty());
        let open = changed.descriptions.get("open").expect("open description");
        assert!(open.enabled);
        assert_eq!(open.parameter_type.as_deref(), Some("s"));
        assert!(open.state.is_empty());
    }

    #[test]
    fn changed_payload_converts_empty_parameter_signature_to_none() {
        let changed = decode_changed_parts(
            Vec::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::from([("quit".into(), (true, String::new(), Vec::new()))]),
        );
        assert_eq!(changed.descriptions["quit"].parameter_type, None);
    }
}
