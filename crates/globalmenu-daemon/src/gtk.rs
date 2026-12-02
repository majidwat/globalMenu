//! GTK exported-menu provider adapter for the daemon.
//!
//! Endpoints are injected by a future registrar/discovery component. The
//! adapter never guesses object paths from process names or window titles.

use crate::{MenuProvider, endpoint::validate_gtk_endpoints};
use globalmenu_core::{
    ActionRef, MenuItem, MenuItemKind, MenuSnapshot, WindowIdentity,
    identity::WindowAssociation,
    provider_error::{ProviderError, ProviderErrorKind},
};
use globalmenu_gtk_provider::{
    GtkActionMetadata, GtkMenuEntry, apply_action_metadata, normalize_menu,
    protocol::{GtkAttribute, GtkMenuTransport, GtkWireMenu},
    zbus_actions::{ZbusConnection, ZbusGtkActionsTransport, decode_changed},
    zbus_transport::{ZbusGtkMenuTransport, apply_menu_changes, decode_menu_changed},
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io::{Error as IoError, ErrorKind},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};
use zbus::zvariant::{OwnedValue, Value as ZValue};

/// Verified GTK menu/action object paths associated with one tracked window.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GtkEndpoint {
    pub menu_destination: String,
    pub menu_object_path: String,
    pub actions_destination: String,
    pub app_actions_object_path: String,
    pub window_actions_object_path: Option<String>,
    pub root_group: u32,
    pub root_menu: u32,
    pub application_id: Option<String>,
    pub application_name: Option<String>,
}

