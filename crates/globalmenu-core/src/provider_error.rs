//! Shared, serializable provider error taxonomy. Provider adapters should classify errors
//! here so the daemon can recover consistently without exposing provider internals.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderErrorKind {
    Unavailable,
    Timeout,
    Disconnected,
    Unsupported,
    PermissionDenied,
    StaleTarget,
    InvalidData,
    Internal,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderError {
    pub provider: String,
    pub kind: ProviderErrorKind,
    pub message: String,
    pub retryable: bool,
}

impl ProviderError {
    pub fn new(
        provider: impl Into<String>,
        kind: ProviderErrorKind,
        message: impl Into<String>,
    ) -> Self {
        let retryable = matches!(
            kind,
            ProviderErrorKind::Unavailable
                | ProviderErrorKind::Timeout
                | ProviderErrorKind::Disconnected
        );
        Self {
            provider: provider.into(),
            kind,
            message: message.into(),
            retryable,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transient_errors_are_retryable() {
        for kind in [
            ProviderErrorKind::Unavailable,
            ProviderErrorKind::Timeout,
            ProviderErrorKind::Disconnected,
        ] {
            assert!(ProviderError::new("test", kind, "temporary").retryable);
        }
    }

    #[test]
    fn target_and_data_errors_are_not_retryable_by_default() {
        for kind in [
            ProviderErrorKind::StaleTarget,
            ProviderErrorKind::InvalidData,
            ProviderErrorKind::PermissionDenied,
            ProviderErrorKind::Unsupported,
            ProviderErrorKind::Internal,
        ] {
            assert!(!ProviderError::new("test", kind, "failure").retryable);
        }
    }

    #[test]
    fn errors_serialize_with_stable_snake_case_codes() {
        let error = ProviderError::new("atspi", ProviderErrorKind::Timeout, "operation timed out");
        let value = serde_json::to_value(error).expect("serializes");
        assert_eq!(value["kind"], "timeout");
        assert_eq!(value["retryable"], true);
    }
}
