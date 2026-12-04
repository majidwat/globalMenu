//! AT-SPI2 accessibility-tree menu provider.
//!
//! AT-SPI is deliberately a lower-priority source than GTK/GMenuModel and
//! DBusMenu. Accessibility trees are not guaranteed to expose every native
//! menu detail, so snapshots are always marked partial and never presented as
//! native-export menus.
use crate::MenuProvider;
use ::atspi::{AccessibilityConnection, Interface, State, proxy::accessible::ObjectRefExt};
use futures_util::StreamExt;
use globalmenu_core::{
    ActionRef, MODEL_SCHEMA_VERSION, MenuCompleteness, MenuItem, MenuItemKind, MenuProvenance,
    MenuSnapshot, MenuSource, ToggleState, WindowIdentity,
    identity::WindowAssociation,
    provider_error::{ProviderError, ProviderErrorKind},
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    future::Future,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AtspiRoleKind {
    MenuBar,
    Menu,
    MenuItem,
    CheckMenuItem,
    RadioMenuItem,
    Separator,
    Other,
}

fn atspi_role_kind(role: &str) -> AtspiRoleKind {
    match role
        .trim()
        .to_ascii_lowercase()
        .replace(['_', '-'], " ")
        .as_str()
    {
        "menu bar" | "menubar" => AtspiRoleKind::MenuBar,
        "menu" | "popup menu" | "popupmenu" => AtspiRoleKind::Menu,
        "menu item" | "menuitem" => AtspiRoleKind::MenuItem,
        "check menu item" | "checkmenuitem" => AtspiRoleKind::CheckMenuItem,
        "radio menu item" | "radiomenuitem" => AtspiRoleKind::RadioMenuItem,
        "separator" | "menu separator" => AtspiRoleKind::Separator,
        _ => AtspiRoleKind::Other,
    }
}

const MAX_DEPTH: usize = 10;
const MAX_NODES: usize = 750;
const EVENT_QUIET_PERIOD: Duration = Duration::from_millis(120);
const EVENT_MAX_BURST: Duration = Duration::from_millis(500);

fn next_event_flush(
    now: tokio::time::Instant,
    max_flush: tokio::time::Instant,
) -> tokio::time::Instant {
    (now + EVENT_QUIET_PERIOD).min(max_flush)
}

fn next_retry_delay(current: Duration) -> Duration {
    (current * 2).min(Duration::from_secs(30))
}

#[derive(Default)]
struct TraversalBudget {
    visited: usize,
}

impl TraversalBudget {
    fn take(&mut self, depth: usize) -> bool {
        if self.visited >= MAX_NODES || depth > MAX_DEPTH {
            return false;
        }
        self.visited += 1;
        true
    }

    fn can_descend(&self, depth: usize) -> bool {
        self.visited < MAX_NODES && depth < MAX_DEPTH
    }

    fn remaining_children(&self, pending: usize) -> usize {
        MAX_NODES.saturating_sub(self.visited.saturating_add(pending))
    }
}

#[derive(Clone, Debug)]
struct AccessibleRecord {
    parent: Option<usize>,
    bus_name: String,
    object_path: String,
    role: String,
    name: String,
    enabled: bool,
    visible: bool,
    checkable: bool,
    checked: bool,
    actions: Vec<::atspi::Action>,
}

fn error(kind: ProviderErrorKind, message: impl Into<String>) -> ProviderError {
    ProviderError::new("atspi", kind, message)
}

fn run_atspi<T>(
    future: impl Future<Output = Result<T, ProviderError>>,
) -> Result<T, ProviderError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| {
            error(
                ProviderErrorKind::Internal,
                format!("create AT-SPI runtime: {e}"),
            )
        })?;
    runtime.block_on(future)
}

fn run_atspi_bounded<T>(
    future: impl Future<Output = Result<T, ProviderError>>,
    timeout: Duration,
    operation: &str,
) -> Result<T, ProviderError> {
    run_atspi(async {
        tokio::time::timeout(timeout, future).await.map_err(|_| {
            error(
                ProviderErrorKind::Unavailable,
                format!("AT-SPI {operation} timed out after {timeout:?}"),
            )
        })?
    })
}

/// Reconnecting AT-SPI event stream. A tree/state/action event invalidates the
/// accessibility snapshot; the daemon callback refreshes only tracked windows.
pub struct AtspiEventMonitor {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    callback_thread: Option<JoinHandle<()>>,
}