/// A reconnecting GTK action-change monitor with explicit shutdown.
pub struct GtkSignalMonitor {
    stop: Arc<AtomicBool>,
    connection: Arc<Mutex<Option<ZbusConnection>>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Drop for GtkSignalMonitor {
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

/// Provider for GTK's org.gtk.Menus and org.gtk.Actions interfaces.
#[derive(Default)]
pub struct GtkProvider {
    endpoints: RwLock<BTreeMap<String, GtkEndpoint>>,
    menu_cache: Arc<RwLock<BTreeMap<String, Vec<GtkWireMenu>>>>,
}

impl GtkProvider {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_endpoint(
        &self,
        window_id: impl Into<String>,
        endpoint: GtkEndpoint,
    ) -> Result<(), String> {
        let window_id = window_id.into();
        if window_id.trim().is_empty() {
            return Err("window ID must not be empty".into());
        }
        validate_gtk_endpoints(
            &endpoint.menu_destination,
            &endpoint.menu_object_path,
            &endpoint.actions_destination,
            &endpoint.app_actions_object_path,
            endpoint.window_actions_object_path.as_deref(),
        )?;
        let mut endpoints = self
            .endpoints
            .write()
            .map_err(|_| "GTK endpoint registry lock is poisoned".to_owned())?;
        if endpoints.contains_key(&window_id) {
            return Err(format!(
                "GTK endpoint for window {window_id} is already registered"
            ));
        }
        endpoints.insert(window_id, endpoint);
        Ok(())
    }

    /// Register a verified endpoint for every window whose compositor app ID matches.
    pub fn register_application_endpoint(
        &self,
        application_id: impl Into<String>,
        endpoint: GtkEndpoint,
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
            .map_err(|_| "GTK endpoint registry lock is poisoned".to_owned())?
            .remove(window_id)
            .is_some();
        self.menu_cache
            .write()
            .map_err(|_| "GTK menu cache lock is poisoned".to_owned())?
            .remove(window_id);
        Ok(removed)
    }

    /// Resolve the exact configured endpoint key used by a tracked window.
    pub fn endpoint_key(&self, window: &WindowAssociation) -> Result<Option<String>, String> {
        let endpoints = self
            .endpoints
            .read()
            .map_err(|_| "GTK endpoint registry lock is poisoned".to_owned())?;
        if endpoints.contains_key(&window.window.value) {
            return Ok(Some(window.window.value.clone()));
        }
        let application_key = window
            .application
            .as_ref()
            .map(|application| format!("app:{}", application.value));
        Ok(application_key.filter(|key| endpoints.contains_key(key)))
    }

    /// Start reconnecting monitors for configured app/window GTK action groups.
    pub fn start_signal_monitors(
        &self,
        on_changed: Arc<dyn Fn(String) + Send + Sync>,
    ) -> Result<Vec<GtkSignalMonitor>, String> {
        let endpoints = self
            .endpoints
            .read()
            .map_err(|_| "GTK endpoint registry lock is poisoned".to_owned())?
            .iter()
            .map(|(key, endpoint)| (key.clone(), endpoint.clone()))
            .collect::<Vec<_>>();
        Self::start_signal_monitors_for_endpoints(
            endpoints,
            on_changed,
            Arc::clone(&self.menu_cache),
        )
    }

    /// Start reconnecting signal monitors for one dynamically discovered window.
    pub fn start_signal_monitors_for_endpoint(
        &self,
        key: &str,
        on_changed: Arc<dyn Fn(String) + Send + Sync>,
    ) -> Result<Vec<GtkSignalMonitor>, String> {
        let endpoint = self
            .endpoints
            .read()
            .map_err(|_| "GTK endpoint registry lock is poisoned".to_owned())?
            .get(key)
            .cloned()
            .ok_or_else(|| format!("GTK endpoint {key} is not registered"))?;
        Self::start_signal_monitors_for_endpoints(
            vec![(key.to_owned(), endpoint)],
            on_changed,
            Arc::clone(&self.menu_cache),
        )
    }

    fn start_signal_monitors_for_endpoints(
        endpoints: Vec<(String, GtkEndpoint)>,
        on_changed: Arc<dyn Fn(String) + Send + Sync>,
        menu_cache: Arc<RwLock<BTreeMap<String, Vec<GtkWireMenu>>>>,
    ) -> Result<Vec<GtkSignalMonitor>, String> {
        let mut monitors = Vec::new();

        for (key, endpoint) in endpoints {
            let mut groups = vec![(
                "app".to_owned(),
                endpoint.actions_destination.clone(),
                endpoint.app_actions_object_path.clone(),
            )];
            if let Some(path) = endpoint.window_actions_object_path.clone() {
                let candidate = (
                    "window".to_owned(),
                    endpoint.actions_destination.clone(),
                    path,
                );
                if !groups.iter().any(|(_, destination, object_path)| {
                    destination == &candidate.1 && object_path == &candidate.2
                }) {
                    groups.push(candidate);
                }
            }

            for (group_name, destination, object_path) in groups {
                let on_changed = Arc::clone(&on_changed);
                let stop = Arc::new(AtomicBool::new(false));
                let connection = Arc::new(Mutex::new(None));
                let thread_stop = Arc::clone(&stop);
                let thread_connection = Arc::clone(&connection);
                let thread_name = format!("gtk-actions-{}-{group_name}", key.replace(':', "-"));
                let callback_key = key.clone();
                let monitor_thread = thread::Builder::new()
                    .name(thread_name)
                    .spawn(move || {
                        let mut retry_delay = Duration::from_secs(2);
                        loop {
                            if thread_stop.load(Ordering::Acquire) {
                                break;
                            }
                            let mut stream_connected = false;
                            match ZbusGtkActionsTransport::session(
                                destination.clone(),
                                object_path.clone(),
                            ) {
                                Ok(transport) => {
                                    if thread_stop.load(Ordering::Acquire) {
                                        break;
                                    }
                                    if let Ok(mut active) = thread_connection.lock() {
                                        *active = Some(transport.connection_handle());
                                    }
                                    match transport.receive_changed() {
                                        Ok(signals) => {
                                            stream_connected = true;
                                            retry_delay = Duration::from_secs(2);
                                            for message in signals {
                                                if thread_stop.load(Ordering::Acquire) {
                                                    break;
                                                }
                                                match decode_changed(&message) {
                                                    Ok(_) => on_changed(callback_key.clone()),
                                                    Err(error) => {
                                                        eprintln!("GTK action signal decode failed for {callback_key}: {error}");
                                                    }
                                                }
                                            }
                                        }
                                        Err(error) => {
                                            eprintln!("GTK action signal subscription failed for {callback_key}: {error}");
                                        }
                                    }
                                }
                                Err(error) => {
                                    eprintln!("GTK action signal connection failed for {callback_key}: {error}");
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
                                retry_delay =
                                    retry_delay.saturating_mul(2).min(Duration::from_secs(30));
                            }
                        }
                    })
                    .map_err(|error| error.to_string())?;
                monitors.push(GtkSignalMonitor {
                    stop,
                    connection,
                    thread: Some(monitor_thread),
                });
            }

            let menu_destination = endpoint.menu_destination.clone();
            let menu_object_path = endpoint.menu_object_path.clone();
            let root_group = endpoint.root_group;
            let on_changed = Arc::clone(&on_changed);
            let stop = Arc::new(AtomicBool::new(false));
            let connection = Arc::new(Mutex::new(None));
            let thread_stop = Arc::clone(&stop);
            let thread_connection = Arc::clone(&connection);
            let thread_name = format!("gtk-menus-{}", key.replace(':', "-"));
            let callback_key = key.clone();
            let thread_menu_cache = Arc::clone(&menu_cache);
            let monitor_thread = thread::Builder::new()
                .name(thread_name)
                .spawn(move || {
                    let mut retry_delay = Duration::from_secs(2);
                    loop {
                        if thread_stop.load(Ordering::Acquire) {
                            break;
                        }
                        let mut stream_connected = false;
                        match ZbusGtkMenuTransport::session(
                            menu_destination.clone(),
                            menu_object_path.clone(),
                        ) {
                            Ok(mut transport) => {
                                if thread_stop.load(Ordering::Acquire) {
                                    break;
                                }
                                if let Ok(mut active) = thread_connection.lock() {
                                    *active = Some(transport.connection_handle());
                                }
                                // Subscribe before Start to avoid missing changes during setup.
                                match transport.receive_changed() {
                                    Ok(signals) => {
                                        let (start_result, mut started) =
                                            Self::start_linked_groups(&mut transport, root_group);
                                        match start_result {
                                            Ok(mut menus) => {
                                                if let Ok(mut cache) =
                                                    thread_menu_cache.write()
                                                {
                                                    cache.insert(
                                                        callback_key.clone(),
                                                        menus.clone(),
                                                    );
                                                }
                                                stream_connected = true;
                                                retry_delay = Duration::from_secs(2);
                                                for message in signals {
                                                    if thread_stop.load(Ordering::Acquire) {
                                                        break;
                                                    }
                                                    match decode_menu_changed(&message) {
                                                        Ok(changes) => {
                                                            let mut updated = menus.clone();
                                                            let applied = apply_menu_changes(
                                                                &mut updated,
                                                                changes,
                                                            )
                                                            .and_then(|()| {
                                                                Self::start_additional_linked_groups(
                                                                    &mut transport,
                                                                    &mut updated,
                                                                    &mut started,
                                                                )
                                                            })
                                                            .and_then(|()| {
                                                                let required = Self::end_unlinked_groups(
                                                                    &mut transport,
                                                                    &updated,
                                                                    root_group,
                                                                    &mut started,
                                                                )?;
                                                                updated.retain(|menu| required.contains(&menu.group));
                                                                Ok(())
                                                            })
                                                            .is_ok();
                                                            if !applied {
                                                                if let Ok(mut cache) =
                                                                    thread_menu_cache.write()
                                                                {
                                                                    cache.remove(&callback_key);
                                                                }
                                                                on_changed(callback_key.clone());
                                                                stream_connected = false;
                                                                break;
                                                            }
                                                            menus = updated;
                                                            if let Ok(mut cache) =
                                                                thread_menu_cache.write()
                                                            {
                                                                cache.insert(
                                                                    callback_key.clone(),
                                                                    menus.clone(),
                                                                );
                                                            }
                                                            on_changed(callback_key.clone());
                                                        }
                                                        Err(error) => {
                                                            if let Ok(mut cache) =
                                                                thread_menu_cache.write()
                                                            {
                                                                cache.remove(&callback_key);
                                                            }
                                                            eprintln!(
                                                                "GTK menu signal decode failed for {callback_key}: {error}"
                                                            );
                                                            on_changed(callback_key.clone());
                                                            stream_connected = false;
                                                            break;
                                                        }
                                                    }
                                                }
                                            }
                                            Err(error) => {
                                                eprintln!(
                                                    "GTK menu subscription Start failed for {callback_key}: {error}"
                                                );
                                            }
                                        }
                                        let groups = started.into_iter().collect::<Vec<_>>();
                                        if !groups.is_empty()
                                            && let Err(error) = transport.end(&groups)
                                        {
                                            eprintln!(
                                                "GTK menu subscription End failed for {callback_key}: {error}"
                                            );
                                        }
                                    }
                                    Err(error) => {
                                        eprintln!(
                                            "GTK menu signal subscription failed for {callback_key}: {error}"
                                        );
                                    }
                                }
                            }
                            Err(error) => {
                                eprintln!(
                                    "GTK menu signal connection failed for {callback_key}: {error}"
                                );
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
                            retry_delay =
                                retry_delay.saturating_mul(2).min(Duration::from_secs(30));
                        }
                    }
                })
                .map_err(|error| error.to_string())?;
            monitors.push(GtkSignalMonitor {
                stop,
                connection,
                thread: Some(monitor_thread),
            });
        }
        Ok(monitors)
    }

    fn endpoint(&self, window: &WindowAssociation) -> Result<GtkEndpoint, ProviderError> {
        let endpoints = self.endpoints.read().map_err(|_| {
            Self::error(
                ProviderErrorKind::Internal,
                "GTK endpoint registry lock is poisoned",
            )
        })?;
        let application_key = window
            .application
            .as_ref()
            .map(|application| format!("app:{}", application.value));
        endpoints
            .get(&window.window.value)
            .or_else(|| application_key.as_ref().and_then(|key| endpoints.get(key)))
            .cloned()
            .ok_or_else(|| {
                Self::error(
                    ProviderErrorKind::StaleTarget,
                    "No verified GTK endpoint is registered for this window or application ID",
                )
            })
    }

    fn find_item<'a>(items: &'a [MenuItem], item_id: &str) -> Option<&'a MenuItem> {
        items.iter().find_map(|item| {
            if item.id == item_id {
                Some(item)
            } else {
                Self::find_item(&item.children, item_id)
            }
        })
    }

    fn start_additional_linked_groups<T>(
        transport: &mut T,
        menus: &mut Vec<GtkWireMenu>,
        started: &mut BTreeSet<u32>,
    ) -> Result<(), String>
    where
        T: GtkMenuTransport,
        T::Error: std::fmt::Display,
    {
        let mut queue = VecDeque::new();
        for menu in menus.iter() {
            for item in &menu.items {
                for attribute in item.attributes.values() {
                    if let GtkAttribute::Link { group, .. } = attribute
                        && !started.contains(group)
                    {
                        queue.push_back(*group);
                    }
                }
            }
        }
        let mut known_menus = menus
            .iter()
            .map(|menu| (menu.group, menu.id))
            .collect::<BTreeSet<_>>();

        while let Some(group) = queue.pop_front() {
            if started.contains(&group) {
                continue;
            }
            let records = transport.start(&[group]).map_err(|error| {
                format!("could not subscribe to GTK menu group {group}: {error}")
            })?;
            started.insert(group);
            for menu in &records {
                for item in &menu.items {
                    for attribute in item.attributes.values() {
                        if let GtkAttribute::Link { group, .. } = attribute
                            && !started.contains(group)
                        {
                            queue.push_back(*group);
                        }
                    }
                }
            }
            for menu in records {
                if known_menus.insert((menu.group, menu.id)) {
                    menus.push(menu);
                }
            }
        }
        Ok(())
    }

    fn end_unlinked_groups<T>(
        transport: &mut T,
        menus: &[GtkWireMenu],
        root_group: u32,
        started: &mut BTreeSet<u32>,
    ) -> Result<BTreeSet<u32>, String>
    where
        T: GtkMenuTransport,
        T::Error: std::fmt::Display,
    {
        let mut required = BTreeSet::from([root_group]);
        let mut queue = VecDeque::from([root_group]);
        while let Some(group) = queue.pop_front() {
            for menu in menus.iter().filter(|menu| menu.group == group) {
                for item in &menu.items {
                    for attribute in item.attributes.values() {
                        if let GtkAttribute::Link { group: linked, .. } = attribute
                            && required.insert(*linked)
                        {
                            queue.push_back(*linked);
                        }
                    }
                }
            }
        }

        let obsolete = started.difference(&required).copied().collect::<Vec<_>>();
        if !obsolete.is_empty() {
            transport
                .end(&obsolete)
                .map_err(|error| format!("could not unsubscribe GTK menu groups: {error}"))?;
            for group in &obsolete {
                started.remove(group);
            }
        }
        Ok(required)
    }

    fn find_entry<'a>(entries: &'a [GtkMenuEntry], item_id: &str) -> Option<&'a GtkMenuEntry> {
        entries.iter().find_map(|entry| {
            if entry.id == item_id {
                Some(entry)
            } else {
                Self::find_entry(&entry.children, item_id)
            }
        })
    }

