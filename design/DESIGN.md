# Shizuku Gateway — Visual Design

## 1. Direction: signal desk

This is an operator tool, not a product site. The visual idea is a network
operations desk: flat dark panels, hairline rules, dense readable data, and one
signal color that means "you can act here". Everything else stays quiet.

The screen has one loud element: **connection status**. It earns attention by
color and weight, not by motion or glow. A user glancing at the phone or the
dashboard must answer "is the link up?" in under a second.

Rules that hold the direction:

- Flat surfaces, 1px borders, no shadows except a scrim. No gradient fills.
- One brand accent: cyan `#4FC3D7`. It marks links, focus, and the primary
  action. Semantic status colors are separate and appear only in status pills.
- No purple, no glow, no glassmorphism, no blur, no emoji labels.
- No uppercase tracked labels used as decoration. Section headers use sentence
  case in the text color. The only tracking is `0.02em` inside monospace ids.
- Data uses monospace. Prose uses the system sans stack.
- Density is high but breathable: 4px grid, 16px card padding, 24px between
  sections.

### Why this direction

The product relays shell commands from an AI client to a phone. Users are
operators who need to trust the link and read exact values (device ids, error
codes, timestamps). A calm low-chroma base reduces fatigue during long sessions.
A single accent keeps "press this" unambiguous. Semantic colors stay reserved
for state so a red pill always means failure, never decoration.

## 2. Palette

All values are in `tokens.json`. Names below are the canonical aliases.

| Role | Token | Hex |
|---|---|---|
| Page background | `color.bg.base` | `#0A0D11` |
| Card / panel | `color.bg.surface` | `#11161C` |
| Raised control | `color.bg.raised` | `#171E26` |
| Inset well (code, logs) | `color.bg.inset` | `#080B0E` |
| Hover surface | `color.bg.hover` | `#1C252E` |
| Hairline border | `color.border.default` | `#25303B` |
| Strong border | `color.border.strong` | `#34414E` |
| Primary text | `color.text.primary` | `#E7EEF5` |
| Secondary text | `color.text.secondary` | `#9EADBC` |
| Muted text | `color.text.muted` | `#6B7B8C` |
| Accent | `color.accent.base` | `#4FC3D7` |
| Accent hover | `color.accent.hover` | `#6FD3E5` |
| Accent pressed | `color.accent.pressed` | `#38A7BA` |
| Text on accent | `color.text.onAccent` | `#04252B` |
| Connected | `color.status.ok` | `#47C97A` |
| Connecting / warning | `color.status.warn` | `#E3A13A` |
| Error / offline | `color.status.bad` | `#F05B5B` |
| Idle | `color.status.idle` | `#7E8C9A` |

Status pills pair a foreground color with a matching 8%-opacity style background
(`okSubtle #10291B`, `warnSubtle #2C2110`, `badSubtle #2E1515`,
`idleSubtle #1A2027`). Do not tint large surfaces with status colors.

## 3. Type scale

System font stack; no web font download. Headings use medium/semibold weight,
not increased tracking. Monospace is for ids, commands, tokens, versions, counts,
and table data.

| Step | Size | Weight | Line height | Use |
|---|---|---|---|---|
| xs | 11px | 500 | 1.2 | Table meta, badge text |
| sm | 12px | 400 | 1.45 | Captions, helper text |
| md | 13px | 400 | 1.45 | Table cells, form labels |
| base | 14px | 400 | 1.45 | Body, inputs, buttons |
| lg | 16px | 500 | 1.45 | Card titles, section heads |
| xl | 20px | 600 | 1.3 | Page subheads |
| 2xl | 26px | 600 | 1.2 | Hero title |
| 3xl | 34px | 600 | 1.2 | Landing headline (desktop) |

Letter spacing: `0` for sans, `0.02em` for mono. Headline max width 18ch to
avoid long ragged lines. Body max width 68ch.

## 4. Spacing scale

4px base grid: `4, 8, 12, 16, 24, 32, 48, 64`.

- Card padding: 16px; dense table padding: 12px horizontal.
- Gap between cards: 16px; between sections: 24px; page gutters: 32px desktop, 20px phone.
- dividers: 1px, `color.border.subtle`.
- Content max width 1120px; dashboard sidebar 232px.

## 5. Radius and borders

- Cards and panels: 8px. Inputs and buttons: 6px. Pills: 999px. Small tags: 4px.
- Borders are 1px solid `color.border.default`. Status pills use a 1px border in
  their own color at low opacity. No double borders, no inner shadows.
- Focus ring: 2px `color.border.focus` with a 2px offset. Always visible on
  keyboard focus; never removed without replacement.

## 6. Component rules

### Button

- Primary: `bg #4FC3D7`, text `#04252B`, 6px radius, 36px height (44px on touch).
  Hover `#6FD3E5`, pressed `#38A7BA`. Semibold 14px.
