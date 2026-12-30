//! 单台设备卡片：状态、动画与绘制（对应 bt_widgets.py 的 DeviceTile）。

use std::time::Instant;

use eframe::egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Painter, Rect, Stroke, StrokeKind,
};

use crate::config::{is_low, CARD_NAME_MIN};
use crate::model::{BtDevice, DeviceKind};
use crate::theme::*;
use crate::ui::draw::*;

/// 缓出三次曲线补间。
#[derive(Clone)]
pub struct Tween {
    pub from: f32,
    pub to: f32,
    pub start: Instant,
    pub dur: f32,
}

impl Tween {
    pub fn new(v: f32) -> Self {
        Self {
            from: v,
            to: v,
            start: Instant::now(),
            dur: 0.0,
        }
    }

    pub fn set(&mut self, to: f32, dur_ms: f32, now: Instant) {
        let cur = self.value(now);
        self.from = cur;
        self.to = to;
        self.start = now;
        self.dur = dur_ms / 1000.0;
    }

    pub fn value(&self, now: Instant) -> f32 {
        if self.dur <= 0.0 {
            return self.to;
        }
        let t = ((now.saturating_duration_since(self.start)).as_secs_f32() / self.dur).clamp(0.0, 1.0);
        let e = 1.0 - (1.0 - t).powi(3);
        self.from + (self.to - self.from) * e
    }

    pub fn active(&self, now: Instant) -> bool {
        self.dur > 0.0 && (now.saturating_duration_since(self.start)).as_secs_f32() < self.dur
    }
}

pub struct TileState {
    pub device: BtDevice,
    pub appear: Tween,
    pub hover: Tween,
    pub conn: Tween,
    pub battery: Option<Tween>,
    pub hovered: bool,
    pub pulse_origin: Option<Instant>,
    pub created: Instant,
}

impl TileState {
    pub fn new(device: BtDevice, now: Instant) -> Self {
        let conn_val = if device.connected { 1.0 } else { 0.0 };
        let mut appear = Tween::new(0.0);
        appear.set(1.0, 200.0, now);
        let battery = device.battery.map(|b| Tween::new(b as f32));
        Self {
            pulse_origin: if device.battery.is_some() { Some(now) } else { None },
            created: now,
            device,
            appear,
            hover: Tween::new(0.0),
            conn: Tween::new(conn_val),
            battery,
            hovered: false,
        }
    }

    pub fn key(&self) -> &str {
        &self.device.key
    }

    pub fn update_device(&mut self, device: BtDevice, now: Instant) {
        let old_connected = self.device.connected;
        let old_battery = self.device.battery;
        self.device = device.clone();

        if device.connected != old_connected {
            self.conn.set(if device.connected { 1.0 } else { 0.0 }, 320.0, now);
        } else {
            let v = if device.connected { 1.0 } else { 0.0 };
            self.conn.from = v;
            self.conn.to = v;
            self.conn.dur = 0.0;
        }

        match device.battery {
            None => {
                self.battery = None;
            }
            Some(b) => {
                if old_battery.is_none() || self.battery.is_none() {
                    self.battery = Some(Tween::new(b as f32));
                } else if old_battery != Some(b) {
                    if let Some(t) = self.battery.as_mut() {
                        t.set(b as f32, 260.0, now);
                    }
                } else if let Some(t) = self.battery.as_mut() {
                    t.from = b as f32;
                    t.to = b as f32;
                    t.dur = 0.0;
                }
            }
        }
        if device.battery.is_some() {
            if self.pulse_origin.is_none() {
                self.pulse_origin = Some(now);
            }
        } else {
            self.pulse_origin = None;
        }
    }

    pub fn set_hovered(&mut self, hovered: bool, now: Instant) {
        if hovered != self.hovered {
            self.hovered = hovered;
            self.hover.set(if hovered { 1.0 } else { 0.0 }, 120.0, now);
        }
    }

    /// 短时补间动画（出现、悬停、连接状态、电量变化）是否仍在进行，需要较高帧率。
    pub fn fast_animations_active(&self, now: Instant) -> bool {
        self.appear.active(now)
            || self.hover.active(now)
            || self.conn.active(now)
            || self.battery.as_ref().map(|t| t.active(now)).unwrap_or(false)
    }

    /// 低电量呼吸脉冲是持续慢动画，用较低帧率即可，降低 CPU 占用。
    pub fn pulse_active(&self, threshold: i32, visible: bool) -> bool {
        visible && is_low(self.device.battery, threshold)
    }
}

pub fn pulse_value(tile: &TileState, now: Instant) -> f32 {
    let start = tile.pulse_origin.unwrap_or(tile.created);
    let t = ((now.saturating_duration_since(start)).as_secs_f32() / 2.4) % 1.0;
    let triangle = if t < 0.5 { t * 2.0 } else { (1.0 - t) * 2.0 };
    0.5 * (1.0 - (std::f32::consts::PI * triangle).cos())
}

