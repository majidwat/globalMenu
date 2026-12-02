//! DBusMenu provider adapter for the daemon.
//!
//! Endpoints can be loaded from explicit configuration or discovered at runtime
//! through the canonical X11 AppMenu Registrar. Service names and object paths
//! are never guessed from application IDs, titles, or process names.

use crate::{MenuProvider, endpoint::validate_dbus_endpoint};
use globalmenu_core::{
    MenuItem, MenuItemKind, MenuSnapshot, WindowIdentity,
    identity::WindowAssociation,
    provider_error::{ProviderError, ProviderErrorKind},
};
use globalmenu_dbusmenu_provider::{
    DbusMenuCache,
    zbus_transport::{
        DbusMenuEvent, DbusMenuSignal, ZbusConnection, ZbusDbusMenuTransport, decode_signal,
    },
};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};
use zbus::zvariant::OwnedValue;

/// A verified DBusMenu endpoint associated with one tracked window.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DbusMenuEndpoint {
    pub destination: String,
    pub object_path: String,
    pub application_id: Option<String>,
    pub application_name: Option<String>,
}

/// Concrete DBusMenu implementation of the daemon provider interface.
///
/// The endpoint table is intentionally injected; registrar discovery is a
/// separate capability and is not inferred from window titles or process names.
/// A reconnecting DBusMenu signal monitor with explicit shutdown.
pub struct SignalMonitor {
    stop: Arc<AtomicBool>,
    connection: Arc<Mutex<Option<ZbusConnection>>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Drop for SignalMonitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Ok(mut connection) = self.connection.lock()
            && let Some(connection) = connection.take()
        {
            let _ = connection.close();
        }
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

fn spawn_signal_monitor(
    key: String,
    endpoint: DbusMenuEndpoint,
    on_signal: Arc<dyn Fn(String, DbusMenuSignal) + Send + Sync>,
) -> Result<SignalMonitor, String> {
    let stop = Arc::new(AtomicBool::new(false));
    let connection = Arc::new(Mutex::new(None));
    let thread_stop = Arc::clone(&stop);
    let thread_connection = Arc::clone(&connection);
    let thread_name = format!("dbusmenu-{}", key.replace(':', "-"));
    let monitor_thread = thread::Builder::new()
        .name(thread_name)
        .spawn(move || {
            let mut retry_delay = Duration::from_secs(2);
            loop {
                if thread_stop.load(Ordering::Acquire) {
                    break;
                }
                let mut stream_connected = false;
                match ZbusDbusMenuTransport::session(
                    endpoint.destination.clone(),
                    endpoint.object_path.clone(),
                ) {
                    Ok(transport) => {
                        if thread_stop.load(Ordering::Acquire) {
                            break;
                        }
                        if let Ok(mut active) = thread_connection.lock() {
                            *active = Some(transport.connection_handle());
                        }
                        match transport.receive_all_signals() {
                            Ok(signals) => {
                                stream_connected = true;
                                retry_delay = Duration::from_secs(2);
                                on_signal(key.clone(), DbusMenuSignal::ResyncRequired);
                                for message in signals {
                                    if thread_stop.load(Ordering::Acquire) {
                                        break;
                                    }
                                    match decode_signal(&message) {
                                        Ok(Some(signal)) => on_signal(key.clone(), signal),
                                        Ok(None) => {}
                                        Err(error) => {
                                            eprintln!(
                                                "DBusMenu signal decode failed for {key}: {error}"
                                            );
                                        }
                                    }
                                }
                            }
                            Err(error) => {
                                eprintln!("DBusMenu signal subscription failed for {key}: {error}");
                            }
                        }
                    }
                    Err(error) => {
                        eprintln!("DBusMenu signal connection failed for {key}: {error}");
                    }
                }
                if let Ok(mut active) = thread_connection.lock() {
                    active.take();
                }
                if thread_stop.load(Ordering::Acquire) {
                    break;
                }
                if stream_connected {
                    thread::park_timeout(Duration::from_secs(1));
                } else {
                    thread::park_timeout(retry_delay);
                    retry_delay = retry_delay.saturating_mul(2).min(Duration::from_secs(30));
                }
            }
        })
        .map_err(|error| error.to_string())?;
    Ok(SignalMonitor {
        stop,
        connection,
        thread: Some(monitor_thread),
    })
}

#[derive(Default)]
pub struct DbusMenuProvider {
    endpoints: RwLock<HashMap<String, DbusMenuEndpoint>>,
    caches: Mutex<HashMap<String, DbusMenuCache>>,
}

impl DbusMenuProvider {
    pub fn new() -> Self {
        Self {
            endpoints: RwLock::new(HashMap::new()),
            caches: Mutex::new(HashMap::new()),
        }
    }