- Secondary: transparent bg, 1px `#34414E` border, `#E7EEF5` text. Hover bg
  `#1C252E`.
- Ghost: no border, `#9EADBC` text, hover `#E7EEF5` on `#1C252E`.
- Danger: text `#F05B5B`, 1px `#F05B5B44` border; never a filled red button —
  red is reserved for status.
- Disabled: `#4C5967` text on `#171E26`, no hover, `cursor: not-allowed`.
- Minimum width 88px; horizontal padding 16px. Buttons in a row are right-aligned
  with primary last (web) or primary first (mobile full-width stacks).

### Input

- Height 36px (44px touch). Bg `#0A0D11`, 1px `#25303B` border, 6px radius,
  12px horizontal padding, 14px text `#E7EEF5`.
- Placeholder `#6B7B8C`. Focus: border `#4FC3D7` plus focus ring.
- Label: 13px `#9EADBC`, placed above with 6px gap. Helper text 12px muted below.
- Read-only / secret fields use mono and a masked value (`••••••••4f2a`) with a
  "Reveal" ghost button. Never render a raw token by default.

### Status pill

- Height 24px, radius pill, padding 0 10px, 12px semibold text.
- Structure: 8px dot + label. Dot color = text color. Background = subtle variant.
- `Connected` green, `Connecting` amber, `Offline` red, `Idle` gray.
- On the phone Home screen the pill is 14px semibold, 32px high — the largest
  control-level element in the view; nothing else competes with it.
- No pulsing on the stable state. A connecting state may pulse opacity
  `1 → 0.6` over 2s, `ease-in-out`, and stops the moment state changes.

### List row (device)

- Height 56px, 1px bottom border `#1E262F`, padding 0 12px.
- Leading 8px status dot. Primary line: device name 14px `#E7EEF5`. Second line:
  device id in mono 12px `#6B7B8C`, truncated with ellipsis.
- Trailing: last-seen in mono 11px muted, then a chevron or selected check.
- Selected row: left 3px accent bar, bg `#12333A`. Hover bg `#171E26`.
- Empty state: centered 14px muted text with a single secondary action.

### Table

- Header row 11px semibold `#6B7B8C`, 1px bottom border `#25303B`, no fill.
- Body rows 40px high, 13px `#E7EEF5` for main cells, 12px mono `#9EADBC` for
  ids and timestamps. Zebra striping off; hover row bg `#171E26`.
- Status cells are a 8px dot plus plain text, not a pill, to keep rows calm.
- Numeric and time columns are right-aligned and tabular (`font-variant-numeric:
  tabular-nums`).
- Commands are displayed as redacted single-line mono snippets (e.g.
  `sh -c “getprop ro.build.version.release”`), never full secrets.
- Overflow: horizontal scroll inside the card; no wrapping inside cells.

## 7. Motion

- Interaction feedback only: 120ms for color/opacity on hover and press, 180ms
  for panel or route transitions. Easing `cubic-bezier(0.2, 0.7, 0.3, 1)`.
- No parallax, no entrance animations on data, no animated gradients.
- Respect `prefers-reduced-motion: reduce`: remove the connecting pulse and all
  transitions.
- Status changes update text and color immediately; no delay for effect.

## 8. Accessibility

- Text contrast on `#0A0D11`: primary `#E7EEF5` ≈ 16:1, secondary `#9EADBC`
  ≈ 8.5:1, muted `#6B7B8C` ≈ 4.6:1. Accent `#4FC3D7` ≈ 9.5:1. All pass WCAG AA
  for normal text; muted is used only for secondary metadata.
- Status foreground colors on their subtle backgrounds all exceed 4.5:1.
  Status is never conveyed by color alone: every pill and dot has a text label.
- Touch targets minimum 44×44px on phone (web) and 48dp on `android/` controls.
- Keyboard: logical tab order, visible focus ring, Enter/Space activates
  controls, Escape closes overlays. Skip link on the landing page.
- Semantic HTML: `nav`, `main`, `table` with `th scope`, real buttons and links.
  Form fields have associated `<label>`.
- Screen readers: status pill uses `aria-live="polite"`; errors use
  `role="alert"`. Decorative dots are `aria-hidden="true"`.
- No auto-playing media, no flashing above 3 Hz.

## 9. Surface map

- `/` landing: base background, one hero panel, four tool cards, flow strip.
- `/dashboard`: base background with left sidebar in surface, content cards in
  surface, table inside a card. Logout is a ghost button in the sidebar footer.
- Android Home: base background, one status panel, device list, one primary action.
- Android Settings: base background, grouped fields in a card, actions below.

Keep the same hex values across web and egui so a device handoff feels continuous.
`egui_theme.md` gives the exact mobile implementation.
