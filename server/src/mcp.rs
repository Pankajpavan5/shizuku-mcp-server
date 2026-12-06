use std::collections::HashMap;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use base64::Engine;
use serde_json::{json, Value};

use crate::error::{ApiError, ApiResult};
use crate::relay::request_frame;
use crate::state::{
    bearer, ct_eq, now_ms, random_hex, sha256, AppState, McpSession, RelayEvent, MAX_COMMAND_BYTES,
    MAX_SCREENSHOT_BYTES, MAX_STDERR, MAX_STDOUT, RATE_LIMIT, RATE_WINDOW_MS,
};

const SESSION_HEADER: &str = "mcp-session-id";
const MCP_IDLE_MS: i64 = 2 * 60 * 60 * 1000;
const MCP_ABSOLUTE_MS: i64 = 8 * 60 * 60 * 1000;
const MCP_SESSION_CAP: usize = 1024;

fn json_response(value: Value, session: Option<String>) -> Response {
    let mut res = Json(value).into_response();
    if let Some(sid) = session {
        if let Ok(value) = HeaderValue::from_str(&sid) {
            res.headers_mut()
                .insert(HeaderName::from_static("mcp-session-id"), value);
        }
    }
    res
}

fn rpc_ok(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn rpc_err(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

// Absent Origin is fine for non-browser clients; configured base is the allowlist.
pub(crate) fn origin_allowed(headers: &HeaderMap, base: &str) -> bool {
    let Some(origin) = headers.get("origin") else {
        return true;
    };
    let base = base.trim_end_matches('/');
    origin
        .to_str()
        .map(|o| base.is_empty() || o.trim_end_matches('/') == base)
        .unwrap_or(false)
}

fn cap_sessions(sessions: &mut HashMap<String, McpSession>) {
    while sessions.len() >= MCP_SESSION_CAP {
        let Some(oldest) = sessions
            .iter()
            .min_by_key(|(_, s)| s.last_ms)
            .map(|(id, _)| id.to_string())
        else {
            break;
        };
        sessions.remove(&oldest);
    }
}

// A cancelled HTTP request drops this future mid-dispatch, past the normal cleanup.
struct DispatchGuard {
    state: AppState,
    device_id: String,
    request_id: String,
    armed: bool,
}

impl Drop for DispatchGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        self.state
            .data
            .lock()
            .unwrap()
            .pending
            .remove(&self.request_id);
        self.state.release_slot(&self.device_id, &self.request_id);
    }
}

