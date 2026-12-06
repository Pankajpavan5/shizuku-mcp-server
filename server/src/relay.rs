use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::state::{
    bearer, ct_eq, now_ms, random_hex, sha256, AppState, Device, DeviceInfo, RelayEvent, RelayOut,
    OFFLINE_AFTER_MS, PING_EVERY_MS, PROTOCOL,
};

#[derive(Deserialize)]
struct Frame {
    #[serde(default)]
    v: u32,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    payload: Value,
}

/// Pending request reference: reply channel, deadline, request id.
type PendingRef = (tokio::sync::oneshot::Sender<RelayEvent>, i64, String);

#[derive(Deserialize, Default)]
struct RegisterPayload {
    #[serde(default)]
    device_id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    app_version: String,
    #[serde(default)]
    protocol: u32,
    #[serde(default)]
    android_version: String,
    #[serde(default)]
    sdk: i32,
    #[serde(default)]
    model: String,
    #[serde(default)]
    manufacturer: String,
    #[serde(default)]
    abi: String,
    #[serde(default)]
    uptime_ms: i64,
}

pub async fn relay_upgrade(
    State(state): State<AppState>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let Some(token) = bearer(&headers) else {
        state.audit("auth", "", "", "AUTH", "relay: missing bearer");
        return (StatusCode::UNAUTHORIZED, "missing relay token").into_response();
    };
    if !ct_eq(&sha256(token.as_bytes()), &state.cfg.relay_token_hash) {
        state.audit("auth", "", "", "AUTH", "relay: bad token");
        return (StatusCode::UNAUTHORIZED, "bad relay token").into_response();
    }
    ws.max_message_size(2 * 1024 * 1024)
        .max_frame_size(2 * 1024 * 1024)
        .on_upgrade(move |socket| relay_loop(state, socket))
}

fn frame_json(kind: &str, id: &str, payload: Value) -> String {
    json!({
        "v": PROTOCOL,
        "type": kind,
        "id": id,
        "ts_ms": now_ms(),
        "payload": payload
    })
    .to_string()
}

async fn send_text(socket: &mut WebSocket, text: String) -> Result<(), ()> {
    socket
        .send(Message::Text(Utf8Bytes::from(text)))
        .await
        .map_err(|_| ())
}

async fn close(socket: &mut WebSocket, code: u16, reason: &str) {
    let _ = socket
        .send(Message::Close(Some(CloseFrame {
            code,
            reason: Utf8Bytes::from(reason.to_string()),
        })))
        .await;
}

fn parse(text: &str) -> Result<Frame, ()> {
    serde_json::from_str::<Frame>(text).map_err(|_| ())
}

