//! Relay WebSocket client (docs/PROTOCOL.md §2). Blocking tungstenite reader
//! thread + shared writer. Reconnect with backoff ONLY while `connect_enabled`.
//! One in-flight request per device. Ping/pong every 30s (JSON envelope frames).
//! 30-min idle auto-disconnect; only run/screenshot reset the timer.
//! Nothing here logs the auth key.

use crate::exec;
use crate::platform;
use crate::protocol::*;
use crate::shizuku;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use tungstenite::stream::Stream;
use tungstenite::{Message, WebSocketWriter};

type WsWriter = WebSocketWriter<Stream>;
type SharedWriter = Arc<Mutex<Option<WsWriter>>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnStatus {
    Offline,
    Connecting,
    Connected,
}

impl ConnStatus {
    pub fn label(self) -> &'static str {
        match self {
            ConnStatus::Offline => "offline",
            ConnStatus::Connecting => "connecting",
            ConnStatus::Connected => "connected",
        }
    }
}

#[derive(Debug)]
pub enum RelayCmd {
    Disconnect,
}

#[derive(Debug, Clone)]
pub enum RelayEvent {
    Status(ConnStatus),
    Devices(Vec<OnlineDevice>, bool),
    Shizuku(shizuku::ShizukuState),
    Notice(String),
}

pub struct RelayConfig {
    pub url: String,       // full ws(s)://.../relay
    pub auth_key: String,  // Bearer; never logged
    pub device_name: String,
    pub device_id: String,
}

enum Incoming {
    Envelope(Envelope),
    Closed,
}

/// Spawn the relay thread. `connect_enabled` gates reconnects. `stop` set on
/// disconnect. Returns command sender + event receiver.
pub fn spawn(
    config: RelayConfig,
    connect_enabled: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
) -> (mpsc::Sender<RelayCmd>, mpsc::Receiver<RelayEvent>) {
    let (cmd_tx, cmd_rx) = mpsc::channel::<RelayCmd>();
    let (ev_tx, ev_rx) = mpsc::channel::<RelayEvent>();

    std::thread::Builder::new()
        .name("relay".into())
        .spawn(move || run(config, connect_enabled, stop, cmd_rx, ev_tx))
        .expect("spawn relay thread");

    (cmd_tx, ev_rx)
}

fn emit(tx: &mpsc::Sender<RelayEvent>, e: RelayEvent) {
    let _ = tx.send(e);
}

