//! Read-only zbus transport for GTK's exported action groups.
//!
//! Action activation is intentionally not exposed yet: callers must validate
//! the action's declared parameter type and construct a matching GVariant.
use std::collections::BTreeMap;
use std::error::Error;
use std::io::{Error as IoError, ErrorKind};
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
        let _: () = self.proxy()?.call(
            "Activate",
            &(action_name, parameters, platform_data),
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
