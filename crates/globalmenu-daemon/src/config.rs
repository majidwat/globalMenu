//! Optional per-application endpoint configuration for native menu providers.
use crate::{dbusmenu::DbusMenuEndpoint, gtk::GtkEndpoint};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    env, fs,
    io::Read,
    path::{Path, PathBuf},
};

const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DaemonConfig {
    /// Keys must match the application ID reported by the active window tracker.
    #[serde(default)]
    pub gtk: BTreeMap<String, GtkEndpoint>,
    /// Keys must match the application ID reported by the active window tracker.
    #[serde(default)]
    pub dbusmenu: BTreeMap<String, DbusMenuEndpoint>,
}

impl DaemonConfig {
    /// Load the explicit GLOBALMENU_CONFIG file, or the standard XDG config path.
    /// A missing default file means an empty configuration; an explicitly named
    /// but missing file is an error so typos cannot silently disable endpoints.
    pub fn load_default() -> Result<Self, String> {
        if let Some(path) = env::var_os("GLOBALMENU_CONFIG") {
            return Self::load_required(Path::new(&path));
        }
        let path = if let Some(config_home) = env::var_os("XDG_CONFIG_HOME") {
            PathBuf::from(config_home).join("globalmenu/config.json")
        } else if let Some(home) = env::var_os("HOME") {
            PathBuf::from(home).join(".config/globalmenu/config.json")
        } else {
            return Ok(Self::default());
        };
        match Self::read_path(&path) {
            Ok(config) => Ok(config),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(format!("cannot read {}: {error}", path.display())),
        }
    }

    fn load_required(path: &Path) -> Result<Self, String> {
        Self::read_path(path).map_err(|error| format!("cannot read {}: {error}", path.display()))
    }

    fn read_path(path: &Path) -> std::io::Result<Self> {
        let file = fs::File::open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "configuration path is not a regular file",
            ));
        }
        if metadata.len() > MAX_CONFIG_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "configuration exceeds the 1 MiB size limit",
            ));
        }
        let mut bytes = Vec::new();
        file.take(MAX_CONFIG_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_CONFIG_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "configuration grew beyond the 1 MiB size limit while being read",
            ));
        }
        serde_json::from_slice(&bytes)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_application_endpoint_maps() {
        let config: DaemonConfig = serde_json::from_str(
            r#"{
              "gtk": {
                "org.example.Editor": {
                  "menu_destination": "org.example.Editor",
                  "menu_object_path": "/org/gtk/Menus",
                  "actions_destination": "org.example.Editor",
                  "app_actions_object_path": "/org/gtk/Actions",
                  "root_group": 0,
                  "root_menu": 0,
                  "application_id": "org.example.Editor",
                  "application_name": "Example Editor"
                }
              },
              "dbusmenu": {
                "org.example.Terminal": {
                  "destination": "org.example.Terminal",
                  "object_path": "/com/canonical/menu",
                  "application_id": "org.example.Terminal",
                  "application_name": "Example Terminal"
                }
              }
            }"#,
        )
        .unwrap();

        assert_eq!(config.gtk.len(), 1);
        assert_eq!(config.dbusmenu.len(), 1);
        assert_eq!(
            config.gtk["org.example.Editor"].menu_object_path,
            "/org/gtk/Menus"
        );
        assert_eq!(
            config.dbusmenu["org.example.Terminal"].object_path,
            "/com/canonical/menu"
        );
    }

    #[test]
    fn rejects_unknown_top_level_configuration_keys() {
        assert!(serde_json::from_str::<DaemonConfig>(r#"{"surprise": true}"#).is_err());
    }
}
