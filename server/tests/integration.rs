use futures_util::{SinkExt, StreamExt};
use reqwest::header::HeaderValue;
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

use shizuku_gateway::state::sha256;
use shizuku_gateway::{app, AppState, Config};

const RELAY: &str = "relay-token-0123456789abcdef0123456789";
const MCP: &str = "mcp-token-0123456789abcdef0123456789ab";
const ADMIN: &str = "admin-token-0123456789abcdef0123456789";

fn config() -> Config {
    Config {
        relay_token_hash: sha256(RELAY.as_bytes()),
        mcp_token_hash: sha256(MCP.as_bytes()),
        admin_token_hash: sha256(ADMIN.as_bytes()),
        host_window_ms: 120_000,
        github_repo: "Pankajpavan5/shizuku-mcp-server".into(),
        app_release_tag: "v1.0".into(),
        server_build: "test".into(),
        port: 0,
        public_base_url: String::new(),
    }
}

async fn start() -> (String, AppState, tokio::task::JoinHandle<()>) {
    let state = AppState::new(config());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = app(state.clone());
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("127.0.0.1:{}", addr.port()), state, handle)
}

#[tokio::test]
async fn health_and_auth() {
    let (addr, _state, handle) = start().await;
    let client = reqwest::Client::new();
    let health: Value = client
        .get(format!("http://{addr}/health"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(health["ok"], true);
    assert_eq!(health["protocol"], 1);

    let unauthenticated = client
        .post(format!("http://{addr}/mcp"))
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}))
        .send()
        .await
        .unwrap();
    assert_eq!(unauthenticated.status(), reqwest::StatusCode::UNAUTHORIZED);
    handle.abort();
}

#[tokio::test]
async fn fake_relay_run_roundtrip() {
    let (addr, _state, handle) = start().await;
    let client = reqwest::Client::new();

    // 1. Device connects and registers.
    let mut request = format!("ws://{addr}/relay").into_client_request().unwrap();
    request
        .headers_mut()
        .insert("authorization", format!("Bearer {RELAY}").parse().unwrap());
    let (mut ws, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    ws.send(Message::Text(
        json!({
            "v": 1,
            "type": "register",
            "id": "c1",
            "ts_ms": 0,
            "payload": {
                "device_id": "test-device",
                "name": "Test Phone",
                "app_version": "1.0",
                "protocol": 1,
                "android_version": "15",
                "sdk": 35,
                "model": "Test Model",
                "manufacturer": "Test",
                "abi": "arm64-v8a",
                "uptime_ms": 1000
            }
        })
        .to_string()
        .into(),
    ))
    .await
    .unwrap();

    // 2. Read presence/ping, then answer the run request that arrives later.
    let responder = tokio::spawn(async move {
        loop {
            let Some(Ok(message)) = ws.next().await else {
                panic!("relay socket closed");
            };
            let Message::Text(text) = message else {
                continue;
            };
            let frame: Value = serde_json::from_str(text.as_str()).unwrap();
            if frame["type"] != "request" {
                continue;
            }
            assert_eq!(frame["payload"]["tool"], "run");
            assert_eq!(frame["payload"]["command"], "id");
            let request_id = frame["payload"]["request_id"].as_str().unwrap().to_string();
            let response = json!({
                "v": 1,
                "type": "response",
                "id": request_id,
                "ts_ms": 0,
                "payload": {
                    "request_id": request_id,
                    "ok": true,
                    "result": {
                        "code": "OK",
                        "device_id": "test-device",
                        "request_id": request_id,
                        "stdout": "uid=0\n",
                        "stderr": "",
                        "exit_code": 0,
                        "duration_ms": 3,
                        "truncated": false,
                        "encoding_lossy": false,
                        "outcome_unknown": false
                    }
                }
            });
            ws.send(Message::Text(response.to_string().into()))
                .await
                .unwrap();
            break;
        }
    });

    // 3. MCP initialize, then tools/call run.
    let init = client
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {}
        }))
        .send()
        .await
        .unwrap();
    assert!(init.status().is_success());
    let sid = init
        .headers()
        .get("mcp-session-id")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();

    let call = client
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .header("mcp-session-id", &sid)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {"name": "run", "arguments": {"command": "id"}}
        }))
        .send()
        .await
        .unwrap();
    assert!(call.status().is_success());
    let body: Value = call.json().await.unwrap();
    assert_eq!(body["jsonrpc"], "2.0");
    assert_eq!(body["result"]["isError"], false);
    let text = body["result"]["content"][0]["text"].as_str().unwrap();
    let run: Value = serde_json::from_str(text).unwrap();
    assert_eq!(run["code"], "OK");
    assert_eq!(run["stdout"], "uid=0\n");
    assert_eq!(run["exit_code"], 0);

    responder.await.unwrap();
    handle.abort();
}

