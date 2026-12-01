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

    for (index, child) in children.iter().enumerate() {
        let accessible = connection.object_as_accessible(child).await?;
        let name = accessible
            .name()
            .await
            .unwrap_or_else(|_| "<unknown>".into());
        let role = accessible
            .get_role()
            .await
            .map(|role| format!("{role:?}"))
            .unwrap_or_else(|_| "<unknown>".into());
        let child_count = accessible
            .get_children()
            .await
            .map(|items| items.len())
            .unwrap_or_default();
        println!("{index}: name={name:?} role={role} children={child_count}");
    }
    Ok(())
}
