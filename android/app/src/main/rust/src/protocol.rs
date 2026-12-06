//! Shizuku Gateway Protocol v1 — wire types (docs/PROTOCOL.md).
//! JSON snake_case. Timestamps i64 epoch milliseconds. Unknown fields ignored.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PROTOCOL_VERSION: i64 = 1;
pub const APP_VERSION: &str = "1.0";

/// Ping/pong cadence (server sends ping every 30s; client answers <10s).
pub const PING_INTERVAL_MS: i64 = 30_000;
pub const PONG_DEADLINE_MS: i64 = 10_000;

/// run limits (PROTOCOL §4.1).
pub const RUN_CMD_MAX_BYTES: usize = 65_536;
pub const RUN_TIMEOUT_MIN_MS: u64 = 1_000;
pub const RUN_TIMEOUT_MAX_MS: u64 = 120_000;
pub const OUTPUT_CAP: usize = 65_536;

/// screenshot limits.
pub const SCREENSHOT_TIMEOUT_MS: u64 = 15_000;
pub const SCREENSHOT_MAX_BYTES: usize = 1_048_576; // 1 MiB
/// Screenshot raw-capture cap before downscale (generous).
pub const SCREENSHOT_RAW_CAP: usize = 32 * 1_048_576;
/// Longest-side downscale ladder (PROTOCOL §4.2 + brief).
pub const SCREENSHOT_SCALES: [u32; 3] = [1920, 1280, 800];

/// Idle auto-disconnect: 30 minutes with no run/screenshot command.
pub const IDLE_DISCONNECT_MS: i64 = 30 * 60 * 1000;

// --- Envelope -------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope {
    pub v: i64,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub ts_ms: i64,
    #[serde(default)]
    pub payload: Value,
}

pub mod kind {
    pub const REGISTER: &str = "register";
    pub const REGISTER_ACK: &str = "register_ack"; // inside a presence frame
    pub const PING: &str = "ping";
    pub const PONG: &str = "pong";
    pub const REQUEST: &str = "request";
    pub const RESPONSE: &str = "response";
    pub const PRESENCE: &str = "presence";
    pub const DISCONNECT: &str = "disconnect";
}

pub fn now_ms() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn envelope(kind: &str, id: &str, payload: Value) -> Envelope {
    Envelope {
        v: PROTOCOL_VERSION,
        kind: kind.to_string(),
        id: id.to_string(),
        ts_ms: now_ms(),
        payload,
    }
}

// --- register -------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct RegisterPayload {
    pub device_id: String,
    pub name: String,
    pub app_version: String,
    pub protocol: i64,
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

// --- ping snapshot --------------------------------------------------------

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct OnlineDevice {
    #[serde(default)]
    pub device_id: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PingPayload {
    #[serde(default)]
    pub online: Vec<OnlineDevice>,
    #[serde(default)]
    pub truncated: bool,
}

// --- requests -------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Run,
    Screenshot,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RequestPayload {
    pub request_id: String,
    pub tool: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

// --- responses ------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct ResponsePayload {
    pub request_id: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<RespError>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RespError {
    pub code: String,
    pub message: String,
}

/// Error codes (PROTOCOL §3).
pub mod err {
    pub const DEVICE_REQUIRED: &str = "DEVICE_REQUIRED";
    pub const DEVICE_OFFLINE: &str = "DEVICE_OFFLINE";
    pub const SHIZUKU_UNAVAILABLE: &str = "SHIZUKU_UNAVAILABLE";
    pub const SHIZUKU_DENIED: &str = "SHIZUKU_DENIED";
    pub const COMMAND_TIMEOUT: &str = "COMMAND_TIMEOUT";
    pub const COMMAND_DISALLOWED: &str = "COMMAND_DISALLOWED";
    pub const INVALID_ARGUMENT: &str = "INVALID_ARGUMENT";
    pub const RATE_LIMITED: &str = "RATE_LIMITED";
    pub const DEVICE_BUSY: &str = "DEVICE_BUSY";
    pub const OUTCOME_UNKNOWN: &str = "OUTCOME_UNKNOWN";
    pub const PROTOCOL: &str = "PROTOCOL";
    pub const AUTH: &str = "AUTH";
    pub const INTERNAL: &str = "INTERNAL";
}

// --- results --------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct RunResult {
    pub code: String,
    pub device_id: String,
    pub request_id: String,
    pub stdout: String,
    pub stderr: String,
    /// null on timeout.
    pub exit_code: Option<i64>,
    pub duration_ms: i64,
    pub truncated: bool,
    pub encoding_lossy: bool,
    pub outcome_unknown: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScreenshotResult {
    pub code: String,
    pub device_id: String,
    pub request_id: String,
    pub png_base64: String,
    pub width: u32,
    pub height: u32,
    pub bytes: usize,
}