#[tokio::test]
async fn selections_and_devices() {
    let (addr, _state, handle) = start().await;
    let client = reqwest::Client::new();
    let init: Value = client
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(init["result"]["serverInfo"]["name"], "shizuku-gateway");

    let sid = client
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .json(&json!({"jsonrpc":"2.0","id":9,"method":"initialize","params":{}}))
        .send()
        .await
        .unwrap()
        .headers()
        .get("mcp-session-id")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();

    // No device online: run returns a tool error, not a crash.
    let call: Value = client
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .header("mcp-session-id", sid)
        .json(&json!({
            "jsonrpc":"2.0","id":2,"method":"tools/call",
            "params":{"name":"run","arguments":{"command":"id"}}
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(call["result"]["isError"], true);
    assert!(call["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .starts_with("DEVICE_OFFLINE"));
    handle.abort();
}

#[test]
fn admin_hash_is_not_the_plain_token() {
    assert_ne!(sha256(ADMIN.as_bytes()).to_vec(), ADMIN.as_bytes().to_vec());
}

#[tokio::test]
async fn partial_timeout_output_is_returned_and_capped() {
    let (addr, _state, handle) = start().await;
    let client = reqwest::Client::new();

    let mut request = format!("ws://{addr}/relay").into_client_request().unwrap();
    request
        .headers_mut()
        .insert("authorization", format!("Bearer {RELAY}").parse().unwrap());
    let (mut ws, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    ws.send(Message::Text(
        json!({
            "v": 1, "type": "register", "id": "c1", "ts_ms": 0,
            "payload": {
                "device_id": "partial-device", "name": "Partial", "app_version": "1.0",
                "protocol": 1, "android_version": "15", "sdk": 35,
                "model": "M", "manufacturer": "T", "abi": "arm64-v8a", "uptime_ms": 1
            }
        })
        .to_string()
        .into(),
    ))
    .await
    .unwrap();

    let responder = tokio::spawn(async move {
        loop {
            let Some(Ok(message)) = ws.next().await else {
                panic!("relay socket closed");
            };
            let Message::Text(text) = message else {
                continue;
            };
            let frame: Value = serde_json::from_str(text.as_str()).unwrap();
            if frame["type"] != "request" {
                continue;
            }
            let request_id = frame["payload"]["request_id"].as_str().unwrap().to_string();
            // Device timed out but kept 70 KiB of partial stdout.
            let response = json!({
                "v": 1, "type": "response", "id": request_id, "ts_ms": 0,
                "payload": {
                    "request_id": request_id,
                    "ok": false,
                    "error": {"code": "COMMAND_TIMEOUT", "message": "timed out"},
                    "result": {
                        "code": "COMMAND_TIMEOUT",
                        "device_id": "partial-device",
                        "request_id": request_id,
                        "stdout": "x".repeat(70_000),
                        "stderr": "",
                        "exit_code": null,
                        "duration_ms": 30_000,
                        "truncated": false,
                        "encoding_lossy": false,
                        "outcome_unknown": true
                    }
                }
            });
            ws.send(Message::Text(response.to_string().into()))
                .await
                .unwrap();
            break;
        }
    });

    let init = client
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}))
        .send()
        .await
        .unwrap();
    let sid = init
        .headers()
        .get("mcp-session-id")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();

    let body: Value = client
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .header("mcp-session-id", &sid)
        .json(&json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": {"name": "run", "arguments": {"command": "sleep 30"}}
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    // Partial output is returned, and the call is still flagged as an error.
    assert_eq!(body["result"]["isError"], true);
    let text = body["result"]["content"][0]["text"].as_str().unwrap();
    let run: Value = serde_json::from_str(text).unwrap();
    assert_eq!(run["code"], "COMMAND_TIMEOUT");
    let stdout = run["stdout"].as_str().unwrap();
    assert_eq!(
        stdout.len(),
        65_536,
        "stdout must be capped including marker"
    );
    assert!(stdout.ends_with("[truncated by gateway]"));
    assert_eq!(run["truncated"], true);

    responder.await.unwrap();
    handle.abort();
}

#[tokio::test]
async fn mcp_delete_requires_auth_and_get_is_405() {
    let (addr, _state, handle) = start().await;
    let client = reqwest::Client::new();

    let unauth = client
        .delete(format!("http://{addr}/mcp"))
        .header("mcp-session-id", "whatever")
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status(), reqwest::StatusCode::UNAUTHORIZED);

    let authed = client
        .delete(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .header("mcp-session-id", "whatever")
        .send()
        .await
        .unwrap();
    assert_eq!(authed.status(), reqwest::StatusCode::OK);

    let get = client
        .get(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .send()
        .await
        .unwrap();
    assert_eq!(get.status(), reqwest::StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(
        get.headers().get("allow").unwrap().to_str().unwrap(),
        "POST, DELETE"
    );
    handle.abort();
}

#[tokio::test]
async fn invalid_argument_keeps_locked_code() {
    let (addr, _state, handle) = start().await;
    let client = reqwest::Client::new();
    let sid = client
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}))
        .send()
        .await
        .unwrap()
        .headers()
        .get("mcp-session-id")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();

    let res: Value = client
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .header("mcp-session-id", sid)
        .json(&json!({
            "jsonrpc":"2.0","id":2,"method":"tools/call",
            "params":{"name":"run","arguments":{}}
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let message = res["error"]["message"].as_str().unwrap();
    assert!(message.starts_with("INVALID_ARGUMENT: "), "{message}");
    handle.abort();
}

#[tokio::test]
async fn session_and_notification_status_codes() {
    let (addr, _state, handle) = start().await;
    let client = reqwest::Client::new();

    let missing = client
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}))
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status(), reqwest::StatusCode::BAD_REQUEST);

    let unknown = client
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .header("mcp-session-id", "deadbeef")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}))
        .send()
        .await
        .unwrap();
    assert_eq!(unknown.status(), reqwest::StatusCode::NOT_FOUND);

    let null_id = client
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .json(&json!({"jsonrpc":"2.0","id":null,"method":"tools/list"}))
        .send()
        .await
        .unwrap();
    assert_eq!(null_id.status(), reqwest::StatusCode::OK);
    let body: Value = null_id.json().await.unwrap();
    assert_eq!(body["error"]["code"], json!(-32600));

    let note = client
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .json(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
        .send()
        .await
        .unwrap();
    assert_eq!(note.status(), reqwest::StatusCode::ACCEPTED);
    handle.abort();
}

