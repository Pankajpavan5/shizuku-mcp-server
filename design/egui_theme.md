# egui theme spec — Shizuku Relay 1.0 (360 dp)

Target: `android-activity + egui + glow`, one phone viewport of **360 × 800 dp**,
system status bar 24 dp reserved at top, gesture bar 16 dp at bottom. All values
below are dp (egui points at density 1). Use `dark_mode = true`.

Source of truth for hex values: `design/tokens.json`. The constants below are the
exact Rust translation. Do not introduce a second palette.

## 1. Color constants

```rust
use eframe::egui::{Color32, Rounding, Stroke, Vec2};

// surfaces
pub const BG_BASE:       Color32 = Color32::from_rgb(10, 13, 17);   // #0A0D11
pub const BG_SURFACE:    Color32 = Color32::from_rgb(17, 22, 28);   // #11161C
pub const BG_RAISED:     Color32 = Color32::from_rgb(23, 30, 38);   // #171E26
pub const BG_INSET:      Color32 = Color32::from_rgb( 8, 11, 14);   // #080B0E
pub const BG_HOVER:      Color32 = Color32::from_rgb(28, 37, 46);   // #1C252E
pub const BG_ACCENT_SUB: Color32 = Color32::from_rgb(18, 51, 58);   // #12333A

// borders
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(30, 38, 47);   // #1E262F
pub const BORDER:        Color32 = Color32::from_rgb(37, 48, 59);   // #25303B
pub const BORDER_STRONG: Color32 = Color32::from_rgb(52, 65, 78);   // #34414E

// text
pub const FG:            Color32 = Color32::from_rgb(231, 238, 245); // #E7EEF5
pub const FG_2:          Color32 = Color32::from_rgb(158, 173, 188); // #9EADBC
pub const FG_3:          Color32 = Color32::from_rgb(107, 123, 140); // #6B7B8C
pub const FG_DISABLED:   Color32 = Color32::from_rgb( 76,  89, 103); // #4C5967
pub const ON_ACCENT:     Color32 = Color32::from_rgb(  4,  37,  43); // #04252B

// single brand accent
pub const ACCENT:        Color32 = Color32::from_rgb( 79, 195, 215); // #4FC3D7
pub const ACCENT_HOVER:  Color32 = Color32::from_rgb(111, 211, 229); // #6FD3E5
pub const ACCENT_PRESS:  Color32 = Color32::from_rgb( 56, 167, 186); // #38A7BA

// semantic status — used only in status pills, dots and banners
pub const OK:            Color32 = Color32::from_rgb( 71, 201, 122); // #47C97A
pub const OK_SUB:        Color32 = Color32::from_rgb( 16,  41,  27); // #10291B
pub const WARN:          Color32 = Color32::from_rgb(227, 161,  58); // #E3A13A
pub const WARN_SUB:      Color32 = Color32::from_rgb( 44,  33,  16); // #2C2110
pub const BAD:           Color32 = Color32::from_rgb(240,  91,  91); // #F05B5B
pub const BAD_SUB:       Color32 = Color32::from_rgb( 46,  21,  21); // #2E1515
pub const IDLE:          Color32 = Color32::from_rgb(126, 140, 154); // #7E8C9A
pub const IDLE_SUB:      Color32 = Color32::from_rgb( 26,  32,  39); // #1A2027

// geometry
pub const RADIUS_CONTROL: f32 = 6.0;
pub const RADIUS_PANEL:   f32 = 8.0;
pub const RADIUS_PILL:    f32 = 16.0;
pub const BORDER_W:       f32 = 1.0;
pub const FOCUS_W:        f32 = 2.0;

pub fn panel_rounding() -> Rounding { Rounding::same(RADIUS_PANEL) }
pub fn control_rounding() -> Rounding { Rounding::same(RADIUS_CONTROL) }
pub fn hairline() -> Stroke { Stroke::new(BORDER_W, BORDER) }
```

Apply once at startup:

