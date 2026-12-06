mod dashboard;
mod error;
mod mcp;
mod relay;
mod state;

use axum::extract::State;
use axum::http::{HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::json;

use state::{now_ms, AppState, Config, PROTOCOL};

async fn index(State(state): State<AppState>) -> Html<String> {
    let page = include_str!("web/index.html")
        .replace("{{REPO}}", &state.cfg.github_repo)
        .replace("{{TAG}}", &state.cfg.app_release_tag);
    Html(page)
}

async fn health(State(state): State<AppState>) -> Json<serde_json::Value> {
    let online = {
        let d = state.data.lock().unwrap();
        d.devices.values().filter(|dev| dev.online).count()
    };
    Json(json!({
        "ok": true,
        "time": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        "version": env!("CARGO_PKG_VERSION"),
        "protocol": PROTOCOL,
        "devices_online": online,
        "uptime_ms": now_ms() - state.data.lock().unwrap().started_ms
    }))
}

async fn version(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(json!({
        "protocol": PROTOCOL,
        "server_version": env!("CARGO_PKG_VERSION"),
        "server_build": state.cfg.server_build,
        "latest_app_version": state.cfg.app_release_tag,
        "release_url": format!(
            "https://github.com/{}/releases/tag/{}",
            state.cfg.github_repo, state.cfg.app_release_tag
        ),
        "actions_url": format!("https://github.com/{}/actions", state.cfg.github_repo)
    }))
}

async fn favicon() -> Response {
    StatusCode::NO_CONTENT.into_response()
}

async fn fallback() -> Response {
    let mut res = (StatusCode::NOT_FOUND, "not found").into_response();
    res.headers_mut().insert(
        axum::http::header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    res
}

fn app(state: AppState) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/health", get(health))
        .route("/healthz", get(health))
        .route("/version", get(version))
        .route("/mcp", post(mcp::mcp_post).delete(mcp::mcp_delete))
        .route("/relay", get(relay::relay_upgrade))
        .route("/dashboard", get(dashboard::dashboard))
        .route(
            "/dashboard/login",
            get(login_get).post(dashboard::login_post),
        )
        .route("/dashboard/logout", post(dashboard::logout))
        .route("/assets/style.css", get(dashboard::css))
        .route("/favicon.ico", get(favicon))
        .fallback(fallback)
        .with_state(state)
}

async fn login_get(headers: axum::http::HeaderMap) -> Response {
    dashboard::login_page(&headers)
}

fn read_config() -> Config {
    match Config::from_env() {
        Ok(cfg) => cfg,
        Err(message) => {
            eprintln!("config error: {message}");
            std::process::exit(1);
        }
    }
}

#[tokio::main]
async fn main() {
    let cfg = read_config();
    let port = cfg.port;
    let state = AppState::new(cfg);
    let router = app(state.clone());
    let listener = match tokio::net::TcpListener::bind(("0.0.0.0", port)).await {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("bind error: {err}");
            std::process::exit(1);
        }
    };
    println!(
        "shizuku-gateway {} listening on :{} (protocol v{})",
        env!("CARGO_PKG_VERSION"),
        port,
        PROTOCOL
    );
    let server = axum::serve(listener, router).with_graceful_shutdown(shutdown_signal());
    if let Err(err) = server.await {
        eprintln!("server error: {err}");
        state.audit("server", "", "", "INTERNAL", &err.to_string());
        std::process::exit(1);
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
