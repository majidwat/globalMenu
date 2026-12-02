use globalmenu_core::{identity::WindowTracker, ipc::IpcEvent};
use globalmenu_daemon::{
    BootstrapHandler, MenuProvider,
    config::DaemonConfig,
    dbusmenu::{DbusMenuEndpoint, DbusMenuProvider, SignalMonitor},
    endpoint,
    gtk::{GtkEndpoint, GtkProvider, GtkSignalMonitor},
    atspi::{AtspiEventMonitor, AtspiProvider},
    hyprland::{HyprlandEvent, HyprlandWindowTracker},
};
use globalmenu_dbusmenu_provider::zbus_transport::{DbusMenuSignal, ZbusDbusMenuTransport};
use globalmenu_gtk_provider::zbus_transport::ZbusGtkMenuTransport;
use globalmenu_ipc::UnixIpcServer;
use std::collections::HashMap;
use std::error::Error;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

async fn shutdown_signal() -> std::io::Result<()> {
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    tokio::select! {
        result = tokio::signal::ctrl_c() => result,
        _ = terminate.recv() => Ok(()),
    }
}

fn normalize_gtk_application_id(value: &str) -> &str {
    value.strip_suffix(".desktop").unwrap_or(value)
}

fn gtk_application_ids_match(window_app_id: &str, gtk_application_id: &str) -> bool {
    let window_app_id = normalize_gtk_application_id(window_app_id);
    let gtk_application_id = normalize_gtk_application_id(gtk_application_id);
    if window_app_id == gtk_application_id {
        return true;
    }

    // LibreOffice's GTK VCL backend exports its per-window GMenuModel as
    // org.libreoffice even though desktop files/window classes use names such
    // as libreoffice-writer. The XID and PID have already been verified by the
    // Hyprland/X11 tracker before these properties reach this function.
    gtk_application_id == "org.libreoffice"
        && (window_app_id == "libreoffice"
            || window_app_id.starts_with("libreoffice-")
            || window_app_id == "soffice"
            || window_app_id == "soffice.bin")
}

fn gtk_endpoint_from_x11_properties(
    window: &globalmenu_core::identity::WindowAssociation,
    properties: &std::collections::BTreeMap<String, String>,
) -> Option<GtkEndpoint> {
    let application_id = properties.get("_GTK_APPLICATION_ID")?.clone();
    if window
        .application
        .as_ref()
        .is_some_and(|application| !gtk_application_ids_match(&application.value, &application_id))
    {
        return None;
    }
    let destination = properties.get("_GTK_UNIQUE_BUS_NAME")?.clone();
    let app_actions_object_path = properties.get("_GTK_APPLICATION_OBJECT_PATH")?.clone();
    let menu_object_path = properties
        .get("_GTK_MENUBAR_OBJECT_PATH")
        .or_else(|| properties.get("_GTK_APP_MENU_OBJECT_PATH"))?
        .clone();
    let window_actions_object_path = properties.get("_GTK_WINDOW_OBJECT_PATH").cloned();

    Some(GtkEndpoint {
        menu_destination: destination.clone(),
        menu_object_path,
        actions_destination: destination,
        app_actions_object_path,
        window_actions_object_path,
        root_group: 0,
        root_menu: 0,
        application_id: Some(application_id),
        application_name: None,
    })
}

fn discover_gtk_endpoint(
    window: &globalmenu_core::identity::WindowAssociation,
    hyprland: &HyprlandWindowTracker,
) -> Option<GtkEndpoint> {
    if let Ok(Some(properties)) = hyprland.x11_window_properties(window)
        && let Some(endpoint) = gtk_endpoint_from_x11_properties(window, &properties)
    {
        return Some(endpoint);
    }

    let compositor_app_id = window.application.as_ref()?.value.clone();
    let mut candidates = vec![compositor_app_id.as_str()];
    if let Some(normalized) = compositor_app_id.strip_suffix(".desktop") {
        candidates.push(normalized);
    }
    for application_id in candidates {
        let Some(export) = ZbusGtkMenuTransport::discover_application(application_id)
            .ok()
            .flatten()
        else {
            continue;
        };
        return Some(GtkEndpoint {
            menu_destination: export.destination.clone(),
            menu_object_path: export.menu_object_path,
            actions_destination: export.destination,
            app_actions_object_path: export.application_object_path,
            window_actions_object_path: None,
            root_group: 0,
            root_menu: 0,
            application_id: Some(application_id.to_owned()),
            application_name: None,
        });
    }
    None
}

