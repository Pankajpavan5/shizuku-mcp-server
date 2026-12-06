# Shizuku Relay (Android) — v1.0

Rust app. **All logic in Rust.** Kotlin is thin platform glue only.
UI: `android-activity` + `winit`(Android backend) + `egui` + `glow` (GLES2).
One `NativeActivity`. No Jetpack Compose. No XML layouts. No Kotlin business logic.

Protocol: `docs/PROTOCOL.md`. Spec: `docs/PROJECT_SPEC.md`.

---

## Exact versions

| Component | Version |
|---|---|
| Gradle | **8.7** (`gradle-wrapper.properties` → `gradle-8.7-bin.zip`) |
| Android Gradle Plugin (AGP) | **8.5.0** |
| Kotlin | **1.9.24** |
| compileSdk | **34** |
| minSdk | **26** |
| targetSdk | **34** |
| NDK | **26.3.11579264** |
| JDK | **17** |
| Rust edition | **2021** |
| Rust targets | **aarch64-linux-android**, **x86_64-linux-android** (cargo-ndk `-t arm64-v8a -t x86_64`) |
| Native lib | **`shizuku_relay`** → `libshizuku_relay.so`, loaded `System.loadLibrary("shizuku_relay")` |

### Rust crates (pinned in `app/src/main/rust/Cargo.toml`)

| Crate | Version | Why |
|---|---|---|
| `android-activity` | 0.6.0 | Android lifecycle + `AndroidApp` (NativeActivity); also re-exported by winit |
| `winit` | 0.30.5 | Android event/window backend (`android-native-activity`), `android_main` |
| `egui` | 0.29.1 | immediate-mode UI |
| `egui-winit` | 0.29.1 | egui↔winit event/IME translation |
| `egui_glow` | 0.29.1 | egui renderer on glow |
| `glow` | 0.14.1 | GLES2 (GL context created with `Gles(2.0)`) |
| `glutin` | 0.32.1 | EGL context/surface (Android EGL) |
| `raw-window-handle` | 0.6.5 | raw window/display handles for EGL |
| `ndk-context` | 0.1.1 | reach `JavaVM` + app context from Rust |
| `jni` | 0.21.1 | JNI calls into thin Kotlin glue |
| `tungstenite` | 0.24.0 | blocking WebSocket; `rustls-tls-webpki-roots` (no cleartext; wss) |
| `serde` / `serde_json` | 1.0 | protocol JSON |
| `uuid` | 1.10 (`v4`) | envelope `id`s |
| `image` | 0.25.2 (`png` only) | PNG decode/resize/encode for screenshots |
| `base64` | 0.22.1 | screenshot PNG + Shizuku stream transport |
| `ureq` | 2.10.2 (`tls`,`json`,`gzip`) | GitHub releases update check |
| `log` / `android_logger` | 0.4 / 0.14.1 | logging (no secrets ever logged) |

### Kotlin glue dependencies

| Dependency | Version |
|---|---|
| `dev.rikka.shizuku:api` | **13.1.5** |
| `dev.rikka.shizuku:provider` | **13.1.5** |
| `kotlin-stdlib` | 1.9.24 |

Shizuku execution via `rikka.shizuku.Shizuku.newProcess(...)`. `newProcess` is
private in 13.1.5 (deprecated in favour of `UserService`), so
`ShizukuBridge.kt` invokes it through Java reflection.

---

## Build (documented cargo-ndk flow)

We use **cargo-ndk** + Gradle (NOT `org.mozilla.rust-android-gradle`). Gradle
only packages prebuilt `jniLibs`. jniLibs loading is predictable:
`app/src/main/jniLibs/<abi>/libshizuku_relay.so`, `abiFilters = arm64-v8a,x86_64`.

### Prerequisites

```sh
# JDK 17
# Android SDK + NDK 26.3.11579264 (ANDROID_SDK_ROOT / ANDROID_NDK_HOME)
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk   # or use a pinned version in CI
```

If `./gradlew` is absent, generate the wrapper once (network) with a Gradle 8.7
install: `gradle wrapper --gradle-version 8.7`. The wrapper
`gradle-wrapper.properties` is committed; `gradle-wrapper.jar` is not (no
network on the authoring machine).

### Build steps

```sh
cd android

# 1. Build Rust .so for both ABIs into jniLibs.
cargo ndk \
  --target aarch64-linux-android \
  --target x86_64-linux-android \
  --platform 26 \
  --output-dir app/src/main/jniLibs \
  --manifest-path app/src/main/rust/Cargo.toml \
  build --release

# 2. Assemble with Gradle (offline-friendly once deps cached).
./gradlew :app:assembleDebug        # debug APK
./gradlew :app:assembleRelease      # release APK (see signing)
```

