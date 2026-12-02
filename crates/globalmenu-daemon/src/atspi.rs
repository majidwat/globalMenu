//! AT-SPI menu fallback provider.
//!
//! This provider reconstructs a bounded menu tree from the active application's
//! accessibility tree. Native GTK/DBusMenu providers remain preferred; AT-SPI
//! snapshots are deliberately marked partial because toolkit accessibility
//! bridges do not expose every native menu detail consistently.

use crate::MenuProvider;
use atspi::{
    AccessibilityConnection, Interface, ObjectRefOwned, State,
    proxy::{
        accessible::{AccessibleProxy, ObjectRefExt},
        action::ActionProxy,
    },
};
use globalmenu_atspi_probe::tree::{MenuRoleKind, classify_role};
use globalmenu_core::{
    ActionRef, ApplicationIdentity, MenuCompleteness, MenuItem, MenuItemKind, MenuProvenance,
    MenuSnapshot, MenuSource, ProviderError, ProviderErrorKind, ToggleState, WindowIdentity,
    identity::WindowAssociation,
};
use std::{
    collections::HashSet,
    future::Future,
    pin::Pin,
};
use tokio::runtime::{Builder, Handle, Runtime, RuntimeFlavor};
use zbus::Proxy;

const MAX_TREE_DEPTH: usize = 12;
const MAX_TREE_NODES: usize = 512;

pub struct AtspiProvider {
    runtime: Runtime,
}

impl AtspiProvider {
    pub fn new() -> Result<Self, ProviderError> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .map_err(|error| {
                ProviderError::new(
                    "atspi",
                    ProviderErrorKind::Internal,
                    format!("could not create AT-SPI runtime: {error}"),
                )
            })?;
        Ok(Self { runtime })
    }

    fn block_on<F: Future>(&self, future: F) -> Result<F::Output, ProviderError> {
        if let Ok(handle) = Handle::try_current() {
            if handle.runtime_flavor() != RuntimeFlavor::MultiThread {
                return Err(ProviderError::new(
                    "atspi",
                    ProviderErrorKind::Internal,
                    "synchronous AT-SPI adapter cannot block inside a current-thread Tokio runtime",
                ));
            }
            Ok(tokio::task::block_in_place(|| {
                self.runtime.handle().block_on(future)
            }))
        } else {
            Ok(self.runtime.block_on(future))
        }
    }

    async fn snapshot_async(
        window: WindowAssociation,
    ) -> Result<Option<MenuSnapshot>, ProviderError> {
        let Some(pid) = window.pid else {
            return Ok(None);
        };
        let connection = AccessibilityConnection::new()
            .await
            .map_err(|error| unavailable(format!("AT-SPI bus connection failed: {error}")))?;
        let Some(application_root) = find_application_root(&connection, pid).await? else {
            return Ok(None);
        };
        let application_proxy = application_root
            .clone()
            .into_accessible_proxy(connection.connection())
            .await
            .map_err(|error| disconnected(format!("application accessible is stale: {error}")))?;
        let application_name = application_proxy.name().await.unwrap_or_default();
        let Some(menu_bar) = find_menu_bar(&connection, application_root).await? else {
            return Ok(None);
        };

        let mut budget = TraversalBudget::default();
        let items = build_menu_items(&connection, menu_bar, 0, &mut budget).await?;
        if items.is_empty() {
            return Ok(None);
        }
        let note = if budget.truncated {
            "AT-SPI tree was bounded by depth or node limits; menu may be incomplete"
        } else {
            "Accessibility-derived menu; native toolkit metadata and hidden lazy items may be unavailable"
        };
        Ok(Some(MenuSnapshot {
            schema_version: globalmenu_core::MODEL_SCHEMA_VERSION,
            application: ApplicationIdentity {
                app_id: window.application.as_ref().map(|application| application.value.clone()),
                name: if application_name.is_empty() {
                    window.application.as_ref().map(|application| application.value.clone())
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
                note: Some(note.into()),
            },
            captured_at_unix_ms: None,
            items,
        }))
    }

    async fn activate_async(
        window: WindowAssociation,
        action: ActionRef,
    ) -> Result<(), ProviderError> {
        if action.provider != "atspi" {
            return Err(unsupported("action belongs to a different provider"));
        }
        let Some(expected_pid) = window.pid else {
            return Err(stale("window process identity is unavailable"));
        };
        let (bus, path, index) =
            parse_action_id(&action.action_id).ok_or_else(|| stale("malformed AT-SPI action id"))?;
        let connection = AccessibilityConnection::new()
            .await
            .map_err(|error| unavailable(format!("AT-SPI bus connection failed: {error}")))?;
        verify_process(&connection, &bus, expected_pid).await?;
        let proxy = action_proxy(&connection, &bus, &path).await?;
        let accepted = proxy
            .do_action(index)
            .await
            .map_err(|error| disconnected(format!("AT-SPI action call failed: {error}")))?;
        if !accepted {
            return Err(stale("AT-SPI provider rejected the action for this object"));
        }
        Ok(())
    }

    async fn change_submenu_async(
        window: WindowAssociation,
        item_id: String,
        action_names: &'static [&'static str],
    ) -> Result<Option<MenuSnapshot>, ProviderError> {
        if let Some(expected_pid) = window.pid {
            let (bus, path) =
                parse_object_id(&item_id).ok_or_else(|| stale("malformed AT-SPI item id"))?;
            let connection = AccessibilityConnection::new()
                .await
                .map_err(|error| unavailable(format!("AT-SPI bus connection failed: {error}")))?;
            verify_process(&connection, &bus, expected_pid).await?;
            perform_named_action(&connection, &bus, &path, action_names).await?;
        }
        Self::snapshot_async(window).await
    }
}

