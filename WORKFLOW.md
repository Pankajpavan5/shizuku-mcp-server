# WORKFLOW.md — development workflow

Commands are copied from the repo (`.github/workflows/*`, `android/README.md`,
`render.yaml`, `server/Dockerfile`). Run them from the paths shown.

## 1. Run the server locally

The server refuses to start without three distinct tokens of at least 32 bytes.

```sh
cd server
export RELAY_TOKEN="$(openssl rand -hex 32)"
export MCP_TOKEN="$(openssl rand -hex 32)"
export ADMIN_TOKEN="$(openssl rand -hex 32)"
cargo run --release
```

It binds `0.0.0.0:$PORT` and prints
`shizuku-gateway <version> listening on :<port> (protocol v1)`. `PORT` defaults
to 10000. First build resolves crates from the network (no `Cargo.lock` is
committed).

Smoke test:

```sh
curl -s http://127.0.0.1:10000/health
curl -s http://127.0.0.1:10000/version
curl -s http://127.0.0.1:10000/mcp \
  -H "Authorization: Bearer $MCP_TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}' -D -
```

The `-D -` shows the `mcp-session-id` response header required by later calls.
Dashboard login: `http://127.0.0.1:10000/dashboard/login` with `ADMIN_TOKEN`.

Useful env vars: `HOST_WINDOW_MS` (default 120000, minimum 7000), `GITHUB_REPO`,
`APP_RELEASE_TAG`, `SERVER_BUILD`, `ALLOWED_COMMANDS`, `COOKIE_SECURE`,
`PUBLIC_BASE_URL` (read, currently unused).

## 2. Server tests and lint

Exact CI steps, working directory `server/`:

```sh
cd server
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo build --release
docker build -t shizuku-gateway:ci .
```

Tests cover unit tests in `state.rs`, `mcp.rs`, `dashboard.rs` plus
`tests/integration.rs` (health/auth, fake-relay `run` roundtrip, partial
`COMMAND_TIMEOUT` output + cap, DELETE auth, `GET /mcp` 405, `INVALID_ARGUMENT`
code, device selection, admin hash). CI also enforces `cargo fmt --check` and
clippy with `-D warnings`.

## 3. Android APK build (local and CI)

Pinned versions: Gradle 8.7 (`android/gradle/wrapper/gradle-wrapper.properties`),
AGP 8.5.0 (`android/build.gradle.kts`), Kotlin 1.9.24, JDK 17, compileSdk/targetSdk
34, minSdk 26, NDK `26.3.11579264`, cargo-ndk 3.5.4 in CI.

Prerequisites: JDK 17, Android SDK + NDK 26.3.11579264
(`ANDROID_SDK_ROOT`/`ANDROID_NDK_HOME`), and:

```sh
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk --version 3.5.4 --locked
```

`gradle-wrapper.jar` is not committed. Generate the wrapper once with the pinned
version, or use a local Gradle 8.7:

```sh
cd android
gradle wrapper --gradle-version 8.7
```

CI-exact build (from `.github/workflows/android.yml`, `cargo ndk` runs with
`working-directory: android/app/src/main/rust`):

```sh
cd android/app/src/main/rust
cargo ndk -t arm64-v8a -t x86_64 --platform 26 -o ../jniLibs build --release
cd ../../../..
gradle -p android :app:assembleDebug --no-daemon --stacktrace
```

APK lands at `android/app/build/outputs/apk/debug/app-debug.apk`; CI uploads it
as artifact `shizuku-relay-debug-apk` (`if-no-files-found: error`).

Release signing (optional, env-provided, never committed):

```sh
KEYSTORE_FILE=/path/release.jks \
KEYSTORE_PASSWORD=... \
KEY_ALIAS=... \
KEY_PASSWORD=... \
gradle -p android :app:assembleRelease --no-daemon
```

Absent or incomplete env → debug keystore.

CI also sets up: Temurin 17, `platforms;android-34 build-tools;34.0.0
ndk;26.3.11579264`, Rust stable with both Android targets, `Swatinem/rust-cache`
on `android/app/src/main/rust`, `gradle/actions/setup-gradle@v4` with
`gradle-version: "8.7"`.

## 4. Release / tag flow

1. Merge to `main` with CI passing (server workflow on `server/**`, android
   workflow on `android/**`).
2. Tag and push:

```sh
git tag v1.1
git push origin v1.1
```

3. `android.yml` triggers on `tags: ["v*"]` (plus `permissions: contents: write`).
   Job `release` runs only when `startsWith(github.ref, 'refs/tags/v')`, after
   `apk`, downloads artifact `shizuku-relay-debug-apk`, and publishes
   `shizuku-relay-<tag>-debug.apk` to a GitHub release with generated notes
   (`softprops/action-gh-release@v2`).
4. The landing page download button and `/version` follow `GITHUB_REPO` +
   `APP_RELEASE_TAG`; the in-app update check reads the repo's
   `releases/latest`. Set `APP_RELEASE_TAG` (e.g. `v1.1`) in Render to point the
   app at the new tag.

Notes: the published APK is the debug-signed one. Verified with tag `v1.0`: a
tag push runs the `apk` and `release` jobs and publishes
`shizuku-relay-v1.0-debug.apk`.

## 5. Deploy to Render

`render.yaml` describes one service:

- `type: web`, `name: shizuku-gateway`, `runtime: docker`, `plan: free`,
  `dockerContext: ./server`, `dockerfilePath: ./server/Dockerfile`,
  `healthCheckPath: /health`.
