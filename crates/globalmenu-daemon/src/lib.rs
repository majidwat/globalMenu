//! Provider registry and request dispatcher for the Global Menu daemon.
//!
//! The library handler starts empty; the shipped executable registers GTK and
//! DBusMenu adapters and optionally a Hyprland tracker. Missing capabilities are
//! returned as explicit errors rather than fabricated menus or actions.

pub mod atspi;
pub mod config;
pub mod dbusmenu;
pub mod endpoint;
pub mod gtk;
pub mod hyprland;

use globalmenu_core::{
    ActionRef, MenuCompleteness, MenuItem, MenuItemKind, MenuSnapshot,
    identity::{WindowAssociation, WindowTracker},
    ipc::{IpcEvent, IpcRequest, IpcResponse},
    provider_error::{ProviderError, ProviderErrorKind},
    validate_snapshot,
};
use globalmenu_dbusmenu_provider::zbus_transport::{DbusMenuSignal, ItemActivationRequested};
use globalmenu_ipc::IpcRequestHandler;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, RwLock},
};
use tokio::sync::broadcast;

/// Provider adapter boundary consumed by the daemon dispatcher.
///
/// Implementations must return native snapshots only. Ok(None) means the
/// provider does not own the requested window/menu.
pub trait MenuProvider: Send + Sync + 'static {
    fn id(&self) -> &str;
    fn menu_for_window(
        &self,
        window: &WindowAssociation,
    ) -> Result<Option<MenuSnapshot>, ProviderError>;
    fn activate(&self, window: &WindowAssociation, action: &ActionRef)
    -> Result<(), ProviderError>;
    fn open_submenu(
        &self,
        window: &WindowAssociation,
        item_id: &str,
    ) -> Result<Option<MenuSnapshot>, ProviderError>;

    /// Notify a provider that a previously opened submenu has been dismissed.
    /// Providers without a native close lifecycle may leave this unsupported.
    fn close_submenu(
        &self,
        _window: &WindowAssociation,
        _item_id: &str,
    ) -> Result<Option<MenuSnapshot>, ProviderError> {
        // Providers without a native close lifecycle have nothing to reset.
        Ok(None)
    }

    /// Apply a provider-native DBusMenu signal to its live cache.
    ///
    /// Ok(Some(snapshot)) means the signal was applied incrementally;
    /// Ok(None) asks the daemon to perform a normal provider refresh.
    fn handle_dbusmenu_signal(
        &self,
        _window: &WindowAssociation,
        _signal: &DbusMenuSignal,
    ) -> Result<Option<MenuSnapshot>, ProviderError> {
        Ok(None)
    }
}

/// Thread-safe daemon state. Providers and a compositor tracker are injected
/// at startup; provider endpoint discovery is a separate capability.
pub struct DaemonHandler {
    tracker: RwLock<Option<Arc<dyn WindowTracker + Send + Sync>>>,
    providers: RwLock<BTreeMap<String, Arc<dyn MenuProvider>>>,
    snapshots: Mutex<BTreeMap<String, MenuSnapshot>>,
    events: broadcast::Sender<IpcEvent>,
}

impl Default for DaemonHandler {
    fn default() -> Self {
        let (events, _) = broadcast::channel(128);
        Self {
            tracker: RwLock::new(None),
            providers: RwLock::new(BTreeMap::new()),
            snapshots: Mutex::new(BTreeMap::new()),
            events,
        }
    }
}

/// Compatibility name for the no-provider bootstrap configuration.
pub type BootstrapHandler = DaemonHandler;