fn run(
    config: RelayConfig,
    connect_enabled: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    cmd_rx: mpsc::Receiver<RelayCmd>,
    ev_tx: mpsc::Sender<RelayEvent>,
) {
    platform::init_vm();

    let writer: SharedWriter = Arc::new(Mutex::new(None));
    let busy = Arc::new(AtomicBool::new(false));
    let last_activity = Arc::new(AtomicI64::new(now_ms()));
    let mut generation: u64 = 0;
    let mut backoff_ms: u64 = 1000;

    while connect_enabled.load(Ordering::SeqCst) && !stop.load(Ordering::SeqCst) {
        emit(&ev_tx, RelayEvent::Status(ConnStatus::Connecting));
        platform::update_service_status("connecting");

        let _ = connect_once(
            &config,
            &writer,
            &busy,
            &last_activity,
            &mut generation,
            ev_tx.clone(),
            &stop,
            &connect_enabled,
        );

        // Cleanup writer for this attempt.
        {
            let mut w = writer.lock().unwrap();
            *w = None;
        }

        emit(&ev_tx, RelayEvent::Status(ConnStatus::Offline));
        platform::update_service_status("offline");

        // 30-min idle auto-disconnect. Only run/screenshot reset the timer.
        if idle_expired(last_activity.load(Ordering::SeqCst)) {
            emit(&ev_tx, RelayEvent::Notice("idle 30m: auto-disconnect".into()));
            connect_enabled.store(false, Ordering::SeqCst);
            break;
        }

        if !connect_enabled.load(Ordering::SeqCst) || stop.load(Ordering::SeqCst) {
            break;
        }

        // Reconnect with backoff ONLY while connect_enabled. Interruptible.
        let wait = backoff_ms;
        backoff_ms = (backoff_ms * 2).min(30_000);
        let step = 100u64;
        let mut waited = 0u64;
        while waited < wait {
            if stop.load(Ordering::SeqCst) || !connect_enabled.load(Ordering::SeqCst) {
                break;
            }
            match cmd_rx.recv_timeout(Duration::from_millis(step)) {
                Ok(RelayCmd::Disconnect) => {
                    connect_enabled.store(false, Ordering::SeqCst);
                    stop.store(true, Ordering::SeqCst);
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            waited += step;
        }
    }

    // Final disconnect frame + close.
    send_frame(&writer, kind::DISCONNECT, &serde_json::json!({}));
    close_writer(&writer);
    emit(&ev_tx, RelayEvent::Status(ConnStatus::Offline));
    platform::update_service_status("offline");
}

fn idle_expired(last_activity_ms: i64) -> bool {
    now_ms() - last_activity_ms >= IDLE_DISCONNECT_MS
}

/// One connection attempt: connect, register, run reader + event loop until
/// closed. Returns when the connection ends.
fn connect_once(
    config: &RelayConfig,
    writer: &SharedWriter,
    busy: &Arc<AtomicBool>,
    last_activity: &Arc<AtomicI64>,
    generation: &mut u64,
    ev_tx: mpsc::Sender<RelayEvent>,
    stop: &Arc<AtomicBool>,
    connect_enabled: &Arc<AtomicBool>,
) -> Result<(), String> {
    // --- build authenticated upgrade request ---
    let mut req = tungstenite::client::IntoClientRequest::into_client_request(config.url.clone())
        .map_err(|e| format!("bad url: {e}"))?;
    let auth = format!("Bearer {}", config.auth_key);
    req.headers_mut().insert(
        tungstenite::http::header::AUTHORIZATION,
        tungstenite::http::HeaderValue::from_str(&auth).map_err(|_| "bad auth header".to_string())?,
    );

    let (ws, _resp) = tungstenite::connect(req).map_err(|e| sanitize_conn_err(e))?;
    let (mut read_half, write_half) = ws.split();

    *writer.lock().unwrap() = Some(write_half);
    *generation += 1;
    let my_gen = *generation;

    // --- register ---
    let reg = envelope(
        kind::REGISTER,
        &uuid::Uuid::new_v4().to_string(),
        serde_json::to_value(RegisterPayload {
            device_id: config.device_id.clone(),
            name: config.device_name.clone(),
            app_version: APP_VERSION.to_string(),
            protocol: PROTOCOL_VERSION,
            android_version: platform::android_version(),
            sdk: platform::sdk_int(),
            model: platform::device_model(),
            manufacturer: platform::manufacturer(),
            abi: platform::abi(),
            uptime_ms: platform::uptime_ms(),
        })
        .unwrap_or(serde_json::Value::Null),
    );
    send_envelope(writer, &reg);

    // connected
    emit(&ev_tx, RelayEvent::Status(ConnStatus::Connected));
    platform::update_service_status("connected");
    last_activity.store(now_ms(), Ordering::SeqCst);

    // --- reader thread feeds a channel ---
    let (in_tx, in_rx) = mpsc::channel::<(u64, Incoming)>();
    let reader = {
        let in_tx = in_tx.clone();
        std::thread::Builder::new()
            .name(format!("relay-read-{my_gen}"))
            .spawn(move || loop {
                match read_half.read() {
                    Ok(Message::Text(t)) => {
                        match serde_json::from_str::<Envelope>(&t) {
                            Ok(env) => {
                                if in_tx.send((my_gen, Incoming::Envelope(env))).is_err() {
                                    break;
                                }
                            }
                            Err(_) => { /* invalid frame; keep reading */ }
                        }
                    }
                    Ok(Message::Binary(_)) => {}
                    Ok(Message::Ping(_)) => {} // tungstenite auto-pongs ws-level
                    Ok(Message::Pong(_)) => {}
                    Ok(Message::Close(_)) => {
                        let _ = in_tx.send((my_gen, Incoming::Closed));
                        break;
                    }
                    Ok(Message::Frame(_)) => {}
                    Err(_) => {
                        let _ = in_tx.send((my_gen, Incoming::Closed));
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?
    };

    // --- event loop ---
    let device_id = config.device_id.clone();

    loop {
        if stop.load(Ordering::SeqCst) || !connect_enabled.load(Ordering::SeqCst) {
            break;
        }
        // 30-min idle auto-disconnect. Only run/screenshot reset.
        if idle_expired(last_activity.load(Ordering::SeqCst)) {
            emit(&ev_tx, RelayEvent::Notice("idle 30m: auto-disconnect".into()));
            break;
        }

        match in_rx.recv_timeout(Duration::from_millis(500)) {
            Ok((gen, Incoming::Closed)) => {
                if gen == my_gen {
                    break;
                }
            }
            Ok((gen, Incoming::Envelope(env))) => {
                if gen != my_gen {
                    continue;
                }
                handle_envelope(env, &device_id, writer, busy, last_activity, &ev_tx);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    // close socket so reader exits.
    close_writer(writer);
    let _ = reader.join();
    Ok(())
}

fn handle_envelope(
    env: Envelope,
    device_id: &str,
    writer: &SharedWriter,
    busy: &Arc<AtomicBool>,
    last_activity: &Arc<AtomicI64>,
    ev_tx: &mpsc::Sender<RelayEvent>,
) {
    match env.kind.as_str() {
        kind::PING => {
            // answer pong <10s, echo id.
            send_envelope(writer, &envelope(kind::PONG, &env.id, serde_json::json!({})));
            // ping payload carries online snapshot.
            if let Ok(p) = serde_json::from_value::<PingPayload>(env.payload.clone()) {
                emit(ev_tx, RelayEvent::Devices(p.online, p.truncated));
            }
        }
        kind::PONG => {}
        kind::PRESENCE => {
            // register_ack inside presence; also snapshot.
            if let Ok(p) = serde_json::from_value::<PingPayload>(env.payload.clone()) {
                if !p.online.is_empty() {
                    emit(ev_tx, RelayEvent::Devices(p.online, p.truncated));
                }
            }
        }
        kind::REQUEST => {
            let req: RequestPayload = match serde_json::from_value(env.payload.clone()) {
                Ok(r) => r,
                Err(_) => {
                    // malformed request: protocol error response if we can echo id.
                    let resp = exec::err_payload(
                        &env.id,
                        err::PROTOCOL,
                        "malformed request payload",
                    );
                    send_response(writer, &env.id, resp);
                    return;
                }
            };

            // Only run/screenshot reset idle timer.
            if req.tool == "run" || req.tool == "screenshot" {
                last_activity.store(now_ms(), Ordering::SeqCst);
            }

            // At most one in-flight request per device.
            if busy.swap(true, Ordering::SeqCst) {
                let resp = exec::err_payload(&req.request_id, err::DEVICE_BUSY, "device busy");
                send_response(writer, &env.id, resp);
                return;
            }

            let writer = writer.clone();
            let busy = busy.clone();
            let device_id = device_id.to_string();
            let env_id = env.id.clone();
            std::thread::Builder::new()
                .name("relay-exec".into())
                .spawn(move || {
                    let resp = exec::handle_request(&device_id, &req);
                    send_response(&writer, &env_id, resp);
                    busy.store(false, Ordering::SeqCst);
                })
                .ok();
        }
        kind::DISCONNECT => {}
        kind::REGISTER => {}
        kind::REGISTER_ACK => {}
        _ => {
            // Unknown type is a protocol error. Ignore after signalling.
            emit(ev_tx, RelayEvent::Notice(format!("unknown type: {}", env.kind)));
        }
    }
}

fn send_response(writer: &SharedWriter, env_id: &str, resp: ResponsePayload) {
    let payload = serde_json::to_value(resp).unwrap_or(serde_json::Value::Null);
    send_envelope(writer, &envelope(kind::RESPONSE, env_id, payload));
}

fn send_frame(writer: &SharedWriter, kind_str: &str, payload: &serde_json::Value) {
    send_envelope(writer, &envelope(kind_str, &uuid::Uuid::new_v4().to_string(), payload.clone()));
}

fn send_envelope(writer: &SharedWriter, env: &Envelope) {
    if let Ok(json) = serde_json::to_string(env) {
        let mut guard = writer.lock().unwrap();
        if let Some(w) = guard.as_mut() {
            let _ = w.send(Message::Text(json));
        }
    }
}

fn close_writer(writer: &SharedWriter) {
    let mut guard = writer.lock().unwrap();
    if let Some(mut w) = guard.take() {
        let _ = w.close(None);
        let _ = w.flush();
    }
}

/// Never include the auth key in error strings.
fn sanitize_conn_err(e: tungstenite::Error) -> String {
    match e {
        tungstenite::Error::Http(resp) => format!("http {}", resp.status()),
        other => other.to_string(),
    }
}