impl MenuProvider for AtspiProvider {
    fn id(&self) -> &str {
        "atspi"
    }

    fn menu_for_window(
        &self,
        window: &WindowAssociation,
    ) -> Result<Option<MenuSnapshot>, ProviderError> {
        self.block_on(Self::snapshot_async(window.clone()))?
    }

    fn activate(
        &self,
        window: &WindowAssociation,
        action: &ActionRef,
    ) -> Result<(), ProviderError> {
        self.block_on(Self::activate_async(window.clone(), action.clone()))?
    }

    fn open_submenu(
        &self,
        window: &WindowAssociation,
        item_id: &str,
    ) -> Result<Option<MenuSnapshot>, ProviderError> {
        self.block_on(Self::change_submenu_async(
            window.clone(),
            item_id.to_owned(),
            &["open", "expand", "show"],
        ))?
    }

    fn close_submenu(
        &self,
        window: &WindowAssociation,
        item_id: &str,
    ) -> Result<Option<MenuSnapshot>, ProviderError> {
        self.block_on(Self::change_submenu_async(
            window.clone(),
            item_id.to_owned(),
            &["close", "collapse", "hide"],
        ))?
    }
}

#[derive(Default)]
struct TraversalBudget {
    visited: usize,
    truncated: bool,
    seen: HashSet<String>,
}

