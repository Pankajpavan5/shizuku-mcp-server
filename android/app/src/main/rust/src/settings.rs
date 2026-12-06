//! App-private settings. JSON file in internal storage. 0600 perms.
//! Authorization key (token) is NEVER logged. Never sent anywhere but the
//! Authorization header to the configured relay URL.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const SETTINGS_FILE: &str = "settings.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    /// WebSocket URL, e.g. wss://host/relay. /relay appended if missing.
    #[serde(default = "default_ws_url")]
    pub ws_url: String,
    /// Authorization key (masked in UI; sent as Bearer). Never logged.
    #[serde(default)]
    pub auth_key: String,
    /// Device display name.
    #[serde(default)]
    pub device_name: String,
    /// User Connect state. Reconnect with backoff only while true.
    #[serde(default)]
    pub connect_enabled: bool,
}

fn default_ws_url() -> String {
    "wss://".to_string()
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            ws_url: default_ws_url(),
            auth_key: String::new(),
            device_name: String::new(),
            connect_enabled: false,
        }
    }
}

impl Settings {
    pub fn path(dir: &Path) -> PathBuf {
        dir.join(SETTINGS_FILE)
    }

    pub fn load(dir: &Path) -> Settings {
        let p = Self::path(dir);
        match fs::read_to_string(&p) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_default(),
            Err(_) => Settings::default(),
        }
    }

    /// Persist app-private with 0600. Writes temp + rename for atomicity.
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        fs::create_dir_all(dir)?;
        let p = Self::path(dir);
        let tmp = dir.join(format!("{SETTINGS_FILE}.tmp"));

        let json = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;

        {
            let mut f = open_0600(&tmp)?;
            f.write_all(json.as_bytes())?;
            f.flush()?;
        }
        // rename within same dir; reset perms on target too.
        fs::rename(&tmp, &p)?;
        set_0600(&p)?;
        Ok(())
    }
}

#[cfg(unix)]
fn open_0600(path: &Path) -> std::io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn open_0600(path: &Path) -> std::io::Result<fs::File> {
    fs::OpenOptions::new().write(true).create(true).truncate(true).open(path)
}

#[cfg(unix)]
fn set_0600(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn set_0600(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Normalize relay URL: ensure scheme, append /relay if no path.
pub fn relay_url(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    // TLS only, except loopback for local testing. The relay bearer token must
    // never cross a cleartext network.
    let is_tls = t.starts_with("wss://");
    let is_loopback = t.starts_with("ws://127.0.0.1")
        || t.starts_with("ws://localhost")
        || t.starts_with("ws://[::1]");
    if !is_tls && !is_loopback {
        return None;
    }
    let trimmed = t.trim_end_matches('/');
    if trimmed.ends_with("/relay") {
        Some(trimmed.to_string())
    } else {
        // append /relay if path empty or not already /relay
        Some(format!("{trimmed}/relay"))
    }
}