impl AtspiEventMonitor {
    pub fn start(on_change: Arc<dyn Fn() + Send + Sync + 'static>) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        // Synchronous daemon callbacks may create their own Tokio runtimes.
        // Dispatch them on a plain worker thread, never inside this runtime.
        let (change_tx, change_rx) = mpsc::sync_channel::<()>(1);
        let callback_thread = thread::Builder::new()
            .name("globalmenu-atspi-callback".into())
            .spawn(move || {
                while change_rx.recv().is_ok() {
                    on_change();
                }
            })?;
        let thread = thread::Builder::new()
            .name("globalmenu-atspi-events".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        eprintln!("AT-SPI event runtime unavailable: {error}");
                        return;
                    }
                };
                runtime.block_on(async move {
                    let mut retry = Duration::from_secs(2);
                    while !thread_stop.load(Ordering::Acquire) {
                        let connection = tokio::select! {
                            _ = wait_for_stop(&thread_stop) => break,
                            result = AccessibilityConnection::new() => match result {
                                Ok(connection) => connection,
                                Err(error) => {
                                    eprintln!("AT-SPI event connection unavailable: {error}");
                                    wait_retry(&thread_stop, retry).await;
                                    retry = next_retry_delay(retry);
                                    continue;
                                }
                            }
                        };
                        let object_events = tokio::select! {
                            _ = wait_for_stop(&thread_stop) => break,
                            result = connection.register_event::<::atspi::events::ObjectEvents>() => result,
                        };
                        // Cache::Ready is only available in newer at-spi2-core
                        // releases (2.61.90+). Registering CacheEvents through the
                        // atspi crate also subscribes to that signal and fails against
                        // older, still-common registries. ObjectEvents provides the
                        // portable invalidation path; snapshots are re-read on those
                        // events and after every successful reconnection.
                        if let Err(error) = object_events {
                            eprintln!("AT-SPI event registration failed: {error}");
                            wait_retry(&thread_stop, retry).await;
                            retry = next_retry_delay(retry);
                            continue;
                        }
                        retry = Duration::from_secs(2);
                        // A fresh registry connection invalidates any cached accessibility
                        // snapshot just as surely as an Object/Cache event does. Notify the
                        // daemon after every successful (re)subscription so it re-discovers
                        // the focused application's current tree after registry restarts.
                        let _ = change_tx.try_send(());
                        let mut events = Box::pin(connection.event_stream());
                        while !thread_stop.load(Ordering::Acquire) {
                            tokio::select! {
                                _ = tokio::time::sleep(Duration::from_millis(150)) => {},
                                event = events.next() => match event {
                                    Some(Ok(_)) => {
                                        let burst_started = tokio::time::Instant::now();
                                        let max_flush = burst_started + EVENT_MAX_BURST;
                                        let mut quiet_until = next_event_flush(burst_started, max_flush);
                                        let mut stream_failed = false;
                                        loop {
                                            tokio::select! {
                                                _ = tokio::time::sleep_until(quiet_until) => break,
                                                next = events.next() => match next {
                                                    Some(Ok(_)) => {
                                                        quiet_until = next_event_flush(tokio::time::Instant::now(), max_flush);
                                                        if quiet_until >= max_flush {
                                                            break;
                                                        }
                                                    }
                                                    Some(Err(error)) => {
                                                        eprintln!("AT-SPI event stream disconnected: {error}");
                                                        stream_failed = true;
                                                        break;
                                                    }
                                                    None => {
                                                        stream_failed = true;
                                                        break;
                                                    }
                                                },
                                                _ = async {
                                                    while !thread_stop.load(Ordering::Acquire) {
                                                        tokio::time::sleep(Duration::from_millis(50)).await;
                                                    }
                                                } => break,
                                            }
                                        }
                                        if !thread_stop.load(Ordering::Acquire) {
                                            let _ = change_tx.try_send(());
                                        }
                                        if stream_failed {
                                            break;
                                        }
                                    }
                                    Some(Err(error)) => {
                                        eprintln!("AT-SPI event stream disconnected: {error}");
                                        break;
                                    }
                                    None => break,
                                }
                            }
                        }
                        drop(events);
                        if !thread_stop.load(Ordering::Acquire) {
                            // A broken peer may not answer deregistration; bound cleanup
                            // before retrying instead of pinning the monitor thread.
                            let _ = tokio::time::timeout(
                                Duration::from_secs(1),
                                connection.deregister_event::<::atspi::events::ObjectEvents>(),
                            )
                            .await;
                            let _ = tokio::time::timeout(
                                Duration::from_secs(1),
                                connection.deregister_event::<::atspi::events::CacheEvents>(),
                            )
                            .await;
                            wait_retry(&thread_stop, retry).await;
                            retry = next_retry_delay(retry);
                        }
                    }
                });
            })?;
        Ok(Self {
            stop,
            thread: Some(thread),
            callback_thread: Some(callback_thread),
        })
    }
}

impl Drop for AtspiEventMonitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if let Some(thread) = self.callback_thread.take() {
            let _ = thread.join();
        }
    }
}