    /// Drive the GTK submenu-action boolean state before reading the updated
    /// menu graph. GTK applications use this state transition to populate
    /// lazy menus (for example, live device or network lists).
    fn set_submenu_open(
        &self,
        endpoint: &GtkEndpoint,
        window: &WindowAssociation,
        item_id: &str,
        open: bool,
    ) -> Result<Option<MenuSnapshot>, ProviderError> {
        let key = self
            .endpoint_key(window)
            .map_err(|error| Self::error(ProviderErrorKind::Internal, error))?
            .ok_or_else(|| {
                Self::error(
                    ProviderErrorKind::StaleTarget,
                    "GTK endpoint key disappeared",
                )
            })?;
        let menus = self.menu_graph_for(&key, endpoint)?;
        let entries = globalmenu_gtk_provider::protocol::decode_menu_graph(
            &menus,
            endpoint.root_group,
            endpoint.root_menu,
        )
        .map_err(|error| Self::error(ProviderErrorKind::InvalidData, error.to_string()))?;
        let entry = Self::find_entry(&entries, item_id).ok_or_else(|| {
            Self::error(
                ProviderErrorKind::StaleTarget,
                "GTK submenu no longer exists",
            )
        })?;
        if entry.link != Some(globalmenu_gtk_provider::GtkLinkKind::Submenu) {
            return Err(Self::error(
                ProviderErrorKind::InvalidData,
                "GTK item is not a submenu",
            ));
        }

        if let Some(action) = entry.submenu_action.as_deref() {
            let (namespace, name) = action.split_once('.').ok_or_else(|| {
                Self::error(
                    ProviderErrorKind::InvalidData,
                    "GTK submenu-action must be namespace-qualified",
                )
            })?;
            let group = Self::action_group(endpoint, namespace)?;
            group.set_boolean_state(name, open).map_err(|error| {
                let kind = if error
                    .downcast_ref::<IoError>()
                    .is_some_and(|error| error.kind() == ErrorKind::InvalidInput)
                {
                    ProviderErrorKind::InvalidData
                } else {
                    ProviderErrorKind::Disconnected
                };
                Self::error(kind, error.to_string())
            })?;
            self.menu_cache
                .write()
                .map_err(|_| {
                    Self::error(
                        ProviderErrorKind::Internal,
                        "GTK menu cache lock is poisoned",
                    )
                })?
                .remove(&key);
        }

        self.fetch_snapshot(endpoint, window).map(Some)
    }

    fn error(kind: ProviderErrorKind, message: impl Into<String>) -> ProviderError {
        ProviderError::new("gtk_menus", kind, message)
    }

    fn menu_graph(endpoint: &GtkEndpoint) -> Result<Vec<GtkWireMenu>, ProviderError> {
        let mut transport = ZbusGtkMenuTransport::session(
            endpoint.menu_destination.clone(),
            endpoint.menu_object_path.clone(),
        )
        .map_err(|error| Self::error(ProviderErrorKind::Unavailable, error.to_string()))?;

        let (result, started) = Self::start_linked_groups(&mut transport, endpoint.root_group);
        let groups = started.into_iter().collect::<Vec<_>>();
        let end_result = if groups.is_empty() {
            Ok(())
        } else {
            transport.end(&groups)
        };

        let menus = result
            .map_err(|error| Self::error(ProviderErrorKind::Disconnected, error.to_string()))?;
        end_result
            .map_err(|error| Self::error(ProviderErrorKind::Disconnected, error.to_string()))?;
        Ok(menus)
    }