### CI shape (what the pipeline will do)

```sh
cargo ndk -t arm64-v8a -t x86_64 -o android/app/src/main/jniLibs \
  --platform 26 --manifest-path android/app/src/main/rust/Cargo.toml build --release
cd android && ./gradlew :app:assembleRelease
```

Rust target triples map to ABIs: `aarch64-linux-android→arm64-v8a`,
`x86_64-linux-android→x86_64`. cargo-ndk outputs `libshizuku_relay.so` under
`jniLibs/<abi>/`; `System.loadLibrary("shizuku_relay")` resolves it. `abiFilters`
restricts packaging to exactly these two ABIs.

### Signing

`debug` builds always use the debug keystore.

`release` signs with an **env-provided keystore when present**, debug otherwise:

```sh
KEYSTORE_FILE=/path/release.jks \
KEYSTORE_PASSWORD=... \
KEY_ALIAS=... \
KEY_PASSWORD=... \
./gradlew :app:assembleRelease
```

Env names read by `app/build.gradle.kts`: `KEYSTORE_FILE`, `KEYSTORE_PASSWORD`,
`KEY_ALIAS`, `KEY_PASSWORD`. Absent/incomplete → debug keystore. Keystore files
are never committed. (`allowBackup=false`.)

---

## Glue-file list (exactly these Kotlin files; nothing else Kotlin)

We use **no** Kotlin/Java business logic. All decisions (connect, reconnect,
backoff, protocol parse, truncation, timeout, screenshot downscale, idle,
Shizuku policy, persistence) are in Rust.

1. **`app/src/main/kotlin/com/shizukurelay/MainActivity.kt`** — `GLUE FILE 1`.
   `MainActivity : NativeActivity`. `System.loadLibrary("shizuku_relay")`.
   `android.app.lib_name=shizuku_relay`. Holds app context. Requests
   `POST_NOTIFICATIONS` runtime permission (Android 13+). JNI passthroughs:
   `androidId()`, `deviceModel()`, `appContextOrNull()`. No logic.
2. **`app/src/main/kotlin/com/shizukurelay/RelayForegroundService.kt`** —
   `GLUE FILE 2`. `Service` shell. Persistent notification; `specialUse`
   foreground type; `START_NOT_STICKY`; **no auto-restart** (`onTaskRemoved`
   noop, no boot restart); notification channel. JNI `start`/`stop`/
   `updateStatus`. No logic.
3. **`app/src/main/kotlin/com/shizukurelay/ShizukuBridge.kt`** — `GLUE FILE 3`.
   Thin JNI wrapper over `rikka.shizuku.Shizuku` (13.1.5). `isAvailable`,
   `hasPermission`, `requestPermission`, `shizukuVersion`, `execJson`.
   `execJson` spawns `Shizuku.newProcess`, reads stdout/stderr concurrently,
   bounds memory (cap+1 then drain), timeout kill best-effort, returns **raw
   facts JSON**. **No policy**; truncation/timeout mapping in Rust.
4. **`app/proguard-rules.pro`** — not Kotlin; keeps JNI + Shizuku + glue.

(There are exactly **3 Kotlin source files**. No XML layouts. No `res/layout`.)

---

## AndroidManifest essentials

- Permissions (exactly): `INTERNET`, `POST_NOTIFICATIONS`, `FOREGROUND_SERVICE`,
  `FOREGROUND_SERVICE_SPECIAL_USE`.
- `application android:allowBackup="false"`, `android:usesCleartextTraffic="false"`.
- `MainActivity` `NativeActivity`, `android:exported="true"`, `MAIN`/`LAUNCHER`.
- `RelayForegroundService` `foregroundServiceType="specialUse"` +
  `<property android:name="android.app.PROPERTY_SPECIAL_USE_FGS_SUBTYPE"
  android:value="device relay: keeps an outbound WebSocket to the user's gateway"/>`, not exported.
- `rikka.shizuku.ShizukuProvider` (13.1.5) authorities `${applicationId}.shizuku`.
- `wss://` required. `relay_url` rejects plain `ws://` except exact loopback
  hosts (`127.0.0.1`, `localhost`, `::1`); the bearer token never crosses
  cleartext to a remote host.

---

## App behaviour

### Screens

**Home** (top): connection status `connected`/`connecting`/`offline` +
Shizuku state; primary Connect/Disconnect. (bottom): connected device list from
the server `ping` snapshot (`online`, `truncated`, max 50, sorted server-side).
**Settings**: WebSocket URL; **masked** Authorization key (password field);
device name; **Save**; **Connect below Save**; Request/Grant Shizuku Permission;
auto-disconnect note; **update check**.