impl DaemonHandler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Publish an event to currently subscribed IPC clients.
    pub fn publish_event(&self, event: IpcEvent) -> usize {
        self.events.send(event).unwrap_or(0)
    }

    pub fn register_window_tracker(
        &self,
        tracker: Arc<dyn WindowTracker + Send + Sync>,
    ) -> Result<(), String> {
        let mut slot = self
            .tracker
            .write()
            .map_err(|_| "window tracker registry lock is poisoned".to_owned())?;
        *slot = Some(tracker);
        Ok(())
    }

    pub fn register_provider(&self, provider: Arc<dyn MenuProvider>) -> Result<(), String> {
        let id = provider.id().to_owned();
        if id.trim().is_empty() {
            return Err("provider ID must not be empty".into());
        }
        let mut providers = self
            .providers
            .write()
            .map_err(|_| "provider registry lock is poisoned".to_owned())?;
        if providers.contains_key(&id) {
            return Err(format!("provider {} is already registered", id));
        }
        providers.insert(id, provider);
        Ok(())
    }

    fn error(code: &str, message: impl Into<String>, retryable: bool) -> IpcResponse {
        IpcResponse::Error {
            code: code.to_owned(),
            message: message.into(),
            retryable,
        }
    }

    fn provider_error(error: ProviderError) -> IpcResponse {
        let code = match error.kind {
            ProviderErrorKind::Unavailable => "unavailable",
            ProviderErrorKind::Timeout => "timeout",
            ProviderErrorKind::Disconnected => "disconnected",
            ProviderErrorKind::Unsupported => "unsupported",
            ProviderErrorKind::PermissionDenied => "permission_denied",
            ProviderErrorKind::StaleTarget => "stale_target",
            ProviderErrorKind::InvalidData => "invalid_data",
            ProviderErrorKind::Internal => "internal",
        };
        Self::error(
            code,
            format!("{}: {}", error.provider, error.message),
            error.retryable,
        )
    }

    fn tracker(&self) -> Result<Arc<dyn WindowTracker + Send + Sync>, IpcResponse> {
        self.tracker
            .read()
            .map_err(|_| Self::error("internal", "window tracker lock is poisoned", false))?
            .clone()
            .ok_or_else(|| {
                Self::error(
                    "window_tracker_unavailable",
                    "No compositor window tracker is registered",
                    false,
                )
            })
    }

    fn window(&self, window_id: &str) -> Result<WindowAssociation, IpcResponse> {
        let tracker = self.tracker()?;
        let windows = tracker.windows().map_err(|error| {
            Self::error("window_tracker_error", error.to_string(), error.recoverable)
        })?;
        windows
            .into_iter()
            .find(|window| window.window.value == window_id)
            .ok_or_else(|| Self::error("stale_window", "Window is no longer tracked", false))
    }

    fn providers(&self) -> Result<Vec<Arc<dyn MenuProvider>>, IpcResponse> {
        let mut providers = self
            .providers
            .read()
            .map(|providers| providers.values().cloned().collect::<Vec<_>>())
            .map_err(|_| Self::error("internal", "provider registry lock is poisoned", false))?;
        providers.sort_by_key(|provider| match provider.id() {
            "dbusmenu" | "gtk_menus" => 0,
            "atspi" => 1,
            _ => 2,
        });
        Ok(providers)
    }

    fn provider(&self, id: &str) -> Result<Arc<dyn MenuProvider>, IpcResponse> {
        self.providers
            .read()
            .map_err(|_| Self::error("internal", "provider registry lock is poisoned", false))?
            .get(id)
            .cloned()
            .ok_or_else(|| {
                Self::error(
                    "provider_unavailable",
                    format!("Provider {} is not registered", id),
                    false,
                )
            })
    }

    fn snapshot(&self, window_id: &str) -> Result<MenuSnapshot, IpcResponse> {
        self.snapshots
            .lock()
            .map_err(|_| Self::error("internal", "snapshot cache lock is poisoned", false))?
            .get(window_id)
            .cloned()
            .ok_or_else(|| {
                Self::error(
                    "stale_target",
                    "No current menu snapshot exists for this window",
                    false,
                )
            })
    }

    /// Refresh the AT-SPI fallback only when no higher-priority provider owns
    /// the current cached snapshot. Native GTK/DBusMenu signal handlers remain
    /// responsible for replacing an accessibility snapshot when they update.
    pub fn refresh_atspi_fallback_window(
        &self,
        window: &WindowAssociation,
    ) -> Result<(), IpcResponse> {
        let is_owned_by_native_provider = self
            .snapshots
            .lock()
            .map_err(|_| Self::error("internal", "snapshot cache lock is poisoned", false))?
            .get(&window.window.value)
            .is_some_and(|snapshot| snapshot.source.provider != "atspi");
        if is_owned_by_native_provider {
            return Ok(());
        }
        self.refresh_provider_window(window, "atspi")
    }

    /// Handle a decoded DBusMenu signal for one tracked window.
    pub fn handle_dbusmenu_signal(
        &self,
        window: &WindowAssociation,
        signal: DbusMenuSignal,
    ) -> Result<(), IpcResponse> {
        match signal {
            signal @ (DbusMenuSignal::LayoutUpdated(_)
            | DbusMenuSignal::ItemsPropertiesUpdated(_)
            | DbusMenuSignal::ResyncRequired) => {
                let provider = self.provider("dbusmenu")?;
                match provider.handle_dbusmenu_signal(window, &signal) {
                    Ok(Some(snapshot)) => {
                        let _ = self.cache_snapshot(&window.window.value, snapshot)?;
                        self.publish_event(IpcEvent::ProviderStatus {
                            provider: "dbusmenu".into(),
                            available: true,
                            detail: None,
                        });
                        Ok(())
                    }
                    Ok(None) => self.refresh_provider_window(window, "dbusmenu"),
                    Err(error) => {
                        let detail = format!("{}: {}", error.provider, error.message);
                        self.publish_event(IpcEvent::ProviderStatus {
                            provider: "dbusmenu".into(),
                            available: false,
                            detail: Some(detail),
                        });
                        Err(Self::provider_error(error))
                    }
                }
            }
            DbusMenuSignal::ItemActivationRequested(ItemActivationRequested {
                item_id,
                timestamp,
            }) => {
                self.publish_event(IpcEvent::MenuActivationRequested {
                    window_id: window.window.value.clone(),
                    item_id,
                    timestamp,
                });
                Ok(())
            }
        }
    }

    /// Refresh one tracked window through a selected provider and publish its snapshot.
    pub fn refresh_provider_window(
        &self,
        window: &WindowAssociation,
        provider_id: &str,
    ) -> Result<(), IpcResponse> {
        let provider = self.provider(provider_id)?;
        match provider.menu_for_window(window) {
            Ok(Some(snapshot)) => {
                let _ = self.cache_snapshot(&window.window.value, snapshot)?;
                self.publish_event(IpcEvent::ProviderStatus {
                    provider: provider_id.to_owned(),
                    available: true,
                    detail: None,
                });
                Ok(())
            }
            Ok(None) => Ok(()),
            Err(error) => {
                let detail = format!("{}: {}", error.provider, error.message);
                self.publish_event(IpcEvent::ProviderStatus {
                    provider: provider_id.to_owned(),
                    available: false,
                    detail: Some(detail),
                });
                Err(Self::provider_error(error))
            }
        }
    }

    fn cache_snapshot(
        &self,
        window_id: &str,
        snapshot: MenuSnapshot,
    ) -> Result<IpcResponse, IpcResponse> {
        if let Err(errors) = validate_snapshot(&snapshot) {
            return Err(Self::error(
                "invalid_data",
                format!(
                    "Provider returned an invalid menu snapshot: {}",
                    errors.join("; ")
                ),
                false,
            ));
        }
        if snapshot
            .window
            .as_ref()
            .is_some_and(|window| window.id != window_id)
        {
            return Err(Self::error(
                "invalid_data",
                "Provider returned a menu snapshot for a different window",
                false,
            ));
        }
        let value = serde_json::to_value(&snapshot)
            .map_err(|error| Self::error("internal", error.to_string(), false))?;
        self.snapshots
            .lock()
            .map_err(|_| Self::error("internal", "snapshot cache lock is poisoned", false))?
            .insert(window_id.to_owned(), snapshot);
        self.publish_event(IpcEvent::MenuUpdated {
            window_id: window_id.to_owned(),
            snapshot: value.clone(),
        });
        Ok(IpcResponse::MenuSnapshot { snapshot: value })
    }

    fn find_item<'a>(items: &'a [MenuItem], item_id: &str) -> Option<&'a MenuItem> {
        for item in items {
            if item.id == item_id {
                return Some(item);
            }
            if let Some(found) = Self::find_item(&item.children, item_id) {
                return Some(found);
            }
        }
        None
    }

    fn menu_richness(items: &[MenuItem], depth: usize) -> (usize, usize) {
        let mut count = 0usize;
        let mut max_depth = depth;
        for item in items {
            if item.visible {
                if !item.label.trim().is_empty() {
                    count += 1;
                }
                max_depth = max_depth.max(depth);
                let (child_count, child_depth) = Self::menu_richness(&item.children, depth + 1);
                count += child_count;
                max_depth = max_depth.max(child_depth);
            }
        }
        (count, max_depth)
    }

    fn get_menu(&self, window_id: &str) -> IpcResponse {
        let window = match self.window(window_id) {
            Ok(window) => window,
            Err(response) => return response,
        };
        let providers = match self.providers() {
            Ok(providers) => providers,
            Err(response) => return response,
        };
        let mut last_error = None;
        let mut best_candidate: Option<((bool, usize, usize), MenuSnapshot)> = None;
        for provider in providers {
            match provider.menu_for_window(&window) {
                Ok(Some(snapshot)) => {
                    let (item_count, depth) = Self::menu_richness(&snapshot.items, 1);
                    let rank = (
                        snapshot.source.completeness == MenuCompleteness::Complete,
                        item_count,
                        depth,
                    );
                    if best_candidate
                        .as_ref()
                        .map_or(true, |(best_rank, _)| rank > *best_rank)
                    {
                        best_candidate = Some((rank, snapshot));
                    }
                }
                Ok(None) => {}
                Err(error) => last_error = Some(error),
            }
        }
        if let Some((_, snapshot)) = best_candidate {
            return match self.cache_snapshot(window_id, snapshot) {
                Ok(response) | Err(response) => response,
            };
        }
        last_error.map(Self::provider_error).unwrap_or_else(|| {
            Self::error(
                "provider_unavailable",
                "No registered provider supplied a native menu for this window",
                false,
            )
        })
    }

    fn focused_window(&self) -> IpcResponse {
        let tracker = match self.tracker() {
            Ok(tracker) => tracker,
            Err(response) => return response,
        };
        let focused = match tracker.focused_window() {
            Ok(focused) => focused,
            Err(error) => {
                return Self::error("window_tracker_error", error.to_string(), error.recoverable);
            }
        };
        let Some(focused) = focused else {
            return IpcResponse::FocusedWindow { window: None };
        };
        let windows = match tracker.windows() {
            Ok(windows) => windows,
            Err(error) => {
                return Self::error("window_tracker_error", error.to_string(), error.recoverable);
            }
        };
        match windows.into_iter().find(|window| window.window == focused) {
            Some(window) => match serde_json::to_value(window) {
                Ok(window) => IpcResponse::FocusedWindow {
                    window: Some(window),
                },
                Err(error) => Self::error("internal", error.to_string(), false),
            },
            None => Self::error(
                "stale_window",
                "Focused window is not present in the tracker snapshot",
                true,
            ),
        }
    }

    fn activate_item(&self, window_id: &str, item_id: &str) -> IpcResponse {
        let window = match self.window(window_id) {
            Ok(window) => window,
            Err(response) => return response,
        };
        let snapshot = match self.snapshot(window_id) {
            Ok(snapshot) => snapshot,
            Err(response) => return response,
        };
        let item = match Self::find_item(&snapshot.items, item_id) {
            Some(item) => item,
            None => {
                return Self::error(
                    "stale_target",
                    "Menu item is not in the current snapshot",
                    false,
                );
            }
        };
        if item.kind != MenuItemKind::Action {
            return Self::error("unsupported", "Menu item is not an action", false);
        }
        if !item.enabled || !item.visible {
            return Self::error("unsupported", "Menu item is disabled or not visible", false);
        }
        let Some(action) = item.action.clone() else {
            return Self::error(
                "unsupported",
                "Menu item has no native activation reference",
                false,
            );
        };
        let provider = match self.provider(&action.provider) {
            Ok(provider) => provider,
            Err(response) => return response,
        };
        match provider.activate(&window, &action) {
            Ok(()) => IpcResponse::ActionAccepted,
            Err(error) => Self::provider_error(error),
        }
    }

    fn close_submenu(&self, window_id: &str, item_id: &str) -> IpcResponse {
        let window = match self.window(window_id) {
            Ok(window) => window,
            Err(response) => return response,
        };
        let snapshot = match self.snapshot(window_id) {
            Ok(snapshot) => snapshot,
            Err(response) => return response,
        };
        let item = match Self::find_item(&snapshot.items, item_id) {
            Some(item) => item,
            None => {
                return Self::error(
                    "stale_target",
                    "Submenu is not in the current snapshot",
                    false,
                );
            }
        };
        if item.kind != MenuItemKind::Submenu {
            return Self::error("unsupported", "Requested item is not a submenu", false);
        }
        let provider = match self.provider(&snapshot.source.provider) {
            Ok(provider) => provider,
            Err(response) => return response,
        };
        match provider.close_submenu(&window, item_id) {
            Ok(Some(updated)) => match self.cache_snapshot(window_id, updated) {
                Ok(response) | Err(response) => response,
            },
            Ok(None) => IpcResponse::ActionAccepted,
            Err(error) => Self::provider_error(error),
        }
    }

    fn open_submenu(&self, window_id: &str, item_id: &str) -> IpcResponse {
        let window = match self.window(window_id) {
            Ok(window) => window,
            Err(response) => return response,
        };
        let snapshot = match self.snapshot(window_id) {
            Ok(snapshot) => snapshot,
            Err(response) => return response,
        };
        let item = match Self::find_item(&snapshot.items, item_id) {
            Some(item) => item,
            None => {
                return Self::error(
                    "stale_target",
                    "Submenu is not in the current snapshot",
                    false,
                );
            }
        };
        if item.kind != MenuItemKind::Submenu {
            return Self::error("unsupported", "Requested item is not a submenu", false);
        }
        if !item.enabled || !item.visible {
            return Self::error("unsupported", "Submenu is disabled or not visible", false);
        }
        let provider = match self.provider(&snapshot.source.provider) {
            Ok(provider) => provider,
            Err(response) => return response,
        };
        match provider.open_submenu(&window, item_id) {
            Ok(Some(updated)) => match self.cache_snapshot(window_id, updated) {
                Ok(response) | Err(response) => response,
            },
            Ok(None) => Self::error(
                "unsupported",
                "Provider did not return an expanded submenu",
                false,
            ),
            Err(error) => Self::provider_error(error),
        }
    }
}

