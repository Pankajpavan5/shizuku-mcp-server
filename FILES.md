# FILES.md — repository map

Walked from the real tree. Excludes `.git/`, `target/`, `build/`, `.gradle/`,
`node_modules/`. Generated and not committed: `android/app/src/main/jniLibs/`
(cargo-ndk output), `gradle-wrapper.jar`, `Cargo.lock`.

## Root

| File | Purpose |
|---|---|
| `README.md` | Project readme: what it is, endpoints, tools, quick start, limits |
| `AGENT.md` | Summary for AI agents: architecture, invariants, security, gates |
| `FILES.md` | This file map |
| `WORKFLOW.md` | Dev workflow: run, test, CI, release, deploy, adding a tool |
| `render.yaml` | Render blueprint: one Docker web service `shizuku-gateway`, free plan, `/health` health check, env vars |
| `.gitignore` | Ignores `target/`, Gradle/IDE build output, `.env`, `*.apk`, `*.aab`, `*.jks`, `*.keystore`, logs |
| `.github/workflows/format.yml` | Manual (`workflow_dispatch`) helper: runs `cargo fmt --all` on `server/` and pushes the result |
| `.github/workflows/server.yml` | Server CI: fmt check, clippy `-D warnings`, tests, release build, Docker build |
| `.github/workflows/android.yml` | Android CI: cargo-ndk build, `assembleDebug`, APK artifact; tag pushes add the release job |

## server/ — Rust MCP gateway (crate `shizuku-gateway`)

| File | Purpose |
|---|---|
| `server/Cargo.toml` | Crate manifest: axum 0.8 (ws), tokio, sha2, rand, base64, chrono; dev-deps reqwest, tokio-tungstenite, futures-util; release profile strip + `panic = "abort"` |
| `server/Dockerfile` | Two-stage build: `rust:1.86-slim` → `debian:bookworm-slim`, non-root uid 10001, `ENV PORT=10000`, `CMD ["shizuku-gateway"]` |
| `server/.dockerignore` | Keeps `target`, `.git`, `*.log` out of the image context |
| `server/src/main.rs` | Binds `0.0.0.0:$PORT`, prints listen line, graceful shutdown on SIGINT/SIGTERM, audits serve errors as `INTERNAL` |
| `server/src/lib.rs` | Module wiring and `app()` router: `/`, `/health`, `/healthz`, `/version`, `POST/DELETE /mcp` (GET → 405), `/relay`, `/dashboard*`, `/assets/style.css`, `/favicon.ico`, 404 fallback; `index`/`health`/`version` handlers; `read_config()` |
| `server/src/state.rs` | `Config::from_env` (token gates, `HOST_WINDOW_MS` gate), protocol/limit constants, `Device`/`Pending`/`McpSession`/`DashSession`, command and audit rings, `ct_eq`/`sha256`/`bearer`, `effective_timeout_ms`, online snapshot (50 max), unit tests |
| `server/src/mcp.rs` | `POST /mcp` JSON-RPC: bearer auth (also on DELETE), `initialize` session issuance, session idle/absolute expiry, `tools/list`, `tools/call`, device selection, rate limit + busy slot, `ALLOWED_COMMANDS` fail-closed gate, `dispatch()` to the relay, partial device results, server-side stdout/stderr caps, `static_code()` locked error codes, tool schemas, unit tests |
| `server/src/relay.rs` | `GET /relay` WebSocket: token check before upgrade, register handshake (10 s), replace-link logic, presence + ping snapshot, 30 s ping loop, pong timeout close 1008, response routing, teardown, `spawn_release`, `request_frame()` |
| `server/src/dashboard.rs` | Dashboard HTML rendering (devices, commands, audit, sessions), login/logout with CSRF cookie + form check, `sid` session cookies (idle 30 min, absolute 8 h), HTML escaping, CSS handler, unit tests |
| `server/src/error.rs` | `ApiError {code, message}` and `ApiResult<T>` |
| `server/src/web/index.html` | Landing page template (`{{REPO}}`, `{{TAG}}`), APK download link to GitHub releases |
| `server/src/web/dashboard.html` | Dashboard template (`{{DEVICE_ROWS}}`, `{{COMMAND_ROWS}}`, `{{AUDIT_ROWS}}`, `{{SESSION_ROWS}}`, `{{CSRF}}`, `{{BUILD}}`, ...) |
| `server/src/web/login.html` | Login form template (`{{CSRF}}`, `{{ERROR}}`) |
| `server/src/web/style.css` | Styles served at `/assets/style.css` |
| `server/tests/integration.rs` | Integration tests: `/health` + auth, fake-relay `run` roundtrip, partial `COMMAND_TIMEOUT` output + cap, DELETE auth, `GET /mcp` 405, `INVALID_ARGUMENT` code, device selection errors, admin hash sanity |