#[tokio::test]
async fn jsonrpc_batches_are_rejected() {
    let (addr, _state, handle) = start().await;
    let client = reqwest::Client::new();
    let res = client
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .json(&json!([{"jsonrpc":"2.0","id":1,"method":"ping"}]))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), reqwest::StatusCode::BAD_REQUEST);
    let body: Value = res.json().await.unwrap();
    assert_eq!(body["error"]["code"], json!(-32600));
    assert!(body["error"]["message"]
        .as_str()
        .unwrap()
        .contains("batching not supported"));
    handle.abort();
}

#[tokio::test]
async fn origin_check_covers_all_mcp_methods() {
    let mut cfg = config();
    cfg.public_base_url = "https://gw.example.com".into();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = app(AppState::new(cfg));
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let client = reqwest::Client::new();
    let url = format!("http://{addr}/mcp");
    for req in [client.get(&url), client.post(&url), client.delete(&url)] {
        let res = req
            .bearer_auth(MCP)
            .header("origin", "https://evil.example")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::FORBIDDEN);
    }
    handle.abort();
}

#[tokio::test]
async fn protocol_version_header_is_validated() {
    let (addr, _state, handle) = start().await;
    let client = reqwest::Client::new();
    let init = client
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}))
        .send()
        .await
        .unwrap();
    let sid = init
        .headers()
        .get("mcp-session-id")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();

    let bad = client
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .header("mcp-session-id", &sid)
        .header("mcp-protocol-version", "1999-01-01")
        .json(&json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), reqwest::StatusCode::BAD_REQUEST);
    let body: Value = bad.json().await.unwrap();
    assert_eq!(
        body["error"]["message"],
        json!("unsupported protocol version")
    );

    let non_utf8 = client
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .header("mcp-session-id", &sid)
        .header(
            "mcp-protocol-version",
            HeaderValue::from_bytes(b"\xff").unwrap(),
        )
        .json(&json!({"jsonrpc":"2.0","id":3,"method":"tools/list"}))
        .send()
        .await
        .unwrap();
    assert_eq!(non_utf8.status(), reqwest::StatusCode::BAD_REQUEST);
    let body: Value = non_utf8.json().await.unwrap();
    assert_eq!(
        body["error"]["message"],
        json!("unsupported protocol version")
    );

    let good = client
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .header("mcp-session-id", &sid)
        .header("mcp-protocol-version", "2025-06-18")
        .json(&json!({"jsonrpc":"2.0","id":3,"method":"tools/list"}))
        .send()
        .await
        .unwrap();
    assert_eq!(good.status(), reqwest::StatusCode::OK);
    handle.abort();
}

#[tokio::test]
async fn response_notifications_get_accepted() {
    let (addr, _state, handle) = start().await;
    let client = reqwest::Client::new();
    let res = client
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .json(&json!({"jsonrpc":"2.0","id":1,"result":{}}))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), reqwest::StatusCode::ACCEPTED);

    let bad_version = client
        .post(format!("http://{addr}/mcp"))
        .bearer_auth(MCP)
        .json(&json!({"jsonrpc":"1.0","result":{}}))
        .send()
        .await
        .unwrap();
    assert_ne!(bad_version.status(), reqwest::StatusCode::ACCEPTED);
    let body: Value = bad_version.json().await.unwrap();
    assert_eq!(body["error"]["code"], json!(-32600));
    handle.abort();
}
