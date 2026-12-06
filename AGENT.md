# AGENT.md — project summary for a future agent

## What it is

Shizuku Gateway has two parts, one wire contract:

- `server/` — Rust MCP gateway (axum 0.8, crate `shizuku-gateway`, v1.0.0). Serves
  MCP streamable HTTP at `/mcp`, holds one WebSocket per phone at `/relay`, serves a
  landing page and an operator dashboard. State is memory only, single instance.
- `android/` — "Shizuku Relay" app. All logic in Rust (crate `shizuku-relay`, lib
  name `shizuku_relay`, cdylib). Exactly 3 Kotlin files, platform glue only. Connects
  out to the gateway, executes commands through Shizuku (`Shizuku.newProcess`).

`docs/PROTOCOL.md` (Protocol v1) is the canonical contract for both sides.
`docs/PROJECT_SPEC.md` is the locked short spec. Repo:
`Pankajpavan5/shizuku-mcp-server` (public; APK download and in-app update check
need anonymous access).

Verified in this task: server CI (clippy, tests, release build, Docker) and the
Android APK CI both pass, and release `v1.0` exists with an APK asset. Not
verified: production deployment and execution on a real device. Integration
tests use a fake relay client, not a phone.

## Architecture

```
MCP client --POST /mcp (Bearer MCP_TOKEN)--> gateway (Rust/axum)
                                               |  enforces session, selection,
                                               |  rate limit, one-in-flight slot, audit
gateway <--WebSocket /relay (Bearer RELAY_TOKEN)-- Shizuku Relay (phone, Rust)
                                               |
phone: exec.rs -> ShizukuBridge.kt -> Shizuku.newProcess("/system/bin/sh -c ...")
```

- The phone dials out (`wss://HOST/relay`); no inbound port on the phone.
- Server pushes `request` frames (`tool` = `run` | `screenshot`), device answers
  `response` frames keyed by `request_id`.
- Keepalive: server `ping` every 30000 ms, device `pong` within 10000 ms, offline
  after 90000 ms (3 missed windows), socket closed 1008.
- Same `device_id` reconnecting replaces the old link; old pending requests fail
  with `OUTCOME_UNKNOWN`.

## Invariants

- `PROTOCOL = 1` (`server/src/state.rs`, `android/app/src/main/rust/src/protocol.rs`). Envelope
  `{v,type,id,ts_ms,payload}`, JSON `snake_case`, `i64` epoch ms, unknown fields
  ignored, unknown `type` is a protocol error.
- Error codes are a locked set: `DEVICE_REQUIRED`, `DEVICE_OFFLINE`,
  `SHIZUKU_UNAVAILABLE`, `SHIZUKU_DENIED`, `COMMAND_TIMEOUT`, `COMMAND_DISALLOWED`,
  `INVALID_ARGUMENT`, `RATE_LIMITED`, `DEVICE_BUSY`, `OUTCOME_UNKNOWN`, `PROTOCOL`,
  `AUTH`, `INTERNAL`. Server `static_code()` in `mcp.rs` maps anything else to
  `INTERNAL`; keep new codes in sync on both sides.
- One in-flight request per device (`Device.busy_token`, else `DEVICE_BUSY`).
- 30 `run` calls per device per 60 s window (else `RATE_LIMITED`).
- Caps: command max 65536 bytes and no NUL (`INVALID_ARGUMENT`); device captures
  first 65536 bytes of stdout and stderr each; screenshot max 1 MiB PNG; `run`
  timeout 1000..120000 ms further capped to `HOST_WINDOW_MS - 5000`; `screenshot`
  fixed 15000 ms.
- Device selection: exactly one online device auto-selects; several require
  `device` else `DEVICE_REQUIRED`; none gives `DEVICE_OFFLINE`; selection lives in
  the MCP session and is cleared when that device goes offline.
- State is memory only: restart drops devices, pending requests, MCP sessions,
  dashboard sessions, command and audit rings. No DB, no files, one instance.
- Kotlin business logic is forbidden; only `MainActivity.kt`,
  `RelayForegroundService.kt`, `ShizukuBridge.kt` may be Kotlin.
- Tokens: each of `RELAY_TOKEN`, `MCP_TOKEN`, `ADMIN_TOKEN` at least 32 bytes and
  pairwise different, checked at startup (process exits 1 otherwise).

## Where to change what

| Change | Files |
|---|---|
| Wire contract | `docs/PROTOCOL.md` first, then `android/app/src/main/rust/src/protocol.rs` and `server/src/relay.rs` |
| MCP tool schema / behavior | `server/src/mcp.rs` (`tool_definitions`, `call_tool`, `dispatch`) |
| Request frame sent to phone | `server/src/relay.rs` `request_frame()` |
| Limits, timeout ceiling, tokens, env | `server/src/state.rs` (note: rate-limit literals 30 / 60_000 are in `mcp.rs` `dispatch`, not the `RATE_LIMIT` consts) |
| Routes / endpoints | `server/src/lib.rs` `app()` |
| Dashboard HTML, CSRF, sessions | `server/src/dashboard.rs` + `server/src/web/*.html` |
| Relay handshake, keepalive, replace-link | `server/src/relay.rs` |
| Phone UI screens | `android/app/src/main/rust/src/app.rs` |
| Phone WS client, reconnect, idle timer | `android/app/src/main/rust/src/relay.rs` |
| Phone command/screenshot policy | `android/app/src/main/rust/src/exec.rs` |
| Shizuku JNI calls | `android/app/src/main/rust/src/shizuku.rs` (Rust) and `android/app/src/main/kotlin/com/shizukurelay/ShizukuBridge.kt` (thin) |
| APK build / signing | `android/app/build.gradle.kts`, `android/gradle/wrapper/gradle-wrapper.properties` |
| CI | `.github/workflows/server.yml`, `.github/workflows/android.yml` |
| Deploy | `render.yaml` |

