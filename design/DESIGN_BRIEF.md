# UI brief — Shizuku Relay

Read `docs/PROJECT_SPEC.md` and `docs/PROTOCOL.md` first.

Deliver static design only under `design/`:

- `DESIGN.md`: direction, palette, type, spacing, components, motion, a11y.
- `tokens.json`.
- `web/index.html`: marketing/landing page for `/` (app info, download link,
  quick start). Desktop and phone.
- `web/dashboard.html`: operator dashboard (connected devices, sessions, last
  30 commands, audit summary). Desktop-first, readable at 1280 px.
- `egui_theme.md`: exact colors, rounding, spacing, layout tree for Home and
  Settings screens, 360 dp.
- `stitch/`: screenshots or notes.

Direction: dark, calm, technical, operator tool. One accent. No purple gradient,
no glow, no emoji labels, no glassmorphism. Status is the loudest element.

Home: connection state (connected/connecting/offline + Shizuku state), device
list from ping snapshot, primary action Connect/Disconnect.
Settings: WebSocket URL, masked Authorization key, device name, Save, Connect,
Request/Grant Shizuku Permission, auto-disconnect (30 min idle), update check.

Use Stitch MCP: create project `Shizuku Relay`, generate Home and Settings
screens at phone size. Download screenshots into `design/stitch/` when the tool
returns files. If a Stitch call fails, note it in `design/STITCH_NOTES.md` and
finish from this brief.