    fn start_linked_groups<T>(
        transport: &mut T,
        root_group: u32,
    ) -> (Result<Vec<GtkWireMenu>, T::Error>, BTreeSet<u32>)
    where
        T: GtkMenuTransport,
        T::Error: std::fmt::Display,
    {
        let mut queue = VecDeque::from([root_group]);
        let mut started = BTreeSet::new();
        let mut menu_keys = BTreeSet::new();
        let mut menus = Vec::new();

        while let Some(group) = queue.pop_front() {
            if started.contains(&group) {
                continue;
            }
            let records = match transport.start(&[group]) {
                Ok(records) => records,
                Err(error) => return (Err(error), started),
            };
            started.insert(group);
            for menu in &records {
                for item in &menu.items {
                    for attribute in item.attributes.values() {
                        if let GtkAttribute::Link { group, .. } = attribute
                            && !started.contains(group)
                        {
                            queue.push_back(*group);
                        }
                    }
                }
            }
            for menu in records {
                if menu_keys.insert((menu.group, menu.id)) {
                    menus.push(menu);
                }
            }
        }
        (Ok(menus), started)
    }

    fn action_metadata(
        endpoint: &GtkEndpoint,
    ) -> Result<BTreeMap<String, GtkActionMetadata>, ProviderError> {
        let mut metadata = BTreeMap::new();
        let app_path = Self::action_object_path(endpoint, "app")?;
        let app = ZbusGtkActionsTransport::session(
            endpoint.actions_destination.clone(),
            app_path,
        )
        .map_err(|error| Self::error(ProviderErrorKind::Unavailable, error.to_string()))?;
        for (name, description) in app
            .describe_all()
            .map_err(|error| Self::error(ProviderErrorKind::Disconnected, error.to_string()))?
        {
            metadata.insert(
                format!("app.{name}"),
                GtkActionMetadata {
                    enabled: description.enabled,
                    state: description
                        .state
                        .first()
                        .and_then(|value| bool::try_from(value.clone()).ok())
                        .map(Value::Bool),
                },
            );
        }

        if let Some(path) = endpoint.window_actions_object_path.as_ref() {
            let window = ZbusGtkActionsTransport::session(
                endpoint.actions_destination.clone(),
                path.clone(),
            )
            .map_err(|error| Self::error(ProviderErrorKind::Unavailable, error.to_string()))?;
            for (name, description) in window
                .describe_all()
                .map_err(|error| Self::error(ProviderErrorKind::Disconnected, error.to_string()))?
            {
                metadata.insert(
                    format!("win.{name}"),
                    GtkActionMetadata {
                        enabled: description.enabled,
                        state: description
                            .state
                            .first()
                            .and_then(|value| bool::try_from(value.clone()).ok())
                            .map(Value::Bool),
                    },
                );
            }
        }
        Ok(metadata)
    }

    fn menu_graph_for(
        &self,
        key: &str,
        endpoint: &GtkEndpoint,
    ) -> Result<Vec<GtkWireMenu>, ProviderError> {
        if let Some(menus) = self
            .menu_cache
            .read()
            .map_err(|_| {
                Self::error(
                    ProviderErrorKind::Internal,
                    "GTK menu cache lock is poisoned",
                )
            })?
            .get(key)
            .cloned()
        {
            return Ok(menus);
        }
        let menus = Self::menu_graph(endpoint)?;
        self.menu_cache
            .write()
            .map_err(|_| {
                Self::error(
                    ProviderErrorKind::Internal,
                    "GTK menu cache lock is poisoned",
                )
            })?
            .insert(key.to_owned(), menus.clone());
        Ok(menus)
    }

    fn fetch_snapshot(
        &self,
        endpoint: &GtkEndpoint,
        window: &WindowAssociation,
    ) -> Result<MenuSnapshot, ProviderError> {
        let key = self
            .endpoint_key(window)
            .map_err(|error| Self::error(ProviderErrorKind::Internal, error))?
            .ok_or_else(|| {
                Self::error(
                    ProviderErrorKind::StaleTarget,
                    "GTK endpoint key disappeared",
                )
            })?;
        let menus = self.menu_graph_for(&key, endpoint)?;
        let mut entries = globalmenu_gtk_provider::protocol::decode_menu_graph(
            &menus,
            endpoint.root_group,
            endpoint.root_menu,
        )
        .map_err(|error| Self::error(ProviderErrorKind::InvalidData, error.to_string()))?;
        let metadata = Self::action_metadata(endpoint)?;
        apply_action_metadata(&mut entries, &metadata);
        let mut snapshot = normalize_menu(
            endpoint.application_id.clone(),
            endpoint.application_name.clone(),
            &entries,
            endpoint.window_actions_object_path.is_some(),
        );
        snapshot.window = Some(WindowIdentity {
            tracker: window.window.tracker.clone(),
            id: window.window.value.clone(),
            title: window.title.clone(),
            activated: window.focused,
        });
        Ok(snapshot)
    }

    fn action_object_path<'a>(
        endpoint: &'a GtkEndpoint,
        namespace: &str,
    ) -> Result<&'a str, ProviderError> {
        match namespace {
            "app" if endpoint.application_id.as_deref() == Some("org.libreoffice") => endpoint
                .window_actions_object_path
                .as_deref()
                .or(Some(endpoint.app_actions_object_path.as_str()))
                .ok_or_else(|| {
                    Self::error(
                        ProviderErrorKind::Unsupported,
                        "LibreOffice GTK window action group is not registered",
                    )
                }),
            "app" => Ok(endpoint.app_actions_object_path.as_str()),
            "win" => endpoint.window_actions_object_path.as_deref().ok_or_else(|| {
                Self::error(
                    ProviderErrorKind::Unsupported,
                    "Window action group is not registered",
                )
            }),
            _ => Err(Self::error(
                ProviderErrorKind::Unsupported,
                "Unsupported GTK action namespace",
            )),
        }
    }

    fn action_group(
        endpoint: &GtkEndpoint,
        namespace: &str,
    ) -> Result<ZbusGtkActionsTransport, ProviderError> {
        let path = Self::action_object_path(endpoint, namespace)?;
        ZbusGtkActionsTransport::session(endpoint.actions_destination.clone(), path)
            .map_err(|error| Self::error(ProviderErrorKind::Unavailable, error.to_string()))
    }
}

