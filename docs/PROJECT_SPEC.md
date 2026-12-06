# Shizuku Gateway — locked project spec (working copy)

Source of truth is the user brief. This file is the short build reference.

## Server (`server/`, Rust, Render)
Endpoints: `/`, `/health`, `/mcp` (MCP streamable HTTP), `/relay` (WebSocket),
`/dashboard`, `/dashboard/login`, `/dashboard/logout`, `/version`.
State is memory only. One instance. `snake_case`. Relays commands to phones.
30 `run` calls/device/minute, one concurrent operation/device, audit every call.
`run` output caps 64 KiB per stream. Screenshot cap 1 MiB PNG.
Admin auth: token login + `sid` cookie session (30 min idle, 8 h absolute) +
CSRF on POST.

## Android (`android/`, Rust logic, Shizuku Relay 1.0)
Screens: Home (status + device list), Settings (URL, token, name, Save, Connect,
Shizuku permission, 30-min idle auto-disconnect, GitHub update check).
Foreground service while connected, `START_NOT_STICKY`, no auto-restart.
App logic in Rust. Only platform glue may be Kotlin: NativeActivity host,
foreground Service shell, Shizuku API bridge. No business logic in Kotlin.
UI: android-activity + egui + glow (GLES2).

## Tools
`devices`, `device_info`, `run`, `screenshot`.

## Selection
One online device: auto-select. Several: `device` argument required. Selection
is remembered per MCP session, cleared when that device goes offline.

## Errors
`DEVICE_REQUIRED`, `DEVICE_OFFLINE`, `SHIZUKU_UNAVAILABLE`, `SHIZUKU_DENIED`,
`COMMAND_TIMEOUT`, `COMMAND_DISALLOWED`, `INVALID_ARGUMENT`, `RATE_LIMITED`,
`DEVICE_BUSY`, `OUTCOME_UNKNOWN`, `PROTOCOL`, `AUTH`, `INTERNAL`.

## Delivery
GitHub repo `Pankajpavan5/shizuku-mcp-server` public. Actions: server build/test,
APK build. Docs: AGENT.md, FILES.md, WORKFLOW.md, README.md.
