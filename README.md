# Shizuku Gateway

MCP server (Rust, axum) plus the Shizuku Relay Android app (Rust logic, three
Kotlin glue files). An AI client calls MCP tools on the server; the phone holds
one outbound WebSocket to the server and executes commands through Shizuku
(`Shizuku.newProcess` → `/system/bin/sh -c`).

Wire contract: [docs/PROTOCOL.md](docs/PROTOCOL.md) (Protocol v1).
Spec: [docs/PROJECT_SPEC.md](docs/PROJECT_SPEC.md). Repo:
`Pankajpavan5/shizuku-mcp-server` (public — the APK download link and the
in-app update check need anonymous access).

Docs: [AGENT.md](AGENT.md) · [FILES.md](FILES.md) · [WORKFLOW.md](WORKFLOW.md)

## Flow

```
MCP client ──POST /mcp (Bearer MCP_TOKEN)──► shizuku-gateway (Rust/axum)
                                               │  session, device selection,
                                               │  30 run/min, 1 in-flight/device,
                                               │  audit + command rings
Shizuku Relay (phone) ◄──wss://…/relay─────────┤  (Bearer RELAY_TOKEN)
  Rust: egui UI, relay client, exec policy     │
  Kotlin glue: NativeActivity, Service,        │
  ShizukuBridge ──► Shizuku.newProcess ──► /system/bin/sh -c <command>
                                               │
MCP client ◄── RunResult / PNG image ──────────┘
```

State is memory only, one instance: a restart drops devices, sessions and audit
logs; phones reconnect on their own.

## Repo layout

```
server/     Rust gateway: src/{main,lib,state,mcp,relay,dashboard,error}.rs,
            web/ templates, tests/integration.rs, Dockerfile
android/    Shizuku Relay app: rust/ (all logic), 3 Kotlin glue files,
            Gradle config, README.md
docs/       PROJECT_SPEC.md, PROTOCOL.md
design/     UI design material (mockups, tokens, theme) — not shipped
.github/    workflows: server.yml (fmt/clippy/test/build/docker), android.yml (APK)
render.yaml Render blueprint (Docker web service, /health check)
```

## Endpoints

| Path | Method | Auth | Purpose |
|---|---|---|---|
| `/` | GET | none | landing page + APK download link (`GITHUB_REPO`/`APP_RELEASE_TAG`) |
| `/health`, `/healthz` | GET | none | liveness JSON: `ok`, `time`, `version`, `protocol`, `devices_online`, `uptime_ms` |
| `/version` | GET | none | `protocol`, `server_version`, `server_build`, `latest_app_version`, `release_url`, `actions_url` |
| `/mcp` | POST, DELETE | `Authorization: Bearer <MCP_TOKEN>` | MCP streamable HTTP; DELETE ends the session |
| `/relay` | GET (WebSocket upgrade) | `Authorization: Bearer <RELAY_TOKEN>` | device link; 401 before upgrade on bad/missing token |
| `/dashboard` | GET | `sid` cookie | operator dashboard (redirects to login) |
| `/dashboard/login` | GET, POST | form `token` + `csrf` | login; `csrf` cookie checked against the form |
| `/dashboard/logout` | POST | `sid` + form `csrf` | logout; 403 `CSRF check failed` on mismatch |
| `/assets/style.css` | GET | none | stylesheet |
| `/favicon.ico` | GET | none | 204 |
| anything else | — | — | 404 `not found` (`text/plain`) |

## MCP tools

`POST /mcp` with `Content-Type: application/json`. `initialize` returns the
`mcp-session-id` header; every later request must send it back. Sessions idle
out after 2 h and expire after 8 h absolute. Supported methods: `initialize`,
`notifications/initialized`, `ping`, `tools/list`, `tools/call`. JSON-RPC error
codes: `-32700` parse, `-32600` invalid request, `-32601` method not found,
`-32602` invalid arguments, `-32001` missing/expired session.

| Tool | Arguments | Returns |
|---|---|---|
| `devices` | none | text JSON `{"devices":[{device_id,name,online,selected,model,app_version}]}` |
| `device_info` | `device?` | text JSON with `android_version`, `sdk`, `model`, `manufacturer`, `abi`, `uptime_ms` |
| `run` | `command` (required), `device?`, `timeout_ms?` | text JSON `RunResult` (`code`, `stdout`, `stderr`, `exit_code`, `duration_ms`, `truncated`, `encoding_lossy`, `outcome_unknown`); partial output is included in that JSON; `isError: true` when `code` is `COMMAND_TIMEOUT` or `OUTCOME_UNKNOWN` |
| `screenshot` | `device?` | `image/png` content block plus a text block with `device_id`, `request_id`, `width`, `height`, `bytes` |