fn gtk_action_target(signature: &str, target: &Value) -> Result<OwnedValue, ProviderError> {
    macro_rules! convert {
        ($value:expr) => {
            ZValue::new($value).try_into_owned().map_err(|error| {
                GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    format!("Could not encode GTK action target: {error}"),
                )
            })
        };
    }

    match signature {
        "s" => target
            .as_str()
            .map(|value| convert!(value.to_owned()))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK action target must be a string",
                ))
            }),
        "y" => target
            .as_u64()
            .and_then(|value| u8::try_from(value).ok())
            .map(|value| convert!(value))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK action target must be an unsigned 8-bit integer",
                ))
            }),
        "n" => target
            .as_i64()
            .and_then(|value| i16::try_from(value).ok())
            .map(|value| convert!(value))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK action target must be a signed 16-bit integer",
                ))
            }),
        "q" => target
            .as_u64()
            .and_then(|value| u16::try_from(value).ok())
            .map(|value| convert!(value))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK action target must be an unsigned 16-bit integer",
                ))
            }),
        "b" => target
            .as_bool()
            .map(|value| convert!(value))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK action target must be a boolean",
                ))
            }),
        "i" => target
            .as_i64()
            .and_then(|value| i32::try_from(value).ok())
            .map(|value| convert!(value))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK action target must be a signed 32-bit integer",
                ))
            }),
        "u" => target
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
            .map(|value| convert!(value))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK action target must be an unsigned 32-bit integer",
                ))
            }),
        "x" => target
            .as_i64()
            .map(|value| convert!(value))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK action target must be a signed 64-bit integer",
                ))
            }),
        "t" => target
            .as_u64()
            .map(|value| convert!(value))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK action target must be an unsigned 64-bit integer",
                ))
            }),
        "d" => target
            .as_f64()
            .map(|value| convert!(value))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK action target must be a floating-point number",
                ))
            }),
        "as" => target
            .as_array()
            .and_then(|values| {
                values
                    .iter()
                    .map(|value| value.as_str().map(str::to_owned))
                    .collect::<Option<Vec<_>>>()
            })
            .map(|values| convert!(values))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK target must be an array of strings",
                ))
            }),
        "ab" => target
            .as_array()
            .and_then(|values| {
                values
                    .iter()
                    .map(Value::as_bool)
                    .collect::<Option<Vec<_>>>()
            })
            .map(|values| convert!(values))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK target must be an array of booleans",
                ))
            }),
        "an" => target
            .as_array()
            .and_then(|values| {
                values
                    .iter()
                    .map(|value| value.as_i64().and_then(|n| i16::try_from(n).ok()))
                    .collect::<Option<Vec<_>>>()
            })
            .map(|values| convert!(values))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK target must be an array of signed 16-bit integers",
                ))
            }),
        "aq" => target
            .as_array()
            .and_then(|values| {
                values
                    .iter()
                    .map(|value| value.as_u64().and_then(|n| u16::try_from(n).ok()))
                    .collect::<Option<Vec<_>>>()
            })
            .map(|values| convert!(values))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK target must be an array of unsigned 16-bit integers",
                ))
            }),
        "ai" => target
            .as_array()
            .and_then(|values| {
                values
                    .iter()
                    .map(|value| value.as_i64().and_then(|n| i32::try_from(n).ok()))
                    .collect::<Option<Vec<_>>>()
            })
            .map(|values| convert!(values))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK target must be an array of signed 32-bit integers",
                ))
            }),
        "au" => target
            .as_array()
            .and_then(|values| {
                values
                    .iter()
                    .map(|value| value.as_u64().and_then(|n| u32::try_from(n).ok()))
                    .collect::<Option<Vec<_>>>()
            })
            .map(|values| convert!(values))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK target must be an array of unsigned 32-bit integers",
                ))
            }),
        "ax" => target
            .as_array()
            .and_then(|values| values.iter().map(Value::as_i64).collect::<Option<Vec<_>>>())
            .map(|values| convert!(values))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK target must be an array of signed 64-bit integers",
                ))
            }),
        "at" => target
            .as_array()
            .and_then(|values| values.iter().map(Value::as_u64).collect::<Option<Vec<_>>>())
            .map(|values| convert!(values))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK target must be an array of unsigned 64-bit integers",
                ))
            }),
        "ad" => target
            .as_array()
            .and_then(|values| values.iter().map(Value::as_f64).collect::<Option<Vec<_>>>())
            .map(|values| convert!(values))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK target must be an array of floating-point numbers",
                ))
            }),
        "ay" => target
            .as_array()
            .and_then(|values| {
                values
                    .iter()
                    .map(|value| value.as_u64().and_then(|n| u8::try_from(n).ok()))
                    .collect::<Option<Vec<_>>>()
            })
            .map(|values| convert!(values))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK target must be an array of bytes",
                ))
            }),
        "a{ss}" => target
            .as_object()
            .and_then(|values| {
                values
                    .iter()
                    .map(|(key, value)| value.as_str().map(|value| (key.clone(), value.to_owned())))
                    .collect::<Option<BTreeMap<_, _>>>()
            })
            .map(|values| {
                convert!(
                    values
                        .into_iter()
                        .collect::<std::collections::HashMap<_, _>>()
                )
            })
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK target must be a string-to-string dictionary",
                ))
            }),
        "a{si}" => target
            .as_object()
            .and_then(|values| {
                values
                    .iter()
                    .map(|(key, value)| {
                        value
                            .as_i64()
                            .and_then(|value| i32::try_from(value).ok())
                            .map(|value| (key.clone(), value))
                    })
                    .collect::<Option<BTreeMap<_, _>>>()
            })
            .map(|values| {
                convert!(
                    values
                        .into_iter()
                        .collect::<std::collections::HashMap<_, _>>()
                )
            })
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK target must be a string-to-int32 dictionary",
                ))
            }),
        "(ss)" => target
            .as_array()
            .filter(|values| values.len() == 2)
            .and_then(|values| {
                Some((
                    values[0].as_str()?.to_owned(),
                    values[1].as_str()?.to_owned(),
                ))
            })
            .map(|value| convert!(value))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK target must be a two-string tuple",
                ))
            }),
        "a{sb}" => target
            .as_object()
            .and_then(|values| {
                values
                    .iter()
                    .map(|(key, value)| value.as_bool().map(|value| (key.clone(), value)))
                    .collect::<Option<BTreeMap<_, _>>>()
            })
            .map(|values| {
                convert!(
                    values
                        .into_iter()
                        .collect::<std::collections::HashMap<_, _>>()
                )
            })
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK target must be a string-to-boolean dictionary",
                ))
            }),
        "(su)" => target
            .as_array()
            .filter(|values| values.len() == 2)
            .and_then(|values| {
                Some((
                    values[0].as_str()?.to_owned(),
                    u32::try_from(values[1].as_u64()?).ok()?,
                ))
            })
            .map(|value| convert!(value))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK target must be a string/uint32 tuple",
                ))
            }),
        "(ii)" => target
            .as_array()
            .filter(|values| values.len() == 2)
            .and_then(|values| {
                Some((
                    i32::try_from(values[0].as_i64()?).ok()?,
                    i32::try_from(values[1].as_i64()?).ok()?,
                ))
            })
            .map(|value| convert!(value))
            .unwrap_or_else(|| {
                Err(GtkProvider::error(
                    ProviderErrorKind::InvalidData,
                    "GTK target must be a two-int32 tuple",
                ))
            }),
        other => Err(GtkProvider::error(
            ProviderErrorKind::Unsupported,
            format!("GTK action parameter type '{other}' is not supported"),
        )),
    }
}

