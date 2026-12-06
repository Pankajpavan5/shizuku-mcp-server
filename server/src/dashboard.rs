use std::collections::HashMap;

use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form as AxumForm;

use crate::state::{bearer, ct_eq, now_ms, random_hex, sha256, AppState};

const DASH_IDLE_MS: i64 = 30 * 60 * 1000;
const DASH_ABSOLUTE_MS: i64 = 8 * 60 * 60 * 1000;
const COOKIE_SID: &str = "sid";
const COOKIE_CSRF: &str = "csrf";

pub fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    let raw = headers.get(axum::http::header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        let mut kv = part.trim().splitn(2, '=');
        if kv.next() == Some(name) {
            return kv.next().map(|v| v.to_string());
        }
    }
    None
}

fn set_cookie(name: &str, value: &str, max_age: i64, http_only: bool) -> HeaderValue {
    let mut cookie = format!(
        "{name}={value}; Path=/; Max-Age={max_age}; SameSite=Strict{}",
        if http_only { "; HttpOnly" } else { "" }
    );
    if std::env::var("COOKIE_SECURE")
        .map(|v| v != "0")
        .unwrap_or(true)
    {
        cookie.push_str("; Secure");
    }
    HeaderValue::from_str(&cookie).unwrap()
}

fn clear_cookie(name: &str) -> HeaderValue {
    HeaderValue::from_str(&format!("{name}=; Path=/; Max-Age=0; SameSite=Strict")).unwrap()
}

fn redirect_with_cookie(location: &str, cookies: Vec<HeaderValue>) -> Response {
    let mut res = Redirect::to(location).into_response();
    for c in cookies {
        res.headers_mut().append(axum::http::header::SET_COOKIE, c);
    }
    res
}

fn valid_dash_session(state: &AppState, sid: &str) -> Option<String> {
    let mut d = state.data.lock().unwrap();
    let now = now_ms();
    let session = d.dash_sessions.get_mut(sid)?;
    if now - session.last_ms > DASH_IDLE_MS || now - session.created_ms > DASH_ABSOLUTE_MS {
        d.dash_sessions.remove(sid);
        return None;
    }
    session.last_ms = now;
    Some(session.csrf.clone())
}

pub fn login_page(headers: &HeaderMap) -> Response {
    // Reuse a CSRF cookie if the browser already has one.
    let existing = cookie(headers, COOKIE_CSRF).unwrap_or_else(|| random_hex(24));
    let page = include_str!("web/login.html")
        .replace("{{CSRF}}", &escape_html(&existing))
        .replace("{{ERROR}}", "");
    let mut res = Html(page).into_response();
    res.headers_mut().insert(
        axum::http::header::SET_COOKIE,
        set_cookie(COOKIE_CSRF, &existing, 600, false),
    );
    res.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    res
}

pub async fn login_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumForm(form): AxumForm<HashMap<String, String>>,
) -> Response {
    let csrf_cookie = cookie(&headers, COOKIE_CSRF).unwrap_or_default();
    let csrf_form = form.get("csrf").cloned().unwrap_or_default();
    if csrf_cookie.is_empty() || !ct_eq(csrf_cookie.as_bytes(), csrf_form.as_bytes()) {
        return invalid_login("CSRF check failed");
    }
    let token = form.get("token").cloned().unwrap_or_default();
    if token.is_empty() || !ct_eq(&sha256(token.as_bytes()), &state.cfg.admin_token_hash) {
        state.audit("auth", "", "", "AUTH", "dashboard login failed");
        return invalid_login("Invalid admin token");
    }
    let sid = random_hex(32);
    let session_csrf = random_hex(24);
    {
        let mut d = state.data.lock().unwrap();
        let now = now_ms();
        d.dash_sessions.retain(|_, s| {
            now - s.last_ms <= DASH_IDLE_MS && now - s.created_ms <= DASH_ABSOLUTE_MS
        });
        d.dash_sessions.insert(
            sid.clone(),
            crate::state::DashSession {
                created_ms: now_ms(),
                last_ms: now_ms(),
                csrf: session_csrf,
            },
        );
    }
    state.audit("auth", "", "", "OK", "dashboard login");
    redirect_with_cookie(
        "/dashboard",
        vec![
            set_cookie(COOKIE_SID, &sid, 8 * 60 * 60, true),
            clear_cookie(COOKIE_CSRF),
        ],
    )
}

fn invalid_login(message: &str) -> Response {
    let csrf = random_hex(24);
    let page = include_str!("web/login.html")
        .replace("{{CSRF}}", &escape_html(&csrf))
        .replace("{{ERROR}}", &escape_html(message));
    let mut res = (StatusCode::UNAUTHORIZED, Html(page)).into_response();
    res.headers_mut().insert(
        axum::http::header::SET_COOKIE,
        set_cookie(COOKIE_CSRF, &csrf, 600, false),
    );
    res
}