- Secrets, `sync: false` (set them in the Render dashboard, never in the repo):
  `RELAY_TOKEN`, `MCP_TOKEN`, `ADMIN_TOKEN`.
- Fixed env: `HOST_WINDOW_MS=120000`, `GITHUB_REPO=Pankajpavan5/shizuku-mcp-server`,
  `APP_RELEASE_TAG=v1.0`, `SERVER_BUILD=dev`.

Steps: push to `main` → Render builds `server/Dockerfile` (image sets
`PORT=10000`, runs as uid 10001) → health check hits `/health` → set the three
tokens in the dashboard → open `/dashboard` and log in with `ADMIN_TOKEN`.
Bump `SERVER_BUILD` per deploy so `/version` and the dashboard show which build
is live. One instance only: state is in memory, so a restart or redeploy drops
devices, sessions and audit — phones reconnect on their own.

## 6. Token setup

| Token | Where it goes | Check |
|---|---|---|
| `RELAY_TOKEN` | Render secret → phone Settings "Authorization key" (masked field) | 401 `missing relay token` / `bad relay token` on `/relay` |
| `MCP_TOKEN` | Render secret → MCP client `Authorization: Bearer` | 401 `missing mcp token` / `bad mcp token` on `/mcp` |
| `ADMIN_TOKEN` | Render secret → `/dashboard/login` form | 401 `Invalid admin token` |

Generate three different values, each at least 32 bytes:

```sh
openssl rand -hex 32   # run three times
```

The server rejects startup if any token is under 32 bytes or two are equal.
Phone Settings also need the WebSocket URL (`wss://HOST/relay`; the app appends
`/relay` when missing) and a device name, then Save → Connect → grant Shizuku
permission.

## 7. Rollback

- **Server**: there is no database and no migration; rolling back = redeploying
  the previous commit/image on Render. Devices reconnect with backoff, MCP and
  dashboard sessions are re-created, command/audit rings start empty. Mark the
  build with `SERVER_BUILD` and read `/version` to confirm which one is live.
- **APK**: releases are per-tag; keep or re-publish an older tag's `app-debug.apk`,
  or revert the `android/**` commit and let CI build again. The app's update
  check compares against `releases/latest`.
- **Config**: `HOST_WINDOW_MS` below 7000 blocks startup by design; rolling the
  value back in Render restores the previous window.

## 8. Add a tool end to end

1. **Protocol** — `docs/PROTOCOL.md`: add the `tool` name, request payload,
   response result shape, and any new error code to the locked set (keep the set
   identical on both sides).
2. **Server request frame** — `server/src/relay.rs`: extend `request_frame()` so
   the phone receives the payload.
3. **Server MCP surface** — `server/src/mcp.rs`:
   - `tool_definitions()`: schema (name, description, `inputSchema`);
   - `call_tool()`: argument validation and result shaping;
   - `dispatch()` / `static_code()`: timeout selection and error-code mapping;
   - `server/src/state.rs`: any new limit constants.
4. **Device protocol** — `android/app/src/main/rust/src/protocol.rs`: payload
   types and kind constants.
5. **Device routing** — `android/app/src/main/rust/src/relay.rs`: route the new
   `tool` from `handle_envelope`, respect the one-in-flight `busy` flag and the
   idle-timer rule (only `run`/`screenshot` reset it today).
6. **Device execution** — `android/app/src/main/rust/src/exec.rs`: policy, caps,
   error mapping. Kotlin only if a new platform API is unavoidable
   (`ShizukuBridge.kt` stays thin).
7. **MCP schema check** — the tool must appear in `tools/list` output produced by
   `tool_definitions()`.
8. **Tests** — update `server/src/mcp.rs` unit test
   `tool_list_has_four_tools` (it asserts exactly four names), add a
   fake-relay roundtrip in `server/tests/integration.rs` (copy the `run` test),
   and run `cargo clippy --all-targets -- -D warnings && cargo test --all-targets`. The android
   side has only the APK build gate; real-device behaviour stays unverified.
9. **Docs** — `docs/PROJECT_SPEC.md` (tool list), `android/README.md` (behaviour
   section), then `README.md`.

## 9. Review gates

Every change passes, in order:

1. **Server CI** (`.github/workflows/server.yml`, triggers on `server/**`):
   `cargo fmt --all -- --check` → `cargo clippy --all-targets -- -D warnings` →
   `cargo test --all-targets` →
   `cargo build --release` → `docker build -t shizuku-gateway:ci .`.
   No formatting gate.
2. **Android CI** (`.github/workflows/android.yml`, triggers on `android/**`):
   cargo-ndk 3.5.4 native build → Gradle 8.7 `assembleDebug` → artifact upload
   (fails if the APK is missing). Tag pushes additionally run the `release` job.
3. **Protocol review** — any wire change updates `docs/PROTOCOL.md` and both
   implementations in the same change; error codes stay inside the locked set.
4. **Security review** — no raw token in logs, code or commit; tokens stay
   ≥32 bytes and distinct; CSRF and cookie flags untouched; Kotlin stays glue-only.
5. **Open flags for review** — the 15 UNVERIFIED items in `android/README.md`
   (crate API exactness, EGL, Shizuku, JNI, screencap, process-group kill,
   `ok:false` with partial `result`, ...). Device-side claims stay unverified
   until someone runs the app on a phone.