### Relay (docs/PROTOCOL.md §2, exactly)

- `wss://HOST/relay` (+`/relay` appended if missing), `Authorization: Bearer`.
- `register` `{device_id, name, app_version, protocol:1}`; `device_id` =
  stable `Settings.Secure.ANDROID_ID`.
- `ping`/`pong` JSON envelope every 30 s; pong `<10 s`, echo `id`. Ping payload
  → device snapshot.
- `request`(`run`/`screenshot`) → `response`; envelope `{v,type,id,ts_ms,payload}`.
- **One in-flight request/device**; `DEVICE_BUSY` if busy.
- **Reconnect with backoff (1s→2s→…→30s) ONLY while `connect_enabled`.**
- **`disconnect`** frame + close on user disconnect.
- **Auto-disconnect after 30 idle minutes**; **only `run`/`screenshot` reset**
  the timer. On idle-stop, Connect is cleared + foreground service stopped.

### Device execution (docs/PROTOCOL.md §4, exactly)

- `run`: `/system/bin/sh -c <command>`, **cwd `/data/local/tmp`**, via Shizuku.
  separate stdout/stderr; **first 65536 bytes each; `truncated` if byte 65537
  exists**; UTF-8 lossy + `encoding_lossy`; `exit_code`; `duration_ms`;
  non-zero exit normal; command max 65536 bytes; `timeout_ms` 1000..120000;
  **timeout kill best-effort + `COMMAND_TIMEOUT` + `outcome_unknown=true` +
  `exit_code=null` + partial output kept**.
- `screenshot`: `screencap -p`, **fixed `timeout_ms` 15000**; PNG; **downscale
  longest side 1920→1280→800 to fit 1 MiB**; base64; **never stored**; output
  `{png_base64,width,height,bytes}`.
- Errors: `DEVICE_REQUIRED`, `DEVICE_OFFLINE`, `SHIZUKU_UNAVAILABLE`,
  `SHIZUKU_DENIED`, `COMMAND_TIMEOUT`, `COMMAND_DISALLOWED`, `INVALID_ARGUMENT`,
  `RATE_LIMITED`, `DEVICE_BUSY`, `OUTCOME_UNKNOWN`, `PROTOCOL`, `AUTH`,
  `INTERNAL`. (App emits the subset it can determine; server may add.)

### Shizuku

Detect availability (`Shizuku.pingBinder()` + `!isPreV11`), check
(`checkSelfPermission()`), request (`requestPermission`), execute
(`Shizuku.newProcess`). `SHIZUKU_UNAVAILABLE` / `SHIZUKU_DENIED` mapping.
Decisions in Rust; Kotlin `ShizukuBridge` is thin.

### Settings persistence

App-private file `<internal_data_path>/settings.json`. **0600** perms
(`OpenOptionsExt::mode`, `set_permissions`), atomic temp+rename.
**Authorization key never logged**, never transmitted except `Authorization`
header to the configured relay. **No token in logs.**

### Foreground service

Runs while connected. Persistent notification. `START_NOT_STICKY`. **No
auto-restart.** Minimal work when disconnected (service stopped). Stopped on
disconnect + on 30-idle-min auto-disconnect. specialUse type + property.

---

## Source layout

```
android/
  settings.gradle.kts build.gradle.kts gradle.properties
  gradle/wrapper/gradle-wrapper.properties
  app/build.gradle.kts app/proguard-rules.pro
  app/src/main/AndroidManifest.xml
  app/src/main/kotlin/com/shizukurelay/   (3 glue files, above)
  app/src/main/rust/                      Cargo.toml + src/
    lib.rs       android_main, winit+glutin EGL GLES2, egui render, events
    app.rs       state + egui screens (Home/Settings), actions
    relay.rs     WS relay client, register, ping/pong, reconnect, idle, busy
    exec.rs      run + screenshot policy, truncation, PNG downscale
    shizuku.rs   JNI calls into ShizukuBridge (thin)
    platform.rs  JNI helpers, ANDROID_ID, service control, classloader
    protocol.rs  Protocol v1 types, codes, limits
    settings.rs  app-private 0600 persistence, relay-url
    update.rs    GitHub releases update check
```

---

## UNVERIFIED assumptions

**No Android device, Shizuku install, or ADB here. The APK compiles in CI
(see `WORKFLOW.md`
for current run ids) but has not been executed on a device.**
The following are written to pinned APIs from memory and need on-device
verification:

1. **Crate-version API exactness** for egui 0.29 / egui-winit 0.29 /
   egui_glow 0.29 / winit 0.30.5 / glutin 0.32.1 / glow 0.14.1 / android-activity
   0.6.0 / tungstenite 0.24.0 / jni 0.21.1 / image 0.25.2 / ureq 2.10.2 /
   khronos none / Kotlin 1.9.24 + Shizuku 13.1.5. Signatures were double-checked
   but not compiler-checked.
2. **winit+android-activity glue**: `EventLoop::builder().with_android_app(app)`,
   `#[no_mangle] android_main`, `EventLoopBuilderExtAndroid`, re-export
   `winit::platform::android::activity::AndroidApp`. Possible `android_main`
   symbol interaction with android-activity's `android-native-activity` feature;
   possible `raw-window-handle` 0.6 alignment.
3. **glutin EGL on Android**: `Display::new(..., Egl)`, `find_configs`,
   `SurfaceAttributesBuilder`, `ContextApi::Gles(Some(Version::new(2,0)))`,
   `make_current`, `surface.swap_buffers`, `glow::Context::from_loader_function`
   + `GlDisplay::get_proc_address`. `Surface::resize`. Painter
   `paint_and_update_textures([u32;2], ppp, clipped, textures_delta)`.
4. **egui-winit 0.29** `State::new(...6 args...)`, `take_egui_input`,
   `on_window_event`, `handle_platform_output`. `Context::tessellate`.
5. **tungstenite 0.24 (handshake + rustls-tls-webpki-roots)**: `connect`,
   `IntoClientRequest`, `WebSocket<MaybeTlsStream<TcpStream>>`, `Message::Text`,
   ws-level auto-pong, `close`, `flush`. One I/O thread owns the socket; a 250 ms
   read timeout lets it drain completed responses between reads. No split reader
   or shared writer. **Not** async; exec runs on separate worker threads.
6. **Shizuku 13.1.5**: `rikka.shizuku.Shizuku.{pingBinder,isPreV11,
   checkSelfPermission,requestPermission,getVersion,newProcess}`;
   `ShizukuRemoteProcess extends Process`; `destroy`, `destroyForcibly`,
   `waitFor(long,TimeUnit)`, `exitValue`, `getInputStream`, `getErrorStream`;
   `PackageManager.PERMISSION_GRANTED`; `ShizukuProvider`. `newProcess` is
   private in 13.1.5; `ShizukuBridge.kt` calls it via
   `getDeclaredMethod("newProcess", ...)` + `isAccessible = true`. `dir` null
   handling.
7. **JNI/classloader**: app classes resolved via `context.getClassLoader().
   loadClass`, not `find_class`, on native threads. `ndk_context`. JObject
   array marshalling. GlobalRef caching. (jni 0.21 `JObjectArray`→`JObject`
   conversions.)
8. **Android**: `Service.startForeground(int,Notification,int)` API29+ branch
   + minSdk26 fallback; `ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE`;
   `Notification.Builder(channel)`; `POST_NOTIFICATIONS` runtime API33+;
   `Settings.Secure.ANDROID_ID`; `Build.MODEL`; `internal_data_path`;
   `NativeWindow` ptr. `START_NOT_STICKY`.
9. **Kotlin JSON** `org.json`, `android.util.Base64`. `ShizukuBridge.execJson`
   raw-facts shape. Kotlin captured-var thread assignment.
10. **Gradle/Kotlin DSL**: AGP 8.5.0 syntax, `signingConfigs`, `packaging`,
    `namespace`, `abiFilters`, `ndkVersion`, env reading. Wrapper jar NOT
    committed; `gradle wrapper` once. No network/offline cache assumptions.
11. **protocol timeout partial-output shape**: `COMMAND_TIMEOUT` `ok:false` +
    `error` + partial `result`. PROTOCOL says partial kept + outcome_unknown +
    exit_code=null but error shape omits `result`; superset emitted. **Server
    must tolerate `result` on `ok:false`.** Flag for server review.
12. **screencap** `screencap -p`→stdout PNG; downscale correctness of
    `image` resize + re-encode; 1 MiB measured on encoded PNG.
13. **run env/cwd**: `Shizuku.newProcess(..., env=null, dir=/data/local/tmp)`;
    `/system/bin/sh -c`. **Kill process group best-effort** — Kotlin
    `destroy()`+`destroyForcibly()`; PROTOCOL says kill process group; exact
    grandchild-kill NOT guaranteed via ShizukuRemoteProcess. Flag.
14. **Update check**: GitHub `releases/latest` `tag_name`, public repo, no
    auth; version compare; not cross-checked against actual releases.
15. **No auto-restart**: no boot receiver; service `START_NOT_STICKY`;
    `onTaskRemoved` noop. Relay reconnect happens only inside a running service.