    pub fn register_endpoint(
        &self,
        window_id: impl Into<String>,
        endpoint: DbusMenuEndpoint,
    ) -> Result<(), String> {
        let window_id = window_id.into();
        if window_id.trim().is_empty() {
            return Err("window ID must not be empty".into());
        }
        validate_dbus_endpoint(&endpoint.destination, &endpoint.object_path)?;
        let mut endpoints = self
            .endpoints
            .write()
            .map_err(|_| "DBusMenu endpoint registry lock is poisoned".to_owned())?;
        if endpoints.contains_key(&window_id) {
            return Err(format!(
                "DBusMenu endpoint for window {window_id} is already registered"
            ));
        }
        endpoints.insert(window_id, endpoint);
        Ok(())
    }

    /// Register a verified endpoint for every window whose compositor app ID matches.
    pub fn register_application_endpoint(
        &self,
        application_id: impl Into<String>,
        endpoint: DbusMenuEndpoint,
    ) -> Result<(), String> {
        let application_id = application_id.into();
        if application_id.trim().is_empty() {
            return Err("application ID must not be empty".into());
        }
        let mut endpoint = endpoint;
        if endpoint.application_id.is_none() {
            endpoint.application_id = Some(application_id.clone());
        }
        self.register_endpoint(format!("app:{application_id}"), endpoint)
    }

    pub fn unregister_application_endpoint(&self, application_id: &str) -> Result<bool, String> {
        self.unregister_endpoint(&format!("app:{application_id}"))
    }

    pub fn unregister_endpoint(&self, window_id: &str) -> Result<bool, String> {
        let removed = self
            .endpoints
            .write()
            .map(|mut endpoints| endpoints.remove(window_id).is_some())
            .map_err(|_| "DBusMenu endpoint registry lock is poisoned".to_owned())?;
        self.caches
            .lock()
            .map_err(|_| "DBusMenu cache lock is poisoned".to_owned())?
            .remove(window_id);
        Ok(removed)
    }

    /// Resolve the exact endpoint registry key selected for a tracked window.
    pub fn endpoint_key(&self, window: &WindowAssociation) -> Result<Option<String>, String> {
        let endpoints = self
            .endpoints
            .read()
            .map_err(|_| "DBusMenu endpoint registry lock is poisoned".to_owned())?;
        if endpoints.contains_key(&window.window.value) {
            return Ok(Some(window.window.value.clone()));
        }
        let application_key = window
            .application
            .as_ref()
            .map(|application| format!("app:{}", application.value));
        Ok(application_key.filter(|key| endpoints.contains_key(key)))
    }

    /// Start one reconnecting signal monitor per configured endpoint.
    ///
    /// The callback is invoked for decoded DBusMenu signals. A service that is
    /// not yet running is retried rather than preventing daemon startup.
    pub fn start_signal_monitors(
        &self,
        on_signal: Arc<dyn Fn(String, DbusMenuSignal) + Send + Sync>,
    ) -> Result<Vec<SignalMonitor>, String> {
        let endpoints = self
            .endpoints
            .read()
            .map_err(|_| "DBusMenu endpoint registry lock is poisoned".to_owned())?
            .iter()
            .map(|(key, endpoint)| (key.clone(), endpoint.clone()))
            .collect::<Vec<_>>();
        endpoints
            .into_iter()
            .map(|(key, endpoint)| spawn_signal_monitor(key, endpoint, Arc::clone(&on_signal)))
            .collect()
    }

    /// Start a monitor for one endpoint registered after daemon startup.
    pub fn start_signal_monitor_for_window(
        &self,
        window_id: &str,
        on_signal: Arc<dyn Fn(String, DbusMenuSignal) + Send + Sync>,
    ) -> Result<Option<SignalMonitor>, String> {
        let endpoint = self
            .endpoints
            .read()
            .map_err(|_| "DBusMenu endpoint registry lock is poisoned".to_owned())?
            .get(window_id)
            .cloned();
        endpoint
            .map(|endpoint| spawn_signal_monitor(window_id.to_owned(), endpoint, on_signal))
            .transpose()
    }

