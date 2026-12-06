use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use rand::RngCore;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, oneshot};

pub const PROTOCOL: u32 = 1;
pub const RATE_LIMIT: usize = 30;
pub const RATE_WINDOW_MS: i64 = 60_000;
pub const MAX_STDOUT: usize = 65_536;
pub const MAX_STDERR: usize = 65_536;
pub const MAX_SCREENSHOT_BYTES: usize = 1_048_576;
pub const MAX_COMMAND_BYTES: usize = 65_536;
pub const PING_EVERY_MS: i64 = 30_000;
pub const PONG_WINDOW_MS: i64 = 10_000;
pub const OFFLINE_AFTER_MS: i64 = 90_000;
pub const COMMAND_RING: usize = 30;
pub const AUDIT_RING: usize = 1000;

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut buf);
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256(input: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(input);
    let out = hasher.finalize();
    let mut hash = [0u8; 32];
    hash.copy_from_slice(&out);
    hash
}

/// Constant-time compare. No early exit on a differing byte.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn bearer(headers: &axum::http::HeaderMap) -> Option<String> {
    let mut parts = headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .split_whitespace();
    if !parts.next()?.eq_ignore_ascii_case("Bearer") {
        return None;
    }
    let token = parts.next()?.trim().to_string();
    if token.is_empty() || parts.next().is_some() {
        return None;
    }
    Some(token)
}

// Char-boundary-safe bound for device-supplied ring fields.
fn truncate_field(s: &str) -> String {
    s.chars().take(64).collect()
}

#[derive(Clone)]
pub struct Config {
    pub relay_token_hash: [u8; 32],
    pub mcp_token_hash: [u8; 32],
    pub admin_token_hash: [u8; 32],
    pub host_window_ms: u64,
    pub github_repo: String,
    pub app_release_tag: String,
    pub server_build: String,
    pub port: u16,
    pub public_base_url: String,
}

fn token_from_env(name: &str) -> Result<String, String> {
    let value = std::env::var(name).map_err(|_| format!("{name} is required"))?;
    if value.len() < 32 {
        return Err(format!("{name} must be at least 32 bytes"));
    }
    Ok(value)
}

impl Config {
    pub fn from_env() -> Result<Config, String> {
        let relay = token_from_env("RELAY_TOKEN")?;
        let mcp = token_from_env("MCP_TOKEN")?;
        let admin = token_from_env("ADMIN_TOKEN")?;
        if relay == mcp || relay == admin || mcp == admin {
            return Err("tokens must be different from each other".into());
        }
        let host_window_ms = std::env::var("HOST_WINDOW_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(120_000);
        if host_window_ms < 7_000 {
            return Err(
                "HOST_WINDOW_MS below 7000: launch is blocked by the host-window gate".into(),
            );
        }
        let port = std::env::var("PORT")
            .ok()
            .and_then(|v| v.parse::<u16>().ok())
            .unwrap_or(10_000);
        Ok(Config {
            relay_token_hash: sha256(relay.as_bytes()),
            mcp_token_hash: sha256(mcp.as_bytes()),
            admin_token_hash: sha256(admin.as_bytes()),
            host_window_ms,
            github_repo: std::env::var("GITHUB_REPO")
                .unwrap_or_else(|_| "Pankajpavan5/shizuku-mcp-server".into()),
            app_release_tag: std::env::var("APP_RELEASE_TAG").unwrap_or_else(|_| "v1.0".into()),
            server_build: std::env::var("SERVER_BUILD").unwrap_or_else(|_| "dev".into()),
            port,
            public_base_url: std::env::var("PUBLIC_BASE_URL").unwrap_or_default(),
        })
    }
}

#[derive(Clone, Debug, Default, Serialize, serde::Deserialize)]
pub struct DeviceInfo {
    #[serde(default)]
    pub android_version: String,
    #[serde(default)]
    pub sdk: i32,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub manufacturer: String,
    #[serde(default)]
    pub abi: String,
    #[serde(default)]
    pub uptime_ms: i64,
}

pub enum RelayOut {
    Text(String),
    Close(u16),
}

pub struct Device {
    pub device_id: String,
    pub name: String,
    pub app_version: String,
    pub info: DeviceInfo,
    pub online: bool,
    pub link_id: String,
    pub tx: Option<mpsc::UnboundedSender<RelayOut>>,
    pub busy_token: Option<String>,
    pub last_seen_ms: i64,
    pub connected_at_ms: i64,
    pub run_times: VecDeque<i64>,
}

pub enum RelayEvent {
    Response(serde_json::Value),
    Disconnected,
}

pub struct Pending {
    pub tx: oneshot::Sender<RelayEvent>,
    pub device_id: String,
    pub link_id: String,
    pub request_id: String,
    pub deadline_ms: i64,
    pub tool: String,
}

pub struct McpSession {
    pub created_ms: i64,
    pub last_ms: i64,
    pub selected: Option<String>,
}

pub struct DashSession {
    pub created_ms: i64,
    pub last_ms: i64,
    pub csrf: String,
}

#[derive(Clone, Serialize)]
pub struct CommandRecord {
    pub ts_ms: i64,
    pub device_id: String,
    pub request_id: String,
    pub tool: String,
    pub code: String,
    pub duration_ms: i64,
}

#[derive(Clone, Serialize)]
pub struct AuditRecord {
    pub ts_ms: i64,
    pub kind: String,
    pub device_id: String,
    pub request_id: String,
    pub code: String,
    pub detail: String,
}

pub struct Data {
    pub started_ms: i64,
    pub devices: HashMap<String, Device>,
    pub pending: HashMap<String, Pending>,
    pub mcp_sessions: HashMap<String, McpSession>,
    pub dash_sessions: HashMap<String, DashSession>,
    pub commands: VecDeque<CommandRecord>,
    pub audit: VecDeque<AuditRecord>,
}

#[derive(Clone)]
pub struct AppState {
    pub cfg: Arc<Config>,
    pub data: Arc<Mutex<Data>>,
}

impl AppState {
    pub fn new(cfg: Config) -> AppState {
        AppState {
            cfg: Arc::new(cfg),
            data: Arc::new(Mutex::new(Data {
                started_ms: now_ms(),
                devices: HashMap::new(),
                pending: HashMap::new(),
                mcp_sessions: HashMap::new(),
                dash_sessions: HashMap::new(),
                commands: VecDeque::new(),
                audit: VecDeque::new(),
            })),
        }
    }

