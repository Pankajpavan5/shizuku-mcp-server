# Shizuku Gateway Protocol v1

Canonical contract between `server/` and `android/`. Both sides must follow this
file. JSON uses `snake_case`. Timestamps are `i64` epoch milliseconds.

## 1. Endpoints

| Path | Method | Auth | Purpose |
|---|---|---|---|
| `/` | GET | none | website + APK download |
| `/health` | GET | none | liveness JSON |
| `/mcp` | POST | `Authorization: Bearer <MCP_TOKEN>` | MCP streamable HTTP |
| `/relay` | GET + WebSocket upgrade | `Authorization: Bearer <RELAY_TOKEN>` | device link |
| `/dashboard` | GET | `sid` cookie | dashboard |
| `/dashboard/login` | GET/POST | admin token in form | login |
| `/dashboard/logout` | POST | `sid` + CSRF | logout |
| `/version` | GET | none | release metadata |

`/health` response:

```json
{"ok":true,"time":"2026-01-01T00:00:00Z","version":"1.0.0","protocol":1,"devices_online":0}
```

## 2. Relay WebSocket

### Envelope

```json
{"v":1,"type":"register","id":"srv-uuid","ts_ms":1767225600000,"payload":{}}
```

Valid types: `register`, `ping`, `pong`, `request`, `response`, `presence`,
`disconnect`.

- `id` is a server-generated string. Clients echo it on `pong` and `response`.
- Unknown fields are ignored. Unknown `type` is a protocol error.

### Handshake

1. Client opens `wss://HOST/relay` with `Authorization: Bearer <RELAY_TOKEN>`.
2. Server validates the token before the upgrade. Bad token → HTTP 401, no upgrade.
3. Client sends `register`:

```json
{"v":1,"type":"register","id":"c1","ts_ms":0,
 "payload":{"device_id":"android-id","name":"Pixel 8","app_version":"1.0","protocol":1,
   "android_version":"15","sdk":35,"model":"Pixel 8","manufacturer":"Google",
   "abi":"arm64-v8a","uptime_ms":123456}}
```

`android_version`, `sdk`, `model`, `manufacturer`, `abi` and `uptime_ms` are
optional but the server uses them for the `device_info` tool. Send them.

4. Server replies with a `presence` frame containing the online snapshot and
   `register_ack: true`, then an immediate `ping`.

`device_id` is stable (`Settings.Secure.ANDROID_ID`). A second connection with
the same id replaces the old link; the old socket closes with code 4001.

### Keepalive

- Server sends `ping` every 30000 ms, first one immediately after register.
- Client answers with `pong` within 10000 ms.
- Three consecutive missed pong windows → device offline, socket closed 1011
  (transient; the client retries).
- Ping payload carries the online-device snapshot for the Home screen:

```json
{"online":[{"device_id":"a","name":"Pixel 8"}],"truncated":false}
```

Max 50 entries, sorted by `name`.

### Requests (server → device)

```json
{"v":1,"type":"request","id":"req-1","ts_ms":0,
 "payload":{"request_id":"req-1","tool":"run","command":"id","timeout_ms":30000}}
```

```json
{"v":1,"type":"request","id":"req-2","ts_ms":0,
 "payload":{"request_id":"req-2","tool":"screenshot","timeout_ms":15000}}
```

- `tool` is `run` or `screenshot`.
- `run`: `command` is a UTF-8 string, max 65536 bytes. `timeout_ms` is
  1000..120000.
- `screenshot`: fixed `timeout_ms` 15000.
- At most one in-flight request per device. The server enforces the slot; the
  device may answer `DEVICE_BUSY` if it disagrees.

### Responses (device → server)

Success, `run`:

```json
{"v":1,"type":"response","id":"req-1","ts_ms":0,
 "payload":{"request_id":"req-1","ok":true,"result":{
   "code":"OK","device_id":"a","request_id":"req-1",
   "stdout":"...","stderr":"...","exit_code":0,"duration_ms":42,
   "truncated":false,"encoding_lossy":false,"outcome_unknown":false}}}
```

Success, `screenshot`:

```json
{"v":1,"type":"response","id":"req-2","ts_ms":0,
 "payload":{"request_id":"req-2","ok":true,"result":{
   "code":"OK","device_id":"a","request_id":"req-2",
   "png_base64":"iVBORw0...","width":1080,"height":2400,"bytes":123456}}}
```

Error:

```json
{"v":1,"type":"response","id":"req-1","ts_ms":0,
 "payload":{"request_id":"req-1","ok":false,
   "error":{"code":"SHIZUKU_DENIED","message":"permission denied"}}}
```

### Error codes

`DEVICE_REQUIRED`, `DEVICE_OFFLINE`, `SHIZUKU_UNAVAILABLE`, `SHIZUKU_DENIED`,
`COMMAND_TIMEOUT`, `COMMAND_DISALLOWED`, `INVALID_ARGUMENT`, `RATE_LIMITED`,
`DEVICE_BUSY`, `OUTCOME_UNKNOWN`, `PROTOCOL`, `AUTH`, `INTERNAL`.

### Close codes

| Code | Meaning |
|---|---|
| 1000 | normal close |
| 1008 | auth/protocol failure |
| 1011 | keepalive timeout (transient) |
| 4001 | replaced by a newer link for the same device |

## 3. MCP

Streamable HTTP. `POST /mcp` with `Content-Type: application/json`.
`Mcp-Session-Id` header is required after `initialize`.

Supported methods: `initialize`, `notifications/initialized`, `ping`,
`tools/list`, `tools/call`.

`initialize` result:

```json
{"protocolVersion":"2025-06-18",
 "capabilities":{"tools":{}},
 "serverInfo":{"name":"shizuku-gateway","version":"1.0.0"}}
```

Tools:

1. `devices` — `{}` → text JSON `{"devices":[{"device_id","name","online",
   "selected"}]}`.
2. `device_info` — `{"device"?:string}` → device details. `android_version`,
   `sdk`, `model`, `manufacturer`, `abi`, `uptime_ms`.
3. `run` — `{"command":string,"device"?:string,"timeout_ms"?:int}` →
   `RunResult` JSON.
4. `screenshot` — `{"device"?:string}` → MCP `image/png` content block plus
   `ScreenshotMeta` text block.

Selection: one online device auto-selects; several require `device`; the choice
is stored per MCP session and cleared when the device goes offline.

## 4. Dashboard auth

- `POST /dashboard/login` form fields `token`, `csrf`.
- Success sets `sid` cookie: `HttpOnly; Secure; SameSite=Strict; Path=/`.
- Session idle 30 min, absolute 8 h.
- `POST /dashboard/logout` requires the CSRF token rendered in the page.

## 5. Device-side execution

- `run` uses `/system/bin/sh -c <command>`, cwd `/data/local/tmp`.
- stdout/stderr captured separately, first 65536 bytes each, rest discarded.
- `truncated=true` when byte 65537 exists.
- Non-zero exit is a normal result.
- Timeout: kill process group, `code=COMMAND_TIMEOUT`, `outcome_unknown=true`,
  `exit_code=null`, partial output kept.
- `screenshot` uses `screencap -p`, longest side scaled 1920 → 1280 → 800 to fit
  1 MiB, PNG only, never stored.
