//! Validation for externally configured D-Bus endpoints.
//!
//! Validate names and object paths before attempting a bus connection so a
//! malformed mapping fails at startup instead of looking like a transient app
//! disconnect.

/// Validate a D-Bus bus name (well-known or unique) and object path.
pub fn validate_dbus_endpoint(destination: &str, object_path: &str) -> Result<(), String> {
    if !valid_bus_name(destination) {
        return Err(format!("invalid D-Bus destination name: {destination:?}"));
    }
    if !valid_object_path(object_path) {
        return Err(format!("invalid D-Bus object path: {object_path:?}"));
    }
    Ok(())
}

/// Validate both GTK menu and action endpoints, including an optional window action group.
pub fn validate_gtk_endpoints(
    menu_destination: &str,
    menu_object_path: &str,
    actions_destination: &str,
    app_actions_object_path: &str,
    window_actions_object_path: Option<&str>,
) -> Result<(), String> {
    validate_dbus_endpoint(menu_destination, menu_object_path)?;
    validate_dbus_endpoint(actions_destination, app_actions_object_path)?;
    if let Some(path) = window_actions_object_path {
        if !valid_object_path(path) {
            return Err(format!("invalid GTK window actions object path: {path:?}"));
        }
    }
    Ok(())
}

fn valid_bus_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 255 || name.contains(':') && !name.starts_with(':') {
        return false;
    }
    let (body, unique) = name
        .strip_prefix(':')
        .map_or((name, false), |body| (body, true));
    let parts: Vec<_> = body.split('.').collect();
    if parts.len() < 2 || parts.iter().any(|part| part.is_empty()) {
        return false;
    }
    parts.iter().all(|part| {
        let mut chars = part.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        (unique || first.is_ascii_alphabetic() || first == '_')
            && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
            && (first.is_ascii_alphanumeric() || first == '_' || first == '-')
    })
}

fn valid_object_path(path: &str) -> bool {
    if path == "/" {
        return true;
    }
    if !path.starts_with('/') || path.ends_with('/') {
        return false;
    }
    path[1..].split('/').all(|part| {
        !part.is_empty()
            && part
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_well_known_and_unique_bus_names_and_valid_paths() {
        assert!(validate_dbus_endpoint("org.example.Editor", "/org/gtk/Menus").is_ok());
        assert!(validate_dbus_endpoint(":1.42", "/com/canonical/menu").is_ok());
        assert!(validate_dbus_endpoint("org.example.App", "/").is_ok());
    }

    #[test]
    fn rejects_malformed_bus_names_and_object_paths() {
        for name in [
            "",
            "org",
            "org..App",
            "org.example App",
            "1org.example.App",
            "org.example.App/",
        ] {
            assert!(
                validate_dbus_endpoint(name, "/valid/path").is_err(),
                "{name}"
            );
        }
        for path in [
            "",
            "relative/path",
            "/trailing/",
            "/double//slash",
            "/bad-char!",
        ] {
            assert!(
                validate_dbus_endpoint("org.example.App", path).is_err(),
                "{path}"
            );
        }
    }

    #[test]
    fn validates_all_gtk_object_paths() {
        assert!(
            validate_gtk_endpoints(
                "org.example.App",
                "/org/gtk/Menus",
                "org.example.App",
                "/org/gtk/Actions",
                Some("/org/gtk/WindowActions")
            )
            .is_ok()
        );
        assert!(
            validate_gtk_endpoints(
                "org.example.App",
                "/org/gtk/Menus",
                "org.example.App",
                "/org/gtk/Actions",
                Some("not/an/object/path")
            )
            .is_err()
        );
    }
}