async fn relay_loop(state: AppState, mut socket: WebSocket) {
    // 1. Wait for register inside 10 seconds.
    let first = tokio::time::timeout(Duration::from_secs(10), socket.recv()).await;
    let register = match first {
        Ok(Some(Ok(Message::Text(text)))) => match parse(text.as_str()) {
            Ok(frame) if frame.kind == "register" => frame,
            _ => {
                close(&mut socket, 1008, "register required").await;
                return;
            }
        },
        _ => {
            close(&mut socket, 1008, "register timeout").await;
            return;
        }
    };

    let payload: RegisterPayload =
        serde_json::from_value(register.payload.clone()).unwrap_or_default();
    let device_id_raw = payload.device_id.trim();
    if device_id_raw.is_empty()
        || device_id_raw.chars().count() > 64
        || payload.protocol != PROTOCOL
    {
        state.audit("relay", "", "", "PROTOCOL", "bad register");
        close(&mut socket, 1008, "bad register").await;
        return;
    }

    let device_id = device_id_raw.to_string();
    let name: String = if payload.name.trim().is_empty() {
        device_id.clone()
    } else {
        payload.name.trim().chars().take(128).collect()
    };
    let link_id = random_hex(8);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<RelayOut>();

    // 2. Insert or replace the device link.
    let (replaced_events, replaced_tx): (
        Vec<PendingRef>,
        Option<tokio::sync::mpsc::UnboundedSender<RelayOut>>,
    ) = {
        let mut d = state.data.lock().unwrap();
        let mut old_events = Vec::new();
        let now = now_ms();
        d.devices
            .retain(|_, dev| dev.online || now - dev.last_seen_ms <= OFFLINE_AFTER_MS);
        let old_tx = d.devices.remove(&device_id).and_then(|d| d.tx);
        // Replace: the old link loses its commands.
        let old_pending: Vec<String> = d
            .pending
            .iter()
            .filter(|(_, p)| p.device_id == device_id)
            .map(|(k, _)| k.clone())
            .collect();
        for key in old_pending {
            if let Some(p) = d.pending.remove(&key) {
                old_events.push((p.tx, p.deadline_ms, p.request_id));
            }
        }
        let info = DeviceInfo {
            android_version: payload.android_version.chars().take(256).collect(),
            sdk: payload.sdk,
            model: payload.model.chars().take(256).collect(),
            manufacturer: payload.manufacturer.chars().take(256).collect(),
            abi: payload.abi.chars().take(256).collect(),
            uptime_ms: payload.uptime_ms,
        };
        let entry = Device {
            device_id: device_id.clone(),
            name: name.clone(),
            app_version: payload.app_version.chars().take(256).collect(),
            info,
            online: true,
            link_id: link_id.clone(),
            tx: Some(tx),
            busy_token: None,
            last_seen_ms: now_ms(),
            connected_at_ms: now_ms(),
            run_times: Default::default(),
        };
        d.devices.insert(device_id.clone(), entry);
        (old_events, old_tx)
    };
    if let Some(old_tx) = replaced_tx {
        let _ = old_tx.send(RelayOut::Close(4001));
    }
    for (sender, deadline, token) in replaced_events {
        let _ = sender.send(RelayEvent::Disconnected);
        spawn_release(state.clone(), device_id.clone(), token, deadline);
    }
    state.audit("relay", &device_id, "", "OK", "registered");

    // 3. Snapshot + first ping immediately.
    let (online, truncated) = state.online_snapshot();
    let presence = frame_json(
        "presence",
        &random_hex(8),
        json!({"online": online, "truncated": truncated, "register_ack": true}),
    );
    if send_text(&mut socket, presence).await.is_err() {
        mark_offline(&state, &device_id, &link_id);
        return;
    }
    let ping = frame_json(
        "ping",
        &random_hex(8),
        json!({"online": online, "truncated": truncated}),
    );
    if send_text(&mut socket, ping).await.is_err() {
        mark_offline(&state, &device_id, &link_id);
        return;
    }

    // 4. Main loop.
    let mut ticker = tokio::time::interval(Duration::from_millis(PING_EVERY_MS as u64));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    ticker.tick().await; // consume the immediate tick
    let mut last_pong = now_ms();

    loop {
        tokio::select! {
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let Ok(frame) = parse(text.as_str()) else {
                            state.audit("protocol", &device_id, "", "PROTOCOL", "bad json frame");
                            close(&mut socket, 1008, "bad frame").await;
                            break;
                        };
                        if frame.v != PROTOCOL {
                            close(&mut socket, 1008, "bad protocol version").await;
                            break;
                        }
                        match frame.kind.as_str() {
                            "pong" => {
                                last_pong = now_ms();
                                touch(&state, &device_id, &link_id);
                            }
                            "response" => {
                                touch(&state, &device_id, &link_id);
                                route_response(&state, &device_id, &link_id, frame.payload);
                            }
                            "disconnect" => {
                                break;
                            }
                            "register" => { /* duplicate register ignored */ }
                            other => {
                                state.audit("protocol", &device_id, "", "PROTOCOL", other);
                                close(&mut socket, 1008, "unknown frame type").await;
                                break;
                            }
                        }
                    }
                    Some(Ok(Message::Ping(_))) | Some(Ok(Message::Pong(_))) | Some(Ok(Message::Binary(_))) => {
                        last_pong = now_ms();
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(_)) => break,
                }
            }
            outbound = rx.recv() => {
                match outbound {
                    Some(RelayOut::Text(text)) => {
                        if send_text(&mut socket, text).await.is_err() {
                            break;
                        }
                    }
                    Some(RelayOut::Close(code)) => {
                        close(&mut socket, code, "replaced by newer link").await;
                        break;
                    }
                    None => break,
                }
            }
            _ = ticker.tick() => {
                if now_ms() - last_pong >= OFFLINE_AFTER_MS {
                    state.audit("relay", &device_id, "", "PROTOCOL", "pong timeout");
                    // 1011 = server-side keepalive failure: transient, retry.
                    close(&mut socket, 1011, "pong timeout").await;
                    break;
                }
                let (online, truncated) = state.online_snapshot();
                let frame = frame_json(
                    "ping",
                    &random_hex(8),
                    json!({"online": online, "truncated": truncated}),
                );
                if send_text(&mut socket, frame).await.is_err() {
                    break;
                }
            }
        }
    }

    // 5. Teardown: offline, fail pending, release slots at their original deadline.
    let events = mark_offline(&state, &device_id, &link_id);
    for (sender, deadline, token) in events {
        let _ = sender.send(RelayEvent::Disconnected);
        spawn_release(state.clone(), device_id.clone(), token, deadline);
    }
    state.audit("relay", &device_id, "", "DEVICE_OFFLINE", "link closed");
}