## android/ — Shizuku Relay app (Rust logic, Kotlin glue)

| File | Purpose |
|---|---|
| `android/README.md` | Android doc: exact versions, cargo-ndk build, glue-file list, behaviour, source layout, 15 UNVERIFIED assumptions |
| `android/.gitignore` | Ignores Gradle/build output, `app/src/main/jniLibs/`, Rust `target/`, keystores, APKs |
| `android/settings.gradle.kts` | Repository config only; `rootProject.name = "ShizukuRelay"`, `include(":app")` |
| `android/build.gradle.kts` | Root plugin pins: AGP 8.5.0, Kotlin 1.9.24 |
| `android/gradle.properties` | JVM args, AndroidX flags, note that NDK 26.3.11579264 is pinned in the app module |
| `android/gradle/wrapper/gradle-wrapper.properties` | `gradle-8.7-bin.zip` (wrapper jar not committed) |
| `android/app/build.gradle.kts` | App module: namespace/applicationId `com.shizukurelay`, compileSdk 34, minSdk 26, targetSdk 34, `abiFilters` arm64-v8a + x86_64, `ndkVersion 26.3.11579264`, env keystore signing (`KEYSTORE_FILE`, `KEYSTORE_PASSWORD`, `KEY_ALIAS`, `KEY_PASSWORD`) with debug fallback, Shizuku 13.1.5 deps |
| `android/app/proguard-rules.pro` | Keeps JNI natives, `com.shizukurelay.**` glue, `MainActivity`, `RelayForegroundService`, Shizuku classes |
| `android/app/src/main/AndroidManifest.xml` | Four permissions (INTERNET, POST_NOTIFICATIONS, FOREGROUND_SERVICE, FOREGROUND_SERVICE_SPECIAL_USE), `allowBackup=false`, `usesCleartextTraffic=false`, `MainActivity` NativeActivity, `RelayForegroundService` specialUse, `ShizukuProvider` |
| `android/app/src/main/kotlin/com/shizukurelay/MainActivity.kt` | Glue 1: `NativeActivity`, `System.loadLibrary("shizuku_relay")`, POST_NOTIFICATIONS request, JNI passthroughs (`androidId`, `deviceModel`, `appContextOrNull`) |
| `android/app/src/main/kotlin/com/shizukurelay/RelayForegroundService.kt` | Glue 2: foreground service shell, notification channel, `START_NOT_STICKY`, no auto-restart, JNI `start`/`stop`/`updateStatus` |
| `android/app/src/main/kotlin/com/shizukurelay/ShizukuBridge.kt` | Glue 3: thin JNI over rikka Shizuku 13.1.5 — `isAvailable`, `hasPermission`, `requestPermission`, `shizukuVersion`, `execJson` (raw facts, bounded reads, no policy) |
| `android/app/src/main/rust/Cargo.toml` | Crate `shizuku-relay`, lib `shizuku_relay` cdylib; pinned deps (android-activity 0.6, winit 0.30.5, egui 0.29.1, glutin 0.32.1, tungstenite 0.24 rustls, image 0.25 png, ureq, jni 0.21) |
| `android/app/src/main/rust/src/lib.rs` | `android_main`: winit event loop + glutin EGL/GLES2 + egui glow rendering, event pump, 4 FPS idle redraw via `ControlFlow::WaitUntil` |
| `android/app/src/main/rust/src/app.rs` | App state and egui screens (Home status/device list, Settings URL/token/name), action dispatch, fatal relay errors reset Connect |
| `android/app/src/main/rust/src/theme.rs` | Design tokens from `design/tokens.json` applied once at startup (colors, spacing, type, rounding) |
| `android/app/src/main/rust/src/relay.rs` | WebSocket client: register, ping/pong 30 s, reconnect backoff 1s→30s gated by `connect_enabled`, fatal 1008/4001 stop with a UI error, 30-min idle auto-disconnect, one-in-flight busy flag, envelope send/receive |
| `android/app/src/main/rust/src/exec.rs` | Execution policy: `run` (`/system/bin/sh -c`, cwd `/data/local/tmp`, 65536-byte caps, truncation, timeout → `COMMAND_TIMEOUT` + `outcome_unknown`) and `screenshot` (`screencap -p`, 15000 ms, 1920→1280→800 downscale to 1 MiB) |
| `android/app/src/main/rust/src/shizuku.rs` | Rust side of the Shizuku bridge: availability/permission state, exec calls, error mapping to `SHIZUKU_UNAVAILABLE`/`SHIZUKU_DENIED` |
| `android/app/src/main/rust/src/platform.rs` | JNI helpers: app classloader lookup, `Settings.Secure.ANDROID_ID`, service start/stop, no secret logging |
| `android/app/src/main/rust/src/protocol.rs` | Protocol v1 wire types, kind/code constants, limits (mirrors `docs/PROTOCOL.md`) |
| `android/app/src/main/rust/src/settings.rs` | App-private `settings.json`, 0600 perms, atomic temp+rename, token never logged |
| `android/app/src/main/rust/src/update.rs` | Update check against `https://api.github.com/repos/Pankajpavan5/shizuku-mcp-server/releases/latest`, no auth |