    pub fn endpoint_count(&self) -> Result<usize, String> {
        self.endpoints
            .read()
            .map(|endpoints| endpoints.len())
            .map_err(|_| "DBusMenu endpoint registry lock is poisoned".to_owned())
    }

    fn endpoint_entry(
        &self,
        window: &WindowAssociation,
    ) -> Result<(String, DbusMenuEndpoint), ProviderError> {
        let endpoints = self.endpoints.read().map_err(|_| {
            Self::error(
                ProviderErrorKind::Internal,
                "endpoint registry lock is poisoned",
            )
        })?;
        let application_key = window
            .application
            .as_ref()
            .map(|application| format!("app:{}", application.value));
        let (key, endpoint) = endpoints
            .get_key_value(&window.window.value)
            .or_else(|| {
                application_key
                    .as_ref()
                    .and_then(|key| endpoints.get_key_value(key))
            })
            .ok_or_else(|| {
                Self::error(
                    ProviderErrorKind::StaleTarget,
                    "No verified DBusMenu endpoint is registered for this window or application ID",
                )
            })?;
        Ok((key.clone(), endpoint.clone()))
    }

    fn snapshot_for_window(mut snapshot: MenuSnapshot, window: &WindowAssociation) -> MenuSnapshot {
        snapshot.window = Some(WindowIdentity {
            tracker: window.window.tracker.clone(),
            id: window.window.value.clone(),
            title: window.title.clone(),
            activated: window.focused,
        });
        snapshot
    }

    fn error(kind: ProviderErrorKind, message: impl Into<String>) -> ProviderError {
        ProviderError::new("dbusmenu", kind, message)
    }

    fn transport(endpoint: &DbusMenuEndpoint) -> Result<ZbusDbusMenuTransport, ProviderError> {
        ZbusDbusMenuTransport::session(endpoint.destination.clone(), endpoint.object_path.clone())
            .map_err(|error| Self::error(ProviderErrorKind::Unavailable, error.to_string()))
    }

    fn fetch_snapshot(
        &self,
        endpoint_key: &str,
        endpoint: &DbusMenuEndpoint,
        window: &WindowAssociation,
    ) -> Result<MenuSnapshot, ProviderError> {
        let transport = Self::transport(endpoint)?;
        let (revision, root) = transport
            .get_layout(0, -1, &[], 0)
            .map_err(|error| Self::error(ProviderErrorKind::Disconnected, error.to_string()))?;
        if root.id != 0 {
            return Err(Self::error(
                ProviderErrorKind::InvalidData,
                "DBusMenu GetLayout root node ID must be zero",
            ));
        }
        let cache = DbusMenuCache::new(
            endpoint.application_id.clone(),
            endpoint.application_name.clone(),
            root.children,
            revision,
            true,
        );
        let snapshot = Self::snapshot_for_window(cache.snapshot(), window);
        self.caches
            .lock()
            .map_err(|_| {
                Self::error(
                    ProviderErrorKind::Internal,
                    "DBusMenu cache lock is poisoned",
                )
            })?
            .insert(endpoint_key.to_owned(), cache);
        Ok(snapshot)
    }

