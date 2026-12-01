//! Provider-independent application and window identity abstractions.
use serde::{Deserialize, Serialize};

/// Stable application key within the backend's identity domain.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ApplicationKey {
    /// Identity namespace (desktop ID, app ID, executable, etc.).
    pub namespace: String,
    /// Value within the namespace.
    pub value: String,
}

/// Stable window key within a tracker/provider namespace.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WindowKey {
    /// Tracker/provider namespace.
    pub tracker: String,
    /// Provider-scoped opaque value; may be invalidated on restart.
    pub value: String,
}

/// Window/application association. PID is optional and must not be used as the
/// sole identity because processes can own multiple windows and PIDs can recycle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowAssociation {
    pub window: WindowKey,
    pub application: Option<ApplicationKey>,
    pub pid: Option<u32>,
    pub title: Option<String>,
    pub focused: bool,
}

/// Resolution policy keeps provider data explicit and makes ambiguity observable.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolutionStatus {
    Resolved,
    Ambiguous,
    Unresolved,
}

/// Result of attempting to associate a window with an application.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplicationResolution {
    pub status: ResolutionStatus,
    pub candidates: Vec<ApplicationKey>,
    pub reason: Option<String>,
}

impl ApplicationResolution {
    pub fn resolved(application: ApplicationKey) -> Self {
        Self {
            status: ResolutionStatus::Resolved,
            candidates: vec![application],
            reason: None,
        }
    }

    pub fn unresolved(reason: impl Into<String>) -> Self {
        Self {
            status: ResolutionStatus::Unresolved,
            candidates: Vec::new(),
            reason: Some(reason.into()),
        }
    }

    pub fn ambiguous(candidates: Vec<ApplicationKey>, reason: impl Into<String>) -> Self {
        Self {
            status: ResolutionStatus::Ambiguous,
            candidates,
            reason: Some(reason.into()),
        }
    }
}

/// Backend-independent window tracking contract. Adapters provide compositor IPC.
pub trait WindowTracker {
    /// Enumerate known windows. Implementations should return promptly and avoid
    /// blocking menu-provider work in this method.
    fn windows(&self) -> Result<Vec<WindowAssociation>, WindowTrackerError>;
    /// Current focused/activated window, if the tracker knows one.
    fn focused_window(&self) -> Result<Option<WindowKey>, WindowTrackerError>;
}

/// Error contract for window-tracker adapters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowTrackerError {
    pub tracker: String,
    pub message: String,
    pub recoverable: bool,
}

impl std::fmt::Display for WindowTrackerError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.tracker, self.message)
    }
}

impl std::error::Error for WindowTrackerError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn application_resolution_states_are_explicit() {
        let key = ApplicationKey {
            namespace: "desktop_id".into(),
            value: "org.example.App".into(),
        };
        assert_eq!(
            ApplicationResolution::resolved(key.clone()).candidates,
            vec![key]
        );
        assert_eq!(
            ApplicationResolution::unresolved("missing app id").status,
            ResolutionStatus::Unresolved
        );
        assert_eq!(
            ApplicationResolution::ambiguous(vec![], "multiple matches").status,
            ResolutionStatus::Ambiguous
        );
    }
}
