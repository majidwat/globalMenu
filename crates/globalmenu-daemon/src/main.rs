use globalmenu_daemon::{
    BootstrapHandler,
    dbusmenu::DbusMenuProvider,
    gtk::GtkProvider,
    hyprland::HyprlandWindowTracker,
};
use globalmenu_ipc::UnixIpcServer;
use std::error::Error;
use std::path::PathBuf;
use std::sync::Arc;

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
    let server = UnixIpcServer::bind(&path)?;
    eprintln!("globalmenu-daemon listening on {}", path.display());
    server
        .run_until(handler, async {
            if let Err(error) = tokio::signal::ctrl_c().await {
                eprintln!("failed to listen for Ctrl-C: {error}");
            }
        })
        .await?;
    eprintln!("globalmenu-daemon stopped");
    Ok(())
}