impl MenuProvider for GtkProvider {
    fn id(&self) -> &str {
        "gtk_menus"
    }

    fn menu_for_window(
        &self,
        window: &WindowAssociation,
    ) -> Result<Option<MenuSnapshot>, ProviderError> {
        let endpoint = match self.endpoint(window) {
            Ok(endpoint) => endpoint,
            Err(error) if error.kind == ProviderErrorKind::StaleTarget => return Ok(None),
            Err(error) => return Err(error),
        };
        self.fetch_snapshot(&endpoint, window).map(Some)
    }

    fn activate(
        &self,
        window: &WindowAssociation,
        action: &ActionRef,
    ) -> Result<(), ProviderError> {
        if action.provider != self.id() {
            return Err(Self::error(
                ProviderErrorKind::Unsupported,
                "Action reference belongs to a different provider",
            ));
        }
        let (namespace, name) = action.action_id.split_once('.').ok_or_else(|| {
            Self::error(
                ProviderErrorKind::InvalidData,
                "GTK action name must be namespace-qualified",
            )
        })?;
        let endpoint = self.endpoint(window)?;
        let group = Self::action_group(&endpoint, namespace)?;
        let description = group
            .describe(name)
            .map_err(|error| Self::error(ProviderErrorKind::Disconnected, error.to_string()))?;
        if !description.enabled {
            return Err(Self::error(
                ProviderErrorKind::PermissionDenied,
                "GTK action is no longer enabled",
            ));
        }
        let parameter = match (&description.parameter_type, &action.target) {
            (None, None) => None,
            (Some(signature), Some(target)) => Some(gtk_action_target(signature, target)?),
            (Some(_), None) => {
                return Err(Self::error(
                    ProviderErrorKind::InvalidData,
                    "GTK action requires a target parameter",
                ));
            }
            (None, Some(_)) => {
                return Err(Self::error(
                    ProviderErrorKind::InvalidData,
                    "GTK action does not accept a target parameter",
                ));
            }
        };
        group
            .activate(name, parameter, BTreeMap::<String, OwnedValue>::new())
            .map_err(|error| Self::error(ProviderErrorKind::Disconnected, error.to_string()))
    }

    fn open_submenu(
        &self,
        window: &WindowAssociation,
        item_id: &str,
    ) -> Result<Option<MenuSnapshot>, ProviderError> {
        if !item_id.starts_with("gtk:") {
            return Err(Self::error(
                ProviderErrorKind::InvalidData,
                "Invalid GTK menu item ID",
            ));
        }
        let endpoint = self.endpoint(window)?;
        let snapshot = self.fetch_snapshot(&endpoint, window)?;
        let item = Self::find_item(&snapshot.items, item_id).ok_or_else(|| {
            Self::error(
                ProviderErrorKind::StaleTarget,
                "GTK submenu no longer exists in the current menu",
            )
        })?;
        if item.kind != MenuItemKind::Submenu || !item.visible {
            return Err(Self::error(
                ProviderErrorKind::PermissionDenied,
                "GTK item is not a visible submenu",
            ));
        }
        self.set_submenu_open(&endpoint, window, item_id, true)
    }

