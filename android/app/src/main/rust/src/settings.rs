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
    if t.is_empty() || t.contains('?') || t.contains('#') {
        return None;
    }
    let authority = t
        .strip_prefix("wss://")
        .or_else(|| t.strip_prefix("ws://"))
        .unwrap_or_default()
        .split('/')
        .next()
        .unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    // TLS only, except loopback for local testing. The relay bearer token must
    // never cross a cleartext network.
    let is_tls = t.starts_with("wss://");
    let is_loopback = is_loopback_ws(t);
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

/// True only for `ws://` URLs whose authority host is exactly a loopback host
/// (`127.0.0.1`, `localhost`, `::1`). Parses the authority instead of
/// prefix-matching, so `ws://127.0.0.1.evil.example`, `ws://localhost@evil`
/// and similar bypasses fail closed. Userinfo (`@`) is rejected outright.
fn is_loopback_ws(t: &str) -> bool {
    let Some(rest) = t.strip_prefix("ws://") else {
        return false;
    };
    let authority = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let host = if let Some(rest) = authority.strip_prefix('[') {
        let Some(end) = rest.find(']') else {
            return false;
        };
        let after = &rest[end + 1..];
        if !after.is_empty() && !after.starts_with(':') {
            return false;
        }
        &rest[..end]
    } else {
        authority.split(':').next().unwrap_or_default()
    };
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_ws_exact_host_only() {
        assert!(is_loopback_ws("ws://127.0.0.1:10000/relay"));
        assert!(is_loopback_ws("ws://localhost/relay"));
        assert!(is_loopback_ws("ws://[::1]:10000/relay"));
        // Prefix bypasses from review must fail closed.
        assert!(!is_loopback_ws("ws://127.0.0.1.evil.example/relay"));
        assert!(!is_loopback_ws("ws://localhost.evil.example/relay"));
        assert!(!is_loopback_ws("ws://127.0.0.1@evil.example/relay"));
        assert!(!is_loopback_ws("ws://[::1].evil.example/relay"));
        assert!(!is_loopback_ws("ws://evil.example/relay"));
        assert!(!is_loopback_ws("wss://127.0.0.1/relay"));
    }

    #[test]
    fn relay_url_rejects_cleartext_non_loopback() {
        assert_eq!(relay_url("ws://127.0.0.1.evil.example"), None);
        assert_eq!(relay_url("ws://localhost@evil.example"), None);
        assert!(relay_url("wss://gw.example.com").is_some());
        assert!(relay_url("ws://localhost:10000").is_some());
        assert_eq!(relay_url("wss://"), None);
        assert_eq!(relay_url("wss://gw.example.com/relay?x=1"), None);
        assert_eq!(relay_url("wss://gw.example.com/relay#f"), None);
    }
}