```rust
ctx.set_visuals(egui::Visuals {
    dark_mode: true,
    window_fill: BG_BASE,
    panel_fill: BG_SURFACE,
    extreme_bg_color: BG_INSET,
    text_color: FG,
    weak_text_color: FG_2,
    noninteractive_text_color: FG_3,
    hyperlink_color: ACCENT,
    selection: egui::selection::Selection {
        bg: ACCENT, text: ON_ACCENT, ..Default::default()
    },
    widgets: egui::style::Widgets {
        noninteractive: egui::style::WidgetVisuals {
            bg_fill: BG_SURFACE, fg_stroke: Stroke::new(1.0, FG_2),
            weak_bg_fill: BG_SURFACE, ..Default::default()
        },
        inactive: egui::style::WidgetVisuals {
            bg_fill: BG_RAISED,
            bg_stroke: hairline(),
            fg_stroke: Stroke::new(1.0, FG),
            rounding: control_rounding(),
            expansion: 0.0,
            ..Default::default()
        },
        hovered: egui::style::WidgetVisuals {
            bg_fill: BG_HOVER,
            bg_stroke: Stroke::new(BORDER_W, BORDER_STRONG),
            fg_stroke: Stroke::new(1.0, FG),
            rounding: control_rounding(),
            expansion: 0.0,
            ..Default::default()
        },
        active: egui::style::WidgetVisuals {
            bg_fill: ACCENT_PRESS,
            bg_stroke: Stroke::new(BORDER_W, ACCENT_PRESS),
            fg_stroke: Stroke::new(1.0, ON_ACCENT),
            rounding: control_rounding(),
            expansion: 0.0,
            ..Default::default()
        },
        disabled: egui::style::WidgetVisuals {
            bg_fill: BG_RAISED,
            bg_stroke: hairline(),
            fg_stroke: Stroke::new(1.0, FG_DISABLED),
            rounding: control_rounding(),
            expansion: 0.0,
            ..Default::default()
        },
    },
    ..Default::default()
});
```

Set font sizes through `Style::text_styles`:

| egui style | FontId size | Used for |
|---|---|---|
| `Small` | 12.0 | ids, timestamps, helpers, status pill label |
| `Body` | 14.0 | labels, rows, buttons, inputs |
| `Button` | 14.0 | button text (medium weight if font offers it) |
| `Heading` | 20.0 | page title (`Shizuku Relay`, `Settings`) |
| `Monospace` | 12.0 | device ids, URL, token, error codes |

Use monospace font family for ids, keys, URLs, versions. Sans for everything else.
No text tracking, no text shadows.

## 2. Spacing and widget sizes

| Token | dp | Use |
|---|---|---|
| `space_1` | 4 | dot-to-label gap, icon padding |
| `space_2` | 8 | control internal gap, row padding top/bottom |
| `space_3` | 12 | gap between form label and input |
| `space_4` | 16 | page side padding, card inner padding |
| `space_5` | 24 | gap between sections |
| content width | 328 | 360 − 2×16 |
| status pill | 32 h | loudest element on Home |
| primary button | 48 h × 328 w | Connect / Disconnect / Save |
| secondary button | 48 h × 156 w | half-width pairs (Settings) |
| input | 48 h × 328 w | URL, token, device name |
| device row | 56 h × 328 w | includes 1px bottom separator |
| card | 328 w, 16 padding | status card, device card, settings groups |
| status dot | 8 | precise circle, no border |
| selected row bar | 3 w × 56 h | accent, left edge |
| separator | 1 h | `BORDER_SUBTLE` |

Minimum touch target is 44 dp; all primary controls are 48 dp. No control smaller
than 44 dp except the 8 dp status dot, which is decorative and inside a 32 dp
pill.

## 3. Home screen — layout tree