## Security rules

- Compare tokens as `sha256(input)` against stored hash with `ct_eq`
  (constant-time). Never store or log a raw token. Never log the app's
  Authorization key — see `android/app/src/main/rust/src/settings.rs` and
  `android/app/src/main/rust/src/relay.rs`.
- `/relay` validates `RELAY_TOKEN` before the WebSocket upgrade; bad/missing
  token = HTTP 401, no upgrade. `/mcp` validates `MCP_TOKEN` the same way per POST.
- MCP requires `mcp-session-id` header after `initialize`; idle 2 h, absolute 8 h.
- Dashboard: login form fields `token` + `csrf`; `sid` cookie
  `HttpOnly; Secure; SameSite=Strict; Path=/` (Secure dropped only if
  `COOKIE_SECURE=0`); idle 30 min, absolute 8 h; logout requires the session CSRF
  token (403 `CSRF check failed` otherwise); all HTML is escaped with
  `escape_html()`.
- `ALLOWED_COMMANDS` is opt-in. Unset or empty = every command allowed. When set,
  only an exact (trimmed) match of an entry runs; any entry containing one of
  `;`, `|`, `&`, `$`, a backtick, a newline, `<`, `>`, `(`, `)` fails closed and
  blocks every command.
- Phone: settings file 0600, atomic write; `wss://` required (`ws://` only for
  loopback), `rustls-tls-webpki-roots`, `usesCleartextTraffic="false"`;
  `allowBackup="false"`; no secrets in logs.
- Docker image runs as non-root uid 10001. Release keystore comes from env
  (`KEYSTORE_FILE`, `KEYSTORE_PASSWORD`, `KEY_ALIAS`, `KEY_PASSWORD`); `*.jks`,
  `*.keystore`, `*.apk`, `.env` are gitignored.

## Commands

```sh
# server: lint, test, release build, image (exactly what CI runs, cwd server/)
cd server
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo build --release
docker build -t shizuku-gateway:ci .

# server: local run (tokens required, >=32 bytes, all different)
cd server
export RELAY_TOKEN="$(openssl rand -hex 32)"
export MCP_TOKEN="$(openssl rand -hex 32)"
export ADMIN_TOKEN="$(openssl rand -hex 32)"
cargo run --release        # binds 0.0.0.0:$PORT, default 10000

# android: what CI runs
cargo install cargo-ndk --version 3.5.4 --locked
cd android/app/src/main/rust
cargo ndk -t arm64-v8a -t x86_64 --platform 26 -o ../jniLibs build --release
gradle -p android :app:assembleDebug --no-daemon --stacktrace
```

No `Cargo.lock` and no `gradle-wrapper.jar` are committed; first build resolves
dependencies from the network. `gradle-wrapper.properties` pins Gradle 8.7; AGP
is 8.5.0.

## Known gates

- Startup config gates (`state.rs`): token shorter than 32 bytes, tokens equal to
  each other, or `HOST_WINDOW_MS` below 7000 → `config error: ...`, exit 1. The
  7000 case prints "launch is blocked by the host-window gate".
- Device-selection gate: >1 online device and no `device` argument →
  `DEVICE_REQUIRED`.
- Server CI gate (`.github/workflows/server.yml`, triggers on `server/**`):
  `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`,
  test, release build, `docker build`.
- Android CI gate (`.github/workflows/android.yml`, triggers on `android/**`):
  cargo-ndk 3.5.4 build, `assembleDebug`, artifact upload with
  `if-no-files-found: error`.
- Release gate: job runs only `if: startsWith(github.ref, 'refs/tags/v')`, after
  `apk`, publishing `shizuku-relay-<tag>-debug.apk` via
  `softprops/action-gh-release@v2`. Verified: tag `v1.0` produced release
  `v1.0` with that asset.
- Read actual CI status from the Actions page; this repo's docs do not assert
  that CI is green.

## Known gaps and unverified points

- No real-device execution has been verified here; `android/README.md` lists 15
  UNVERIFIED assumptions (crate API exactness, EGL, Shizuku, JNI, screencap).
- `Shizuku.newProcess` is private in Shizuku 13.1.5 (deprecated for
  `UserService`); `ShizukuBridge.kt` calls it through Java reflection. This is
  thin glue, but it is a version-specific reflection point to re-check on a
  Shizuku API bump.
- `docs/PROTOCOL.md` `/health` sample omits `uptime_ms`; the code returns it.
  The endpoint table there also omits `/healthz`, `/assets/style.css`,
  `/favicon.ico`.
- Device may answer `ok:false` with a partial `result` on `COMMAND_TIMEOUT`;
  the server returns that partial `result` and truncates `stdout`/`stderr` to
  `MAX_STDOUT`/`MAX_STDERR` as a backstop.
- `PUBLIC_BASE_URL` is read into `Config` and never used.
- `PONG_WINDOW_MS` and `PUBLIC_BASE_URL` remain unused; `RATE_LIMIT`,
  `RATE_WINDOW_MS`, `MAX_STDOUT` and `MAX_STDERR` are now enforced.
