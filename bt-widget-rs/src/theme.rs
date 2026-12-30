//! 配色与颜色工具（对应 bt_theme.py 中的配色常量）。

use eframe::egui::Color32;

pub const C_TEXT: Color32 = Color32::from_rgb(0xF2, 0xF3, 0xF5);
pub const C_TEXT_DIM: Color32 = Color32::from_rgb(0x8F, 0x95, 0xA3);
pub const C_TEXT_FAINT: Color32 = Color32::from_rgb(0x7E, 0x85, 0x95);
pub const C_GREEN: Color32 = Color32::from_rgb(0x30, 0xD1, 0x58);
pub const C_GREEN_HI: Color32 = Color32::from_rgb(0x5B, 0xE8, 0x8A);
pub const C_GREEN_DIM: Color32 = Color32::from_rgb(0x14, 0xA6, 0x4A);
pub const C_RED: Color32 = Color32::from_rgb(0xFF, 0x45, 0x3A);
pub const C_RED_SOFT: Color32 = Color32::from_rgb(0xFF, 0x6B, 0x61);
pub const C_RED_HI: Color32 = Color32::from_rgb(0xFF, 0x81, 0x77);
pub const C_RED_DIM: Color32 = Color32::from_rgb(0xE0, 0x2A, 0x20);
pub const C_RING_TRACK: Color32 = Color32::from_rgb(0x2B, 0x30, 0x3B);
pub const C_CARD_TOP: Color32 = Color32::from_rgb(0x20, 0x24, 0x2C);
pub const C_CARD_BOTTOM: Color32 = Color32::from_rgb(0x19, 0x1C, 0x23);
pub const C_CARD_TOP_HOVER: Color32 = Color32::from_rgb(0x25, 0x2A, 0x33);
pub const C_CARD_BOTTOM_HOVER: Color32 = Color32::from_rgb(0x1C, 0x20, 0x27);
pub const C_CARD_CONN_TOP: Color32 = Color32::from_rgb(0x30, 0x27, 0x50);
pub const C_CARD_CONN_BOTTOM: Color32 = Color32::from_rgb(0x1B, 0x15, 0x32);
pub const C_CARD_CONN_TOP_HOVER: Color32 = Color32::from_rgb(0x3A, 0x30, 0x5F);
pub const C_CARD_CONN_BOTTOM_HOVER: Color32 = Color32::from_rgb(0x22, 0x1B, 0x3D);
pub fn pill_bg() -> Color32 {
    rgba(10, 12, 16, 235)
}
pub fn pill_border() -> Color32 {
    rgba(255, 255, 255, 30)
}

pub fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

pub fn border_normal() -> Color32 {
    rgba(255, 255, 255, 14)
}
pub fn border_hover() -> Color32 {
    rgba(255, 255, 255, 44)
}
pub fn border_low() -> Color32 {
    rgba(255, 69, 58, 72)
}
pub fn top_sheen() -> Color32 {
    rgba(255, 255, 255, 16)
}

/// 在两种颜色之间线性插值，t=0 返回 a，t=1 返回 b（对应 QColor 的 RGBA 线性插值）。
pub fn mix_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let [ar, ag, ab, aa] = a.to_srgba_unmultiplied();
    let [br, bg, bb, ba] = b.to_srgba_unmultiplied();
    let lerp = |x: u8, y: u8| -> u8 { (x as f32 + (y as f32 - x as f32) * t).round() as u8 };
    Color32::from_rgba_unmultiplied(
        lerp(ar, br),
        lerp(ag, bg),
        lerp(ab, bb),
        lerp(aa, ba),
    )
}

/// 缩放颜色的不透明度（mul 为 0..1 系数，与已有 alpha 相乘）。
pub fn fade(c: Color32, mul: f32) -> Color32 {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let na = (a as f32 * mul.clamp(0.0, 1.0)).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(r, g, b, na)
}

pub fn with_alpha(c: Color32, alpha: u8) -> Color32 {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, alpha)
}
