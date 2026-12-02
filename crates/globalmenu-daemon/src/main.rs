use globalmenu_daemon::{
    BootstrapHandler, config::DaemonConfig, dbusmenu::DbusMenuProvider, endpoint, gtk::GtkProvider,
    hyprland::HyprlandWindowTracker,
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
    handler
        .register_provider(dbusmenu)
        .map_err(std::io::Error::other)?;
    handler
        .register_provider(gtk)
        .map_err(std::io::Error::other)?;

    match HyprlandWindowTracker::from_env() {
        Ok(tracker) => handler
            .register_window_tracker(Arc::new(tracker))
            .map_err(std::io::Error::other)?,
        Err(error) => eprintln!("Hyprland tracker unavailable: {error}"),
    }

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
