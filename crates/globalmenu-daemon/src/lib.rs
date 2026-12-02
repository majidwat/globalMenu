//! Initial daemon request handler.
//!
//! This bootstrap deliberately reports missing providers instead of fabricating
//! application menus or claiming that activation succeeded.

use globalmenu_core::ipc::{IpcRequest, IpcResponse};
use globalmenu_ipc::IpcRequestHandler;

/// Honest bootstrap handler until provider discovery and routing are wired in.
#[derive(Clone, Copy, Debug, Default)]
pub struct BootstrapHandler;

impl IpcRequestHandler for BootstrapHandler {
    fn handle(&self, request: IpcRequest) -> IpcResponse {
        match request {
            IpcRequest::GetStatus => IpcResponse::Status {
                running: true,
                backend: "globalmenu-daemon".into(),
                providers: Vec::new(),
            },
            IpcRequest::GetFocusedWindow => IpcResponse::Error {
                code: "window_tracker_unavailable".into(),
                message: "No compositor window tracker is registered yet".into(),
                retryable: false,
            },
            IpcRequest::GetMenu { .. } => IpcResponse::Error {
                code: "provider_unavailable".into(),
                message: "No native menu provider is registered; no fallback menu was fabricated"
                    .into(),
                retryable: false,
            },
            IpcRequest::ActivateItem { .. } => IpcResponse::Error {
                code: "provider_unavailable".into(),
                message: "Menu activation is unavailable until a native provider is registered"
                    .into(),
                retryable: false,
            },
            IpcRequest::OpenSubmenu { .. } => IpcResponse::Error {
                code: "provider_unavailable".into(),
                message: "Submenu expansion is unavailable until a native provider is registered"
                    .into(),
                retryable: false,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_does_not_claim_unregistered_providers() {
        assert_eq!(
            BootstrapHandler.handle(IpcRequest::GetStatus),
            IpcResponse::Status {
                running: true,
                backend: "globalmenu-daemon".into(),
                providers: Vec::new(),
            }
        );
    }

    #[test]
    fn menu_and_activation_requests_fail_explicitly_without_fabrication() {
        let menu = BootstrapHandler.handle(IpcRequest::GetMenu {
            window_id: "window".into(),
        });
        assert!(matches!(
            menu,
            IpcResponse::Error { code, .. } if code == "provider_unavailable"
        ));
        let activation = BootstrapHandler.handle(IpcRequest::ActivateItem {
            window_id: "window".into(),
            item_id: "item".into(),
        });
        assert!(matches!(
            activation,
            IpcResponse::Error { code, .. } if code == "provider_unavailable"
        ));
    }
}