```
Window 360 × 800
├─ Status bar reserve                         y 0..24      (24)
├─ Page root: ScrollArea, padding 16 horizontal   y 24..784
│  ├─ Title row                                y 40..64      (24)
│  │   ├─ Label "Shizuku Relay"  Heading/20   x 16
│  │   └─ Settings link icon 44×44            x 300
│  ├─ Spacer 12
│  ├─ Status panel  card 328×120              y 76..196
│  │   ├─ Status pill 32 h  (green/amber/red/gray)
│  │   │    dot 8 + "Connected" 12 semibold
│  │   ├─ Spacer 8
│  │   ├─ Row "Shizuku available · uid 2000" 14 / FG_2
│  │   └─ Row "wss://relay.example.com/relay" 12 mono / FG_3
│  ├─ Spacer 24
│  ├─ Section head "Devices"  Body/FG_2        y 220..240
│  ├─ Spacer 8
│  ├─ Device list card 328 w                  y 248..
│  │   ├─ Row 0  56 h  Pixel 8     [online, selected]
│  │   ├─ separator 1
│  │   ├─ Row 1  56 h  OnePlus 12  [online]
│  │   ├─ separator 1
│  │   └─ Row 2  56 h  Tablet T490 [online]
│  ├─ Spacer 24
│  ├─ Primary button "Disconnect"  48 h       y ..
│  └─ Spacer 8
│     Ghost button "Open dashboard" 44 h (link)
└─ Gesture bar reserve                        y 784..800
```

Device row internals, left to right: 8 dp status dot, 8 dp gap, a vertical stack
(name 14 `FG`, id 12 mono `FG_3`, 2 dp gap), flexible space, last-seen 11 mono
`FG_3`. A selected row paints `BG_ACCENT_SUB` and a 3 dp `ACCENT` bar at x=16.
Hover/press paints `BG_HOVER`. Row click selects the device; it does not connect.

Connection status is the loudest element: 32 dp pill, 12 semibold text, filled
subtle background, 1 px border in the status color at low alpha. Nothing else on
Home uses a filled color except the primary button.

### Home states

| State | Status pill | Device list | Primary action |
|---|---|---|---|
| Empty (no devices known) | `Offline`, gray | "No devices online" 14 `FG_3`, centered, plus hint "Open Settings to connect." | `Connect` enabled |
| Loading (connecting) | `Connecting…`, amber, opacity pulse 1.0 → 0.6 over 2 s | Cached rows drawn at 50% alpha, no selection change | `Connecting…` disabled |
| Error (`SHIZUKU_DENIED`) | `Offline`, red | Cached rows at 50% alpha | `Retry` enabled + red banner "SHIZUKU_DENIED — grant permission in Settings." |
| Offline | `Offline`, gray | "Last seen 11:52" rows in `FG_DISABLED` | `Connect` enabled |
| Connected | `Connected`, green | Live rows, selected row accented | `Disconnect` enabled |
| Shizuku unavailable | `Connected`, green + second line "Shizuku unavailable" in amber | Live rows | `Request permission` link under the pill |

Pulse stops immediately when state changes. Respect reduced motion: no pulse,
no easing — state text changes instantly.

## 4. Settings screen — layout tree