fn socket_path() -> Result<PathBuf, Box<dyn Error>> {
    if let Some(path) = std::env::args_os().nth(1) {
        return Ok(PathBuf::from(path));
    }
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR").ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "XDG_RUNTIME_DIR is not set; pass an explicit socket path as the first argument",
        )
    })?;
    Ok(PathBuf::from(runtime_dir).join("globalmenu.sock"))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let path = socket_path()?;
    let config = DaemonConfig::load_default().map_err(std::io::Error::other)?;
    let gtk_count = config.gtk.len();
    let dbusmenu_count = config.dbusmenu.len();

    let handler = Arc::new(BootstrapHandler::new());
    let gtk = Arc::new(GtkProvider::new());
    for (application_id, endpoint_config) in config.gtk {
        endpoint::validate_gtk_endpoints(
            &endpoint_config.menu_destination,
            &endpoint_config.menu_object_path,
            &endpoint_config.actions_destination,
            &endpoint_config.app_actions_object_path,
            endpoint_config.window_actions_object_path.as_deref(),
        )
        .map_err(std::io::Error::other)?;
        gtk.register_application_endpoint(application_id, endpoint_config)
            .map_err(std::io::Error::other)?;
    }
    let dbusmenu = Arc::new(DbusMenuProvider::new());
    for (application_id, endpoint_config) in config.dbusmenu {
        endpoint::validate_dbus_endpoint(
            &endpoint_config.destination,
            &endpoint_config.object_path,
        )
        .map_err(std::io::Error::other)?;
        dbusmenu
            .register_application_endpoint(application_id, endpoint_config)
            .map_err(std::io::Error::other)?;
    }
    let dbusmenu_provider: Arc<dyn MenuProvider> = dbusmenu.clone();
    handler
        .register_provider(dbusmenu_provider)
        .map_err(std::io::Error::other)?;
    handler
        .register_provider(gtk.clone())
        .map_err(std::io::Error::other)?;
    // Accessibility-derived menus are a fallback only; the dispatcher prefers
    // complete native GTK/DBusMenu snapshots before considering this provider.
    handler
        .register_provider(Arc::new(AtspiProvider))
        .map_err(std::io::Error::other)?;

    let hyprland_tracker = match HyprlandWindowTracker::from_env() {
        Ok(tracker) => Some(tracker),
        Err(error) => {
            eprintln!("Hyprland tracker unavailable: {error}");
            None
        }
    };
    let tracker: Option<Arc<dyn WindowTracker + Send + Sync>> =
        if let Some(hyprland) = hyprland_tracker.as_ref() {
            let tracker: Arc<dyn WindowTracker + Send + Sync> = Arc::new(hyprland.clone());
            handler
                .register_window_tracker(Arc::clone(&tracker))
                .map_err(std::io::Error::other)?;
            Some(tracker)
        } else {
            None
        };

    let dbusmenu_signal_handler: Arc<dyn Fn(String, DbusMenuSignal) + Send + Sync> =
        if let Some(tracker) = tracker.as_ref() {
            let tracker = Arc::clone(tracker);
            let weak_handler = Arc::downgrade(&handler);
            let provider = Arc::clone(&dbusmenu);
            Arc::new(move |endpoint_key, signal| {
                let Some(handler) = weak_handler.upgrade() else {
                    return;
                };
                let Ok(windows) = tracker.windows() else {
                    return;
                };
                for window in windows {
                    match provider.endpoint_key(&window) {
                        Ok(Some(key)) if key == endpoint_key => {
                            if let Err(error) =
                                handler.handle_dbusmenu_signal(&window, signal.clone())
                            {
                                eprintln!("DBusMenu event handling failed: {error:?}");
                            }
                        }
                        _ => {}
                    }
                }
            })
        } else {
            Arc::new(|_, _| {})
        };

    let _signal_monitors = if tracker.is_some() {
        dbusmenu
            .start_signal_monitors(Arc::clone(&dbusmenu_signal_handler))
            .map_err(std::io::Error::other)?
    } else {
        Vec::new()
    };
    let dynamic_signal_monitors =
        Arc::new(Mutex::new(HashMap::<String, Option<SignalMonitor>>::new()));

    let _atspi_event_monitor = if let Some(tracker) = tracker.as_ref() {
        let tracker = Arc::clone(tracker);
        let weak_handler = Arc::downgrade(&handler);
        Some(AtspiEventMonitor::start(Arc::new(move || {
            let Some(handler) = weak_handler.upgrade() else {
                return;
            };
            let Ok(Some(focused)) = tracker.focused_window() else {
                return;
            };
            let Ok(windows) = tracker.windows() else {
                return;
            };
            if let Some(window) = windows
                .into_iter()
                .find(|window| window.window == focused)
            {
                if let Err(error) = handler.refresh_atspi_fallback_window(&window) {
                    eprintln!("AT-SPI event refresh failed: {error:?}");
                }
            }
        }))?)
    } else {
        None
    };

    let _gtk_signal_monitors = if let Some(tracker) = tracker.as_ref() {
        let tracker = Arc::clone(tracker);
        let weak_handler = Arc::downgrade(&handler);
        let provider = Arc::clone(&gtk);
        gtk.start_signal_monitors(Arc::new(move |endpoint_key| {
            let Some(handler) = weak_handler.upgrade() else {
                return;
            };
            let Ok(windows) = tracker.windows() else {
                return;
            };
            for window in windows {
                match provider.endpoint_key(&window) {
                    Ok(Some(key)) if key == endpoint_key => {
                        if let Err(error) = handler.refresh_provider_window(&window, "gtk_menus") {
                            eprintln!("GTK action-change refresh failed: {error:?}");
                        }
                    }
                    _ => {}
                }
            }
        }))
        .map_err(std::io::Error::other)?
    } else {
        Vec::new()
    };

    let _hyprland_event_monitor = if let (Some(hyprland), Some(tracker)) =
        (hyprland_tracker.as_ref(), tracker.as_ref())
    {
        let event_source = hyprland.clone();
        let discovery_hyprland = hyprland.clone();
        let tracker = Arc::clone(tracker);
        let dbusmenu = Arc::clone(&dbusmenu);
        let gtk_for_discovery = Arc::clone(&gtk);
        let signal_handler = Arc::clone(&dbusmenu_signal_handler);
        let dynamic_monitors = Arc::clone(&dynamic_signal_monitors);
        let dynamic_gtk_monitors =
            Arc::new(Mutex::new(HashMap::<String, Vec<GtkSignalMonitor>>::new()));
        let dynamic_gtk_monitors_for_events = Arc::clone(&dynamic_gtk_monitors);
        let handler = Arc::clone(&handler);
        let initial_focus = tracker
            .focused_window()
            .ok()
            .flatten()
            .map(|window| window.value);
        let event_handler: Arc<dyn Fn(HyprlandEvent) + Send + Sync> = Arc::new(move |event| {
            match event {
                HyprlandEvent::ActiveWindowChanged(address) => {
                    let mut window = tracker.windows().ok().and_then(|windows| {
                        windows
                            .into_iter()
                            .find(|window| window.window.value == address)
                    });
                    if let Some(window) = window.as_mut() {
                        window.focused = true;
                        let existing_gtk_key =
                            gtk_for_discovery.endpoint_key(window).ok().flatten();
                        let can_enrich_application_endpoint = existing_gtk_key
                            .as_deref()
                            .is_some_and(|key| key.starts_with("app:"));
                        let discovered_gtk_endpoint = if can_enrich_application_endpoint {
                            discovery_hyprland
                                .x11_window_properties(window)
                                .ok()
                                .flatten()
                                .and_then(|properties| {
                                    gtk_endpoint_from_x11_properties(window, &properties)
                                })
                        } else if existing_gtk_key.is_none() {
                            discover_gtk_endpoint(window, &discovery_hyprland)
                        } else {
                            None
                        };
                        if let Some(endpoint) = discovered_gtk_endpoint {
                            let key = window.window.value.clone();
                            match gtk_for_discovery.register_endpoint(key.clone(), endpoint) {
                                Ok(()) => {
                                    let weak_handler = Arc::downgrade(&handler);
                                    let callback_tracker = Arc::clone(&tracker);
                                    let callback_provider = Arc::clone(&gtk_for_discovery);
                                    match gtk_for_discovery.start_signal_monitors_for_endpoint(
                                        &key,
                                        Arc::new(move |endpoint_key| {
                                            let Some(handler) = weak_handler.upgrade() else {
                                                return;
                                            };
                                            if let Ok(windows) = callback_tracker.windows() {
                                                for tracked in windows {
                                                    if callback_provider
                                                        .endpoint_key(&tracked)
                                                        .ok()
                                                        .flatten()
                                                        .as_deref()
                                                        == Some(endpoint_key.as_str())
                                                    {
                                                        let _ = handler.refresh_provider_window(
                                                            &tracked,
                                                            "gtk_menus",
                                                        );
                                                    }
                                                }
                                            }
                                        }),
                                    ) {
                                        Ok(monitors) => {
                                            if let Ok(mut active) =
                                                dynamic_gtk_monitors_for_events.lock()
                                            {
                                                active.insert(key, monitors);
                                            }
                                        }
                                        Err(error) => eprintln!(
                                            "Could not monitor discovered GTK endpoint: {error}"
                                        ),
                                    }
                                }
                                Err(error) => {
                                    eprintln!("Could not register discovered GTK endpoint: {error}")
                                }
                            }
                        }
                        if dbusmenu.endpoint_key(window).ok().flatten().is_none() {
                            match discovery_hyprland.x11_window_id(window) {
                                Ok(Some(x11_window_id)) => {
                                    match ZbusDbusMenuTransport::discover_x11_window(x11_window_id)
                                    {
                                        Ok((destination, object_path)) => {
                                            let endpoint = DbusMenuEndpoint {
                                                destination,
                                                object_path,
                                                application_id: window
                                                    .application
                                                    .as_ref()
                                                    .map(|application| application.value.clone()),
                                                application_name: None,
                                            };
                                            match dbusmenu.register_endpoint(
                                                window.window.value.clone(),
                                                endpoint,
                                            ) {
                                                Ok(()) => {
                                                    let monitor = match dbusmenu
                                                        .start_signal_monitor_for_window(
                                                            &window.window.value,
                                                            Arc::clone(&signal_handler),
                                                        ) {
                                                        Ok(monitor) => monitor,
                                                        Err(error) => {
                                                            eprintln!(
                                                                "Could not monitor discovered DBusMenu endpoint: {error}"
                                                            );
                                                            None
                                                        }
                                                    };
                                                    if let Ok(mut monitors) =
                                                        dynamic_monitors.lock()
                                                    {
                                                        monitors.insert(
                                                            window.window.value.clone(),
                                                            monitor,
                                                        );
                                                    }
                                                }
                                                Err(error) => {
                                                    eprintln!(
                                                        "Could not register discovered DBusMenu endpoint: {error}"
                                                    );
                                                }
                                            }
                                        }
                                        Err(error) => {
                                            eprintln!(
                                                "X11 AppMenu registrar lookup failed: {error}"
                                            );
                                        }
                                    }
                                }
                                Ok(None) => {}
                                Err(error) => {
                                    eprintln!(
                                        "Could not resolve focused XWayland window ID: {error}"
                                    );
                                }
                            }
                        }
                    }
                    let event_window = window.and_then(|window| serde_json::to_value(window).ok());
                    handler.publish_event(IpcEvent::FocusChanged {
                        window: event_window,
                    });
                }
                HyprlandEvent::WindowClosed(window_id) => {
                    if let Ok(mut monitors) = dynamic_gtk_monitors_for_events.lock() {
                        monitors.remove(&window_id);
                    }
                    let _ = gtk_for_discovery.unregister_endpoint(&window_id);
                    if let Ok(mut monitors) = dynamic_monitors.lock() {
                        monitors.remove(&window_id);
                    }
                    let _ = dbusmenu.unregister_endpoint(&window_id);
                    handler.publish_event(IpcEvent::WindowClosed { window_id });
                }
            }
        });
        if let Some(address) = initial_focus {
            event_handler(HyprlandEvent::ActiveWindowChanged(address));
        }
        Some(event_source.start_event_monitor(event_handler)?)
    } else {
        None
    };

    eprintln!("Loaded application endpoint mappings: GTK={gtk_count}, DBusMenu={dbusmenu_count}");
    let server = UnixIpcServer::bind(&path)?;
    eprintln!("globalmenu-daemon listening on {}", path.display());
    server
        .run_until(handler, async {
            if let Err(error) = shutdown_signal().await {
                eprintln!("failed to listen for shutdown signal: {error}");
            }
        })
        .await?;
    eprintln!("globalmenu-daemon stopped");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use globalmenu_core::identity::{ApplicationKey, WindowKey};

    fn test_window() -> globalmenu_core::identity::WindowAssociation {
        globalmenu_core::identity::WindowAssociation {
            window: WindowKey {
                tracker: "hyprland".into(),
                value: "0xabc".into(),
            },
            application: Some(ApplicationKey {
                namespace: "app_id".into(),
                value: "org.example.App".into(),
            }),
            pid: Some(123),
            title: Some("Example".into()),
            focused: true,
        }
    }

    #[test]
    fn maps_only_verified_gtk_x11_properties_to_an_endpoint() {
        let properties = std::collections::BTreeMap::from([
            ("_GTK_APPLICATION_ID".into(), "org.example.App".into()),
            ("_GTK_UNIQUE_BUS_NAME".into(), ":1.42".into()),
            (
                "_GTK_APPLICATION_OBJECT_PATH".into(),
                "/org/example/App".into(),
            ),
            (
                "_GTK_MENUBAR_OBJECT_PATH".into(),
                "/org/example/App/menus/menubar".into(),
            ),
            (
                "_GTK_WINDOW_OBJECT_PATH".into(),
                "/org/example/App/window/3".into(),
            ),
        ]);
        let endpoint = gtk_endpoint_from_x11_properties(&test_window(), &properties).unwrap();
        assert_eq!(endpoint.menu_destination, ":1.42");
        assert_eq!(endpoint.actions_destination, ":1.42");
        assert_eq!(endpoint.menu_object_path, "/org/example/App/menus/menubar");
        assert_eq!(
            endpoint.window_actions_object_path.as_deref(),
            Some("/org/example/App/window/3")
        );
        assert_eq!(endpoint.root_group, 0);
        assert_eq!(endpoint.root_menu, 0);
    }

    #[test]
    fn accepts_desktop_file_suffix_when_matching_gtk_application_id() {
        let properties = std::collections::BTreeMap::from([
            ("_GTK_APPLICATION_ID".into(), "org.example.App".into()),
            ("_GTK_UNIQUE_BUS_NAME".into(), ":1.42".into()),
            (
                "_GTK_APPLICATION_OBJECT_PATH".into(),
                "/org/example/App".into(),
            ),
            (
                "_GTK_MENUBAR_OBJECT_PATH".into(),
                "/org/example/App/menus/MenuBar".into(),
            ),
        ]);
        let mut window = test_window();
        window
            .application
            .as_mut()
            .unwrap()
            .value
            .push_str(".desktop");
        assert!(gtk_endpoint_from_x11_properties(&window, &properties).is_some());
    }

    #[test]
    fn discovers_libreoffice_gtk_vcl_export_from_verified_window_properties() {
        let properties = std::collections::BTreeMap::from([
            ("_GTK_APPLICATION_ID".into(), "org.libreoffice".into()),
            ("_GTK_UNIQUE_BUS_NAME".into(), ":1.77".into()),
            (
                "_GTK_APPLICATION_OBJECT_PATH".into(),
                "/org/libreoffice".into(),
            ),
            (
                "_GTK_MENUBAR_OBJECT_PATH".into(),
                "/org/libreoffice/window/7340033/menus/menubar".into(),
            ),
            (
                "_GTK_WINDOW_OBJECT_PATH".into(),
                "/org/libreoffice/window/7340033".into(),
            ),
        ]);
        let mut window = test_window();
        window.application.as_mut().unwrap().value = "libreoffice-writer".into();
        let endpoint = gtk_endpoint_from_x11_properties(&window, &properties).unwrap();
        assert_eq!(
            endpoint.menu_object_path,
            "/org/libreoffice/window/7340033/menus/menubar"
        );
        assert_eq!(
            endpoint.window_actions_object_path.as_deref(),
            Some("/org/libreoffice/window/7340033")
        );
        assert_eq!(endpoint.actions_destination, ":1.77");
    }

    #[test]
    fn libreoffice_alias_does_not_match_unrelated_windows() {
        assert!(gtk_application_ids_match(
            "libreoffice-writer.desktop",
            "org.libreoffice"
        ));
        assert!(gtk_application_ids_match("soffice.bin", "org.libreoffice"));
        assert!(!gtk_application_ids_match(
            "writer.desktop",
            "org.libreoffice"
        ));
        assert!(!gtk_application_ids_match(
            "org.example.App",
            "org.libreoffice"
        ));
    }

    #[test]
    fn refuses_gtk_properties_for_a_different_application() {
        let properties = std::collections::BTreeMap::from([
            ("_GTK_APPLICATION_ID".into(), "org.example.Other".into()),
            ("_GTK_UNIQUE_BUS_NAME".into(), ":1.42".into()),
            (
                "_GTK_APPLICATION_OBJECT_PATH".into(),
                "/org/example/Other".into(),
            ),
            (
                "_GTK_MENUBAR_OBJECT_PATH".into(),
                "/org/example/Other/menus/menubar".into(),
            ),
        ]);
        assert!(gtk_endpoint_from_x11_properties(&test_window(), &properties).is_none());
    }
}