impl IpcRequestHandler for DaemonHandler {
    fn subscribe_events(&self) -> Option<broadcast::Receiver<IpcEvent>> {
        Some(self.events.subscribe())
    }

    fn handle(&self, request: IpcRequest) -> IpcResponse {
        match request {
            IpcRequest::GetStatus => match self.providers() {
                Ok(providers) => IpcResponse::Status {
                    running: true,
                    backend: "globalmenu-daemon".into(),
                    providers: providers
                        .iter()
                        .map(|provider| provider.id().to_owned())
                        .collect(),
                },
                Err(response) => response,
            },
            IpcRequest::GetFocusedWindow => self.focused_window(),
            IpcRequest::SubscribeEvents => IpcResponse::EventsSubscribed,
            IpcRequest::GetMenu { window_id } => self.get_menu(&window_id),
            IpcRequest::ActivateItem { window_id, item_id } => {
                self.activate_item(&window_id, &item_id)
            }
            IpcRequest::OpenSubmenu { window_id, item_id } => {
                self.open_submenu(&window_id, &item_id)
            }
            IpcRequest::CloseSubmenu { window_id, item_id } => {
                self.close_submenu(&window_id, &item_id)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use globalmenu_core::{
        ApplicationIdentity, MenuProvenance, MenuSource, ToggleState,
        identity::{WindowKey, WindowTrackerError},
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct FakeTracker {
        window: WindowAssociation,
    }

    impl WindowTracker for FakeTracker {
        fn windows(&self) -> Result<Vec<WindowAssociation>, WindowTrackerError> {
            Ok(vec![self.window.clone()])
        }

        fn focused_window(&self) -> Result<Option<WindowKey>, WindowTrackerError> {
            Ok(Some(self.window.window.clone()))
        }
    }

    struct FakeProvider {
        snapshot: MenuSnapshot,
        activations: AtomicUsize,
    }

    impl MenuProvider for FakeProvider {
        fn id(&self) -> &str {
            "fake"
        }

        fn menu_for_window(
            &self,
            _window: &WindowAssociation,
        ) -> Result<Option<MenuSnapshot>, ProviderError> {
            Ok(Some(self.snapshot.clone()))
        }

        fn activate(
            &self,
            _window: &WindowAssociation,
            _action: &ActionRef,
        ) -> Result<(), ProviderError> {
            self.activations.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        fn open_submenu(
            &self,
            _window: &WindowAssociation,
            _item_id: &str,
        ) -> Result<Option<MenuSnapshot>, ProviderError> {
            Ok(Some(self.snapshot.clone()))
        }
    }

    fn window() -> WindowAssociation {
        WindowAssociation {
            window: WindowKey {
                tracker: "fake-tracker".into(),
                value: "window-1".into(),
            },
            application: None,
            pid: Some(42),
            title: Some("Example".into()),
            focused: true,
        }
    }

    fn snapshot() -> MenuSnapshot {
        MenuSnapshot {
            application: ApplicationIdentity {
                app_id: Some("org.example.App".into()),
                name: Some("Example".into()),
                pid: Some(42),
            },
            source: MenuSource {
                provider: "fake".into(),
                provenance: MenuProvenance::NativeExport,
                completeness: MenuCompleteness::Complete,
                note: None,
            },
            items: vec![MenuItem {
                id: "save".into(),
                kind: MenuItemKind::Action,
                label: "Save".into(),
                enabled: true,
                visible: true,
                accelerator: None,
                icon: None,
                toggle: ToggleState::None,
                action: Some(ActionRef {
                    provider: "fake".into(),
                    action_id: "save".into(),
                    target: None,
                }),
                children: Vec::new(),
            }],
            ..MenuSnapshot::default()
        }
    }

    fn handler_with_provider() -> (DaemonHandler, Arc<FakeProvider>) {
        let handler = DaemonHandler::new();
        handler
            .register_window_tracker(Arc::new(FakeTracker { window: window() }))
            .unwrap();
        let provider = Arc::new(FakeProvider {
            snapshot: snapshot(),
            activations: AtomicUsize::new(0),
        });
        handler.register_provider(provider.clone()).unwrap();
        (handler, provider)
    }

    #[test]
    fn status_lists_only_registered_providers() {
        let (handler, _) = handler_with_provider();
        assert_eq!(
            handler.handle(IpcRequest::GetStatus),
            IpcResponse::Status {
                running: true,
                backend: "globalmenu-daemon".into(),
                providers: vec!["fake".into()],
            }
        );
    }

    #[test]
    fn menu_snapshot_publication_emits_a_menu_updated_event() {
        let (handler, _) = handler_with_provider();
        let mut events = handler.subscribe_events().unwrap();
        assert!(matches!(
            handler.handle(IpcRequest::GetMenu {
                window_id: "window-1".into()
            }),
            IpcResponse::MenuSnapshot { .. }
        ));
        assert!(matches!(
            events.try_recv().unwrap(),
            IpcEvent::MenuUpdated { window_id, .. } if window_id == "window-1"
        ));
    }

    #[test]
    fn signal_refresh_publishes_updated_snapshot_and_provider_status() {
        let (handler, _) = handler_with_provider();
        let mut events = handler.subscribe_events().unwrap();
        handler.refresh_provider_window(&window(), "fake").unwrap();
        assert!(matches!(
            events.try_recv().unwrap(),
            IpcEvent::MenuUpdated { window_id, .. } if window_id == "window-1"
        ));
        assert!(matches!(
            events.try_recv().unwrap(),
            IpcEvent::ProviderStatus {
                provider,
                available: true,
                detail: None
            } if provider == "fake"
        ));
    }

    #[test]
    fn item_activation_signal_publishes_native_hotkey_event() {
        let (handler, _) = handler_with_provider();
        let mut events = handler.subscribe_events().unwrap();
        handler
            .handle_dbusmenu_signal(
                &window(),
                DbusMenuSignal::ItemActivationRequested(ItemActivationRequested {
                    item_id: 23,
                    timestamp: 1234,
                }),
            )
            .unwrap();
        assert_eq!(
            events.try_recv().unwrap(),
            IpcEvent::MenuActivationRequested {
                window_id: "window-1".into(),
                item_id: 23,
                timestamp: 1234,
            }
        );
    }

    #[test]
    fn focused_window_query_does_not_publish_a_focus_event() {
        let (handler, _) = handler_with_provider();
        let mut events = handler.subscribe_events().unwrap();
        assert!(matches!(
            handler.handle(IpcRequest::GetFocusedWindow),
            IpcResponse::FocusedWindow { window: Some(_) }
        ));
        assert!(events.try_recv().is_err());
    }

    #[test]
    fn menu_is_cached_and_activation_routes_by_native_action_provider() {
        let (handler, provider) = handler_with_provider();
        assert!(matches!(
            handler.handle(IpcRequest::GetMenu {
                window_id: "window-1".into()
            }),
            IpcResponse::MenuSnapshot { .. }
        ));
        assert_eq!(
            handler.handle(IpcRequest::ActivateItem {
                window_id: "window-1".into(),
                item_id: "save".into(),
            }),
            IpcResponse::ActionAccepted
        );
        assert_eq!(provider.activations.load(Ordering::SeqCst), 1);
    }

    struct StaticProvider {
        provider_id: &'static str,
        snapshot: MenuSnapshot,
    }

    impl MenuProvider for StaticProvider {
        fn id(&self) -> &str {
            self.provider_id
        }

        fn menu_for_window(
            &self,
            _window: &WindowAssociation,
        ) -> Result<Option<MenuSnapshot>, ProviderError> {
            Ok(Some(self.snapshot.clone()))
        }

        fn activate(
            &self,
            _window: &WindowAssociation,
            _action: &ActionRef,
        ) -> Result<(), ProviderError> {
            Ok(())
        }

        fn open_submenu(
            &self,
            _window: &WindowAssociation,
            _item_id: &str,
        ) -> Result<Option<MenuSnapshot>, ProviderError> {
            Ok(Some(self.snapshot.clone()))
        }
    }

    #[test]
    fn complete_provider_snapshot_wins_over_partial_provider_snapshot() {
        let handler = DaemonHandler::new();
        handler
            .register_window_tracker(Arc::new(FakeTracker { window: window() }))
            .unwrap();

        let mut partial = snapshot();
        partial.source.provider = "aaa_partial".into();
        partial.source.completeness = MenuCompleteness::Partial;
        handler
            .register_provider(Arc::new(StaticProvider {
                provider_id: "aaa_partial",
                snapshot: partial,
            }))
            .unwrap();

        let mut complete = snapshot();
        complete.source.provider = "zzz_complete".into();
        complete.items[0].action.as_mut().unwrap().provider = "zzz_complete".into();
        handler
            .register_provider(Arc::new(StaticProvider {
                provider_id: "zzz_complete",
                snapshot: complete,
            }))
            .unwrap();

        let response = handler.handle(IpcRequest::GetMenu {
            window_id: "window-1".into(),
        });
        let IpcResponse::MenuSnapshot { snapshot } = response else {
            panic!("expected a menu snapshot");
        };
        let snapshot: MenuSnapshot = serde_json::from_value(snapshot).unwrap();
        assert_eq!(snapshot.source.provider, "zzz_complete");
        assert_eq!(snapshot.source.completeness, MenuCompleteness::Complete);
    }

    #[test]
    fn atspi_event_refresh_does_not_replace_a_native_provider_snapshot() {
        let handler = DaemonHandler::new();
        handler
            .register_window_tracker(Arc::new(FakeTracker { window: window() }))
            .unwrap();

        let mut native = snapshot();
        native.source.provider = "gtk_menus".into();
        native.items[0].action.as_mut().unwrap().provider = "gtk_menus".into();
        handler
            .register_provider(Arc::new(StaticProvider {
                provider_id: "gtk_menus",
                snapshot: native,
            }))
            .unwrap();

        let mut accessibility = snapshot();
        accessibility.source.provider = "atspi".into();
        accessibility.source.provenance = MenuProvenance::Accessibility;
        accessibility.source.completeness = MenuCompleteness::Partial;
        accessibility.items[0].action.as_mut().unwrap().provider = "atspi".into();
        handler
            .register_provider(Arc::new(StaticProvider {
                provider_id: "atspi",
                snapshot: accessibility,
            }))
            .unwrap();

        handler
            .refresh_provider_window(&window(), "gtk_menus")
            .unwrap();
        handler.refresh_atspi_fallback_window(&window()).unwrap();
        assert_eq!(
            handler.snapshot("window-1").unwrap().source.provider,
            "gtk_menus"
        );
    }

    #[test]
    fn atspi_event_refresh_populates_an_empty_fallback_cache() {
        let handler = DaemonHandler::new();
        handler
            .register_window_tracker(Arc::new(FakeTracker { window: window() }))
            .unwrap();
        let mut accessibility = snapshot();
        accessibility.source.provider = "atspi".into();
        accessibility.source.provenance = MenuProvenance::Accessibility;
        accessibility.source.completeness = MenuCompleteness::Partial;
        accessibility.items[0].action.as_mut().unwrap().provider = "atspi".into();
        handler
            .register_provider(Arc::new(StaticProvider {
                provider_id: "atspi",
                snapshot: accessibility,
            }))
            .unwrap();

        handler.refresh_atspi_fallback_window(&window()).unwrap();
        assert_eq!(
            handler.snapshot("window-1").unwrap().source.provider,
            "atspi"
        );
    }

    #[test]
    fn rejects_provider_snapshots_for_a_different_window() {
        let (handler, _) = handler_with_provider();
        let mut wrong_window = snapshot();
        wrong_window.window = Some(globalmenu_core::WindowIdentity {
            tracker: "fake-tracker".into(),
            id: "window-2".into(),
            title: Some("Other window".into()),
            activated: false,
        });
        let response = handler
            .cache_snapshot("window-1", wrong_window)
            .unwrap_err();
        assert!(matches!(
            response,
            IpcResponse::Error { code, .. } if code == "invalid_data"
        ));
    }

    #[test]
    fn bootstrap_returns_explicit_errors_instead_of_fabricating_menus() {
        let handler = DaemonHandler::new();
        assert!(matches!(
            handler.handle(IpcRequest::GetMenu { window_id: "window-1".into() }),
            IpcResponse::Error { code, .. } if code == "window_tracker_unavailable"
        ));
        assert!(matches!(
            handler.handle(IpcRequest::GetFocusedWindow),
            IpcResponse::Error { code, .. } if code == "window_tracker_unavailable"
        ));
    }
}