pub async fn mcp_post(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    if !origin_allowed(&headers, &state.cfg.public_base_url) {
        state.audit("auth", "", "", "AUTH", "mcp: bad origin");
        return (StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    let Some(token) = bearer(&headers) else {
        state.audit("auth", "", "", "AUTH", "mcp: missing bearer");
        return (StatusCode::UNAUTHORIZED, "missing mcp token").into_response();
    };
    if !ct_eq(&sha256(token.as_bytes()), &state.cfg.mcp_token_hash) {
        state.audit("auth", "", "", "AUTH", "mcp: bad token");
        return (StatusCode::UNAUTHORIZED, "bad mcp token").into_response();
    }

    let request: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => {
            return json_response(rpc_err(Value::Null, -32700, "parse error"), None);
        }
    };
    if request.is_array() {
        return (
            StatusCode::BAD_REQUEST,
            Json(rpc_err(
                Value::Null,
                -32600,
                "invalid request: batching not supported",
            )),
        )
            .into_response();
    }
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let method = request.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = request.get("params").cloned().unwrap_or(Value::Null);

    if method.is_empty()
        && request.get("jsonrpc").and_then(|v| v.as_str()) == Some("2.0")
        && (request.get("result").is_some() || request.get("error").is_some())
    {
        return StatusCode::ACCEPTED.into_response();
    }
    if request.get("jsonrpc").and_then(|v| v.as_str()) != Some("2.0") || method.is_empty() {
        return json_response(rpc_err(id, -32600, "invalid request"), None);
    }

    // Notifications carry no id and get no body.
    if method.starts_with("notifications/") {
        return StatusCode::ACCEPTED.into_response();
    }
    if id.is_null() {
        return json_response(rpc_err(id, -32600, "invalid request"), None);
    }

    if method == "initialize" {
        let sid = random_hex(24);
        {
            let mut d = state.data.lock().unwrap();
            let now = now_ms();
            d.mcp_sessions.retain(|_, s| {
                now - s.last_ms <= MCP_IDLE_MS && now - s.created_ms <= MCP_ABSOLUTE_MS
            });
            cap_sessions(&mut d.mcp_sessions);
            d.mcp_sessions.insert(
                sid.clone(),
                crate::state::McpSession {
                    created_ms: now_ms(),
                    last_ms: now_ms(),
                    selected: None,
                },
            );
        }
        state.audit("mcp", "", "", "OK", "initialize");
        let result = json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "shizuku-gateway", "version": env!("CARGO_PKG_VERSION")}
        });
        return json_response(rpc_ok(id, result), Some(sid));
    }

    let Some(sid) = headers
        .get(SESSION_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
    else {
        return (
            StatusCode::BAD_REQUEST,
            Json(rpc_err(id, -32001, "AUTH: missing session")),
        )
            .into_response();
    };
    if !session_valid(&state, &sid) {
        return (
            StatusCode::NOT_FOUND,
            Json(rpc_err(id, -32001, "AUTH: session expired")),
        )
            .into_response();
    }
    if let Some(version) = headers.get("mcp-protocol-version") {
        // Keep 2025-03-26 for clients that negotiated the old advertisement.
        match version.to_str() {
            Ok("2025-06-18") | Ok("2025-03-26") => {}
            _ => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(rpc_err(id, -32600, "unsupported protocol version")),
                )
                    .into_response();
            }
        }
    }

    match method {
        "ping" => json_response(rpc_ok(id, json!({})), None),
        "tools/list" => {
            let tools = json!({"tools": tool_definitions()});
            json_response(rpc_ok(id, tools), None)
        }
        "tools/call" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match call_tool(&state, &sid, name, &args).await {
                Ok(result) => json_response(rpc_ok(id, result), None),
                Err(e) if e.code == "INVALID_ARGUMENT" => json_response(
                    rpc_err(id, -32602, &format!("{}: {}", e.code, e.message)),
                    None,
                ),
                Err(e) => json_response(rpc_ok(id, tool_error(&e)), None),
            }
        }
        _ => json_response(rpc_err(id, -32601, "method not found"), None),
    }
}

pub async fn mcp_delete(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if !origin_allowed(&headers, &state.cfg.public_base_url) {
        state.audit("auth", "", "", "AUTH", "mcp delete: bad origin");
        return (StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    let Some(token) = bearer(&headers) else {
        state.audit("auth", "", "", "AUTH", "mcp delete: missing bearer");
        return (StatusCode::UNAUTHORIZED, "missing mcp token").into_response();
    };
    if !ct_eq(&sha256(token.as_bytes()), &state.cfg.mcp_token_hash) {
        state.audit("auth", "", "", "AUTH", "mcp delete: bad token");
        return (StatusCode::UNAUTHORIZED, "bad mcp token").into_response();
    }
    if let Some(sid) = headers.get(SESSION_HEADER).and_then(|v| v.to_str().ok()) {
        state.data.lock().unwrap().mcp_sessions.remove(sid);
    }
    StatusCode::OK.into_response()
}

fn session_valid(state: &AppState, sid: &str) -> bool {
    let mut d = state.data.lock().unwrap();
    let now = now_ms();
    let Some(session) = d.mcp_sessions.get_mut(sid) else {
        return false;
    };
    if now - session.last_ms > MCP_IDLE_MS || now - session.created_ms > MCP_ABSOLUTE_MS {
        d.mcp_sessions.remove(sid);
        return false;
    }
    session.last_ms = now;
    true
}

fn tool_error(e: &ApiError) -> Value {
    json!({
        "content": [{"type": "text", "text": format!("{}: {}", e.code, e.message)}],
        "isError": true
    })
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "devices",
            "description": "List devices known to this gateway and whether each is online.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
        },
        {
            "name": "device_info",
            "description": "Android version and basic hardware details for the selected device.",
            "inputSchema": {
                "type": "object",
                "properties": {"device": {"type": "string", "description": "Device id or name. Omit when one device is online."}},
                "additionalProperties": false
            }
        },
        {
            "name": "run",
            "description": "Run a shell command on the device through Shizuku. Returns stdout, stderr, exit code and duration.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "command": {"type": "string", "description": "Shell command, max 65536 bytes."},
                    "device": {"type": "string", "description": "Device id or name. Omit when one device is online."},
                    "timeout_ms": {"type": "integer", "minimum": 1000, "maximum": 120000}
                },
                "required": ["command"],
                "additionalProperties": false
            }
        },
        {
            "name": "screenshot",
            "description": "Capture the selected device screen as a PNG image.",
            "inputSchema": {
                "type": "object",
                "properties": {"device": {"type": "string", "description": "Device id or name. Omit when one device is online."}},
                "additionalProperties": false
            }
        }
    ])
}