Selection: one online device auto-selects; several online devices require
`device` (else `DEVICE_REQUIRED`); the choice is remembered per MCP session and
cleared when the device goes offline. Tool failures come back as
`isError: true` with text `CODE: message`.

Error codes: `DEVICE_REQUIRED`, `DEVICE_OFFLINE`, `SHIZUKU_UNAVAILABLE`,
`SHIZUKU_DENIED`, `COMMAND_TIMEOUT`, `COMMAND_DISALLOWED`, `INVALID_ARGUMENT`,
`RATE_LIMITED`, `DEVICE_BUSY`, `OUTCOME_UNKNOWN`, `PROTOCOL`, `AUTH`,
`INTERNAL`.

## Quick start

### Server

```sh
cd server
export RELAY_TOKEN="$(openssl rand -hex 32)"
export MCP_TOKEN="$(openssl rand -hex 32)"
export ADMIN_TOKEN="$(openssl rand -hex 32)"
cargo run --release
```

Requires three distinct tokens, each at least 32 bytes (startup fails otherwise).
Listens on `0.0.0.0:$PORT` (default 10000). Check with
`curl http://127.0.0.1:10000/health`. Dashboard: `/dashboard` +
`ADMIN_TOKEN`.

### APK

Prerequisites: JDK 17, Android SDK + NDK `26.3.11579264`, and:

```sh
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk --version 3.5.4 --locked
cd android/app/src/main/rust
cargo ndk -t arm64-v8a -t x86_64 --platform 26 -o ../jniLibs build --release
cd ../../../..
gradle -p android :app:assembleDebug --no-daemon --stacktrace
# APK: android/app/build/outputs/apk/debug/app-debug.apk
```

`gradle-wrapper.jar` is not committed; run `gradle wrapper --gradle-version 8.7`
once in `android/`, or use a local Gradle 8.7 (AGP is 8.5.0). CI builds the same
APK and uploads it as artifact `shizuku-relay-debug-apk`. In the app: Settings →
WebSocket URL `wss://HOST/relay`, Authorization key = `RELAY_TOKEN`, device name
→ Save → Connect → grant Shizuku permission.

### MCP client

```sh
export MCP_TOKEN="..."   # same value as the server

# 1. initialize — keep the mcp-session-id response header
curl -s http://127.0.0.1:10000/mcp \
  -H "Authorization: Bearer $MCP_TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}' -D -

# 2. tools/list and tools/call — send the session id from step 1
curl -s http://127.0.0.1:10000/mcp \
  -H "Authorization: Bearer $MCP_TOKEN" \
  -H 'Content-Type: application/json' \
  -H 'mcp-session-id: <sid>' \
  -d '{"jsonrpc":"2.0","id":2,"method":"tools/call",
       "params":{"name":"run","arguments":{"command":"id"}}}'
```

Point any MCP streamable-HTTP client at `http://HOST/mcp` with the bearer token;
`protocolVersion` is `2025-06-18`, `serverInfo.name` is `shizuku-gateway`.

## Environment variables (server)

| Name | Required | Default | Effect |
|---|---|---|---|
| `RELAY_TOKEN` | yes | — | Bearer token for `/relay`; ≥32 bytes, must differ from the others |
| `MCP_TOKEN` | yes | — | Bearer token for `/mcp`; ≥32 bytes |
| `ADMIN_TOKEN` | yes | — | Dashboard login token; ≥32 bytes |
| `HOST_WINDOW_MS` | no | `120000` | Host window gate: below 7000 the process refuses to start. Also caps `run` timeouts to `HOST_WINDOW_MS - 5000` (hard ceiling 120000) |
| `PORT` | no | `10000` | Listen port (Docker image sets `PORT=10000`) |
| `GITHUB_REPO` | no | `Pankajpavan5/shizuku-mcp-server` | Links on `/` and `/version` |
| `APP_RELEASE_TAG` | no | `v1.0` | APK download link and `latest_app_version` |
| `SERVER_BUILD` | no | `dev` | Build label on `/version` and the dashboard |
| `ALLOWED_COMMANDS` | no | unset | Opt-in exact-match allowlist, one entry per line; unset/empty = all commands allowed; an entry containing one of `;`, `|`, `&`, `$`, a backtick, a newline, `<`, `>`, `(`, `)` fails closed and blocks every command |
| `COOKIE_SECURE` | no | on | Set to `0` to drop the `Secure` cookie flag (plain-HTTP local testing only) |
| `PUBLIC_BASE_URL` | no | empty | Allowlisted Origin for `/mcp` GET/POST/DELETE; empty allows all |