    fn close_submenu(
        &self,
        window: &WindowAssociation,
        item_id: &str,
    ) -> Result<Option<MenuSnapshot>, ProviderError> {
        if !item_id.starts_with("gtk:") {
            return Err(Self::error(
                ProviderErrorKind::InvalidData,
                "Invalid GTK menu item ID",
            ));
        }
        let endpoint = self.endpoint(window)?;
        self.set_submenu_open(&endpoint, window, item_id, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use globalmenu_gtk_provider::protocol::GtkWireItem;

    fn endpoint() -> GtkEndpoint {
        GtkEndpoint {
            menu_destination: "org.example.App".into(),
            menu_object_path: "/org/example/Menus".into(),
            actions_destination: "org.example.App".into(),
            app_actions_object_path: "/org/example/Actions".into(),
            window_actions_object_path: Some("/org/example/WindowActions".into()),
            root_group: 0,
            root_menu: 0,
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

    struct MockGtkActions;

    #[zbus::interface(name = "org.gtk.Actions")]
    impl MockGtkActions {
        fn list(&self) -> Vec<String> {
            Vec::new()
        }

        fn describe_all(&self) -> BTreeMap<String, (bool, String, Vec<OwnedValue>)> {
            BTreeMap::new()
        }
    }

    type MockGtkMenuContent = Vec<(u32, u32, Vec<BTreeMap<String, OwnedValue>>)>;

    #[derive(Clone, Default)]
    struct MockGtkMenuCalls {
        started: Arc<Mutex<Vec<Vec<u32>>>>,
    }

    struct MockGtkMenus {
        calls: MockGtkMenuCalls,
    }

    #[zbus::interface(name = "org.gtk.Menus")]
    impl MockGtkMenus {
        fn start(&self, groups: Vec<u32>) -> MockGtkMenuContent {
            self.calls.started.lock().unwrap().push(groups.clone());
            if groups[0] == 0 {
                let label = ZValue::new("Open".to_owned()).try_into_owned().unwrap();
                let item = BTreeMap::from([("label".into(), label)]);
                vec![(0, 0, vec![item])]
            } else {
                let label = ZValue::new("Child".to_owned()).try_into_owned().unwrap();
                let item = BTreeMap::from([("label".into(), label)]);
                vec![(groups[0], 5, vec![item])]
            }
        }

        fn end(&self, _groups: Vec<u32>) {}
    }

    #[derive(Clone, Default)]
    struct DynamicSubmenuState {
        open: Arc<Mutex<bool>>,
        transitions: Arc<Mutex<Vec<bool>>>,
    }

    struct DynamicSubmenuActions {
        state: DynamicSubmenuState,
    }

    #[zbus::interface(name = "org.gtk.Actions")]
    impl DynamicSubmenuActions {
        fn list(&self) -> Vec<String> {
            vec!["populate".into()]
        }

        fn describe(&self, name: String) -> (bool, String, Vec<OwnedValue>) {
            if name == "populate" {
                let state = *self.state.open.lock().unwrap();
                (
                    true,
                    String::new(),
                    vec![ZValue::new(state).try_into_owned().unwrap()],
                )
            } else {
                (false, String::new(), Vec::new())
            }
        }

        fn describe_all(&self) -> BTreeMap<String, (bool, String, Vec<OwnedValue>)> {
            BTreeMap::from([("populate".into(), self.describe("populate".into()))])
        }

        fn set_state(
            &self,
            name: String,
            state: OwnedValue,
            _platform_data: BTreeMap<String, OwnedValue>,
        ) {
            if name == "populate" {
                let open = bool::try_from(state).unwrap();
                *self.state.open.lock().unwrap() = open;
                self.state.transitions.lock().unwrap().push(open);
            }
        }
    }

    struct DynamicSubmenuMenus {
        state: DynamicSubmenuState,
    }

    #[zbus::interface(name = "org.gtk.Menus")]
    impl DynamicSubmenuMenus {
        fn start(&self, groups: Vec<u32>) -> MockGtkMenuContent {
            let group = groups[0];
            let label = ZValue::new("Devices".to_owned()).try_into_owned().unwrap();
            let link = ZValue::new((group, 1_u32)).try_into_owned().unwrap();
            let action = ZValue::new("app.populate".to_owned())
                .try_into_owned()
                .unwrap();
            let mut root = BTreeMap::new();
            root.insert("label".into(), label);
            root.insert(":submenu".into(), link);
            root.insert("submenu-action".into(), action);

            let mut menus = vec![(group, 0, vec![root])];
            if *self.state.open.lock().unwrap() {
                let child_label = ZValue::new("USB device".to_owned())
                    .try_into_owned()
                    .unwrap();
                let child_action = ZValue::new("app.connect".to_owned())
                    .try_into_owned()
                    .unwrap();
                let mut child = BTreeMap::new();
                child.insert("label".into(), child_label);
                child.insert("action".into(), child_action);
                menus.push((group, 1, vec![child]));
            } else {
                menus.push((group, 1, Vec::new()));
            }
            menus
        }

        fn end(&self, _groups: Vec<u32>) {}
    }

    #[test]
    fn dynamic_submenu_action_is_set_true_on_open_and_false_on_close() {
        use zbus::blocking::connection::Builder;

        let state = DynamicSubmenuState::default();
        let service = Builder::session()
            .unwrap()
            .name("org.example.GlobalMenuGtkDynamicTest")
            .unwrap()
            .serve_at(
                "/org/example/Menus",
                DynamicSubmenuMenus {
                    state: state.clone(),
                },
            )
            .unwrap()
            .serve_at(
                "/org/example/Actions",
                DynamicSubmenuActions {
                    state: state.clone(),
                },
            )
            .unwrap()
            .build()
            .unwrap();

        let provider = GtkProvider::new();
        let mut configured = endpoint();
        configured.menu_destination = "org.example.GlobalMenuGtkDynamicTest".into();
        configured.menu_object_path = "/org/example/Menus".into();
        configured.actions_destination = "org.example.GlobalMenuGtkDynamicTest".into();
        configured.app_actions_object_path = "/org/example/Actions".into();
        configured.window_actions_object_path = None;
        provider
            .register_application_endpoint("org.example.App", configured)
            .unwrap();

        let window = application_window();
        let initial = provider.menu_for_window(&window).unwrap().unwrap();
        assert_eq!(initial.items[0].kind, MenuItemKind::Submenu);
        assert!(initial.items[0].enabled);
        assert!(initial.items[0].children.is_empty());

        let opened = provider
            .open_submenu(&window, "gtk:0:0:0")
            .unwrap()
            .unwrap();
        assert!(*state.open.lock().unwrap());
        assert_eq!(opened.items[0].children.len(), 1);
        assert_eq!(opened.items[0].children[0].label, "USB device");

        let closed = provider
            .close_submenu(&window, "gtk:0:0:0")
            .unwrap()
            .unwrap();
        assert!(!*state.open.lock().unwrap());
        assert!(closed.items[0].children.is_empty());
        assert_eq!(*state.transitions.lock().unwrap(), vec![true, false]);

        drop(service);
    }

    #[test]
    fn action_changed_signal_refreshes_matching_application_endpoint() {
        use std::sync::mpsc;
        use zbus::blocking::connection::Builder;

        let menu_calls = MockGtkMenuCalls::default();
        let service = Builder::session()
            .unwrap()
            .name("org.example.GlobalMenuGtkMonitorTest")
            .unwrap()
            .serve_at("/org/example/Actions", MockGtkActions)
            .unwrap()
            .serve_at(
                "/org/example/Menus",
                MockGtkMenus {
                    calls: menu_calls.clone(),
                },
            )
            .unwrap()
            .build()
            .unwrap();

        let provider = GtkProvider::new();
        let mut configured = endpoint();
        configured.menu_destination = "org.example.GlobalMenuGtkMonitorTest".into();
        configured.menu_object_path = "/org/example/Menus".into();
        configured.actions_destination = "org.example.GlobalMenuGtkMonitorTest".into();
        configured.app_actions_object_path = "/org/example/Actions".into();
        configured.window_actions_object_path = None;
        provider
            .register_application_endpoint("org.example.App", configured)
            .unwrap();

        let (sender, receiver) = mpsc::channel();
        let monitors = provider
            .start_signal_monitors(Arc::new(move |key| {
                let _ = sender.send(key);
            }))
            .unwrap();
        thread::sleep(Duration::from_millis(100));

        let removed = vec!["old_action".to_owned()];
        let enabled = BTreeMap::<String, bool>::new();
        let state = BTreeMap::<String, OwnedValue>::new();
        let descriptions = BTreeMap::<String, (bool, String, Vec<OwnedValue>)>::new();
        service
            .emit_signal(
                None::<&str>,
                "/org/example/Actions",
                "org.gtk.Actions",
                "Changed",
                &(removed, enabled, state, descriptions),
            )
            .unwrap();

        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(2)).unwrap(),
            "app:org.example.App"
        );

        let replacement_label = ZValue::new("Devices".to_owned()).try_into_owned().unwrap();
        let submenu_link = ZValue::new((1_u32, 5_u32)).try_into_owned().unwrap();
        let replacement_item: BTreeMap<String, OwnedValue> = BTreeMap::from([
            ("label".into(), replacement_label),
            (":submenu".into(), submenu_link),
        ]);
        let changes = vec![(0_u32, 0_u32, 0_u32, 1_u32, vec![replacement_item])];
        service
            .emit_signal(
                None::<&str>,
                "/org/example/Menus",
                "org.gtk.Menus",
                "Changed",
                &changes,
            )
            .unwrap();
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(2)).unwrap(),
            "app:org.example.App"
        );
        let updated = provider
            .menu_for_window(&application_window())
            .unwrap()
            .unwrap();
        assert_eq!(updated.items[0].label, "Devices");
        assert_eq!(updated.items[0].kind, MenuItemKind::Submenu);
        assert_eq!(updated.items[0].children[0].label, "Child");
        // The new linked group was subscribed once and the menu read used the updated cache.
        assert_eq!(*menu_calls.started.lock().unwrap(), vec![vec![0], vec![1]]);
        drop(monitors);
        drop(service);
    }

