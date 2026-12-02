use globalmenu_core::{identity::WindowTracker, ipc::IpcEvent};
use globalmenu_dbusmenu_provider::zbus_transport::DbusMenuSignal;
use globalmenu_daemon::{
    BootstrapHandler, MenuProvider, config::DaemonConfig, dbusmenu::DbusMenuProvider, endpoint,
    gtk::GtkProvider, hyprland::HyprlandWindowTracker,
};
use globalmenu_ipc::UnixIpcServer;
use std::error::Error;
use std::path::PathBuf;
use std::sync::Arc;

async fn shutdown_signal() -> std::io::Result<()> {
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    tokio::select! {
        result = tokio::signal::ctrl_c() => result,
        _ = terminate.recv() => Ok(()),
    }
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
        .register_provider(gtk)
        .map_err(std::io::Error::other)?;

    let tracker = match HyprlandWindowTracker::from_env() {
        Ok(tracker) => {
            let tracker: Arc<dyn WindowTracker + Send + Sync> = Arc::new(tracker);
            handler
                .register_window_tracker(Arc::clone(&tracker))
                .map_err(std::io::Error::other)?;
            Some(tracker)
        }
        Err(error) => {
            eprintln!("Hyprland tracker unavailable: {error}");
            None
        }
    };

    let _signal_monitors = if let Some(tracker) = tracker {
        let weak_handler = Arc::downgrade(&handler);
        let provider = Arc::clone(&dbusmenu);
        dbusmenu
            .start_signal_monitors(Arc::new(move |endpoint_key, signal| {
                let Some(handler) = weak_handler.upgrade() else {
                    return;
                };
                let Ok(windows) = tracker.windows() else {
                    return;
                };
                for window in windows {
                    match provider.endpoint_key(&window) {
                        Ok(Some(key)) if key == endpoint_key => match signal {
                            DbusMenuSignal::LayoutUpdated(_)
                            | DbusMenuSignal::ItemsPropertiesUpdated(_) => {
                                if let Err(error) =
                                    handler.refresh_provider_window(&window, "dbusmenu")
                                {
                                    eprintln!("DBusMenu event refresh failed: {error:?}");
                                }
                            }
                            DbusMenuSignal::ItemActivationRequested(request) => {
                                handler.publish_event(IpcEvent::MenuActivationRequested {
                                    window_id: window.window.value.clone(),
                                    item_id: request.item_id,
                                    timestamp: request.timestamp,
                                });
                            }
                        },
                        _ => {}
                    }
                }
            }))
            .map_err(std::io::Error::other)?
    } else {
        Vec::new()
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
