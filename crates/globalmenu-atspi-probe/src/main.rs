//! Minimal AT-SPI registry probe. Discovery only; it does not invoke actions.
use atspi::AccessibilityConnection;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let connection = AccessibilityConnection::new().await?;
    let root = connection.root_accessible_on_registry().await?;
    let children = root.get_children().await?;
    println!(
        "AT-SPI registry reachable; application entries: {}",
        children.len()
    );
    Ok(())
}