```
Window 360 × 800
├─ Status bar reserve                         y 0..24
├─ Top bar 56 h                               y 24..80
│  ├─ Back button 44×44 (arrow, no label)     x 16
│  └─ Title "Settings" Heading/20             x 72
├─ Page root: ScrollArea, padding 16 horizontal  y 80..784
│  ├─ Group card "Gateway"  328 w, 16 pad
│  │   ├─ Label "WebSocket URL"  12 / FG_2
│  │   ├─ Input "wss://relay.example.com/relay" 48 h mono
│  │   ├─ Spacer 12
│  │   ├─ Label "Authorization key"  12 / FG_2
│  │   ├─ Secret field "••••••••4f2a" 48 h mono + "Reveal" ghost 44 h
│  │   ├─ Spacer 12
│  │   ├─ Label "Device name"  12 / FG_2
│  │   └─ Input "Pixel 8" 48 h
│  ├─ Spacer 16
│  ├─ Primary "Save" 48 h × 328
│  ├─ Spacer 8
│  ├─ Secondary "Connect" 48 h × 328 (outline)
│  ├─ Spacer 24
│  ├─ Group card "Shizuku"  328 w, 16 pad
│  │   ├─ Row "Permission"  14 / FG
│  │   ├─ Value "Not granted" / "Granted"  12 mono
│  │   ├─ Button "Request permission" 44 h (secondary)
│  │   ├─ Button "Grant permission" 44 h (secondary)
│  │   └─ helper 12 / FG_3: "Grant opens Shizuku's authorization screen."
│  ├─ Spacer 16
│  ├─ Group card "Session"  328 w, 16 pad
│  │   ├─ Row "Auto-disconnect after 30 min idle"
│  │   └─ Switch 52×32, on = ACCENT, off = BORDER_STRONG
│  ├─ Spacer 16
│  ├─ Group card "Update"  328 w, 16 pad
│  │   ├─ Row "Version"  value "1.0.0"
│  │   └─ Ghost button "Check for updates" 44 h
│  │       result "1.0.0 — up to date" or "1.1.0 available — open releases"
│  └─ Spacer 24
└─ Gesture bar reserve                        y 784..800
```

### Settings states

| State | Behavior |
|---|---|
| Editable | Save disabled until any field differs from saved values. Connect disabled while URL or token is empty. |
| Saving | Save label becomes "Saving…", disabled; no spinner animation. On success revert to "Save" and show 12 px `OK` text "Saved locally." |
| Validation error | Field border becomes `BAD`, helper text below in `BAD` 12 px: "Enter a wss:// URL." Do not clear the input. |
| Secret reveal | Toggle shows the raw key in mono only while held; default is masked. |
| Shizuku unavailable | "Request permission" enabled, "Grant permission" disabled, helper "Shizuku is not installed." |
| Permission denied | Value "Denied" in `BAD`; helper "Grant Shizuku access, then retry." |
| Update check running | Label "Checking…", disabled. Result uses `OK` for up-to-date, `WARN` for available. |
| Update check failed | Result in `BAD`: "Update check failed — no network." Link "Open GitHub releases" remains. |

## 5. Widget rules

- Buttons: `Rounding::same(6.0)`, 1 px border. Primary fill `ACCENT`, text
  `ON_ACCENT`; hover `ACCENT_HOVER`; active `ACCENT_PRESS`. Secondary transparent
  fill, `BORDER_STRONG` border, `FG` text, hover `BG_HOVER`. Ghost has no border,
  `FG_2` text, hover `BG_HOVER`.
- Inputs: `BG_BASE` fill, `BORDER` 1 px, 6 px rounding, 12 px inner padding,
  `FG` text, `FG_3` placeholder. Focus paints a 2 px `ACCENT` stroke (replaces the
  1 px border; no glow).
- Panels: `BG_SURFACE`, `Rounding::same(8.0)`, `BORDER` 1 px, 16 px inner padding.
  No shadow.
- Switch: track 52×32, radius 16; knob 24×24 radius 12. On: track `ACCENT`,
  knob `ON_ACCENT`. Off: track `BG_RAISED`, 1 px `BORDER_STRONG`, knob `FG_2`.
- Links and text buttons: `ACCENT`, underline on hover only.
- Banners: `BAD_SUB` background, 1 px `BAD` border, 8 px rounding, 12 px `BAD`
  text plus a short code in mono. `role=alert` equivalent: place above the
  affected group with high priority.
- Focus: egui gives keyboard focus a 2 px `ACCENT` stroke on the widget. Never
  disable it. Tab order follows the layout trees above.

## 6. Anti-patterns (do not implement)

- No purple, no gradients, no shadow/glow, no glass or blur.
- No emoji in labels. No uppercase tracked micro-labels.
- No status conveyed by dot color alone: every pill and dot has adjacent text.
- No animation on data rows, no auto-scroll, no confetti, no animated background.
- No raw token visible by default, no screenshot persistence on the device.