    fn apply_signal(
        &self,
        window: &WindowAssociation,
        signal: &DbusMenuSignal,
    ) -> Result<Option<MenuSnapshot>, ProviderError> {
        let (endpoint_key, endpoint) = self.endpoint_entry(window)?;
        match signal {
            DbusMenuSignal::ItemsPropertiesUpdated(delta) => {
                let mut caches = self.caches.lock().map_err(|_| {
                    Self::error(
                        ProviderErrorKind::Internal,
                        "DBusMenu cache lock is poisoned",
                    )
                })?;
                let Some(cache) = caches.get_mut(&endpoint_key) else {
                    return Ok(None);
                };
                let result = cache.apply_property_signal(delta);
                if result.unknown_nodes > 0 || cache.refresh_required() {
                    return Ok(None);
                }
                Ok(Some(Self::snapshot_for_window(cache.snapshot(), window)))
            }
            DbusMenuSignal::LayoutUpdated(delta) => {
                if delta.parent_id < 0 {
                    if let Ok(mut caches) = self.caches.lock()
                        && let Some(cache) = caches.get_mut(&endpoint_key)
                    {
                        cache.mark_stale();
                    }
                    return Ok(None);
                }
                {
                    let mut caches = self.caches.lock().map_err(|_| {
                        Self::error(
                            ProviderErrorKind::Internal,
                            "DBusMenu cache lock is poisoned",
                        )
                    })?;
                    let Some(cache) = caches.get_mut(&endpoint_key) else {
                        return Ok(None);
                    };
                    if delta.revision == cache.revision() && !cache.refresh_required() {
                        return Ok(Some(Self::snapshot_for_window(cache.snapshot(), window)));
                    }
                    cache.mark_stale();
                }

                let transport = Self::transport(&endpoint)?;
                let (revision, subtree) = match transport.get_layout(delta.parent_id, -1, &[], 0) {
                    Ok(layout) => layout,
                    Err(_) => return Ok(None),
                };
                if revision != delta.revision || subtree.id != delta.parent_id {
                    return Ok(None);
                }
                let mut caches = self.caches.lock().map_err(|_| {
                    Self::error(
                        ProviderErrorKind::Internal,
                        "DBusMenu cache lock is poisoned",
                    )
                })?;
                let Some(cache) = caches.get_mut(&endpoint_key) else {
                    return Ok(None);
                };
                if !cache.replace_subtree(delta.parent_id, subtree, revision, true) {
                    return Ok(None);
                }
                Ok(Some(Self::snapshot_for_window(cache.snapshot(), window)))
            }
            DbusMenuSignal::ResyncRequired => {
                if let Ok(mut caches) = self.caches.lock()
                    && let Some(cache) = caches.get_mut(&endpoint_key)
                {
                    cache.mark_stale();
                }
                Ok(None)
            }
            DbusMenuSignal::ItemActivationRequested(_) => Ok(None),
        }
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

    fn parse_item_id(item_id: &str) -> Result<i32, ProviderError> {
        item_id
            .strip_prefix("dbusmenu:")
            .ok_or_else(|| Self::error(ProviderErrorKind::InvalidData, "Invalid DBusMenu item ID"))?
            .parse::<i32>()
            .map_err(|error| Self::error(ProviderErrorKind::InvalidData, error.to_string()))
    }
}

impl MenuProvider for DbusMenuProvider {
    fn id(&self) -> &str {
        "dbusmenu"
    }

    fn menu_for_window(
        &self,
        window: &WindowAssociation,
    ) -> Result<Option<MenuSnapshot>, ProviderError> {
        let (endpoint_key, endpoint) = match self.endpoint_entry(window) {
            Ok(endpoint) => endpoint,
            Err(error) if error.kind == ProviderErrorKind::StaleTarget => return Ok(None),
            Err(error) => return Err(error),
        };
        if let Some(snapshot) = self
            .caches
            .lock()
            .map_err(|_| {
                Self::error(
                    ProviderErrorKind::Internal,
                    "DBusMenu cache lock is poisoned",
                )
            })?
            .get(&endpoint_key)
            .filter(|cache| !cache.refresh_required())
            .map(|cache| Self::snapshot_for_window(cache.snapshot(), window))
        {
            return Ok(Some(snapshot));
        }
        self.fetch_snapshot(&endpoint_key, &endpoint, window)
            .map(Some)
    }

    fn activate(
        &self,
        window: &WindowAssociation,
        action: &globalmenu_core::ActionRef,
    ) -> Result<(), ProviderError> {
        if action.provider != self.id() {
            return Err(Self::error(
                ProviderErrorKind::Unsupported,
                "Action reference belongs to a different provider",
            ));
        }
        let item_id = action
            .action_id
            .parse::<i32>()
            .map_err(|error| Self::error(ProviderErrorKind::InvalidData, error.to_string()))?;
        let (_, endpoint) = self.endpoint_entry(window)?;
        let transport = Self::transport(&endpoint)?;
        let properties = transport
            .get_group_properties(&[item_id], &["enabled".into(), "visible".into()])
            .map_err(|error| Self::error(ProviderErrorKind::Disconnected, error.to_string()))?;
        let Some((_, properties)) = properties.into_iter().find(|(id, _)| *id == item_id) else {
            return Err(Self::error(
                ProviderErrorKind::StaleTarget,
                "DBusMenu item no longer exists",
            ));
        };
        if properties
            .get("enabled")
            .and_then(serde_json::Value::as_bool)
            == Some(false)
            || properties
                .get("visible")
                .and_then(serde_json::Value::as_bool)
                == Some(false)
        {
            return Err(Self::error(
                ProviderErrorKind::PermissionDenied,
                "DBusMenu item is no longer enabled and visible",
            ));
        }
        // No native input timestamp is available at this IPC boundary. DBusMenu
        // defines zero as the unknown/no-originating-event timestamp.
        transport
            .event(item_id, DbusMenuEvent::Clicked, OwnedValue::from(0u32), 0)
            .map_err(|error| Self::error(ProviderErrorKind::Disconnected, error.to_string()))
    }

