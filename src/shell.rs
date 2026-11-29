// SPDX-License-Identifier: GPL-3.0-or-later

//! GNOME Shell integration over the `org.gnome.Shell.Extensions` D-Bus API.
//!
//! The sandbox-friendly proxy service (`org.gnome.Shell.Extensions`,
//! `/org/gnome/Shell/Extensions`) is preferred; the original object on
//! `org.gnome.Shell` is used as a fallback for native builds and older shells.

use std::collections::HashMap;

use anyhow::{Context, Result};
use zbus::{Connection, OwnedVariant, Proxy};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtensionState {
    Active,
    Inactive,
    Error,
    OutOfDate,
    Downloading,
    Initialized,
    Deactivating,
    Activating,
    Uninstalled,
    Unknown(i32),
}

impl ExtensionState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Active => "Active",
            Self::Inactive => "Inactive",
            Self::Error => "Error",
            Self::OutOfDate => "Out of date",
            Self::Downloading => "Downloading",
            Self::Initialized => "Initialized",
            Self::Deactivating => "Deactivating",
            Self::Activating => "Activating",
            Self::Uninstalled => "Uninstalled",
            Self::Unknown(_) => "Unknown",
        }
    }
}

impl From<i32> for ExtensionState {
    fn from(value: i32) -> Self {
        match value {
            1 => Self::Active,
            2 => Self::Inactive,
            3 => Self::Error,
            4 => Self::OutOfDate,
            5 => Self::Downloading,
            6 => Self::Initialized,
            7 => Self::Deactivating,
            8 => Self::Activating,
            99 => Self::Uninstalled,
            other => Self::Unknown(other),
        }
    }
}

#[derive(Debug, Clone)]
pub struct InstalledExtension {
    pub uuid: String,
    pub name: String,
    pub description: String,
    pub state: ExtensionState,
    pub is_system: bool,
    pub version: Option<i64>,
    pub path: String,
    pub error: Option<String>,
    pub has_prefs: bool,
}

#[derive(Clone)]
pub struct ShellClient {
    conn: Connection,
    proxy: Proxy<'static>,
}

impl ShellClient {
    /// Connect to GNOME Shell, preferring the sandbox-friendly proxy service.
    pub fn connect() -> Result<Self> {
        zbus::block_on(async {
            let conn = Connection::session()
                .await
                .context("cannot connect to the session bus")?;

            let proxy = match Proxy::new(
                &conn,
                "org.gnome.Shell.Extensions",
                "/org/gnome/Shell/Extensions",
                "org.gnome.Shell.Extensions",
            )
            .await
            {
                Ok(proxy) => proxy,
                Err(_) => Proxy::new(
                    &conn,
                    "org.gnome.Shell",
                    "/org/gnome/Shell",
                    "org.gnome.Shell.Extensions",
                )
                .await
                .context("GNOME Shell extensions service is not available")?,
            };

            Ok(Self { conn, proxy })
        })
    }

    pub fn shell_version(&self) -> Result<String> {
        zbus::block_on(async {
            self.proxy
                .get_property::<String>("ShellVersion")
                .await
                .context("cannot read the Shell version")
        })
    }

    pub fn list(&self) -> Result<Vec<InstalledExtension>> {
        zbus::block_on(async {
            let map: HashMap<String, HashMap<String, OwnedVariant>> = self
                .proxy
                .call("ListExtensions", &())
                .await
                .context("ListExtensions failed")?;
            Ok(map
                .into_iter()
                .map(|(uuid, info)| parse(uuid, info))
                .collect())
        })
    }

    pub fn info(&self, uuid: &str) -> Result<InstalledExtension> {
        zbus::block_on(async {
            let info: HashMap<String, OwnedVariant> = self
                .proxy
                .call("GetExtensionInfo", &(uuid,))
                .await
                .with_context(|| format!("GetExtensionInfo failed for {uuid}"))?;
            Ok(parse(uuid.to_string(), info))
        })
    }

    pub fn reload(&self, uuid: &str) -> Result<()> {
        zbus::block_on(async {
            self.proxy
                .call::<_, _, ()>("ReloadExtension", &(uuid,))
                .await
                .with_context(|| format!("ReloadExtension failed for {uuid}"))
        })
    }

    /// Ask GNOME Shell to update all extensions that have newer versions.
    pub fn check_for_updates(&self) -> Result<()> {
        zbus::block_on(async {
            self.proxy
                .call::<_, _, ()>("CheckForUpdates", &())
                .await
                .context("CheckForUpdates failed")
        })
    }

    pub fn set_enabled(&self, uuid: &str, enabled: bool) -> Result<bool> {
        zbus::block_on(async {
            let method = if enabled {
                "EnableExtension"
            } else {
                "DisableExtension"
            };
            self.proxy
                .call::<_, _, bool>(method, &(uuid,))
                .await
                .with_context(|| format!("{method} failed for {uuid}"))
        })
    }