## design/ — UI design material (not shipped, not served)

| File | Purpose |
|---|---|
| `design/DESIGN.md` | Visual design direction ("signal desk") for the gateway website/dashboard |
| `design/DESIGN_BRIEF.md` | UI brief for the app screens (Home/Settings) |
| `design/STITCH_NOTES.md` | Notes from generating mockups with Stitch |
| `design/egui_theme.md` | egui theme spec for the 360 dp phone UI |
| `design/tokens.json` | Design tokens (colors and related values) |
| `design/stitch/home.html`, `design/stitch/home.png` | Stitch Home mockup and its render |
| `design/stitch/settings.html`, `design/stitch/settings.png` | Stitch Settings mockup and its render |
| `design/web/index.html`, `design/web/dashboard.html` | Static website/dashboard mockups (the pages actually served live in `server/src/web/`) |

## docs/

| File | Purpose |
|---|---|
| `docs/PROJECT_SPEC.md` | Locked short spec: endpoints, limits, auth, screens, tools, error codes, delivery |
| `docs/PROTOCOL.md` | Canonical Protocol v1 contract: endpoints, relay envelope, handshake, keepalive, request/response, error and close codes, MCP methods and tools, dashboard auth, device execution rules |

## .github/

| File | Purpose |
|---|---|
| `.github/workflows/server.yml` | `server` workflow: on push to `main`/PR touching `server/**` (or manual). Clippy, `cargo test --all-targets`, release build, `docker build -t shizuku-gateway:ci .`, cwd `server` |
| `.github/workflows/android.yml` | `android` workflow: on push to `main` (paths `android/**`), tags `v*`, PRs touching `android/**`, or manual. JDK 17, Android SDK + NDK 26.3.11579264, cargo-ndk 3.5.4, `cargo ndk` for arm64-v8a + x86_64, Gradle 8.7 `assembleDebug`, uploads `shizuku-relay-debug-apk`; `release` job on `v*` tags publishes `shizuku-relay-<tag>-debug.apk` via `softprops/action-gh-release@v2` |
