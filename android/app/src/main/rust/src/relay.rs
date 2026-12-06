//! Relay WebSocket client (docs/PROTOCOL.md §2). One I/O thread owns the
//! socket: reads with a short timeout, drains a response queue, writes directly.
//! Reconnect with backoff ONLY while `connect_enabled`.
//! One in-flight request per device. Ping/pong every 30s (JSON envelope frames).
//! 30-min idle auto-disconnect; only run/screenshot reset the timer.
//! Nothing here logs the auth key.

use crate::exec;
use crate::platform;
use crate::protocol::*;
use crate::shizuku;
use std::io::ErrorKind;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

type Ws = WebSocket<MaybeTlsStream<TcpStream>>;
/// Completed request responses waiting for the I/O thread to write them.
type Outbound = mpsc::Sender<(String, ResponsePayload)>;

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
    Error(String),
}

/// Why one connection attempt ended. `Fatal` stops reconnecting and shows the
/// reason; `Retryable` backs off and tries again.
enum EndReason {
    Retryable(String),
    Fatal(String),
}

pub struct RelayConfig {
    pub url: String,      // full ws(s)://.../relay
    pub auth_key: String, // Bearer; never logged
    pub device_name: String,
    pub device_id: String,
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

    let busy = Arc::new(AtomicBool::new(false));
    let last_activity = Arc::new(AtomicI64::new(now_ms()));
    let mut backoff_ms: u64 = 1000;