async fn call_tool(state: &AppState, sid: &str, name: &str, args: &Value) -> ApiResult<Value> {
    match name {
        "devices" => {
            let d = state.data.lock().unwrap();
            let selected = d.mcp_sessions.get(sid).and_then(|s| s.selected.clone());
            let mut list: Vec<Value> = d
                .devices
                .values()
                .map(|dev| {
                    json!({
                        "device_id": dev.device_id,
                        "name": dev.name,
                        "online": dev.online,
                        "selected": selected.as_deref() == Some(dev.device_id.as_str()),
                        "model": dev.info.model,
                        "app_version": dev.app_version
                    })
                })
                .collect();
            list.sort_by(|a, b| {
                a["name"]
                    .as_str()
                    .unwrap_or("")
                    .cmp(b["name"].as_str().unwrap_or(""))
            });
            Ok(text_result(&json!({"devices": list}).to_string()))
        }
        "device_info" => {
            let device_id =
                resolve_device(state, sid, args.get("device").and_then(|v| v.as_str()))?;
            let d = state.data.lock().unwrap();
            let dev = d
                .devices
                .get(&device_id)
                .ok_or_else(|| ApiError::new("DEVICE_OFFLINE", "device is not connected"))?;
            let info = json!({
                "device_id": dev.device_id,
                "name": dev.name,
                "online": dev.online,
                "app_version": dev.app_version,
                "android_version": dev.info.android_version,
                "sdk": dev.info.sdk,
                "model": dev.info.model,
                "manufacturer": dev.info.manufacturer,
                "abi": dev.info.abi,
                "uptime_ms": dev.info.uptime_ms
            });
            Ok(text_result(&info.to_string()))
        }
        "run" => {
            let command = args
                .get("command")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ApiError::new("INVALID_ARGUMENT", "command is required"))?;
            if command.len() > MAX_COMMAND_BYTES {
                return Err(ApiError::new(
                    "INVALID_ARGUMENT",
                    "command exceeds 65536 bytes",
                ));
            }
            if command.contains('\0') {
                return Err(ApiError::new(
                    "INVALID_ARGUMENT",
                    "command contains a NUL byte",
                ));
            }
            if let Some(list) = disallowed_commands() {
                let normalized = command.trim();
                if !list.iter().any(|allowed| allowed == normalized) {
                    state.audit(
                        "run",
                        "",
                        "",
                        "COMMAND_DISALLOWED",
                        &format!("len={}", command.len()),
                    );
                    return Err(ApiError::new(
                        "COMMAND_DISALLOWED",
                        "command is not in allowed_commands",
                    ));
                }
            }
            let device_id =
                resolve_device(state, sid, args.get("device").and_then(|v| v.as_str()))?;
            let requested = args.get("timeout_ms").and_then(|v| v.as_u64());
            let result = dispatch(state, &device_id, "run", Some(command), requested).await?;
            let code = result.get("code").and_then(|v| v.as_str()).unwrap_or("OK");
            Ok(json!({
                "content": [{"type": "text", "text": result.to_string()}],
                "isError": code == "COMMAND_TIMEOUT" || code == "OUTCOME_UNKNOWN"
            }))
        }
        "screenshot" => {
            let device_id =
                resolve_device(state, sid, args.get("device").and_then(|v| v.as_str()))?;
            let result = dispatch(state, &device_id, "screenshot", None, Some(15_000)).await?;
            let png = result
                .get("png_base64")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ApiError::new("INTERNAL", "device returned no image"))?;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(png)
                .map_err(|_| ApiError::new("INTERNAL", "device returned invalid base64"))?;
            if bytes.len() > MAX_SCREENSHOT_BYTES {
                return Err(ApiError::new("INTERNAL", "screenshot exceeds 1 MiB"));
            }
            let meta = json!({
                "device_id": result.get("device_id").cloned().unwrap_or(Value::Null),
                "request_id": result.get("request_id").cloned().unwrap_or(Value::Null),
                "width": result.get("width").cloned().unwrap_or(Value::Null),
                "height": result.get("height").cloned().unwrap_or(Value::Null),
                "bytes": bytes.len()
            });
            Ok(json!({
                "content": [
                    {"type": "image", "data": png, "mimeType": "image/png"},
                    {"type": "text", "text": meta.to_string()}
                ],
                "isError": false
            }))
        }
        other => Err(ApiError::new(
            "INVALID_ARGUMENT",
            format!("unknown tool: {other}"),
        )),
    }
}