async fn wait_for_stop(stop: &AtomicBool) {
    while !stop.load(Ordering::Acquire) {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn wait_retry(stop: &AtomicBool, duration: Duration) {
    tokio::select! {
        _ = tokio::time::sleep(duration) => {},
        _ = async { while !stop.load(Ordering::Acquire) { tokio::time::sleep(Duration::from_millis(100)).await; } } => {},
    }
}

async fn process_id(
    connection: &AccessibilityConnection,
    bus_name: &str,
) -> Result<u32, ProviderError> {
    let reply = connection
        .connection()
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "GetConnectionUnixProcessID",
            &(bus_name,),
        )
        .await
        .map_err(|e| {
            error(
                ProviderErrorKind::Unavailable,
                format!("resolve AT-SPI peer PID: {e}"),
            )
        })?;
    reply.body().deserialize::<u32>().map_err(|e| {
        error(
            ProviderErrorKind::InvalidData,
            format!("decode AT-SPI peer PID: {e}"),
        )
    })
}

async fn action_list(
    connection: &AccessibilityConnection,
    bus_name: &str,
    object_path: &str,
) -> Vec<::atspi::Action> {
    let Ok(reply) = connection
        .connection()
        .call_method(
            Some(bus_name),
            object_path,
            Some("org.a11y.atspi.Action"),
            "GetActions",
            &(),
        )
        .await
    else {
        return Vec::new();
    };
    reply
        .body()
        .deserialize::<Vec<::atspi::Action>>()
        .unwrap_or_default()
}

async fn snapshot_for_pid(
    window: &WindowAssociation,
) -> Result<Option<MenuSnapshot>, ProviderError> {
    let Some(pid) = window.pid else {
        return Ok(None);
    };
    let connection = AccessibilityConnection::new().await.map_err(|e| {
        error(
            ProviderErrorKind::Unavailable,
            format!("connect to AT-SPI registry: {e}"),
        )
    })?;
    let registry_root = connection
        .root_accessible_on_registry()
        .await
        .map_err(|e| {
            error(
                ProviderErrorKind::Unavailable,
                format!("read AT-SPI registry root: {e}"),
            )
        })?;
    let applications = registry_root.get_children().await.map_err(|e| {
        error(
            ProviderErrorKind::Unavailable,
            format!("enumerate AT-SPI applications: {e}"),
        )
    })?;

    let mut matched = None;
    for object_ref in applications {
        if object_ref.is_null() {
            continue;
        }
        let Some(bus_name) = object_ref.name_as_str() else {
            continue;
        };
        if process_id(&connection, bus_name).await.ok() == Some(pid) {
            matched = object_ref
                .into_accessible_proxy(connection.connection())
                .await
                .ok();
            if matched.is_some() {
                break;
            }
        }
    }
    let Some(application_root) = matched else {
        return Ok(None);
    };
    let application_name = application_root.name().await.unwrap_or_default();
    let mut records = Vec::<AccessibleRecord>::new();
    let root_children = application_root.get_children().await.map_err(|e| {
        error(
            ProviderErrorKind::Unavailable,
            format!("read application accessibility tree: {e}"),
        )
    })?;
    let mut stack = VecDeque::new();
    let mut visited_objects = HashSet::<(String, String)>::new();
    let mut budget = TraversalBudget::default();
    for object_ref in root_children.into_iter().take(MAX_NODES) {
        if object_ref.is_null() {
            continue;
        }
        let Some(bus_name) = object_ref.name_as_str() else {
            continue;
        };
        let bus_name = bus_name.to_owned();
        let object_path = object_ref.path_as_str().to_owned();
        if !visited_objects.insert((bus_name.clone(), object_path.clone())) {
            continue;
        }
        if let Ok(proxy) = object_ref
            .into_accessible_proxy(connection.connection())
            .await
        {
            stack.push_back((proxy, None, bus_name, object_path, 0usize));
        }
    }

    while let Some((accessible, parent, bus_name, object_path, depth)) = stack.pop_front() {
        if !budget.take(depth) {
            break;
        }
        let role = accessible
            .get_role()
            .await
            .map(|r| format!("{r:?}"))
            .unwrap_or_else(|_| "unknown".into());
        let name = accessible.name().await.unwrap_or_default();
        let state = accessible.get_state().await.unwrap_or_default();
        let has_action_interface = accessible
            .get_interfaces()
            .await
            .map(|set| set.contains(Interface::Action))
            .unwrap_or(false);
        let is_menu_role = matches!(
            atspi_role_kind(&role),
            AtspiRoleKind::MenuBar
                | AtspiRoleKind::Menu
                | AtspiRoleKind::MenuItem
                | AtspiRoleKind::CheckMenuItem
                | AtspiRoleKind::RadioMenuItem
                | AtspiRoleKind::Separator
        );
        let actions = if is_menu_role && has_action_interface {
            action_list(&connection, &bus_name, &object_path).await
        } else {
            Vec::new()
        };
        let index = records.len();
        records.push(AccessibleRecord {
            parent,
            bus_name,
            object_path,
            role,
            name,
            enabled: state.contains(State::Enabled) && state.contains(State::Sensitive),
            visible: state.contains(State::Visible) || state.contains(State::Showing),
            checkable: state.contains(State::Checkable),
            checked: state.contains(State::Checked),
            actions,
        });
        if !budget.can_descend(depth) {
            continue;
        }
        let Ok(children) = accessible.get_children().await else {
            continue;
        };
        let remaining = budget.remaining_children(stack.len());
        for child in children.into_iter().take(remaining).rev() {
            if child.is_null() {
                continue;
            }
            let Some(child_bus) = child.name_as_str() else {
                continue;
            };
            let child_bus = child_bus.to_owned();
            let child_path = child.path_as_str().to_owned();
            if !visited_objects.insert((child_bus.clone(), child_path.clone())) {
                continue;
            }
            if let Ok(proxy) = child.into_accessible_proxy(connection.connection()).await {
                stack.push_back((proxy, Some(index), child_bus, child_path, depth + 1));
            }
        }
    }

    let items = build_menu_items(&records, None);
    let note = if items.is_empty() {
        "The focused application is registered with AT-SPI, but no recognized menu roles were exposed.".to_owned()
    } else {
        "Reconstructed from AT-SPI roles and actions; some application menu details may not be exposed by its accessibility bridge.".to_owned()
    };
    Ok(Some(MenuSnapshot {
        schema_version: MODEL_SCHEMA_VERSION,
        application: globalmenu_core::ApplicationIdentity {
            app_id: window.application.as_ref().map(|a| a.value.clone()),
            name: if application_name.is_empty() {
                window.application.as_ref().map(|a| a.value.clone())
            } else {
                Some(application_name)
            },
            pid: Some(pid),
        },
        window: Some(WindowIdentity {
            tracker: window.window.tracker.clone(),
            id: window.window.value.clone(),
            title: window.title.clone(),
            activated: window.focused,
        }),
        source: MenuSource {
            provider: "atspi".into(),
            provenance: MenuProvenance::Accessibility,
            completeness: MenuCompleteness::Partial,
            note: Some(note),
        },
        captured_at_unix_ms: None,
        items,
    }))
}

fn accelerator_from_keybinding(value: &str) -> Option<String> {
    let parts: Vec<_> = value.split(';').map(str::trim).collect();
    let selected = if parts.len() >= 3 && !parts[2].is_empty() {
        parts[2]
    } else if parts.len() >= 2 && !parts[1].is_empty() {
        parts[1]
    } else {
        parts.first().copied().unwrap_or_default()
    };
    (!selected.is_empty()).then(|| selected.to_owned())
}

fn action_ref(record: &AccessibleRecord, preferred: &[&str]) -> Option<ActionRef> {
    let (index, native_action) = record.actions.iter().enumerate().find(|(_, action)| {
        preferred
            .iter()
            .any(|name| action.name.eq_ignore_ascii_case(name))
    })?;
    Some(ActionRef {
        provider: "atspi".into(),
        action_id: format!("{}|{}|{}", record.bus_name, record.object_path, index),
        target: Some(serde_json::json!({"expected_action_name": native_action.name})),
    })
}

fn submenu_action_ref(record: &AccessibleRecord) -> Option<ActionRef> {
    let mut action = action_ref(record, &["open", "show", "click", "activate", "press"])?;
    if let Some(close) = action_ref(record, &["close", "hide", "collapse"]) {
        let close_name = close
            .target
            .as_ref()
            .and_then(|target| target.get("expected_action_name"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let metadata = action.target.get_or_insert_with(|| serde_json::json!({}));
        metadata["close_action_id"] = serde_json::json!(close.action_id);
        metadata["close_action_name"] = serde_json::json!(close_name);
    }
    Some(action)
}

fn build_menu_items(records: &[AccessibleRecord], parent: Option<usize>) -> Vec<MenuItem> {
    let mut id_occurrences = HashMap::<String, usize>::new();
    build_menu_items_with_ids(records, parent, &mut id_occurrences)
}

fn build_menu_items_with_ids(
    records: &[AccessibleRecord],
    parent: Option<usize>,
    id_occurrences: &mut HashMap<String, usize>,
) -> Vec<MenuItem> {
    let mut result = Vec::new();
    for (index, record) in records
        .iter()
        .enumerate()
        .filter(|(_, r)| r.parent == parent)
    {
        let kind = atspi_role_kind(&record.role);
        let children = build_menu_items_with_ids(records, Some(index), id_occurrences);
        let parent_role = parent
            .and_then(|parent_index| records.get(parent_index))
            .map(|parent_record| atspi_role_kind(&parent_record.role));
        let menu_container_belongs_to_item = parent_role.is_some_and(|role| {
            matches!(
                role,
                AtspiRoleKind::MenuItem
                    | AtspiRoleKind::CheckMenuItem
                    | AtspiRoleKind::RadioMenuItem
            )
        });
        let is_top_level_menu = parent_role == Some(AtspiRoleKind::MenuBar);
        let mut item = match kind {
            AtspiRoleKind::MenuBar => {
                result.extend(children);
                continue;
            }
            // GTK/LibreOffice commonly exposes MenuItem("File") -> Menu("File")
            // -> MenuItem("Open"). The Menu node is only the popup container;
            // render its children under the clickable MenuItem instead of
            // displaying a duplicate title-only row.
            AtspiRoleKind::Menu if menu_container_belongs_to_item => {
                result.extend(children);
                continue;
            }
            AtspiRoleKind::Menu => MenuItem {
                id: format!("atspi:{}:{}", record.bus_name, record.object_path),
                kind: MenuItemKind::Submenu,
                label: record.name.clone(),
                enabled: record.enabled,
                visible: record.visible,
                accelerator: None,
                icon: None,
                toggle: ToggleState::None,
                action: submenu_action_ref(record),
                children,
            },
            AtspiRoleKind::MenuItem
            | AtspiRoleKind::CheckMenuItem
            | AtspiRoleKind::RadioMenuItem => {
                // A menu-bar entry is a submenu even when its popup
                // container is omitted from the collapsed accessibility tree.
                let submenu = !children.is_empty() || is_top_level_menu;
                let action = if submenu {
                    submenu_action_ref(record)
                } else {
                    action_ref(record, &["click", "activate", "press"])
                };
                let accelerator = action.as_ref().and_then(|_| {
                    record
                        .actions
                        .iter()
                        .find(|a| {
                            ["click", "activate", "press", "open", "show"]
                                .iter()
                                .any(|n| a.name.eq_ignore_ascii_case(n))
                        })
                        .and_then(|a| accelerator_from_keybinding(&a.keybinding))
                });
                MenuItem {
                    id: format!("atspi:{}:{}", record.bus_name, record.object_path),
                    kind: if submenu {
                        MenuItemKind::Submenu
                    } else if action.is_some() {
                        MenuItemKind::Action
                    } else {
                        MenuItemKind::Unknown
                    },
                    label: record.name.clone(),
                    enabled: record.enabled,
                    visible: record.visible,
                    accelerator,
                    icon: None,
                    toggle: if record.checkable && kind == AtspiRoleKind::RadioMenuItem {
                        ToggleState::Radio {
                            checked: record.checked,
                            group_id: None,
                        }
                    } else if record.checkable {
                        ToggleState::Check {
                            checked: record.checked,
                        }
                    } else {
                        ToggleState::None
                    },
                    action,
                    children,
                }
            }
            AtspiRoleKind::Separator => MenuItem {
                id: format!("atspi:{}:{}", record.bus_name, record.object_path),
                kind: MenuItemKind::Separator,
                label: String::new(),
                enabled: false,
                visible: record.visible,
                accelerator: None,
                icon: None,
                toggle: ToggleState::None,
                action: None,
                children: Vec::new(),
            },
            AtspiRoleKind::Other => {
                result.extend(children);
                continue;
            }
        };
        // Some accessibility bridges expose the same Accessible object more than
        // once in a single tree. Keep every occurrence renderable, but guarantee
        // globally unique model IDs so snapshot validation and menu lookup remain
        // deterministic. The action reference still targets the original AT-SPI
        // object, so activating a disambiguated occurrence invokes the same native
        // action safely.
        let occurrence = id_occurrences.entry(item.id.clone()).or_insert(0);
        if *occurrence > 0 {
            item.id = format!("{}#{}", item.id, occurrence);
        }
        *occurrence += 1;
        result.push(item);
    }
    result
}

fn has_visible_menu_children(item: &MenuItem) -> bool {
    item.children.iter().any(|child| {
        child.visible && (child.kind != MenuItemKind::Section || has_visible_menu_children(child))
    })
}

fn find_item<'a>(items: &'a [MenuItem], id: &str) -> Option<&'a MenuItem> {
    for item in items {
        if item.id == id {
            return Some(item);
        }
        if let Some(found) = find_item(&item.children, id) {
            return Some(found);
        }
    }
    None
}

fn parse_action_id(value: &str) -> Result<(&str, &str, i32), ProviderError> {
    let mut parts = value.splitn(3, '|');
    let bus = parts.next().unwrap_or_default();
    let path = parts.next().unwrap_or_default();
    let index = parts.next().and_then(|v| v.parse::<i32>().ok());
    if zbus::names::UniqueName::try_from(bus).is_err()
        || zbus::zvariant::ObjectPath::try_from(path).is_err()
        || index.is_none_or(|i| i < 0)
    {
        return Err(error(
            ProviderErrorKind::InvalidData,
            "malformed AT-SPI action reference",
        ));
    }
    Ok((bus, path, index.expect("checked above")))
}

fn validate_action_owner(expected_pid: u32, actual_pid: u32) -> Result<(), ProviderError> {
    if actual_pid != expected_pid {
        return Err(error(
            ProviderErrorKind::StaleTarget,
            "AT-SPI action owner no longer matches the focused application PID",
        ));
    }
    Ok(())
}

fn validate_action_index(index: i32, action_count: usize) -> Result<(), ProviderError> {
    if index < 0 || index as usize >= action_count {
        return Err(error(
            ProviderErrorKind::StaleTarget,
            "AT-SPI action index is no longer available",
        ));
    }
    Ok(())
}

fn validate_action_name(expected: Option<&str>, actual: &str) -> Result<(), ProviderError> {
    if expected.is_some_and(|name| name != actual) {
        return Err(error(
            ProviderErrorKind::StaleTarget,
            "AT-SPI action list changed; refusing to invoke a different action at the old index",
        ));
    }
    Ok(())
}

async fn activate_action(action: &ActionRef, expected_pid: u32) -> Result<(), ProviderError> {
    let (bus, path, index) = parse_action_id(&action.action_id)?;
    let connection = AccessibilityConnection::new().await.map_err(|e| {
        error(
            ProviderErrorKind::Unavailable,
            format!("connect to AT-SPI: {e}"),
        )
    })?;
    validate_action_owner(expected_pid, process_id(&connection, bus).await?)?;
    let actions = action_list(&connection, bus, path).await;
    validate_action_index(index, actions.len())?;
    let expected_name = action
        .target
        .as_ref()
        .and_then(|target| target.get("expected_action_name"))
        .and_then(Value::as_str);
    validate_action_name(expected_name, &actions[index as usize].name)?;
    let reply = connection
        .connection()
        .call_method(
            Some(bus),
            path,
            Some("org.a11y.atspi.Action"),
            "DoAction",
            &(index),
        )
        .await
        .map_err(|e| {
            error(
                ProviderErrorKind::Disconnected,
                format!("invoke AT-SPI action: {e}"),
            )
        })?;
    let performed = reply.body().deserialize::<bool>().map_err(|e| {
        error(
            ProviderErrorKind::InvalidData,
            format!("decode AT-SPI action result: {e}"),
        )
    })?;
    if !performed {
        return Err(error(
            ProviderErrorKind::Unsupported,
            "AT-SPI application declined the action",
        ));
    }
    Ok(())
}

#[derive(Default)]
pub struct AtspiProvider;

impl MenuProvider for AtspiProvider {
    fn id(&self) -> &str {
        "atspi"
    }

    fn menu_for_window(
        &self,
        window: &WindowAssociation,
    ) -> Result<Option<MenuSnapshot>, ProviderError> {
        // Tree traversal makes many D-Bus round trips; allow longer than one action,
        // but never let a stalled accessibility peer block the daemon indefinitely.
        run_atspi_bounded(
            snapshot_for_pid(window),
            Duration::from_secs(10),
            "menu snapshot",
        )
    }

    fn activate(
        &self,
        window: &WindowAssociation,
        action: &ActionRef,
    ) -> Result<(), ProviderError> {
        let pid = window.pid.ok_or_else(|| {
            error(
                ProviderErrorKind::StaleTarget,
                "focused window has no verified PID",
            )
        })?;
        if action.provider != "atspi" {
            return Err(error(
                ProviderErrorKind::InvalidData,
                "action belongs to another provider",
            ));
        }
        run_atspi_bounded(
            activate_action(action, pid),
            Duration::from_secs(5),
            "action activation",
        )
    }

    fn open_submenu(
        &self,
        window: &WindowAssociation,
        item_id: &str,
    ) -> Result<Option<MenuSnapshot>, ProviderError> {
        let snapshot = self.menu_for_window(window)?;
        let Some(snapshot) = snapshot else {
            return Ok(None);
        };
        let item = find_item(&snapshot.items, item_id).ok_or_else(|| {
            error(
                ProviderErrorKind::StaleTarget,
                "AT-SPI submenu no longer exists",
            )
        })?;
        if item.kind != MenuItemKind::Submenu {
            return Err(error(
                ProviderErrorKind::InvalidData,
                "requested AT-SPI item is not a submenu",
            ));
        }
        if let Some(action) = &item.action {
            self.activate(window, action)?;
        }

        // GTK/LibreOffice accessibility bridges may publish the menu children
        // only after the native submenu-open action has been processed by the
        // application's event loop. Re-read the live tree briefly instead of
        // returning the pre-expansion tree (which contains only the menu title).
        let mut latest = None;
        for attempt in 0..3 {
            if attempt > 0 {
                thread::sleep(Duration::from_millis(100));
            }
            let Some(updated) = self.menu_for_window(window)? else {
                continue;
            };
            let expanded =
                find_item(&updated.items, item_id).is_some_and(has_visible_menu_children);
            latest = Some(updated);
            if expanded {
                break;
            }
        }
        Ok(latest)
    }

    fn close_submenu(
        &self,
        window: &WindowAssociation,
        item_id: &str,
    ) -> Result<Option<MenuSnapshot>, ProviderError> {
        let snapshot = self.menu_for_window(window)?;
        let Some(snapshot) = snapshot else {
            return Ok(None);
        };
        let item = find_item(&snapshot.items, item_id).ok_or_else(|| {
            error(
                ProviderErrorKind::StaleTarget,
                "AT-SPI submenu no longer exists",
            )
        })?;
        if item.kind != MenuItemKind::Submenu {
            return Err(error(
                ProviderErrorKind::InvalidData,
                "requested AT-SPI item is not a submenu",
            ));
        }
        let close_action = item.action.as_ref().and_then(|action| {
            let target = action.target.as_ref()?;
            Some((
                target.get("close_action_id")?.as_str()?.to_owned(),
                target.get("close_action_name")?.as_str()?.to_owned(),
            ))
        });
        if let Some((action_id, expected_action_name)) = close_action {
            self.activate(
                window,
                &ActionRef {
                    provider: "atspi".into(),
                    action_id,
                    target: Some(serde_json::json!({"expected_action_name": expected_action_name})),
                },
            )?;
        }
        self.menu_for_window(window)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(role: &str, name: &str, parent: Option<usize>) -> AccessibleRecord {
        AccessibleRecord {
            parent,
            bus_name: ":1.42".into(),
            object_path: format!("/org/example/{}", name.replace(' ', "_")),
            role: role.into(),
            name: name.into(),
            enabled: true,
            visible: true,
            checkable: false,
            checked: false,
            actions: vec![::atspi::Action {
                name: "click".into(),
                description: String::new(),
                keybinding: "Ctrl+O".into(),
            }],
        }
    }

    #[test]
    fn duplicate_accessible_objects_receive_unique_menu_item_ids() {
        let records = vec![
            record("MenuBar", "Main", None),
            record("MenuItem", "File", Some(0)),
            record("MenuItem", "File", Some(0)),
        ];

        let items = build_menu_items(&records, None);
        assert_eq!(items.len(), 2);
        assert_ne!(items[0].id, items[1].id);
        assert!(items[1].id.ends_with("#1"));
        assert_eq!(
            items[0].action.as_ref().unwrap().action_id,
            items[1].action.as_ref().unwrap().action_id
        );
    }

    #[test]
    fn recognizes_camel_case_popup_menu_role() {
        assert_eq!(atspi_role_kind("PopupMenu"), AtspiRoleKind::Menu);
        assert_eq!(atspi_role_kind("MenuBar"), AtspiRoleKind::MenuBar);
        assert_eq!(
            atspi_role_kind("CheckMenuItem"),
            AtspiRoleKind::CheckMenuItem
        );
    }

    #[test]
    fn converts_accessibility_menu_tree_with_actions_and_shortcuts() {
        let records = vec![
            record("MenuBar", "Main", None),
            record("Menu", "File", Some(0)),
            record("MenuItem", "Open", Some(1)),
            record("Separator", "", Some(1)),
            record("MenuItem", "Save", Some(1)),
        ];
        let items = build_menu_items(&records, None);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, MenuItemKind::Submenu);
        assert_eq!(items[0].children.len(), 3);
        assert_eq!(items[0].children[0].kind, MenuItemKind::Action);
        assert_eq!(items[0].children[0].accelerator.as_deref(), Some("Ctrl+O"));
        assert_eq!(items[0].children[1].kind, MenuItemKind::Separator);
        assert_eq!(
            items[0].children[2].action.as_ref().unwrap().provider,
            "atspi"
        );
    }

    #[test]
    fn collapsed_menu_bar_entries_remain_openable_submenus() {
        let records = vec![
            record("MenuBar", "Main", None),
            record("MenuItem", "Window", Some(0)),
        ];
        let items = build_menu_items(&records, None);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label, "Window");
        assert_eq!(items[0].kind, MenuItemKind::Submenu);
        assert!(items[0].action.is_some());
    }

    #[test]
    fn menu_container_under_menu_item_is_flattened_into_its_parent() {
        let records = vec![
            record("MenuBar", "Main", None),
            record("MenuItem", "File", Some(0)),
            record("Menu", "File", Some(1)),
            record("MenuItem", "Open", Some(2)),
            record("MenuItem", "Save", Some(2)),
        ];
        let items = build_menu_items(&records, None);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label, "File");
        assert_eq!(items[0].kind, MenuItemKind::Submenu);
        assert_eq!(
            items[0]
                .children
                .iter()
                .map(|item| item.label.as_str())
                .collect::<Vec<_>>(),
            vec!["Open", "Save"]
        );
    }

    #[test]
    fn unknown_action_names_are_not_exposed_as_activatable_items() {
        let mut item = record("MenuItem", "Run", None);
        item.actions = vec![::atspi::Action {
            name: "vendor-private-command".into(),
            description: String::new(),
            keybinding: String::new(),
        }];
        let items = build_menu_items(&[item], None);
        assert_eq!(items[0].kind, MenuItemKind::Unknown);
        assert!(items[0].action.is_none());
    }

    #[test]
    fn disabled_and_inaccessible_actions_are_not_fabricated() {
        let mut disabled = record("MenuItem", "Disabled", None);
        disabled.enabled = false;
        disabled.actions.clear();
        let items = build_menu_items(&[disabled], None);
        assert_eq!(items[0].kind, MenuItemKind::Unknown);
        assert!(!items[0].enabled);
        assert!(items[0].action.is_none());
    }

    #[test]
    fn check_and_radio_menu_state_is_preserved() {
        let mut check = record("CheckMenuItem", "Show Toolbar", None);
        check.checkable = true;
        check.checked = true;
        let mut radio = record("RadioMenuItem", "Automatic", None);
        radio.checkable = true;
        radio.checked = false;
        let items = build_menu_items(&[check, radio], None);
        assert_eq!(items[0].toggle, ToggleState::Check { checked: true });
        assert_eq!(
            items[1].toggle,
            ToggleState::Radio {
                checked: false,
                group_id: None
            }
        );
    }

    #[test]
    fn atspi_keybinding_prefers_standalone_shortcut() {
        assert_eq!(
            accelerator_from_keybinding("N;Alt+F:N;Ctrl+O").as_deref(),
            Some("Ctrl+O")
        );
        assert_eq!(
            accelerator_from_keybinding("N;Alt+F:N;").as_deref(),
            Some("Alt+F:N")
        );
        assert_eq!(
            accelerator_from_keybinding("Ctrl+O").as_deref(),
            Some("Ctrl+O")
        );
        assert_eq!(accelerator_from_keybinding(";;").as_deref(), None);
    }

    #[test]
    fn submenu_retains_only_a_verified_close_action_as_opaque_metadata() {
        let mut submenu = record("Menu", "Tools", None);
        submenu.actions = vec![
            atspi::Action {
                name: "open".into(),
                description: String::new(),
                keybinding: String::new(),
            },
            atspi::Action {
                name: "close".into(),
                description: String::new(),
                keybinding: String::new(),
            },
        ];
        let action = submenu_action_ref(&submenu).unwrap();
        assert_eq!(action.action_id, ":1.42|/org/example/Tools|0");
        assert_eq!(
            action.target.as_ref().unwrap()["expected_action_name"],
            "open"
        );
        assert_eq!(
            action.target.as_ref().unwrap()["close_action_id"],
            ":1.42|/org/example/Tools|1"
        );
        assert_eq!(
            action.target.as_ref().unwrap()["close_action_name"],
            "close"
        );
    }

    #[test]
    fn submenu_uses_only_a_verified_open_action() {
        let mut submenu = record("Menu", "Tools", None);
        submenu.actions = vec![
            ::atspi::Action {
                name: "open".into(),
                description: String::new(),
                keybinding: String::new(),
            },
            ::atspi::Action {
                name: "close".into(),
                description: String::new(),
                keybinding: String::new(),
            },
        ];
        let items = build_menu_items(&[submenu], None);
        assert_eq!(items[0].kind, MenuItemKind::Submenu);
        assert!(items[0].action.as_ref().unwrap().action_id.ends_with("|0"));
    }

    #[test]
    fn activation_rejects_recycled_or_mismatched_application_pid() {
        assert!(validate_action_owner(4100, 4100).is_ok());
        let error = validate_action_owner(4100, 4200).unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::StaleTarget);
    }

    #[test]
    fn activation_rejects_reordered_action_names_at_a_valid_index() {
        assert!(validate_action_name(Some("click"), "click").is_ok());
        let error = validate_action_name(Some("click"), "open").unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::StaleTarget);
        assert!(validate_action_name(None, "vendor-action").is_ok());
    }

    #[test]
    fn activation_rejects_stale_action_indices() {
        assert!(validate_action_index(0, 1).is_ok());
        assert!(validate_action_index(1, 1).is_err());
        assert!(validate_action_index(-1, 1).is_err());
        assert!(validate_action_index(0, 0).is_err());
    }

    #[test]
    fn event_burst_debounce_has_quiet_period_and_hard_upper_bound() {
        let start = tokio::time::Instant::now();
        let max_flush = start + EVENT_MAX_BURST;
        assert_eq!(
            next_event_flush(start, max_flush),
            start + EVENT_QUIET_PERIOD
        );
        assert_eq!(
            next_event_flush(start + Duration::from_millis(450), max_flush),
            max_flush
        );
    }

    #[test]
    fn provider_requests_return_a_typed_error_when_the_deadline_expires() {
        let result = run_atspi_bounded(
            async {
                tokio::time::sleep(Duration::from_secs(1)).await;
                Ok::<(), ProviderError>(())
            },
            Duration::from_millis(10),
            "test request",
        );
        assert_eq!(result.unwrap_err().kind, ProviderErrorKind::Unavailable);
    }

    #[test]
    fn event_monitor_retry_backoff_is_exponential_and_bounded() {
        assert_eq!(
            next_retry_delay(Duration::from_secs(2)),
            Duration::from_secs(4)
        );
        assert_eq!(
            next_retry_delay(Duration::from_secs(16)),
            Duration::from_secs(30)
        );
        assert_eq!(
            next_retry_delay(Duration::from_secs(30)),
            Duration::from_secs(30)
        );
    }

    #[tokio::test]
    async fn event_monitor_retry_wait_is_cancelled_during_shutdown() {
        let stop = AtomicBool::new(true);
        tokio::time::timeout(
            Duration::from_millis(50),
            wait_retry(&stop, Duration::from_secs(30)),
        )
        .await
        .expect("shutdown must cancel the retry wait promptly");
    }

    #[test]
    fn traversal_budget_caps_nodes_depth_and_pending_children() {
        let mut budget = TraversalBudget::default();
        assert!(budget.take(0));
        assert!(budget.can_descend(0));
        assert_eq!(budget.remaining_children(0), MAX_NODES - 1);

        for _ in 1..MAX_NODES {
            assert!(budget.take(1));
        }
        assert!(!budget.take(1));
        assert!(!budget.can_descend(1));
        assert_eq!(budget.remaining_children(0), 0);

        let mut depth_budget = TraversalBudget::default();
        assert!(depth_budget.take(MAX_DEPTH));
        assert!(!depth_budget.can_descend(MAX_DEPTH));
        assert!(!depth_budget.take(MAX_DEPTH + 1));
    }

    #[test]
    fn traversal_budget_reserves_capacity_for_already_queued_nodes() {
        let mut budget = TraversalBudget::default();
        assert!(budget.take(0));
        assert_eq!(budget.remaining_children(10), MAX_NODES - 11);
        assert_eq!(budget.remaining_children(MAX_NODES), 0);
    }

    #[test]
    fn role_aliases_are_case_and_separator_insensitive() {
        assert_eq!(atspi_role_kind("MENU_BAR"), AtspiRoleKind::MenuBar);
        assert_eq!(atspi_role_kind("popup-menu"), AtspiRoleKind::Menu);
        assert_eq!(
            atspi_role_kind("CHECK_MENU_ITEM"),
            AtspiRoleKind::CheckMenuItem
        );
        assert_eq!(
            atspi_role_kind("radio-menu-item"),
            AtspiRoleKind::RadioMenuItem
        );
        assert_eq!(atspi_role_kind("menu separator"), AtspiRoleKind::Separator);
    }

    #[test]
    fn unrelated_accessible_containers_are_flattened() {
        let records = vec![
            record("Panel", "Toolbar", None),
            record("MenuItem", "Open", Some(0)),
        ];
        let items = build_menu_items(&records, None);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label, "Open");
        assert_eq!(items[0].kind, MenuItemKind::Action);
    }

    #[test]
    fn visibility_and_enabled_state_are_preserved_independently() {
        let mut hidden = record("MenuItem", "Hidden", None);
        hidden.visible = false;
        let mut insensitive = record("MenuItem", "Unavailable", None);
        insensitive.enabled = false;
        let items = build_menu_items(&[hidden, insensitive], None);
        assert!(!items[0].visible);
        assert!(items[0].enabled);
        assert!(items[1].visible);
        assert!(!items[1].enabled);
    }

    #[test]
    fn submenu_close_metadata_is_optional_and_never_guessed() {
        let mut submenu = record("Menu", "Recent", None);
        submenu.actions = vec![::atspi::Action {
            name: "open".into(),
            description: String::new(),
            keybinding: String::new(),
        }];
        let action = submenu_action_ref(&submenu).unwrap();
        let target = action.target.unwrap();
        assert_eq!(target["expected_action_name"], "open");
        assert!(target.get("close_action_id").is_none());
    }

    #[test]
    fn malformed_action_references_reject_empty_bus_and_path() {
        assert!(parse_action_id("|/menu/item|0").is_err());
        assert!(parse_action_id(":1.2||0").is_err());
        assert!(parse_action_id(":1.2|relative/path|0").is_err());
        assert!(parse_action_id(":invalid|/menu/item|0").is_err());
        assert!(parse_action_id(":1.2|/menu//item|0").is_err());
        assert!(parse_action_id(":1.2|/menu/item|not-an-index").is_err());
    }
}
