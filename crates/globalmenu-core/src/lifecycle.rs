//! Provider lifecycle state machine shared by daemon and provider adapters.
use serde::{Deserialize, Serialize};
use tracing::debug;

/// Observable lifecycle state of one provider instance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderState {
    #[default]
    Stopped,
    Starting,
    Ready,
    Degraded,
    Stopping,
    Failed,
}

/// Runtime lifecycle information. Generation increases on each accepted start,
/// allowing consumers to reject events emitted by an obsolete provider instance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderLifecycle {
    pub provider_id: String,
    pub state: ProviderState,
    pub generation: u64,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvalidTransition {
    pub from: ProviderState,
    pub to: ProviderState,
}

impl std::fmt::Display for InvalidTransition {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(\n            formatter,\n            "invalid provider lifecycle transition: {:?} -> {:?}",\n            self.from, self.to\n        )
    }
}

impl std::error::Error for InvalidTransition {}

impl ProviderLifecycle {
    pub fn new(provider_id: impl Into<String>) -> Self {
        Self {
            provider_id: provider_id.into(),
            state: ProviderState::Stopped,
            generation: 0,
            detail: None,
        }
    }

    /// Apply a valid transition. Starting a new generation invalidates stale events.
    pub fn transition(
        &mut self,
        next: ProviderState,
        detail: Option<String>,
    ) -> Result<(), InvalidTransition> {
        let valid = matches!(
            (self.state, next),
            (ProviderState::Stopped, ProviderState::Starting)
                | (ProviderState::Starting, ProviderState::Ready)
                | (ProviderState::Starting, ProviderState::Degraded)
                | (ProviderState::Starting, ProviderState::Stopping)
                | (ProviderState::Starting, ProviderState::Failed)
                | (ProviderState::Ready, ProviderState::Degraded)
                | (ProviderState::Ready, ProviderState::Stopping)
                | (ProviderState::Ready, ProviderState::Failed)
                | (ProviderState::Degraded, ProviderState::Ready)
                | (ProviderState::Degraded, ProviderState::Stopping)
                | (ProviderState::Degraded, ProviderState::Failed)
                | (ProviderState::Stopping, ProviderState::Stopped)
                | (ProviderState::Stopping, ProviderState::Failed)
                | (ProviderState::Failed, ProviderState::Starting)
                | (ProviderState::Failed, ProviderState::Stopped)
        );

        if !valid {
            return Err(InvalidTransition {\n                from: self.state,\n                to: next,\n            });
        }

        if next == ProviderState::Starting {
            self.generation = self.generation.saturating_add(1);
        }
        debug!(
            provider = %self.provider_id,
            generation = self.generation,
            from = ?self.state,
            to = ?next,
            "provider lifecycle transition"
        );
        self.state = next;
        self.detail = detail;
        Ok(())
    }

    /// True only for events produced by the currently active provider generation.
    pub fn accepts_generation(&self, generation: u64) -> bool {
        generation == self.generation
            && matches!(self.state, ProviderState::Ready | ProviderState::Degraded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle_moves_through_start_ready_stop() {
        let mut lifecycle = ProviderLifecycle::new("atspi");
        lifecycle.transition(ProviderState::Starting, None).unwrap();
        assert_eq!(lifecycle.generation, 1);
        lifecycle.transition(ProviderState::Ready, None).unwrap();
        assert!(lifecycle.accepts_generation(1));
        lifecycle.transition(ProviderState::Stopping, None).unwrap();
        assert!(!lifecycle.accepts_generation(1));
        lifecycle.transition(ProviderState::Stopped, None).unwrap();
    }

    #[test]
    fn restart_increments_generation_and_rejects_stale_events() {
        let mut lifecycle = ProviderLifecycle::new("gtk_menus");
        lifecycle.transition(ProviderState::Starting, None).unwrap();
        lifecycle\n            .transition(ProviderState::Failed, Some("bus disconnected".into()))\n            .unwrap();
        lifecycle.transition(ProviderState::Starting, None).unwrap();
        lifecycle.transition(ProviderState::Ready, None).unwrap();
        assert_eq!(lifecycle.generation, 2);
        assert!(!lifecycle.accepts_generation(1));
        assert!(lifecycle.accepts_generation(2));
    }

    #[test]
    fn rejects_invalid_transition_without_mutating_state() {
        let mut lifecycle = ProviderLifecycle::new("dbusmenu");
        let error = lifecycle\n            .transition(ProviderState::Ready, None)\n            .unwrap_err();
        assert_eq!(error.from, ProviderState::Stopped);
        assert_eq!(lifecycle.state, ProviderState::Stopped);
        assert_eq!(lifecycle.generation, 0);
    }

    #[test]
    fn degraded_provider_can_recover() {
        let mut lifecycle = ProviderLifecycle::new("atspi");
        lifecycle.transition(ProviderState::Starting, None).unwrap();
        lifecycle\n            .transition(ProviderState::Degraded, Some("partial tree".into()))\n            .unwrap();
        assert!(lifecycle.accepts_generation(1));
        lifecycle.transition(ProviderState::Ready, None).unwrap();
        assert!(lifecycle.accepts_generation(1));
    }
}