App build signing (optional): `KEYSTORE_FILE`, `KEYSTORE_PASSWORD`, `KEY_ALIAS`,
`KEY_PASSWORD` — all four present and the file existing switches release
signing; otherwise the debug keystore is used. Keystores are never committed.

## Build and test

```sh
# server (what CI runs, cwd server/)
cd server
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo build --release
docker build -t shizuku-gateway:ci .

# android (what CI runs)
cargo install cargo-ndk --version 3.5.4 --locked
cd android/app/src/main/rust
cargo ndk -t arm64-v8a -t x86_64 --platform 26 -o ../jniLibs build --release
cd ../../../..
gradle -p android :app:assembleDebug --no-daemon --stacktrace
```

CI: `server.yml` runs format check, clippy (`-D warnings`), tests, release build and a Docker build on changes
to `server/**`; `android.yml` builds the APK on changes to `android/**` (and on
`v*` tags, where a `release` job publishes `shizuku-relay-<tag>-debug.apk`). Whether CI is green
is read from the Actions page — this README does not assert it.

## Security rules

- Tokens are stored as SHA-256 hashes and compared in constant time; they are
  never logged. `/relay` is validated before the WebSocket upgrade.
- Dashboard: CSRF cookie + form check on login and logout, `sid` cookie
  `HttpOnly; Secure; SameSite=Strict; Path=/`, idle 30 min / absolute 8 h, all
  HTML escaped.
- MCP sessions need `mcp-session-id` after `initialize`; idle 2 h / absolute 8 h.
- `run` is audited on every outcome; audit detail is capped at 160 chars;
  rings hold 1000 audit and 30 command records.
- Phone: settings file 0600 and atomic; `wss://` required (plain `ws://` only for
  `127.0.0.1`/`localhost`), `rustls`, `usesCleartextTraffic="false"`;
  `allowBackup="false"`; no secrets in logs.
- Docker runs as non-root uid 10001; `.env`, keystores and APKs are gitignored.
- Kotlin holds no business logic — only `MainActivity.kt`,
  `RelayForegroundService.kt`, `ShizukuBridge.kt`.

## Limits

| Limit | Value |
|---|---|
| `run` rate | 30 calls / device / 60 s → `RATE_LIMITED` |
| Concurrency | 1 in-flight request / device → `DEVICE_BUSY` |
| Command size | 65536 bytes, no NUL → `INVALID_ARGUMENT` |
| stdout / stderr | first 65536 bytes each, `truncated: true` past that (device side) |
| `run` timeout | requested 1000..120000 ms, capped to `HOST_WINDOW_MS - 5000`, default 30000; timeout → `COMMAND_TIMEOUT`, `outcome_unknown: true`, `exit_code: null`, partial output kept |
| `screenshot` | fixed 15000 ms, PNG ≤ 1 MiB (downscale 1920→1280→800), never stored |
| Relay | register within 10 s; ping every 30000 ms; pong window 10000 ms; offline after 90000 ms; WebSocket message ≤ 2 MiB |
| Device list in ping | 50 entries max, sorted by name, `truncated` flag |
| Sessions | MCP idle 2 h / absolute 8 h; dashboard idle 30 min / absolute 8 h |
| State | memory only, single instance — restart clears everything |

## Unverified

- **No real-device execution is claimed as tested.** Integration tests use a
  fake relay client over WebSocket; the phone side has never been run in CI.
- **Deployment is not claimed.** `render.yaml` describes how to deploy; the
  docs do not assert that any instance is live.
- `android/README.md` lists 15 UNVERIFIED assumptions (crate API exactness,
  winit/glutin EGL, Shizuku 13.1.5 signatures, JNI/classloader, screencap
  resize, process-group kill, ...).
- `docs/PROTOCOL.md` documents close codes 1000/4001; server code sends 1008 for
  protocol failures, 1011 for keepalive timeout, and 4001 when a newer link
  replaces an old one.
  Normal closes may carry no custom code.
- `Shizuku.newProcess` is private in Shizuku 13.1.5; `ShizukuBridge.kt` calls it
  through Java reflection. Re-check that reflection point on a Shizuku API bump.
- A device answer of `ok:false` with a partial `result` is returned to the MCP
  client; server-side `MAX_STDOUT`/`MAX_STDERR` truncation is the backstop.
- Release `v1.0` is published with `shizuku-relay-v1.0-debug.apk`; the landing
  page tag link and the in-app `releases/latest` check both resolve. The asset
  is debug-signed (no release keystore secrets are configured). A tag push
  passes the `paths` filter — verified with `v1.0`.
- `PUBLIC_BASE_URL` gates `/mcp` Origin on GET/POST/DELETE and is set in
  `render.yaml`; no `Cargo.lock` or `gradle-wrapper.jar` is committed.