    #[test]
    fn libreoffice_application_and_window_actions_share_the_per_window_export() {
        let mut endpoint = endpoint();
        endpoint.application_id = Some("org.libreoffice".into());
        endpoint.app_actions_object_path = "/org/libreoffice".into();
        endpoint.window_actions_object_path =
            Some("/org/libreoffice/window/7340033".into());
        assert_eq!(
            GtkProvider::action_object_path(&endpoint, "app").unwrap(),
            "/org/libreoffice/window/7340033"
        );
        assert_eq!(
            GtkProvider::action_object_path(&endpoint, "win").unwrap(),
            "/org/libreoffice/window/7340033"
        );
    }

    #[test]
    fn regular_gtk_application_keeps_separate_action_group_paths() {
        let endpoint = endpoint();
        assert_eq!(
            GtkProvider::action_object_path(&endpoint, "app").unwrap(),
            "/org/example/Actions"
        );
        assert_eq!(
            GtkProvider::action_object_path(&endpoint, "win").unwrap(),
            "/org/example/WindowActions"
        );
    }

    #[test]
    fn encodes_common_gtk_action_target_signatures() {
        assert_eq!(
            String::try_from(gtk_action_target("s", &Value::String("doc".into())).unwrap())
                .unwrap(),
            "doc"
        );
        assert!(bool::try_from(gtk_action_target("b", &Value::Bool(true)).unwrap()).unwrap());
        assert_eq!(
            i32::try_from(gtk_action_target("i", &serde_json::json!(-12)).unwrap()).unwrap(),
            -12
        );
        assert_eq!(
            u32::try_from(gtk_action_target("u", &serde_json::json!(12)).unwrap()).unwrap(),
            12
        );
        assert_eq!(
            i64::try_from(gtk_action_target("x", &serde_json::json!(-5000000000_i64)).unwrap())
                .unwrap(),
            -5000000000_i64
        );
        assert_eq!(
            u64::try_from(gtk_action_target("t", &serde_json::json!(5000000000_u64)).unwrap())
                .unwrap(),
            5000000000_u64
        );
        assert_eq!(
            f64::try_from(gtk_action_target("d", &serde_json::json!(1.25)).unwrap()).unwrap(),
            1.25
        );
        assert!(gtk_action_target("as", &serde_json::json!(["one", "two"])).is_ok());
        assert!(gtk_action_target("ai", &serde_json::json!([-1, 2])).is_ok());
        assert!(gtk_action_target("a{ss}", &serde_json::json!({"key": "value"})).is_ok());
        assert!(gtk_action_target("(ii)", &serde_json::json!([1, 2])).is_ok());
        assert!(gtk_action_target("y", &serde_json::json!(255)).is_ok());
        assert!(gtk_action_target("n", &serde_json::json!(-32768)).is_ok());
        assert!(gtk_action_target("q", &serde_json::json!(65535)).is_ok());
        assert!(gtk_action_target("an", &serde_json::json!([-1, 2])).is_ok());
        assert!(gtk_action_target("aq", &serde_json::json!([1, 65535])).is_ok());
        assert!(gtk_action_target("a{sb}", &serde_json::json!({"visible": true})).is_ok());
        assert!(gtk_action_target("(su)", &serde_json::json!(["document", 3])).is_ok());
    }

    #[test]
    fn rejects_mismatched_and_unknown_gtk_action_target_signatures() {
        assert!(gtk_action_target("b", &Value::String("true".into())).is_err());
        assert!(gtk_action_target("i", &serde_json::json!(i64::MAX)).is_err());
        assert_eq!(
            gtk_action_target("as", &serde_json::json!([1, 2]))
                .unwrap_err()
                .kind,
            ProviderErrorKind::InvalidData
        );
        assert_eq!(
            gtk_action_target("unsupported", &Value::Null)
                .unwrap_err()
                .kind,
            ProviderErrorKind::Unsupported
        );
    }

    struct EndTrackingMenuTransport {
        ended: Vec<Vec<u32>>,
    }

    impl GtkMenuTransport for EndTrackingMenuTransport {
        type Error = String;

        fn start(&mut self, _groups: &[u32]) -> Result<Vec<GtkWireMenu>, Self::Error> {
            Ok(Vec::new())
        }

        fn end(&mut self, groups: &[u32]) -> Result<(), Self::Error> {
            self.ended.push(groups.to_vec());
            Ok(())
        }
    }

    #[test]
    fn removes_unlinked_gtk_menu_groups_and_ends_their_subscriptions() {
        let mut transport = EndTrackingMenuTransport { ended: Vec::new() };
        let mut started = BTreeSet::from([0, 2, 3]);
        let mut menus = vec![
            GtkWireMenu {
                group: 0,
                id: 0,
                items: Vec::new(),
            },
            GtkWireMenu {
                group: 2,
                id: 1,
                items: vec![GtkWireItem {
                    attributes: BTreeMap::from([(
                        ":submenu".into(),
                        GtkAttribute::Link { group: 3, menu: 1 },
                    )]),
                }],
            },
            GtkWireMenu {
                group: 3,
                id: 1,
                items: Vec::new(),
            },
        ];

        let required =
            GtkProvider::end_unlinked_groups(&mut transport, &menus, 0, &mut started).unwrap();
        menus.retain(|menu| required.contains(&menu.group));

        assert_eq!(transport.ended, vec![vec![2, 3]]);
        assert_eq!(started, BTreeSet::from([0]));
        assert_eq!(required, BTreeSet::from([0]));
        assert_eq!(menus.len(), 1);
        assert_eq!(menus[0].group, 0);
    }

    #[test]
    fn application_endpoint_is_used_when_no_window_specific_binding_exists() {
        let provider = GtkProvider::new();
        provider
            .register_application_endpoint("org.example.App", endpoint())
            .unwrap();
        assert_eq!(
            provider.endpoint(&application_window()).unwrap(),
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
        let provider = GtkProvider::new();
        provider
            .register_application_endpoint("org.example.App", endpoint())
            .unwrap();
        let mut window_endpoint = endpoint();
        window_endpoint.menu_destination = "org.example.Window".into();
        provider
            .register_endpoint("0xabc", window_endpoint)
            .unwrap();
        assert_eq!(
            provider
                .endpoint(&application_window())
                .unwrap()
                .menu_destination,
            "org.example.Window"
        );
    }

    #[test]
    fn application_id_is_filled_from_the_configuration_key_when_missing() {
        let provider = GtkProvider::new();
        let mut configured = endpoint();
        configured.application_id = None;
        provider
            .register_application_endpoint("org.example.App", configured)
            .unwrap();
        assert_eq!(
            provider
                .endpoint(&application_window())
                .unwrap()
                .application_id
                .as_deref(),
            Some("org.example.App")
        );
    }

    #[test]
    fn endpoint_registry_rejects_empty_and_duplicate_bindings() {
        let provider = GtkProvider::new();
        assert!(provider.register_endpoint("window-1", endpoint()).is_ok());
        assert!(provider.register_endpoint("window-1", endpoint()).is_err());
        assert!(provider.unregister_endpoint("window-1").unwrap());
    }
}