    fn open_submenu(
        &self,
        window: &WindowAssociation,
        item_id: &str,
    ) -> Result<Option<MenuSnapshot>, ProviderError> {
        let native_id = Self::parse_item_id(item_id)?;
        let (endpoint_key, endpoint) = self.endpoint_entry(window)?;
        let current = self.menu_for_window(window)?.ok_or_else(|| {
            Self::error(
                ProviderErrorKind::StaleTarget,
                "DBusMenu endpoint is no longer available",
            )
        })?;
        let item = Self::find_item(&current.items, item_id).ok_or_else(|| {
            Self::error(
                ProviderErrorKind::StaleTarget,
                "DBusMenu submenu no longer exists",
            )
        })?;
        if item.kind != MenuItemKind::Submenu {
            return Err(Self::error(
                ProviderErrorKind::InvalidData,
                "DBusMenu item is no longer a submenu",
            ));
        }
        if !item.enabled || !item.visible {
            return Err(Self::error(
                ProviderErrorKind::PermissionDenied,
                "DBusMenu submenu is no longer enabled and visible",
            ));
        }

        let transport = Self::transport(&endpoint)?;
        transport
            .about_to_show(native_id)
            .map_err(|error| Self::error(ProviderErrorKind::Disconnected, error.to_string()))?;
        transport
            .event(native_id, DbusMenuEvent::Opened, OwnedValue::from(0u32), 0)
            .map_err(|error| Self::error(ProviderErrorKind::Disconnected, error.to_string()))?;
        self.fetch_snapshot(&endpoint_key, &endpoint, window)
            .map(Some)
    }

    fn close_submenu(
        &self,
        window: &WindowAssociation,
        item_id: &str,
    ) -> Result<Option<MenuSnapshot>, ProviderError> {
        let native_id = Self::parse_item_id(item_id)?;
        let (endpoint_key, endpoint) = self.endpoint_entry(window)?;
        let current = self.menu_for_window(window)?.ok_or_else(|| {
            Self::error(
                ProviderErrorKind::StaleTarget,
                "DBusMenu endpoint is no longer available",
            )
        })?;
        let item = Self::find_item(&current.items, item_id).ok_or_else(|| {
            Self::error(
                ProviderErrorKind::StaleTarget,
                "DBusMenu submenu no longer exists",
            )
        })?;
        if item.kind != MenuItemKind::Submenu {
            return Err(Self::error(
                ProviderErrorKind::InvalidData,
                "DBusMenu item is no longer a submenu",
            ));
        }
        let transport = Self::transport(&endpoint)?;
        transport
            .event(native_id, DbusMenuEvent::Closed, OwnedValue::from(0u32), 0)
            .map_err(|error| Self::error(ProviderErrorKind::Disconnected, error.to_string()))?;
        self.fetch_snapshot(&endpoint_key, &endpoint, window)
            .map(Some)
    }

