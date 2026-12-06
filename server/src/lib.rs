pub mod dashboard;
pub mod error;
pub mod mcp;
pub mod relay;
pub mod state;

use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::json;

pub use state::{AppState, Config, PROTOCOL};

async fn index(State(state): State<AppState>) -> Html<String> {
    let page = include_str!("web/index.html")
        .replace("{{REPO}}", &dashboard::escape_html(&state.cfg.github_repo))
        .replace(
            "{{TAG}}",
            &dashboard::escape_html(&state.cfg.app_release_tag),
        );
    Html(page)
}

async fn health(State(state): State<AppState>) -> Json<serde_json::Value> {
    let (online, uptime_ms) = {
        let d = state.data.lock().unwrap();
        (
            d.devices.values().filter(|dev| dev.online).count(),
            state::now_ms() - d.started_ms,
        )
    };
    Json(json!({
        "ok": true,
        "time": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        "version": env!("CARGO_PKG_VERSION"),
        "protocol": PROTOCOL,
        "devices_online": online,
        "uptime_ms": uptime_ms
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

async fn login_get(headers: axum::http::HeaderMap) -> Response {
    dashboard::login_page(&headers)
}

/// Streamable HTTP has no server-to-client stream here: GET is 405, not 404.
async fn mcp_get(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if !crate::mcp::origin_allowed(&headers, &state.cfg.public_base_url) {
        state.audit("auth", "", "", "AUTH", "mcp get: bad origin");
        return (StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    let mut res = (StatusCode::METHOD_NOT_ALLOWED, "method not allowed").into_response();
    res.headers_mut().insert(
        axum::http::header::ALLOW,
        HeaderValue::from_static("POST, DELETE"),
    );
    res
}

pub fn app(state: AppState) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/health", get(health))
        .route("/healthz", get(health))
        .route("/version", get(version))
        .route(
            "/mcp",
            post(mcp::mcp_post).get(mcp_get).delete(mcp::mcp_delete),
        )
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

pub fn read_config() -> Config {
    match Config::from_env() {
        Ok(cfg) => cfg,
        Err(message) => {
            eprintln!("config error: {message}");
            std::process::exit(1);
        }
    }
}