async fn find_application_root(
    connection: &AccessibilityConnection,
    pid: u32,
) -> Result<Option<ObjectRefOwned>, ProviderError> {
    let registry = connection
        .root_accessible_on_registry()
        .await
        .map_err(|error| unavailable(format!("AT-SPI registry is unavailable: {error}")))?;
    let applications = registry
        .get_children()
        .await
        .map_err(|error| disconnected(format!("could not enumerate AT-SPI applications: {error}")))?;
    let dbus = Proxy::new(
        connection.connection(),
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
    .await
    .map_err(|error| unavailable(format!("session bus PID lookup failed: {error}")))?;

    for application in applications {
        let Some(bus_name) = application.name_as_str() else {
            continue;
        };
        let owner_pid: Result<u32, _> = dbus
            .call("GetConnectionUnixProcessID", &(bus_name,))
            .await;
        if matches!(owner_pid, Ok(owner_pid) if owner_pid == pid) {
            return Ok(Some(application));
        }
    }
    Ok(None)
}

async fn verify_process(
    connection: &AccessibilityConnection,
    bus_name: &str,
    expected_pid: u32,
) -> Result<(), ProviderError> {
    let dbus = Proxy::new(
        connection.connection(),
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
    .await
    .map_err(|error| unavailable(format!("session bus PID lookup failed: {error}")))?;
    let actual_pid: u32 = dbus
        .call("GetConnectionUnixProcessID", &(bus_name,))
        .await
        .map_err(|error| stale(format!("AT-SPI application bus owner disappeared: {error}")))?;
    if actual_pid != expected_pid {
        return Err(stale("AT-SPI object no longer belongs to the tracked window process"));
    }
    Ok(())
}

async fn find_menu_bar(
    connection: &AccessibilityConnection,
    application_root: ObjectRefOwned,
) -> Result<Option<ObjectRefOwned>, ProviderError> {
    let mut stack = vec![(application_root, 0usize)];
    let mut visited = HashSet::new();
    while let Some((object_ref, depth)) = stack.pop() {
        let key = object_key(&object_ref);
        if !visited.insert(key) {
            continue;
        }
        if visited.len() > MAX_TREE_NODES {
            break;
        }
        let proxy = match object_ref
            .clone()
            .into_accessible_proxy(connection.connection())
            .await
        {
            Ok(proxy) => proxy,
            Err(_) => continue,
        };
        let role = proxy.get_role_name().await.unwrap_or_default();
        if classify_role(&role) == MenuRoleKind::MenuBar {
            return Ok(Some(object_ref));
        }
        if depth >= MAX_TREE_DEPTH {
            continue;
        }
        let children = proxy.get_children().await.unwrap_or_default();
        for child in children.into_iter().rev() {
            if !child.is_null() {
                stack.push((child, depth + 1));
            }
        }
    }
    Ok(None)
}

fn build_menu_items<'a>(
    connection: &'a AccessibilityConnection,
    container: ObjectRefOwned,
    depth: usize,
    budget: &'a mut TraversalBudget,
) -> Pin<Box<dyn Future<Output = Result<Vec<MenuItem>, ProviderError>> + Send + 'a>> {
    Box::pin(async move {
        if depth > MAX_TREE_DEPTH {
            budget.truncated = true;
            return Ok(Vec::new());
        }
        let proxy = container
            .clone()
            .into_accessible_proxy(connection.connection())
            .await
            .map_err(|error| disconnected(format!("AT-SPI menu container disappeared: {error}")))?;
        let children = proxy
            .get_children()
            .await
            .map_err(|error| disconnected(format!("AT-SPI menu children query failed: {error}")))?;
        let mut items = Vec::new();
        for child in children {
            if budget.visited >= MAX_TREE_NODES {
                budget.truncated = true;
                break;
            }
            let child_proxy = match child
                .clone()
                .into_accessible_proxy(connection.connection())
                .await
            {
                Ok(proxy) => proxy,
                Err(_) => continue,
            };
            let role = child_proxy.get_role_name().await.unwrap_or_default();
            if let Some(item) = build_menu_item(
                connection,
                child,
                classify_role(&role),
                depth + 1,
                budget,
            )
            .await?
            {
                items.push(item);
            }
        }
        Ok(items)
    })
}

