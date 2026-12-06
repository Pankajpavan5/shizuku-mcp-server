//! Design tokens from `design/egui_theme.md` / `design/tokens.json`.
//! Applied once at startup; never re-applied per frame.

use egui::{Color32, FontFamily, FontId, Rounding, Stroke, TextStyle, Visuals};

pub const BG_BASE: Color32 = Color32::from_rgb(0x0A, 0x0D, 0x11);
const BG_SURFACE: Color32 = Color32::from_rgb(0x11, 0x16, 0x1C);
const BG_RAISED: Color32 = Color32::from_rgb(0x17, 0x1E, 0x26);
const BG_INSET: Color32 = Color32::from_rgb(0x08, 0x0B, 0x0E);
const BG_HOVER: Color32 = Color32::from_rgb(0x1C, 0x25, 0x2E);
const BORDER: Color32 = Color32::from_rgb(0x25, 0x30, 0x3B);
pub const ACCENT: Color32 = Color32::from_rgb(0x4F, 0xC3, 0xD7);
const ACCENT_SUBTLE: Color32 = Color32::from_rgb(0x12, 0x33, 0x3A);
const ACCENT_PRESSED: Color32 = Color32::from_rgb(0x38, 0xA7, 0xBA);
const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xE7, 0xEE, 0xF5);
const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x9E, 0xAD, 0xBC);
const TEXT_MUTED: Color32 = Color32::from_rgb(0x6B, 0x7B, 0x8C);
pub const OK: Color32 = Color32::from_rgb(0x47, 0xC9, 0x7A);
pub const WARN: Color32 = Color32::from_rgb(0xE3, 0xA1, 0x3A);
pub const BAD: Color32 = Color32::from_rgb(0xF0, 0x5B, 0x5B);

pub fn apply(ctx: &egui::Context) {
    let mut v = Visuals::dark();
    v.panel_fill = BG_BASE;
    v.window_fill = BG_SURFACE;
    v.extreme_bg_color = BG_INSET;
    v.faint_bg_color = BG_RAISED;
    v.override_text_color = Some(TEXT_PRIMARY);
    v.hyperlink_color = ACCENT;
    v.selection.bg_fill = ACCENT_SUBTLE;
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT);

    v.widgets.noninteractive.bg_fill = BG_SURFACE;
    v.widgets.noninteractive.weak_bg_fill = BG_SURFACE;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_SECONDARY);
    v.widgets.noninteractive.rounding = Rounding::same(8.0);

    v.widgets.inactive.bg_fill = BG_RAISED;
    v.widgets.inactive.weak_bg_fill = BG_RAISED;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    v.widgets.inactive.rounding = Rounding::same(8.0);

    v.widgets.hovered.bg_fill = BG_HOVER;
    v.widgets.hovered.weak_bg_fill = BG_HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    v.widgets.hovered.rounding = Rounding::same(8.0);

    v.widgets.active.bg_fill = ACCENT_SUBTLE;
    v.widgets.active.weak_bg_fill = ACCENT_PRESSED;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    v.widgets.active.rounding = Rounding::same(8.0);

    v.widgets.open.bg_fill = BG_SURFACE;
    v.widgets.open.weak_bg_fill = BG_SURFACE;
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, TEXT_MUTED);

    let mut style = (*ctx.style()).clone();
    style.visuals = v;
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 8.0);
    style.spacing.interact_size.y = 44.0;
    style.text_styles = [
        (TextStyle::Heading, FontId::new(20.0, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
    ]
    .into();
    ctx.set_style(style);
}