pub fn paint_tile(
    painter: &Painter,
    rect: Rect,
    tile: &TileState,
    threshold: i32,
    show_icons: bool,
    now: Instant,
) {
    let appear = tile.appear.value(now);
    if appear <= 0.001 {
        return;
    }
    let mut p = painter.clone();
    p.set_opacity(appear);

    let w = rect.width();
    let h = rect.height();
    let size = w.min(h).max(1.0);
    let cx = rect.center().x;
    let cy = rect.center().y;
    let low = is_low(tile.device.battery, threshold);
    let battery = tile.device.battery;
    let display = tile.battery.as_ref().map(|t| t.value(now));
    let pulse = if low { pulse_value(tile, now) } else { 0.0 };
    let conn_progress = tile.conn.value(now);

    // ---------- 卡片背景 ----------
    let radius = (size * 0.16).clamp(10.0, 18.0);
    let (neutral_top, neutral_bottom, conn_top, conn_bottom) = if tile.hovered {
        (
            C_CARD_TOP_HOVER,
            C_CARD_BOTTOM_HOVER,
            C_CARD_CONN_TOP_HOVER,
            C_CARD_CONN_BOTTOM_HOVER,
        )
    } else {
        (C_CARD_TOP, C_CARD_BOTTOM, C_CARD_CONN_TOP, C_CARD_CONN_BOTTOM)
    };
    let top = mix_color(neutral_top, conn_top, conn_progress);
    let bottom = mix_color(neutral_bottom, conn_bottom, conn_progress);
    gradient_rounded_rect(&p, rect, radius, |t| mix_color(top, bottom, t));

    // 顶部高光，到卡片一半高度处淡出
    let sheen = top_sheen();
    gradient_rounded_rect(&p, rect, radius, |t| {
        let k = (1.0 - t / 0.5).clamp(0.0, 1.0);
        fade(sheen, k)
    });

    let border = if low {
        let base = border_low();
        with_alpha(base, (72.0 + 42.0 * pulse).min(255.0) as u8)
    } else if tile.hovered {
        border_hover()
    } else {
        border_normal()
    };
    p.rect_stroke(
        rect.shrink(0.5),
        CornerRadius::same(radius_u8(radius)),
        Stroke::new(1.0, border),
        StrokeKind::Middle,
    );

    // ---------- 电量环 ----------
    let show_name = size >= CARD_NAME_MIN;
    let (ring_center_y, ring_d) = if show_name {
        (
            cy - size * 0.10,
            size * if show_icons { 0.62 } else { 0.66 },
        )
    } else {
        (cy, size * 0.72)
    };
    let ring_outer = Rect::from_center_size(pos2(cx, ring_center_y), vec2(ring_d, ring_d));
    let pen_w = (size * 0.055).max(3.0);
    let ring_radius = (ring_outer.width() - pen_w) / 2.0;
    let ring_center = ring_outer.center();

    p.circle_stroke(ring_center, ring_radius, Stroke::new(pen_w, C_RING_TRACK));

    if let Some(disp) = display {
        let value = disp.clamp(0.0, 100.0);
        let span = value / 100.0 * 360.0;
        let (c_start, c_end, glow_base) = if low {
            (C_RED_HI, C_RED_DIM, C_RED)
        } else {
            (C_GREEN_HI, C_GREEN_DIM, C_GREEN)
        };
        let glow_alpha = (38.0 + if low { 24.0 * pulse } else { 0.0 }).min(255.0) as u8;
        let glow_color = with_alpha(glow_base, glow_alpha);

        if value >= 99.5 {
            p.circle_stroke(
                ring_center,
                ring_radius,
                Stroke::new(pen_w * 2.2, glow_color),
            );
            stroke_arc(
                &p,
                ring_center,
                ring_radius,
                90.0,
                -360.0,
                pen_w,
                |t| {
                    if t < 0.5 {
                        mix_color(c_start, c_end, t * 2.0)
                    } else {
                        mix_color(c_end, c_start, (t - 0.5) * 2.0)
                    }
                },
                true,
            );
        } else if span > 0.4 {
            stroke_arc(
                &p,
                ring_center,
                ring_radius,
                90.0,
                -span,
                pen_w * 2.2,
                |_| glow_color,
                true,
            );
            stroke_arc(
                &p,
                ring_center,
                ring_radius,
                90.0,
                -span,
                pen_w,
                |t| mix_color(c_end, c_start, t),
                true,
            );
            let theta = (90.0 - span).to_radians();
            let ex = cx + ring_radius * theta.cos();
            let ey = ring_center_y - ring_radius * theta.sin();
            p.circle_filled(pos2(ex, ey), pen_w * 0.55, c_start);
        } else if value <= 0.0 {
            p.circle_filled(
                pos2(cx, ring_outer.top() + pen_w / 2.0),
                pen_w / 2.0,
                c_start,
            );
        }
    }

    // ---------- 图标 / 电量文字 / 名称 ----------
    let (text_center_y, font_size) = if show_icons {
        let icon_size = size * if show_name { 0.20 } else { 0.22 };
        let (icon_center_y, text_center_y, font_size) = if show_name {
            (
                ring_center_y - size * 0.16,
                ring_center_y + size * 0.08,
                (size * 0.13).round().max(9.0),
            )
        } else {
            (
                cy - size * 0.10,
                cy + size * 0.05,
                (size * 0.14).round().max(8.0),
            )
        };
        let icon_color = if low {
            C_RED_SOFT
        } else if battery.is_none() {
            Color32::from_rgb(0x6F, 0x75, 0x83)
        } else {
            Color32::from_rgb(0xDD, 0xE1, 0xE8)
        };
        draw_device_icon(
            &p,
            Rect::from_center_size(pos2(cx, icon_center_y), vec2(icon_size, icon_size)),
            tile.device.icon,
            icon_color,
        );
        (text_center_y, font_size)
    } else {
        let font_size = (size * if show_name { 0.19 } else { 0.22 })
            .round()
            .max(10.0);
        (ring_center_y, font_size)
    };

    if let Some(b) = battery {
        let _ = b;
        let value_text = display
            .map(|d| d.round() as i32)
            .unwrap_or(b)
            .clamp(0, 100);
        draw_value(
            &p,
            cx,
            text_center_y,
            value_text,
            font_size,
            if low { C_RED } else { C_TEXT },
        );
    } else {
        p.text(
            pos2(cx, text_center_y),
            Align2::CENTER_CENTER,
            "—",
            num_font(font_size),
            C_TEXT_FAINT,
        );
    }

    if show_name && !tile.device.name.is_empty() {
        let name_px = (size * 0.085).round().max(8.0);
        let name_font = ui_font(name_px);
        let name_top = cy + size * 0.22;
        let name_w = (w - 12.0).max(0.0);
        let galley = elide_text(&p, &tile.device.name, name_font, C_TEXT_DIM, name_w);
        let x = cx - galley.size().x / 2.0;
        p.galley(pos2(x, name_top), galley, C_TEXT_DIM);
    }

    // 小卡片悬停时的名称气泡
    let hover_progress = tile.hover.value(now);
    if hover_progress > 0.01 && !show_name {
        p.set_opacity(appear * hover_progress);
        let name_px = (size * 0.095).round().max(7.0);
        let name_font = ui_font(name_px);
        let galley = elide_text(
            &p,
            &tile.device.name,
            name_font.clone(),
            C_TEXT,
            (size - 14.0).max(20.0),
        );
        let text_w = galley.size().x;
        let pill_w = (size - 8.0).min(text_w + 12.0);
        let pill_h = (name_px + 5.0).max(14.0);
        let pill = Rect::from_center_size(
            pos2(cx, rect.top() + 4.0 + pill_h / 2.0),
            vec2(pill_w, pill_h),
        );
        p.rect(
            pill,
            CornerRadius::same(radius_u8(pill_h / 2.0)),
            pill_bg(),
            Stroke::new(1.0, pill_border()),
            StrokeKind::Middle,
        );
        p.galley(
            pos2(
                cx - galley.size().x / 2.0,
                pill.center().y - galley.size().y / 2.0,
            ),
            galley,
            C_TEXT,
        );
        p.set_opacity(appear);
    }
    let _ = DeviceKind::Generic;
}

/// 数字大、百分号小，视觉上更精致。
fn draw_value(p: &Painter, cx: f32, cy: f32, value: i32, font_size: f32, color: Color32) {
    let num_font_id = num_font(font_size);
    let pct_font_id = num_font((font_size * 0.52).round().max(7.0));
    let num_text = value.to_string();
    let num_g = p.layout_no_wrap(num_text, num_font_id.clone(), color);
    let pct_color = with_alpha(color, 190);
    let pct_g = p.layout_no_wrap("%".to_string(), pct_font_id, pct_color);
    let num_w = num_g.size().x;
    let pct_w = pct_g.size().x;
    let gap = (font_size * 0.05).max(1.0);
    let total = num_w + gap + pct_w;
    let x = cx - total / 2.0;
    let num_h = num_g.size().y;
    let num_y = cy - num_h / 2.0;
    p.galley(pos2(x, num_y), num_g, color);
    let pct_y = num_y + num_h - pct_g.size().y - num_h * 0.06;
    p.galley(pos2(x + num_w + gap, pct_y), pct_g, pct_color);
}