fn build_menu_item<'a>(
    connection: &'a AccessibilityConnection,
    object_ref: ObjectRefOwned,
    role_kind: MenuRoleKind,
    depth: usize,
    budget: &'a mut TraversalBudget,
) -> Pin<Box<dyn Future<Output = Result<Option<MenuItem>, ProviderError>> + Send + 'a>> {
    Box::pin(async move {
        if depth > MAX_TREE_DEPTH {
            budget.truncated = true;
            return Ok(None);
        }
        if !matches!(
            role_kind,
            MenuRoleKind::Menu
                | MenuRoleKind::MenuItem
                | MenuRoleKind::CheckMenuItem
                | MenuRoleKind::RadioMenuItem
                | MenuRoleKind::Separator
        ) {
            return Ok(None);
        }
        let id = object_key(&object_ref);
        if !budget.seen.insert(id.clone()) {
            return Ok(None);
        }
        if budget.visited >= MAX_TREE_NODES {
            budget.truncated = true;
            return Ok(None);
        }
        budget.visited += 1;

        let proxy = object_ref
            .clone()
            .into_accessible_proxy(connection.connection())
            .await
            .map_err(|error| stale(format!("AT-SPI menu item disappeared: {error}")))?;
        let name = proxy.name().await.unwrap_or_default();
        let states = proxy.get_state().await.unwrap_or_default();
        if states.contains(State::Defunct) {
            return Ok(None);
        }

        let mut children = Vec::new();
        let mut has_menu_child = false;
        if role_kind == MenuRoleKind::Menu {
            children = build_menu_items(connection, object_ref.clone(), depth + 1, budget).await?;
        } else {
            let child_refs = proxy.get_children().await.unwrap_or_default();
            for child in child_refs {
                let child_proxy = match child
                    .clone()
                    .into_accessible_proxy(connection.connection())
                    .await
                {
                    Ok(proxy) => proxy,
                    Err(_) => continue,
                };
                let child_role = child_proxy.get_role_name().await.unwrap_or_default();
                if classify_role(&child_role) == MenuRoleKind::Menu {
                    has_menu_child = true;
                    children.extend(
                        build_menu_items(connection, child, depth + 1, budget).await?,
                    );
                } else if let Some(item) = build_menu_item(
                    connection,
                    child,
                    classify_role(&child_role),
                    depth + 1,
                    budget,
                )
                .await?
                {
                    children.push(item);
                }
            }
        }

        if role_kind == MenuRoleKind::Separator {
            return Ok(Some(MenuItem {
                id,
                kind: MenuItemKind::Separator,
                label: String::new(),
                enabled: false,
                visible: true,
                accelerator: None,
                toggle: ToggleState::None,
                action: None,
                children: Vec::new(),
            }));
        }

        let bus_name = object_ref.name_as_str().unwrap_or_default();
        let object_path = object_ref.path_as_str();
        let interfaces = proxy.get_interfaces().await.unwrap_or_default();
        let actions = if interfaces.contains(Interface::Action) {
            match action_proxy(connection, bus_name, object_path).await {
                Ok(action_proxy) => action_proxy.get_actions().await.unwrap_or_default(),
                Err(_) => Vec::new(),
            }
        } else {
            Vec::new()
        };
        let action = (!actions.is_empty()).then(|| ActionRef {
            provider: "atspi".into(),
            action_id: format!("{bus_name}|{object_path}|0"),
            target: None,
        });
        let accelerator = actions
            .first()
            .map(|action| action.keybinding.clone())
            .filter(|keybinding| !keybinding.is_empty());
        let has_popup = states.contains(State::HasPopup) || states.contains(State::Expandable);
        let kind = if role_kind == MenuRoleKind::Menu || has_menu_child || has_popup {
            MenuItemKind::Submenu
        } else if action.is_some() {
            MenuItemKind::Action
        } else {
            MenuItemKind::Unknown
        };
        let toggle = match role_kind {
            MenuRoleKind::CheckMenuItem => ToggleState::Check {
                checked: states.contains(State::Checked),
            },
            MenuRoleKind::RadioMenuItem => ToggleState::Radio {
                checked: states.contains(State::Checked),
                group_id: None,
            },
            _ => ToggleState::None,
        };
        Ok(Some(MenuItem {
            id,
            kind,
            label: name,
            enabled: states.contains(State::Enabled) && states.contains(State::Sensitive),
            visible: true,
            accelerator,
            toggle,
            action,
            children,
        }))
    })
}

async fn action_proxy<'a>(
    connection: &'a AccessibilityConnection,
    bus_name: &str,
    object_path: &str,
) -> Result<ActionProxy<'a>, ProviderError> {
    ActionProxy::builder(connection.connection())
        .destination(bus_name)
        .map_err(|error| disconnected(format!("invalid AT-SPI bus name: {error}")))?
        .path(object_path)
        .map_err(|error| disconnected(format!("invalid AT-SPI object path: {error}")))?
        .build()
        .await
        .map_err(|error| disconnected(format!("AT-SPI Action interface unavailable: {error}")))
}