    /// Ask GNOME Shell to download and install an extension from
    /// extensions.gnome.org. The app never needs to write to the extensions
    /// directory itself for this path.
    pub fn install_remote(&self, uuid: &str) -> Result<String> {
        zbus::block_on(async {
            self.proxy
                .call::<_, _, String>("InstallRemoteExtension", &(uuid,))
                .await
                .with_context(|| format!("InstallRemoteExtension failed for {uuid}"))
        })
    }

    pub fn uninstall(&self, uuid: &str) -> Result<bool> {
        zbus::block_on(async {
            self.proxy
                .call::<_, _, bool>("UninstallExtension", &(uuid,))
                .await
                .with_context(|| format!("UninstallExtension failed for {uuid}"))
        })
    }

    pub fn errors(&self, uuid: &str) -> Result<Vec<String>> {
        zbus::block_on(async {
            self.proxy
                .call::<_, _, Vec<String>>("GetExtensionErrors", &(uuid,))
                .await
                .with_context(|| format!("GetExtensionErrors failed for {uuid}"))
        })
    }

    pub fn open_prefs(&self, uuid: &str) -> Result<()> {
        zbus::block_on(async {
            let options: HashMap<String, OwnedVariant> = HashMap::new();
            self.proxy
                .call::<_, _, ()>("OpenExtensionPrefs", &(uuid, "", options))
                .await
                .with_context(|| format!("OpenExtensionPrefs failed for {uuid}"))
        })
    }

    /// Ask the host file manager to reveal an extension directory through the
    /// xdg-desktop-portal API — no host filesystem access is required.
    pub fn reveal_path(&self, path: &str) -> Result<()> {
        let file = gtk4::gio::File::for_path(path);
        let uri = gtk4::gio::prelude::FileExt::uri(&file).to_string();
        zbus::block_on(async {
            let portal = Proxy::new(
                &self.conn,
                "org.freedesktop.portal.Desktop",
                "/org/freedesktop/portal/desktop",
                "org.freedesktop.portal.FileManager",
            )
            .await
            .context("cannot reach the file manager portal")?;
            let options: HashMap<String, OwnedVariant> = HashMap::new();
            portal
                .call::<_, _, ()>("ShowInFolder", &(uri, options))
                .await
                .context("ShowInFolder failed")
        })
    }
}

fn get_string(info: &HashMap<String, OwnedVariant>, key: &str) -> Option<String> {
    info.get(key)
        .and_then(|v| <&str>::try_from(v).ok())
        .map(str::to_string)
}

fn get_i64(info: &HashMap<String, OwnedVariant>, key: &str) -> Option<i64> {
    info.get(key).and_then(|v| i64::try_from(v).ok())
}

fn get_f64(info: &HashMap<String, OwnedVariant>, key: &str) -> Option<f64> {
    info.get(key).and_then(|v| f64::try_from(v).ok())
}

fn get_bool(info: &HashMap<String, OwnedVariant>, key: &str) -> Option<bool> {
    info.get(key).and_then(|v| bool::try_from(v).ok())
}

fn parse(uuid: String, info: HashMap<String, OwnedVariant>) -> InstalledExtension {
    InstalledExtension {
        name: get_string(&info, "name").unwrap_or_else(|| uuid.clone()),
        description: get_string(&info, "description").unwrap_or_default(),
        state: ExtensionState::from(get_i64(&info, "state").unwrap_or(0) as i32),
        is_system: get_f64(&info, "type").unwrap_or(0.0) < 1.5,
        version: get_i64(&info, "version"),
        path: get_string(&info, "path").unwrap_or_default(),
        error: get_string(&info, "error"),
        has_prefs: get_bool(&info, "hasPrefs").unwrap_or(false),
        uuid,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extension(state: i64, type_: f64, name: &str) -> InstalledExtension {
        let mut info = HashMap::new();
        info.insert(
            "name".to_string(),
            OwnedVariant::from(zbus::Str::from(name)),
        );
        info.insert(
            "description".to_string(),
            OwnedVariant::from(zbus::Str::from("A test")),
        );
        info.insert("state".to_string(), OwnedVariant::from(state));
        info.insert("type".to_string(), OwnedVariant::from(type_));
        info.insert("version".to_string(), OwnedVariant::from(7_i64));
        info.insert(
            "path".to_string(),
            OwnedVariant::from(zbus::Str::from("/tmp/test@example.org")),
        );
        info.insert("hasPrefs".to_string(), OwnedVariant::from(true));
        parse("test@example.org".to_string(), info)
    }

    #[test]
    fn parses_user_extension() {
        let ext = extension(1, 2.0, "Test");
        assert_eq!(ext.name, "Test");
        assert_eq!(ext.state, ExtensionState::Active);
        assert!(!ext.is_system);
        assert_eq!(ext.version, Some(7));
        assert!(ext.has_prefs);
    }

    #[test]
    fn parses_system_extension_in_error_state() {
        let ext = extension(3, 1.0, "System Test");
        assert!(ext.is_system);
        assert_eq!(ext.state, ExtensionState::Error);
        assert_eq!(ExtensionState::Error.label(), "Error");
    }

    #[test]
    fn unknown_state_is_preserved() {
        assert_eq!(ExtensionState::from(42), ExtensionState::Unknown(42));
    }
}