fn text_result(text: &str) -> Value {
    json!({"content": [{"type": "text", "text": text}], "isError": false})
}

/// `allowed_commands` is opt-in. Default OFF means every command is allowed.
fn disallowed_commands() -> Option<Vec<String>> {
    let raw = std::env::var("ALLOWED_COMMANDS").ok()?;
    if raw.trim().is_empty() {
        return None;
    }
    let mut out = Vec::new();
    for entry in raw.split('\n') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        let dangerous = [';', '|', '&', '$', '`', '\n', '<', '>', '(', ')'];
        if entry.chars().any(|c| dangerous.contains(&c)) {
            // Fail closed: a bad deny list blocks every command.
            return Some(Vec::new());
        }
        out.push(entry.to_string());
    }
    Some(out)
}

fn resolve_device(state: &AppState, sid: &str, arg: Option<&str>) -> ApiResult<String> {
    let mut d = state.data.lock().unwrap();
    let online: Vec<(String, String)> = d
        .devices
        .values()
        .filter(|dev| dev.online)
        .map(|dev| (dev.device_id.clone(), dev.name.clone()))
        .collect();

    let chosen = if let Some(wanted) = arg {
        online
            .iter()
            .find(|(id, name)| id == wanted || name == wanted)
            .map(|(id, _)| id.clone())
            .ok_or_else(|| {
                if d.devices.contains_key(wanted) {
                    ApiError::new("DEVICE_OFFLINE", format!("{wanted} is offline"))
                } else {
                    ApiError::new("INVALID_ARGUMENT", format!("unknown device: {wanted}"))
                }
            })?
    } else {
        let session = d
            .mcp_sessions
            .get(sid)
            .ok_or_else(|| ApiError::new("AUTH", "session expired"))?;
        let remembered = session
            .selected
            .as_ref()
            .filter(|sel| online.iter().any(|(id, _)| id == *sel))
            .cloned();
        if let Some(id) = remembered {
            id
        } else if online.len() == 1 {
            online[0].0.clone()
        } else if online.is_empty() {
            return Err(ApiError::new("DEVICE_OFFLINE", "no device is online"));
        } else {
            return Err(ApiError::new(
                "DEVICE_REQUIRED",
                "several devices are online: pass device",
            ));
        }
    };

    if let Some(session) = d.mcp_sessions.get_mut(sid) {
        session.selected = Some(chosen.clone());
        session.last_ms = now_ms();
    }
    Ok(chosen)
}