pub async fn dashboard(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(sid) = cookie(&headers, COOKIE_SID) else {
        return Redirect::to("/dashboard/login").into_response();
    };
    let Some(csrf) = valid_dash_session(&state, &sid) else {
        return redirect_with_cookie("/dashboard/login", vec![clear_cookie(COOKIE_SID)]);
    };

    let body = {
        let d = state.data.lock().unwrap();
        let online = d.devices.values().filter(|dev| dev.online).count();
        let busy = d
            .devices
            .values()
            .filter(|dev| dev.busy_token.is_some())
            .count();
        let mut device_rows = String::new();
        let mut devices: Vec<_> = d.devices.values().collect();
        devices.sort_by(|a, b| a.name.cmp(&b.name));
        for dev in devices {
            device_rows.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td><span class=\"pill {}\">{}</span></td><td>{}</td><td>{}</td><td>{}</td></tr>",
                escape_html(&dev.name),
                escape_html(&dev.device_id),
                if dev.online { "ok" } else { "off" },
                if dev.online { "online" } else { "offline" },
                dev.info.sdk,
                escape_html(&dev.info.model),
                dev.busy_token.is_some()
            ));
        }
        if device_rows.is_empty() {
            device_rows.push_str(
                "<tr><td colspan=\"6\" class=\"empty\">No device has connected yet.</td></tr>",
            );
        }

        let mut command_rows = String::new();
        for cmd in d.commands.iter().rev() {
            command_rows.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{} ms</td></tr>",
                cmd.ts_ms,
                escape_html(&cmd.device_id),
                escape_html(&cmd.tool),
                escape_html(&cmd.code),
                escape_html(&cmd.request_id),
                cmd.duration_ms
            ));
        }
        if command_rows.is_empty() {
            command_rows.push_str(
                "<tr><td colspan=\"6\" class=\"empty\">No commands in this process.</td></tr>",
            );
        }

        let mut audit_rows = String::new();
        for row in d.audit.iter().rev().take(20) {
            audit_rows.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                row.ts_ms,
                escape_html(&row.kind),
                escape_html(&row.code),
                escape_html(&row.device_id),
                escape_html(&row.detail)
            ));
        }
        if audit_rows.is_empty() {
            audit_rows
                .push_str("<tr><td colspan=\"5\" class=\"empty\">Audit ring is empty.</td></tr>");
        }

        let mut session_rows = String::new();
        for (id, s) in d.mcp_sessions.iter() {
            let selected = s.selected.clone().unwrap_or_else(|| "-".into());
            session_rows.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
                escape_html(&format!("{}…", &id[..id.len().min(10)])),
                escape_html(&selected),
                s.created_ms
            ));
        }
        if session_rows.is_empty() {
            session_rows
                .push_str("<tr><td colspan=\"3\" class=\"empty\">No MCP session.</td></tr>");
        }

        (
            device_rows,
            command_rows,
            audit_rows,
            session_rows,
            online,
            busy,
            d.mcp_sessions.len(),
            d.pending.len(),
        )
    };
    let (device_rows, command_rows, audit_rows, session_rows, online, busy, sessions, pending) =
        body;
    let page = include_str!("web/dashboard.html")
        .replace("{{DEVICE_ROWS}}", &device_rows)
        .replace("{{COMMAND_ROWS}}", &command_rows)
        .replace("{{AUDIT_ROWS}}", &audit_rows)
        .replace("{{SESSION_ROWS}}", &session_rows)
        .replace("{{ONLINE}}", &online.to_string())
        .replace("{{BUSY}}", &busy.to_string())
        .replace("{{SESSIONS}}", &sessions.to_string())
        .replace("{{PENDING}}", &pending.to_string())
        .replace("{{CSRF}}", &escape_html(&csrf))
        .replace("{{BUILD}}", &escape_html(&state.cfg.server_build))
        .replace("{{REPO}}", &escape_html(&state.cfg.github_repo));
    let mut res = Html(page).into_response();
    res.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    res
}

pub async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumForm(form): AxumForm<HashMap<String, String>>,
) -> Response {
    let Some(sid) = cookie(&headers, COOKIE_SID) else {
        return Redirect::to("/dashboard/login").into_response();
    };
    let Some(expected) = valid_dash_session(&state, &sid) else {
        return Redirect::to("/dashboard/login").into_response();
    };
    let sent = form.get("csrf").cloned().unwrap_or_default();
    if !ct_eq(expected.as_bytes(), sent.as_bytes()) {
        return (StatusCode::FORBIDDEN, "CSRF check failed").into_response();
    }
    state.data.lock().unwrap().dash_sessions.remove(&sid);
    state.audit("auth", "", "", "OK", "dashboard logout");
    redirect_with_cookie("/dashboard/login", vec![clear_cookie(COOKIE_SID)])
}

pub async fn css() -> Response {
    let mut res = (
        [(axum::http::header::CONTENT_TYPE, "text/css; charset=utf-8")],
        include_str!("web/style.css"),
    )
        .into_response();
    res.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=3600"),
    );
    res
}

/// Unused on purpose: keeps the bearer helper import honest for future admin API.
#[allow(dead_code)]
fn _bearer(headers: &HeaderMap) -> Option<String> {
    bearer(headers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_is_escaped() {
        assert_eq!(escape_html("<b>&'\""), "&lt;b&gt;&amp;&#39;&quot;");
    }

    #[test]
    fn cookie_parsing() {
        let mut headers = HeaderMap::new();
        headers.insert(
            axum::http::header::COOKIE,
            HeaderValue::from_static("a=1; sid=abc; b=2"),
        );
        assert_eq!(cookie(&headers, "sid"), Some("abc".into()));
        assert_eq!(cookie(&headers, "nope"), None);
    }
}