async fn perform_named_action(
    connection: &AccessibilityConnection,
    bus_name: &str,
    object_path: &str,
    action_names: &[&str],
) -> Result<bool, ProviderError> {
    let accessible = AccessibleProxy::builder(connection.connection())
        .destination(bus_name)
        .map_err(|error| disconnected(format!("invalid AT-SPI bus name: {error}")))?
        .path(object_path)
        .map_err(|error| disconnected(format!("invalid AT-SPI object path: {error}")))?
        .build()
        .await
        .map_err(|error| disconnected(format!("AT-SPI object unavailable: {error}")))?;
    if !accessible
        .get_interfaces()
        .await
        .map_err(|error| disconnected(format!("AT-SPI interface lookup failed: {error}")))?
        .contains(Interface::Action)
    {
        return Ok(false);
    }
    let proxy = action_proxy(connection, bus_name, object_path).await?;
    let actions = proxy
        .get_actions()
        .await
        .map_err(|error| disconnected(format!("AT-SPI action lookup failed: {error}")))?;
    let Some((index, _)) = actions.iter().enumerate().find(|(_, action)| {
        let name = action.name.to_ascii_lowercase();
        action_names.iter().any(|candidate| name == *candidate)
    }) else {
        return Ok(false);
    };
    let accepted = proxy
        .do_action(index as i32)
        .await
        .map_err(|error| disconnected(format!("AT-SPI submenu action failed: {error}")))?;
    if !accepted {
        return Err(stale("AT-SPI provider rejected the submenu state action"));
    }
    Ok(true)
}

fn object_key(object_ref: &ObjectRefOwned) -> String {
    format!(
        "{}|{}",
        object_ref.name_as_str().unwrap_or_default(),
        object_ref.path_as_str()
    )
}

fn parse_object_id(value: &str) -> Option<(String, String)> {
    let (bus_name, object_path) = value.split_once('|')?;
    if bus_name.is_empty() || !object_path.starts_with('/') {
        return None;
    }
    Some((bus_name.to_owned(), object_path.to_owned()))
}

fn parse_action_id(value: &str) -> Option<(String, String, i32)> {
    let mut parts = value.splitn(3, '|');
    let bus_name = parts.next()?;
    let object_path = parts.next()?;
    let action_index = parts.next()?.parse::<i32>().ok()?;
    if bus_name.is_empty() || !object_path.starts_with('/') || action_index < 0 {
        return None;
    }
    Some((bus_name.to_owned(), object_path.to_owned(), action_index))
}

fn unavailable(message: impl Into<String>) -> ProviderError {
    ProviderError::new("atspi", ProviderErrorKind::Unavailable, message)
}

fn disconnected(message: impl Into<String>) -> ProviderError {
    ProviderError::new("atspi", ProviderErrorKind::Disconnected, message)
}

fn unsupported(message: impl Into<String>) -> ProviderError {
    ProviderError::new("atspi", ProviderErrorKind::Unsupported, message)
}

fn stale(message: impl Into<String>) -> ProviderError {
    ProviderError::new("atspi", ProviderErrorKind::StaleTarget, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_well_formed_object_and_action_ids() {
        assert_eq!(
            parse_object_id(":1.23|/org/a11y/app/item_1"),
            Some((":1.23".into(), "/org/a11y/app/item_1".into()))
        );
        assert_eq!(
            parse_action_id(":1.23|/org/a11y/app/item_1|2"),
            Some((":1.23".into(), "/org/a11y/app/item_1".into(), 2))
        );
        assert!(parse_object_id("missing-path").is_none());
        assert!(parse_action_id(":1.23|relative|0").is_none());
        assert!(parse_action_id(":1.23|/org/a11y/app/item_1|-1").is_none());
    }
}