async fn dispatch(
    state: &AppState,
    device_id: &str,
    tool: &str,
    command: Option<&str>,
    requested: Option<u64>,
) -> ApiResult<Value> {
    let timeout_ms = if tool == "screenshot" {
        15_000
    } else {
        state.effective_timeout_ms(requested)
    };
    let deadline_ms = now_ms() + timeout_ms as i64 + 5_000;
    let request_id = random_hex(12);
    let (tx, rx) = tokio::sync::oneshot::channel::<RelayEvent>();
    let frame = request_frame(&request_id, tool, command, timeout_ms);

    let (sender, limited) = {
        let mut d = state.data.lock().unwrap();
        let dev = d
            .devices
            .get_mut(device_id)
            .ok_or_else(|| ApiError::new("DEVICE_OFFLINE", "device is not connected"))?;
        if !dev.online {
            return Err(ApiError::new("DEVICE_OFFLINE", "device is offline"));
        }
        if dev.busy_token.is_some() {
            return Err(ApiError::new("DEVICE_BUSY", "another operation is running"));
        }
        let mut limited = false;
        if tool == "run" {
            let now = now_ms();
            while dev
                .run_times
                .front()
                .map(|ts| now - *ts > RATE_WINDOW_MS)
                .unwrap_or(false)
            {
                dev.run_times.pop_front();
            }
            if dev.run_times.len() >= RATE_LIMIT {
                limited = true;
            } else {
                dev.run_times.push_back(now);
            }
        }
        if limited {
            (None, true)
        } else {
            let sender = dev.tx.clone();
            let link_id = dev.link_id.clone();
            if let Some(sender) = sender {
                dev.busy_token = Some(request_id.clone());
                d.pending.insert(
                    request_id.clone(),
                    crate::state::Pending {
                        tx,
                        device_id: device_id.to_string(),
                        link_id,
                        request_id: request_id.clone(),
                        deadline_ms,
                        tool: tool.to_string(),
                    },
                );
                (Some(sender), false)
            } else {
                (None, false)
            }
        }
    };
    let Some(sender) = sender else {
        // The lock is released here: audit is safe.
        if limited {
            state.audit("run", device_id, &request_id, "RATE_LIMITED", "30/min");
            return Err(ApiError::new("RATE_LIMITED", "30 run calls per minute"));
        }
        state.audit(
            "run",
            device_id,
            &request_id,
            "DEVICE_OFFLINE",
            "link closed",
        );
        return Err(ApiError::new("DEVICE_OFFLINE", "device link is closed"));
    };

    if sender.send(crate::state::RelayOut::Text(frame)).is_err() {
        state.data.lock().unwrap().pending.remove(&request_id);
        state.release_slot(device_id, &request_id);
        state.audit(
            "run",
            device_id,
            &request_id,
            "DEVICE_OFFLINE",
            "send failed",
        );
        return Err(ApiError::new("DEVICE_OFFLINE", "device link is closed"));
    }

    let mut guard = DispatchGuard {
        state: state.clone(),
        device_id: device_id.to_string(),
        request_id: request_id.clone(),
        armed: true,
    };
    let started = now_ms();
    let wait = Duration::from_millis((deadline_ms - started).max(0) as u64);
    let outcome = tokio::time::timeout(wait, rx).await;
    guard.armed = false;

    let finish = |code: &str, state: &AppState| {
        state.record_command(device_id, &request_id, tool, code, now_ms() - started);
        state.audit("run", device_id, &request_id, code, tool);
    };

    match outcome {
        Ok(Ok(RelayEvent::Response(payload))) => {
            state.release_slot(device_id, &request_id);
            if payload.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
                let mut result = payload.get("result").cloned().unwrap_or(Value::Null);
                enforce_output_caps(&mut result);
                let code = result
                    .get("code")
                    .and_then(|v| v.as_str())
                    .unwrap_or("OK")
                    .to_string();
                finish(&code, state);
                Ok(result)
            } else {
                let code = payload
                    .get("error")
                    .and_then(|e| e.get("code"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("INTERNAL");
                let message = payload
                    .get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("device error");
                finish(code, state);
                // Timeout/partial-output case: keep what the device produced.
                if let Some(result) = payload.get("result").filter(|v| !v.is_null()) {
                    let mut result = result.clone();
                    enforce_output_caps(&mut result);
                    return Ok(result);
                }
                Err(ApiError::new(static_code(code), message))
            }
        }
        Ok(Ok(RelayEvent::Disconnected)) => {
            crate::relay::spawn_release(
                state.clone(),
                device_id.to_string(),
                request_id.clone(),
                deadline_ms,
            );
            finish("OUTCOME_UNKNOWN", state);
            Err(ApiError::new(
                "OUTCOME_UNKNOWN",
                "device disconnected after dispatch",
            ))
        }
        Ok(Err(_)) | Err(_) => {
            state.data.lock().unwrap().pending.remove(&request_id);
            state.release_slot(device_id, &request_id);
            finish("OUTCOME_UNKNOWN", state);
            Err(ApiError::new(
                "OUTCOME_UNKNOWN",
                "no response before the deadline",
            ))
        }
    }
}

/// Server-side backstop: a buggy or altered relay cannot push oversized text.
fn enforce_output_caps(result: &mut Value) {
    const MARKER: &str = "\n[truncated by gateway]";
    for (key, cap) in [("stdout", MAX_STDOUT), ("stderr", MAX_STDERR)] {
        if let Some(text) = result.get_mut(key).and_then(|v| v.as_str()) {
            if text.len() > cap {
                let limit = cap.saturating_sub(MARKER.len());
                let mut end = limit;
                while end > 0 && !text.is_char_boundary(end) {
                    end -= 1;
                }
                let mut cut = text[..end].to_string();
                cut.push_str(MARKER);
                result[key] = Value::String(cut);
                result["truncated"] = Value::Bool(true);
            }
        }
    }
}

/// Keep error codes inside the locked set.
fn static_code(code: &str) -> &'static str {
    match code {
        "DEVICE_REQUIRED" => "DEVICE_REQUIRED",
        "DEVICE_OFFLINE" => "DEVICE_OFFLINE",
        "SHIZUKU_UNAVAILABLE" => "SHIZUKU_UNAVAILABLE",
        "SHIZUKU_DENIED" => "SHIZUKU_DENIED",
        "COMMAND_TIMEOUT" => "COMMAND_TIMEOUT",
        "COMMAND_DISALLOWED" => "COMMAND_DISALLOWED",
        "INVALID_ARGUMENT" => "INVALID_ARGUMENT",
        "RATE_LIMITED" => "RATE_LIMITED",
        "DEVICE_BUSY" => "DEVICE_BUSY",
        "OUTCOME_UNKNOWN" => "OUTCOME_UNKNOWN",
        "PROTOCOL" => "PROTOCOL",
        "AUTH" => "AUTH",
        _ => "INTERNAL",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_list_has_four_tools() {
        let tools = tool_definitions();
        assert_eq!(tools.as_array().unwrap().len(), 4);
        let names: Vec<&str> = tools
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["devices", "device_info", "run", "screenshot"]);
    }

    #[test]
    fn error_codes_stay_in_the_locked_set() {
        assert_eq!(static_code("SHIZUKU_DENIED"), "SHIZUKU_DENIED");
        assert_eq!(static_code("nope"), "INTERNAL");
    }

    #[test]
    fn origin_check_respects_public_base_url() {
        let mut headers = HeaderMap::new();
        assert!(origin_allowed(&headers, "https://gw.example.com"));
        headers.insert("origin", HeaderValue::from_static("https://gw.example.com"));
        assert!(origin_allowed(&headers, "https://gw.example.com/"));
        assert!(origin_allowed(&headers, ""));
        assert!(!origin_allowed(&headers, "https://evil.example"));
        headers.insert("origin", HeaderValue::from_bytes(b"\xff").unwrap());
        assert!(!origin_allowed(&headers, ""));
    }

    #[test]
    fn session_cap_drops_oldest_last_seen() {
        let mut sessions = HashMap::new();
        for i in 0..=MCP_SESSION_CAP {
            sessions.insert(
                format!("s{i}"),
                McpSession {
                    created_ms: 0,
                    last_ms: i as i64,
                    selected: None,
                },
            );
        }
        cap_sessions(&mut sessions);
        // Pre-insert cap: leaves room for the session about to be inserted.
        assert_eq!(sessions.len(), MCP_SESSION_CAP - 1);
        assert!(!sessions.contains_key("s0"));
    }
}