fn touch(state: &AppState, device_id: &str, link_id: &str) {
    let mut d = state.data.lock().unwrap();
    if let Some(dev) = d.devices.get_mut(device_id) {
        if dev.link_id == link_id {
            dev.last_seen_ms = now_ms();
            dev.online = true;
        }
    }
}

fn route_response(state: &AppState, device_id: &str, link_id: &str, payload: Value) {
    let request_id = payload
        .get("request_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if request_id.is_empty() {
        state.audit(
            "protocol",
            device_id,
            "",
            "PROTOCOL",
            "response without request_id",
        );
        return;
    }
    // Peek first: a response from another device must not steal its pending entry.
    let owner = state
        .data
        .lock()
        .unwrap()
        .pending
        .get(&request_id)
        .map(|p| (p.device_id.clone(), p.link_id.clone()));
    match owner {
        Some((pdevice, plink)) if pdevice == device_id && plink == link_id => {
            if let Some(p) = state.data.lock().unwrap().pending.remove(&request_id) {
                if p.tx.send(RelayEvent::Response(payload)).is_err() {
                    state.release_slot(&p.device_id, &p.request_id);
                }
            }
        }
        Some(_) => {
            state.audit(
                "protocol",
                device_id,
                &request_id,
                "PROTOCOL",
                "stale response",
            );
        }
        None => {
            state.audit(
                "protocol",
                device_id,
                &request_id,
                "PROTOCOL",
                "unknown response",
            );
        }
    }
}

fn mark_offline(state: &AppState, device_id: &str, link_id: &str) -> Vec<PendingRef> {
    let mut d = state.data.lock().unwrap();
    let mut events = Vec::new();
    // Only this link's teardown may mark the device offline and clear the
    // per-session selection; a replaced link must not disturb the new one.
    let mut went_offline = false;
    match d.devices.get_mut(device_id) {
        Some(dev) if dev.link_id == link_id => {
            dev.online = false;
            dev.tx = None;
            dev.last_seen_ms = now_ms();
            went_offline = true;
        }
        Some(_) => {}
        None => went_offline = true,
    }
    let pending_keys: Vec<String> = d
        .pending
        .iter()
        .filter(|(_, p)| p.device_id == device_id && p.link_id == link_id)
        .map(|(k, _)| k.clone())
        .collect();
    for key in pending_keys {
        if let Some(p) = d.pending.remove(&key) {
            events.push((p.tx, p.deadline_ms, p.request_id));
        }
    }
    if went_offline {
        for session in d.mcp_sessions.values_mut() {
            if session.selected.as_deref() == Some(device_id) {
                session.selected = None;
            }
        }
    }
    events
}

pub fn spawn_release(state: AppState, device_id: String, token: String, deadline_ms: i64) {
    tokio::spawn(async move {
        let wait = (deadline_ms - now_ms()).max(0) as u64;
        tokio::time::sleep(Duration::from_millis(wait)).await;
        state.release_slot(&device_id, &token);
    });
}

/// Build the request frame the device receives.
pub fn request_frame(
    request_id: &str,
    tool: &str,
    command: Option<&str>,
    timeout_ms: u64,
) -> String {
    let payload = match tool {
        "run" => json!({
            "request_id": request_id,
            "tool": "run",
            "command": command.unwrap_or(""),
            "timeout_ms": timeout_ms
        }),
        _ => json!({
            "request_id": request_id,
            "tool": "screenshot",
            "timeout_ms": timeout_ms
        }),
    };
    frame_json("request", request_id, payload)
}
