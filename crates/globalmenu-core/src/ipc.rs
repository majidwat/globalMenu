//! Versioned JSON IPC contract. Transport/socket implementation is deliberately
//! separate so this crate can be tested without Linux desktop services.
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const IPC_SCHEMA_VERSION: u32 = 1;

/// Message envelope for requests, responses, and backend events.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IpcEnvelope {
    pub schema_version: u32,
    pub message: IpcMessage,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum IpcMessage {
    Request(IpcRequest),
    Response(IpcResponse),
    Event(IpcEvent),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", content = "args", rename_all = "snake_case")]
pub enum IpcRequest {
    GetStatus,
    GetFocusedWindow,
    SubscribeEvents,
    GetMenu { window_id: String },
    ActivateItem { window_id: String, item_id: String },
    OpenSubmenu { window_id: String, item_id: String },
    CloseSubmenu { window_id: String, item_id: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "result", content = "data", rename_all = "snake_case")]
pub enum IpcResponse {
    Status {
        running: bool,
        backend: String,
        providers: Vec<String>,
    },
    FocusedWindow {
        window: Option<Value>,
    },
    MenuSnapshot {
        snapshot: Value,
    },
    ActionAccepted,
    EventsSubscribed,
    Error {
        code: String,
        message: String,
        retryable: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
pub enum IpcEvent {
    FocusChanged {
        window: Option<Value>,
    },
    MenuUpdated {
        window_id: String,
        snapshot: Value,
    },
    MenuActivationRequested {
        window_id: String,
        item_id: i32,
        timestamp: u32,
    },
    WindowClosed {
        window_id: String,
    },
    ProviderStatus {
        provider: String,
        available: bool,
        detail: Option<String>,
    },
}

impl IpcEnvelope {
    pub fn request(request: IpcRequest) -> Self {
        Self {
            schema_version: IPC_SCHEMA_VERSION,
            message: IpcMessage::Request(request),
        }
    }

    pub fn response(response: IpcResponse) -> Self {
        Self {
            schema_version: IPC_SCHEMA_VERSION,
            message: IpcMessage::Response(response),
        }
    }

    pub fn event(event: IpcEvent) -> Self {
        Self {
            schema_version: IPC_SCHEMA_VERSION,
            message: IpcMessage::Event(event),
        }
    }

    /// Reject unsupported contract versions rather than misinterpreting messages.
    pub fn validate_version(&self) -> Result<(), IpcVersionError> {
        if self.schema_version == IPC_SCHEMA_VERSION {
            Ok(())
        } else {
            Err(IpcVersionError {
                expected: IPC_SCHEMA_VERSION,
                received: self.schema_version,
            })
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IpcVersionError {
    pub expected: u32,
    pub received: u32,
}

impl std::fmt::Display for IpcVersionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "unsupported IPC schema version {}; expected {}",
            self.received, self.expected
        )
    }
}

impl std::error::Error for IpcVersionError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_envelope_round_trips() {
        let envelope = IpcEnvelope::request(IpcRequest::ActivateItem {
            window_id: "window-1".into(),
            item_id: "menu-item-7".into(),
        });
        let json = serde_json::to_string(&envelope).unwrap();
        let decoded: IpcEnvelope = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, envelope);
        assert_eq!(decoded.validate_version(), Ok(()));
    }

    #[test]
    fn menu_activation_event_round_trips() {
        let envelope = IpcEnvelope::event(IpcEvent::MenuActivationRequested {
            window_id: "window-1".into(),
            item_id: 23,
            timestamp: 1234,
        });
        let json = serde_json::to_string(&envelope).unwrap();
        assert_eq!(
            serde_json::from_str::<IpcEnvelope>(&json).unwrap(),
            envelope
        );
    }

    #[test]
    fn event_subscription_request_round_trips() {
        let envelope = IpcEnvelope::request(IpcRequest::SubscribeEvents);
        let json = serde_json::to_string(&envelope).unwrap();
        assert_eq!(
            serde_json::from_str::<IpcEnvelope>(&json).unwrap(),
            envelope
        );
    }

    #[test]
    fn close_submenu_request_round_trips() {
        let request = IpcRequest::CloseSubmenu {
            window_id: "window-1".into(),
            item_id: "gtk:0:1:0".into(),
        };
        let encoded = serde_json::to_string(&IpcEnvelope::request(request.clone())).unwrap();
        assert_eq!(
            serde_json::from_str::<IpcEnvelope>(&encoded).unwrap(),
            IpcEnvelope::request(request)
        );
    }

    #[test]
    fn rejects_wrong_schema_version() {
        let mut envelope = IpcEnvelope::request(IpcRequest::GetStatus);
        envelope.schema_version = 999;
        assert_eq!(
            envelope.validate_version(),
            Err(IpcVersionError {
                expected: IPC_SCHEMA_VERSION,
                received: 999,
            })
        );
    }

    #[test]
    fn events_are_tagged_and_round_trip() {
        let event = IpcEnvelope::event(IpcEvent::WindowClosed {
            window_id: "w-2".into(),
        });
        let json = serde_json::to_string(&event).unwrap();
        assert!(json.contains("window_closed"));
        assert_eq!(serde_json::from_str::<IpcEnvelope>(&json).unwrap(), event);
    }
}
