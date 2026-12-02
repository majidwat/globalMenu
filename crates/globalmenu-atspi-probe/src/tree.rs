//! Bounded, action-free traversal model for AT-SPI menu tree diagnostics.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MenuRoleKind {
    MenuBar,
    Menu,
    MenuItem,
    CheckMenuItem,
    RadioMenuItem,
    Separator,
    Other,
}

/// Normalize AT-SPI role text to menu-oriented categories. Role text remains stored
/// alongside the category because provider implementations may use differing labels.
pub fn classify_role(role: &str) -> MenuRoleKind {
    match role
        .trim()
        .to_ascii_lowercase()
        .replace(['_', '-'], " ")
        .as_str()
    {
        "menu bar" | "menubar" => MenuRoleKind::MenuBar,
        "menu" | "popup menu" => MenuRoleKind::Menu,
        "menu item" | "menuitem" => MenuRoleKind::MenuItem,
        "check menu item" | "checkmenuitem" => MenuRoleKind::CheckMenuItem,
        "radio menu item" | "radiomenuitem" => MenuRoleKind::RadioMenuItem,
        "separator" | "menu separator" => MenuRoleKind::Separator,
        _ => MenuRoleKind::Other,
    }
}

/// JSON-shaped accessibility node. The live AT-SPI adapter will map native objects into this
/// representation before traversal, so traversal policy can be tested without a desktop session.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct AccessibleNode {
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub children: Vec<AccessibleNode>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct NodeRecord {
    pub path: Vec<usize>,
    pub depth: usize,
    pub role: String,
    pub role_kind: MenuRoleKind,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct TraversalReport {
    pub nodes: Vec<NodeRecord>,
    pub truncated_by_depth: bool,
    pub truncated_by_node_limit: bool,
}

/// Walk a tree without invoking actions. Both limits are explicit to protect against
/// pathological or cyclic-looking provider output (cycles cannot occur in this JSON model).
pub fn walk_bounded(root: &AccessibleNode, max_depth: usize, max_nodes: usize) -> TraversalReport {
    let mut report = TraversalReport {
        nodes: Vec::new(),
        truncated_by_depth: false,
        truncated_by_node_limit: false,
    };
    if max_nodes == 0 {
        report.truncated_by_node_limit = true;
        return report;
    }
    let mut stack = vec![(root, Vec::<usize>::new(), 0usize)];
    while let Some((node, path, depth)) = stack.pop() {
        if report.nodes.len() >= max_nodes {
            report.truncated_by_node_limit = true;
            break;
        }
        report.nodes.push(NodeRecord {
            path: path.clone(),
            depth,
            role: node.role.clone(),
            role_kind: classify_role(&node.role),
            name: node.name.clone(),
        });
        if depth >= max_depth && !node.children.is_empty() {
            report.truncated_by_depth = true;
            continue;
        }
        for (index, child) in node.children.iter().enumerate().rev() {
            let mut child_path = path.clone();
            child_path.push(index);
            stack.push((child, child_path, depth + 1));
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> AccessibleNode {
        serde_json::from_str(
            r#"{
            "role":"application","name":"Example",
            "children":[
              {"role":"menu bar","name":"Main","children":[
                {"role":"menu","name":"File","children":[
                  {"role":"menu item","name":"Open"},
                  {"role":"menu item","name":"Exit"}
                ]}
              ]},
              {"role":"button","name":"Help"}
            ]
        }"#,
        )
        .expect("fixture parses")
    }

    #[test]
    fn walks_nested_nodes_in_stable_order_without_actions() {
        let report = walk_bounded(&fixture(), 5, 20);
        let names: Vec<_> = report.nodes.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["Example", "Main", "File", "Open", "Exit", "Help"]);
        assert_eq!(report.nodes[3].path, [0, 0, 0]);
        assert_eq!(report.nodes[1].role_kind, MenuRoleKind::MenuBar);
        assert_eq!(report.nodes[2].role_kind, MenuRoleKind::Menu);
        assert_eq!(report.nodes[3].role_kind, MenuRoleKind::MenuItem);
        assert_eq!(report.nodes[5].role_kind, MenuRoleKind::Other);
        assert!(!report.truncated_by_depth);
        assert!(!report.truncated_by_node_limit);
    }

    #[test]
    fn depth_limit_reports_truncation() {
        let report = walk_bounded(&fixture(), 1, 20);
        assert!(report.truncated_by_depth);
        assert_eq!(report.nodes.len(), 3);
    }

    #[test]
    fn node_limit_reports_truncation() {
        let report = walk_bounded(&fixture(), 10, 3);
        assert_eq!(report.nodes.len(), 3);
        assert!(report.truncated_by_node_limit);
    }

    #[test]
    fn zero_node_limit_returns_empty_report() {
        let report = walk_bounded(&fixture(), 10, 0);
        assert!(report.nodes.is_empty());
        assert!(report.truncated_by_node_limit);
    }
}