    fn handle_dbusmenu_signal(
        &self,
        window: &WindowAssociation,
        signal: &DbusMenuSignal,
    ) -> Result<Option<MenuSnapshot>, ProviderError> {
        self.apply_signal(window, signal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use globalmenu_dbusmenu_provider::DbusMenuNode;

    fn endpoint() -> DbusMenuEndpoint {
        DbusMenuEndpoint {
            destination: "org.example.App".into(),
            object_path: "/org/example/Menu".into(),
            application_id: Some("org.example.App".into()),
            application_name: Some("Example".into()),
        }
    }

    fn application_window() -> WindowAssociation {
        WindowAssociation {
            window: globalmenu_core::identity::WindowKey {
                tracker: "hyprland".into(),
                value: "0xabc".into(),
            },
            application: Some(globalmenu_core::identity::ApplicationKey {
                namespace: "app_id".into(),
                value: "org.example.App".into(),
            }),
            pid: Some(42),
            title: Some("Example".into()),
            focused: true,
        }
    }

    #[derive(Clone, Default)]
    struct LifecycleCalls {
        about_to_show: Arc<Mutex<Vec<i32>>>,
        events: Arc<Mutex<Vec<(i32, String, u32)>>>,
    }

    type LifecycleLayout = (u32, (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>));

    struct LifecycleService {
        calls: LifecycleCalls,
    }

    #[zbus::interface(name = "com.canonical.dbusmenu")]
    impl LifecycleService {
        fn get_layout(
            &self,
            _parent_id: i32,
            _recursion_depth: i32,
            _property_names: Vec<String>,
            _known_revision: u32,
        ) -> LifecycleLayout {
            (4, (0, HashMap::new(), Vec::new()))
        }

        fn about_to_show(&self, item_id: i32) -> bool {
            self.calls.about_to_show.lock().unwrap().push(item_id);
            true
        }

        fn event(&self, item_id: i32, event: String, _data: OwnedValue, timestamp: u32) {
            self.calls
                .events
                .lock()
                .unwrap()
                .push((item_id, event, timestamp));
        }
    }

    fn provider_with_submenu(destination: &str) -> (DbusMenuProvider, WindowAssociation) {
        let provider = DbusMenuProvider::new();
        let mut endpoint = endpoint();
        endpoint.destination = destination.into();
        provider.register_endpoint("0xabc", endpoint).unwrap();
        provider.caches.lock().unwrap().insert(
            "0xabc".into(),
            DbusMenuCache::new(
                Some("org.example.App".into()),
                Some("Example".into()),
                vec![DbusMenuNode {
                    id: 7,
                    properties: serde_json::json!({
                        "label": "File",
                        "children-display": "submenu"
                    }),
                    children: vec![],
                }],
                3,
                true,
            ),
        );
        (provider, application_window())
    }

    fn provider_with_seeded_cache() -> (DbusMenuProvider, WindowAssociation) {
        let provider = DbusMenuProvider::new();
        provider.register_endpoint("0xabc", endpoint()).unwrap();
        provider.caches.lock().unwrap().insert(
            "0xabc".into(),
            DbusMenuCache::new(
                Some("org.example.App".into()),
                Some("Example".into()),
                vec![DbusMenuNode {
                    id: 7,
                    properties: serde_json::json!({"label": "Before", "enabled": true}),
                    children: vec![],
                }],
                3,
                true,
            ),
        );
        (provider, application_window())
    }

    #[test]
    fn applies_property_signal_incrementally_to_the_live_provider_cache() {
        let (provider, window) = provider_with_seeded_cache();
        let snapshot = provider
            .apply_signal(
                &window,
                &DbusMenuSignal::ItemsPropertiesUpdated(
                    globalmenu_dbusmenu_provider::zbus_transport::ItemsPropertiesUpdated {
                        updated: vec![(7, serde_json::json!({"label": "After"}))],
                        removed: vec![],
                    },
                ),
            )
            .unwrap()
            .unwrap();
        assert_eq!(snapshot.items[0].label, "After");
        assert_eq!(snapshot.items[0].id, "dbusmenu:7");
        assert_eq!(
            provider.caches.lock().unwrap()["0xabc"].revision(),
            3,
            "property-only updates do not advance the layout revision"
        );
    }

    #[test]
    fn monitor_resync_request_invalidates_cached_layout() {
        let (provider, window) = provider_with_seeded_cache();
        assert!(
            provider
                .apply_signal(&window, &DbusMenuSignal::ResyncRequired)
                .unwrap()
                .is_none()
        );
        assert!(provider.caches.lock().unwrap()["0xabc"].refresh_required());
    }

    #[test]
    fn unknown_property_signal_invalidates_cache_and_requests_full_refresh() {
        let (provider, window) = provider_with_seeded_cache();
        let result = provider
            .apply_signal(
                &window,
                &DbusMenuSignal::ItemsPropertiesUpdated(
                    globalmenu_dbusmenu_provider::zbus_transport::ItemsPropertiesUpdated {
                        updated: vec![(99, serde_json::json!({"label": "Not fabricated"}))],
                        removed: vec![],
                    },
                ),
            )
            .unwrap();
        assert!(result.is_none());
        assert!(provider.caches.lock().unwrap()["0xabc"].refresh_required());
    }

    #[test]
    fn layout_signal_fetches_and_splices_only_the_invalidated_subtree() {
        use std::collections::HashMap;
        use zbus::blocking::connection::Builder;
        use zbus::zvariant::OwnedValue;

        type MockNode = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

        struct LayoutOnlyService;

        #[zbus::interface(name = "com.canonical.dbusmenu")]
        impl LayoutOnlyService {
            fn get_layout(
                &self,
                _parent_id: i32,
                _recursion_depth: i32,
                _property_names: Vec<String>,
                _known_revision: u32,
            ) -> (u32, MockNode) {
                (4, (0, HashMap::new(), Vec::new()))
            }
        }

        let _service = Builder::session()
            .unwrap()
            .name("com.example.GlobalMenuSubtreeTest")
            .unwrap()
            .serve_at("/org/example/Menu", LayoutOnlyService)
            .unwrap()
            .build()
            .unwrap();

        let mut configured = endpoint();
        configured.destination = "com.example.GlobalMenuSubtreeTest".into();
        let provider = DbusMenuProvider::new();
        provider.register_endpoint("0xabc", configured).unwrap();
        let window = application_window();
        provider.caches.lock().unwrap().insert(
            "0xabc".into(),
            DbusMenuCache::new(
                Some("org.example.App".into()),
                Some("Example".into()),
                vec![DbusMenuNode {
                    id: 7,
                    properties: serde_json::json!({"label": "Old"}),
                    children: vec![],
                }],
                3,
                true,
            ),
        );

        let snapshot = provider
            .apply_signal(
                &window,
                &DbusMenuSignal::LayoutUpdated(
                    globalmenu_dbusmenu_provider::zbus_transport::LayoutUpdated {
                        revision: 4,
                        parent_id: 0,
                    },
                ),
            )
            .unwrap()
            .unwrap();
        assert!(snapshot.items.is_empty());
        assert_eq!(provider.caches.lock().unwrap()["0xabc"].revision(), 4);
        assert!(!provider.caches.lock().unwrap()["0xabc"].refresh_required());
    }

    #[test]
    fn opening_submenu_sends_about_to_show_and_native_opened_event() {
        let calls = LifecycleCalls::default();
        let _service = zbus::blocking::connection::Builder::session()
            .unwrap()
            .name("com.example.GlobalMenuOpenSubmenuTest")
            .unwrap()
            .serve_at(
                "/org/example/Menu",
                LifecycleService {
                    calls: calls.clone(),
                },
            )
            .unwrap()
            .build()
            .unwrap();
        let (provider, window) = provider_with_submenu("com.example.GlobalMenuOpenSubmenuTest");
        provider
            .open_submenu(&window, "dbusmenu:7")
            .unwrap()
            .unwrap();
        assert_eq!(*calls.about_to_show.lock().unwrap(), vec![7]);
        assert_eq!(*calls.events.lock().unwrap(), vec![(7, "opened".into(), 0)]);
    }

    #[test]
    fn closing_submenu_sends_native_closed_event() {
        let calls = LifecycleCalls::default();
        let _service = zbus::blocking::connection::Builder::session()
            .unwrap()
            .name("com.example.GlobalMenuCloseSubmenuTest")
            .unwrap()
            .serve_at(
                "/org/example/Menu",
                LifecycleService {
                    calls: calls.clone(),
                },
            )
            .unwrap()
            .build()
            .unwrap();
        let (provider, window) = provider_with_submenu("com.example.GlobalMenuCloseSubmenuTest");
        provider
            .close_submenu(&window, "dbusmenu:7")
            .unwrap()
            .unwrap();
        assert_eq!(*calls.events.lock().unwrap(), vec![(7, "closed".into(), 0)]);
    }

    #[test]
    fn signal_monitor_requests_a_full_resync_after_connecting() {
        let calls = LifecycleCalls::default();
        let _service = zbus::blocking::connection::Builder::session()
            .unwrap()
            .name("com.example.GlobalMenuReconnectTest")
            .unwrap()
            .serve_at(
                "/org/example/Menu",
                LifecycleService {
                    calls: calls.clone(),
                },
            )
            .unwrap()
            .build()
            .unwrap();
        let (provider, _) = provider_with_submenu("com.example.GlobalMenuReconnectTest");
        let (sender, receiver) = std::sync::mpsc::channel();
        let monitor = provider
            .start_signal_monitor_for_window(
                "0xabc",
                Arc::new(move |_, signal| {
                    let _ = sender.send(signal);
                }),
            )
            .unwrap()
            .unwrap();
        let signal = receiver.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(matches!(signal, DbusMenuSignal::ResyncRequired));
        drop(monitor);
    }

    #[test]
    fn cached_snapshot_is_reused_until_a_signal_invalidates_it() {
        let (provider, window) = provider_with_seeded_cache();
        let snapshot = provider.menu_for_window(&window).unwrap().unwrap();
        assert_eq!(snapshot.items[0].label, "Before");
        assert_eq!(snapshot.window.as_ref().unwrap().id, "0xabc");
    }

    #[test]
    fn unregistering_window_endpoint_also_releases_its_menu_cache() {
        let (provider, _) = provider_with_seeded_cache();
        assert!(provider.unregister_endpoint("0xabc").unwrap());
        assert!(!provider.caches.lock().unwrap().contains_key("0xabc"));
    }

    #[test]
    fn dynamically_registered_endpoint_can_start_and_stop_its_signal_monitor() {
        let provider = DbusMenuProvider::new();
        provider.register_endpoint("0xabc", endpoint()).unwrap();
        let monitor = provider
            .start_signal_monitor_for_window("0xabc", Arc::new(|_, _| {}))
            .unwrap()
            .unwrap();
        drop(monitor);
    }

    #[test]
    fn application_endpoint_is_used_when_no_window_specific_binding_exists() {
        let provider = DbusMenuProvider::new();
        provider
            .register_application_endpoint("org.example.App", endpoint())
            .unwrap();
        assert_eq!(
            provider.endpoint_entry(&application_window()).unwrap().1,
            endpoint()
        );
        assert!(
            provider
                .unregister_application_endpoint("org.example.App")
                .unwrap()
        );
    }

    #[test]
    fn window_specific_endpoint_overrides_application_mapping() {
        let provider = DbusMenuProvider::new();
        provider
            .register_application_endpoint("org.example.App", endpoint())
            .unwrap();
        let mut window_endpoint = endpoint();
        window_endpoint.destination = "org.example.Window".into();
        provider
            .register_endpoint("0xabc", window_endpoint)
            .unwrap();
        assert_eq!(
            provider
                .endpoint_entry(&application_window())
                .unwrap()
                .1
                .destination,
            "org.example.Window"
        );
    }

    #[test]
    fn application_id_is_filled_from_the_configuration_key_when_missing() {
        let provider = DbusMenuProvider::new();
        let mut configured = endpoint();
        configured.application_id = None;
        provider
            .register_application_endpoint("org.example.App", configured)
            .unwrap();
        assert_eq!(
            provider
                .endpoint_entry(&application_window())
                .unwrap()
                .1
                .application_id
                .as_deref(),
            Some("org.example.App")
        );
    }

    #[test]
    fn signal_monitors_stop_and_join_cleanly() {
        let provider = DbusMenuProvider::new();
        provider
            .register_application_endpoint("org.example.App", endpoint())
            .unwrap();
        let monitors = provider.start_signal_monitors(Arc::new(|_, _| {})).unwrap();
        thread::sleep(Duration::from_millis(50));
        drop(monitors);
    }

    #[test]
    fn endpoint_key_prefers_window_binding_then_application_binding() {
        let provider = DbusMenuProvider::new();
        provider
            .register_application_endpoint("org.example.App", endpoint())
            .unwrap();
        assert_eq!(
            provider.endpoint_key(&application_window()).unwrap(),
            Some("app:org.example.App".into())
        );

        let mut window_endpoint = endpoint();
        window_endpoint.destination = "org.example.Window".into();
        provider
            .register_endpoint("0xabc", window_endpoint)
            .unwrap();
        assert_eq!(
            provider.endpoint_key(&application_window()).unwrap(),
            Some("0xabc".into())
        );
    }

    #[test]
    fn endpoint_registry_rejects_empty_and_duplicate_bindings() {
        let provider = DbusMenuProvider::new();
        assert!(provider.register_endpoint("window-1", endpoint()).is_ok());
        assert_eq!(provider.endpoint_count().unwrap(), 1);
        let mut malformed = endpoint();
        malformed.destination = "not a bus name".into();
        assert!(provider.register_endpoint("window-2", malformed).is_err());
        let mut malformed = endpoint();
        malformed.object_path = "relative/path".into();
        assert!(provider.register_endpoint("window-3", malformed).is_err());
        assert!(provider.register_endpoint("window-1", endpoint()).is_err());
        assert!(
            provider
                .register_endpoint(
                    "",
                    DbusMenuEndpoint {
                        destination: String::new(),
                        object_path: String::new(),
                        application_id: None,
                        application_name: None,
                    }
                )
                .is_err()
        );
        assert!(provider.unregister_endpoint("window-1").unwrap());
        assert_eq!(provider.endpoint_count().unwrap(), 0);
    }
}