    while connect_enabled.load(Ordering::SeqCst) && !stop.load(Ordering::SeqCst) {
        emit(&ev_tx, RelayEvent::Status(ConnStatus::Connecting));
        platform::update_service_status("connecting");

        let started = std::time::Instant::now();
        match connect_once(
            &config,
            &busy,
            &last_activity,
            ev_tx.clone(),
            &stop,
            &connect_enabled,
        ) {
            EndReason::Fatal(msg) => {
                emit(&ev_tx, RelayEvent::Status(ConnStatus::Offline));
                emit(&ev_tx, RelayEvent::Error(msg));
                connect_enabled.store(false, Ordering::SeqCst);
                platform::update_service_status("offline");
                break;
            }
            EndReason::Retryable(msg) => {
                if !msg.is_empty() {
                    emit(&ev_tx, RelayEvent::Notice(msg));
                }
                // A session that lived long enough resets the backoff.
                if started.elapsed() > Duration::from_secs(10) {
                    backoff_ms = 1000;
                }
            }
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

    emit(&ev_tx, RelayEvent::Status(ConnStatus::Offline));
    platform::update_service_status("offline");
}

fn idle_expired(last_activity_ms: i64) -> bool {
    now_ms() - last_activity_ms >= IDLE_DISCONNECT_MS
}

/// One connection attempt: connect, register, then run the read/write loop
/// until the connection ends.
fn connect_once(
    config: &RelayConfig,
    busy: &Arc<AtomicBool>,
    last_activity: &Arc<AtomicI64>,
    ev_tx: mpsc::Sender<RelayEvent>,
    stop: &Arc<AtomicBool>,
    connect_enabled: &Arc<AtomicBool>,
) -> EndReason {
    // --- build authenticated upgrade request ---
    let mut req = match tungstenite::client::IntoClientRequest::into_client_request(config.url.clone()) {
        Ok(req) => req,
        Err(e) => return EndReason::Fatal(format!("bad url: {e}")),
    };
    let auth = format!("Bearer {}", config.auth_key);
    match auth.parse() {
        Ok(value) => {
            req.headers_mut().insert("authorization", value);
        }
        Err(_) => return EndReason::Fatal("bad auth header".into()),
    }

    let (mut ws, _resp) = match tungstenite::connect(req) {
        Ok(v) => v,
        // Auth failures are decided at the handshake: retrying cannot help.
        Err(tungstenite::Error::Http(resp)) => {
            return EndReason::Fatal(format!("server rejected connection: HTTP {}", resp.status()));
        }
        Err(e) => return EndReason::Retryable(sanitize_conn_err(e)),
    };
    // Short read timeout lets the same thread drain the response queue.
    set_read_timeout(&mut ws, Duration::from_millis(250));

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
    send_ws(&mut ws, &reg);

    emit(&ev_tx, RelayEvent::Status(ConnStatus::Connected));
    platform::update_service_status("connected");
    last_activity.store(now_ms(), Ordering::SeqCst);

    let (out_tx, out_rx) = mpsc::channel::<(String, ResponsePayload)>();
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

        // Write any responses finished by exec threads.
        while let Ok((env_id, resp)) = out_rx.try_recv() {
            let payload = serde_json::to_value(resp).unwrap_or(serde_json::Value::Null);
            send_ws(&mut ws, &envelope(kind::RESPONSE, &env_id, payload));
        }

        match ws.read() {
            Ok(Message::Text(t)) => {
                if let Ok(env) = serde_json::from_str::<Envelope>(&t) {
                    handle_envelope(
                        env,
                        &device_id,
                        &mut ws,
                        &out_tx,
                        busy,
                        last_activity,
                        &ev_tx,
                    );
                }
            }
            Ok(Message::Binary(_)) => {}
            Ok(Message::Ping(_)) => {} // tungstenite auto-pongs ws-level
            Ok(Message::Pong(_)) => {}
            Ok(Message::Close(frame)) => {
                let code = frame.map(|f| f.code);
                return match code {
                    Some(tungstenite::protocol::frame::coding::CloseCode::Library(4001)) => {
                        EndReason::Fatal("another connection took over this device id".into())
                    }
                    Some(tungstenite::protocol::frame::coding::CloseCode::Policy) => {
                        EndReason::Fatal("server rejected the link (auth or protocol)".into())
                    }
                    // 1011: server-side keepalive failure; retry with backoff.
                    Some(tungstenite::protocol::frame::coding::CloseCode::Error) => {
                        EndReason::Retryable("server keepalive timeout".into())
                    }
                    _ => EndReason::Retryable(String::new()),
                };
            }
            Ok(Message::Frame(_)) => {}
            Err(tungstenite::Error::Io(e))
                if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {}
            Err(e) => return EndReason::Retryable(e.to_string()),
        }
    }

    // Final disconnect frame + close.
    send_ws(
        &mut ws,
        &envelope(
            kind::DISCONNECT,
            &uuid::Uuid::new_v4().to_string(),
            serde_json::json!({}),
        ),
    );
    let _ = ws.close(None);
    let _ = ws.flush();
    EndReason::Retryable(String::new())
}

/// Read timeout on the underlying TCP stream; the TLS layer keeps partial
/// records buffered, so retrying after a timeout is safe.
fn set_read_timeout(ws: &mut Ws, dur: Duration) {
    match ws.get_mut() {
        MaybeTlsStream::Plain(s) => {
            let _ = s.set_read_timeout(Some(dur));
        }
        MaybeTlsStream::Rustls(s) => {
            let _ = s.get_mut().set_read_timeout(Some(dur));
        }
        _ => {}
    }
}

fn handle_envelope(
    env: Envelope,
    device_id: &str,
    ws: &mut Ws,
    out: &Outbound,
    busy: &Arc<AtomicBool>,
    last_activity: &Arc<AtomicI64>,
    ev_tx: &mpsc::Sender<RelayEvent>,
) {
    match env.kind.as_str() {
        kind::PING => {
            // answer pong <10s, echo id.
            send_ws(ws, &envelope(kind::PONG, &env.id, serde_json::json!({})));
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
                    let resp =
                        exec::err_payload(&env.id, err::PROTOCOL, "malformed request payload");
                    let payload = serde_json::to_value(resp).unwrap_or(serde_json::Value::Null);
                    send_ws(ws, &envelope(kind::RESPONSE, &env.id, payload));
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
                let payload = serde_json::to_value(resp).unwrap_or(serde_json::Value::Null);
                send_ws(ws, &envelope(kind::RESPONSE, &env.id, payload));
                return;
            }

            let out = out.clone();
            let busy = busy.clone();
            let busy_task = busy.clone();
            let device_id = device_id.to_string();
            let env_id = env.id.clone();
            let request_id = req.request_id.clone();
            if std::thread::Builder::new()
                .name("relay-exec".into())
                .spawn(move || {
                    let resp = exec::handle_request(&device_id, &req);
                    let _ = out.send((env_id, resp));
                    busy_task.store(false, Ordering::SeqCst);
                })
                .is_err()
            {
                busy.store(false, Ordering::SeqCst);
                let resp = exec::err_payload(&request_id, err::INTERNAL, "exec thread spawn failed");
                let payload = serde_json::to_value(resp).unwrap_or(serde_json::Value::Null);
                send_ws(ws, &envelope(kind::RESPONSE, &env.id, payload));
            }
        }
        kind::DISCONNECT => {}
        kind::REGISTER => {}
        kind::REGISTER_ACK => {}
        _ => {
            // Unknown type is a protocol error: close 1008 and stop.
            emit(
                ev_tx,
                RelayEvent::Notice(format!("unknown type: {}", env.kind)),
            );
            let _ = ws.close(Some(tungstenite::protocol::CloseFrame {
                code: tungstenite::protocol::frame::coding::CloseCode::Policy,
                reason: "unknown frame type".into(),
            }));
        }
    }
}

fn send_ws(ws: &mut Ws, env: &Envelope) {
    if let Ok(json) = serde_json::to_string(env) {
        let _ = ws.send(Message::Text(json));
    }
}

/// Never include the auth key in error strings.
fn sanitize_conn_err(e: tungstenite::Error) -> String {
    match e {
        tungstenite::Error::Http(resp) => format!("http {}", resp.status()),
        other => other.to_string(),
    }
}