    pub fn audit(&self, kind: &str, device: &str, request: &str, code: &str, detail: &str) {
        let mut d = self.data.lock().unwrap();
        if d.audit.len() >= AUDIT_RING {
            d.audit.pop_front();
        }
        d.audit.push_back(AuditRecord {
            ts_ms: now_ms(),
            kind: kind.into(),
            device_id: truncate_field(device),
            request_id: truncate_field(request),
            code: code.into(),
            detail: detail.chars().take(160).collect(),
        });
    }

    pub fn record_command(
        &self,
        device: &str,
        request: &str,
        tool: &str,
        code: &str,
        duration_ms: i64,
    ) {
        let mut d = self.data.lock().unwrap();
        if d.commands.len() >= COMMAND_RING {
            d.commands.pop_front();
        }
        d.commands.push_back(CommandRecord {
            ts_ms: now_ms(),
            device_id: truncate_field(device),
            request_id: truncate_field(request),
            tool: truncate_field(tool),
            code: code.into(),
            duration_ms,
        });
    }

    /// Release the per-device slot only if the token still owns it.
    pub fn release_slot(&self, device_id: &str, token: &str) {
        let mut d = self.data.lock().unwrap();
        if let Some(dev) = d.devices.get_mut(device_id) {
            if dev.busy_token.as_deref() == Some(token) {
                dev.busy_token = None;
            }
        }
    }

    pub fn effective_timeout_ms(&self, requested: Option<u64>) -> u64 {
        let host_cap = self.cfg.host_window_ms.saturating_sub(5_000);
        let ceiling = 120_000u64.min(host_cap);
        let wanted = requested.unwrap_or(30_000).min(ceiling);
        wanted.max(1_000)
    }

    pub fn online_snapshot(&self) -> (Vec<serde_json::Value>, bool) {
        let d = self.data.lock().unwrap();
        let mut online: Vec<(String, String)> = d
            .devices
            .values()
            .filter(|dev| dev.online)
            .map(|dev| (dev.name.clone(), dev.device_id.clone()))
            .collect();
        online.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        let truncated = online.len() > 50;
        online.truncate(50);
        let list = online
            .into_iter()
            .map(|(name, id)| serde_json::json!({"device_id": id, "name": name}))
            .collect();
        (list, truncated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_compare() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
    }

    #[test]
    fn token_length_is_enforced() {
        std::env::remove_var("RELAY_TOKEN");
        assert!(token_from_env("RELAY_TOKEN").is_err());
    }

    #[test]
    fn timeout_floor_and_ceiling() {
        let mut cfg = Config {
            relay_token_hash: [0; 32],
            mcp_token_hash: [0; 32],
            admin_token_hash: [0; 32],
            host_window_ms: 120_000,
            github_repo: String::new(),
            app_release_tag: String::new(),
            server_build: String::new(),
            port: 0,
            public_base_url: String::new(),
        };
        let state = AppState::new(cfg.clone());
        assert_eq!(state.effective_timeout_ms(Some(5)), 1_000);
        assert_eq!(state.effective_timeout_ms(Some(999_999)), 115_000);
        cfg.host_window_ms = 30_000;
        let state = AppState::new(cfg);
        assert_eq!(state.effective_timeout_ms(Some(60_000)), 25_000);
    }

    #[test]
    fn random_ids_differ() {
        assert_ne!(random_hex(16), random_hex(16));
    }

    #[test]
    fn bearer_is_case_insensitive_and_strict() {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            axum::http::header::AUTHORIZATION,
            axum::http::HeaderValue::from_static("bearer abc"),
        );
        assert_eq!(bearer(&headers).as_deref(), Some("abc"));
        headers.insert(
            axum::http::header::AUTHORIZATION,
            axum::http::HeaderValue::from_static("Bearer abc extra"),
        );
        assert_eq!(bearer(&headers), None);
    }

    #[test]
    fn ring_fields_are_bounded() {
        let cfg = Config {
            relay_token_hash: [0; 32],
            mcp_token_hash: [0; 32],
            admin_token_hash: [0; 32],
            host_window_ms: 120_000,
            github_repo: String::new(),
            app_release_tag: String::new(),
            server_build: String::new(),
            port: 0,
            public_base_url: String::new(),
        };
        let state = AppState::new(cfg);
        let big = "x".repeat(4096);
        state.audit("test", &big, &big, "OK", &big);
        state.record_command(&big, &big, &big, "OK", 1);
        let d = state.data.lock().unwrap();
        assert_eq!(d.audit.back().unwrap().device_id.len(), 64);
        assert_eq!(d.audit.back().unwrap().request_id.len(), 64);
        assert_eq!(d.commands.back().unwrap().tool.len(), 64);
    }
}
