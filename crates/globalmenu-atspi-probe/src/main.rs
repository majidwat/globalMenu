//! AT-SPI registry discovery and bounded, action-free accessibility-tree probe.
use atspi::{AccessibilityConnection, proxy::accessible::ObjectRefExt};
use globalmenu_atspi_probe::tree::{NodeRecord, TraversalReport, classify_role};

const MAX_DEPTH: usize = 8;
const MAX_NODES: usize = 500;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let connection = AccessibilityConnection::new().await?;
    let root = connection.root_accessible_on_registry().await?;
    let mut stack = vec![(root, Vec::<usize>::new(), 0usize)];
    let mut report = TraversalReport {
        nodes: Vec::new(),
        truncated_by_depth: false,
        truncated_by_node_limit: false,
    };

    while let Some((accessible, path, depth)) = stack.pop() {
        if report.nodes.len() >= MAX_NODES {
            report.truncated_by_node_limit = true;
            break;
        }

        let name = accessible.name().await.unwrap_or_default();
        let role = accessible
            .get_role()
            .await
            .map(|value| format!("{value:?}"))
            .unwrap_or_else(|_| "unknown".to_owned());
        report.nodes.push(NodeRecord {
            path: path.clone(),
            depth,
            role_kind: classify_role(&role),
            role,
            name,
        });

        if depth >= MAX_DEPTH {
            if accessible
                .get_children()
                .await
                .map(|children| !children.is_empty())
                .unwrap_or(false)
            {
                report.truncated_by_depth = true;
            }
            continue;
        }

        let children = match accessible.get_children().await {
            Ok(children) => children,
            Err(_) => continue,
        };
        for (index, child) in children.into_iter().enumerate().rev() {
            if child.is_null() {
                continue;
            }
            let child_path = {
                let mut next = path.clone();
                next.push(index);
                next
            };
            match child.into_accessible_proxy(connection.connection()).await {
                Ok(proxy) => stack.push((proxy, child_path, depth + 1)),
                Err(_) => continue,
            }
        }
    }

    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
