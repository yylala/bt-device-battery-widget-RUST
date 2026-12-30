//! 自绘基础图形：圆角渐变、圆弧、图标、文本省略。

use std::sync::Arc;

use eframe::egui::epaint::Mesh;
use eframe::egui::{
    pos2, vec2, Color32, CornerRadius, FontFamily, FontId, Galley, Painter, Pos2, Rect, Shape,
    Stroke, StrokeKind,
};

use crate::model::DeviceKind;

/// egui 0.31 的 CornerRadius 用 u8 表示半径。
pub fn radius_u8(r: f32) -> u8 {
    r.round().clamp(0.0, 255.0) as u8
}

pub fn ui_font(px: f32) -> FontId {
    FontId::new(px, FontFamily::Proportional)
}

pub fn num_font(px: f32) -> FontId {
    FontId::new(px, FontFamily::Name("num".into()))
}

/// 圆角矩形 + 纵向渐变（逐行切片网格，圆角处按圆弧收缩）。
pub fn gradient_rounded_rect(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    color: impl Fn(f32) -> Color32,
) {
    let w = rect.width();
    let h = rect.height();
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let r = radius.min(w / 2.0).min(h / 2.0).max(0.0);
    let bands = ((h / 1.5).ceil() as usize).clamp(2, 2000);
    let inset_at = |dy_top: f32, dy_bottom: f32| -> f32 {
        let mut inset = 0.0f32;
        if r > 0.0 {
            if dy_top < r {
                let d = r - dy_top;
                inset = inset.max(r - (r * r - d * d).max(0.0).sqrt());
            }
            if dy_bottom < r {
                let d = r - dy_bottom;
                inset = inset.max(r - (r * r - d * d).max(0.0).sqrt());
            }
        }
        inset
    };
    let mut mesh = Mesh::default();
    let mut prev_l = rect.left();
    let mut prev_r = rect.right();
    let mut prev_y = rect.top();
    let mut prev_c = color(0.0);
    for i in 1..=bands {
        let t = i as f32 / bands as f32;
        let y = rect.top() + t * h;
        let inset = inset_at(y - rect.top(), rect.bottom() - y);
        let l = rect.left() + inset;
        let rr = rect.right() - inset;
        let c = color(t);
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(pos2(prev_l, prev_y), prev_c);
        mesh.colored_vertex(pos2(prev_r, prev_y), prev_c);
        mesh.colored_vertex(pos2(l, y), c);
        mesh.colored_vertex(pos2(rr, y), c);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base + 1, base + 3, base + 2);
        prev_l = l;
        prev_r = rr;
        prev_y = y;
        prev_c = c;
    }
    painter.add(Shape::mesh(mesh));
}

/// 沿圆弧描边。角度采用数学约定（0° 在右、逆时针为正），屏幕 y 轴向下。
pub fn stroke_arc(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    start_deg: f32,
    sweep_deg: f32,
    width: f32,
    color: impl Fn(f32) -> Color32,
    round_caps: bool,
) {
    if sweep_deg.abs() < 0.05 || radius <= 0.0 || width <= 0.0 {
        return;
    }
    let steps = ((sweep_deg.abs() / 4.0).ceil() as usize).max(1);
    let pt = |deg: f32| -> Pos2 {
        let a = deg.to_radians();
        center + vec2(a.cos(), -a.sin()) * radius
    };
    let mut prev = pt(start_deg);
    for i in 1..=steps {
        let p = i as f32 / steps as f32;
        let deg = start_deg + sweep_deg * p;
        let cur = pt(deg);
        let c = color((i as f32 - 0.5) / steps as f32);
        painter.line_segment([prev, cur], Stroke::new(width, c));
        prev = cur;
    }
    if round_caps {
        painter.circle_filled(pt(start_deg), width / 2.0, color(0.0));
        painter.circle_filled(pt(start_deg + sweep_deg), width / 2.0, color(1.0));
    }
}

pub fn draw_bluetooth_rune(painter: &Painter, rect: Rect, color: Color32, width: f32) {
    let cx = rect.center().x;
    let cy = rect.center().y;
    let rx = rect.width() * 0.33;
    let ry = rect.height() * 0.44;
    let stroke = Stroke::new(width, color);
    let pts = vec![
        pos2(cx, cy - ry),
        pos2(cx + rx, cy - ry / 2.0),
        pos2(cx - rx, cy + ry / 2.0),
        pos2(cx, cy + ry),
        pos2(cx, cy - ry),
    ];
    painter.add(Shape::line(pts, stroke));
    painter.line_segment(
        [pos2(cx + rx, cy + ry / 2.0), pos2(cx - rx, cy - ry / 2.0)],
        stroke,
    );
}

pub fn draw_device_icon(painter: &Painter, rect: Rect, kind: DeviceKind, color: Color32) {
    if kind == DeviceKind::Generic || rect.width() <= 0.0 {
        draw_bluetooth_rune(painter, rect, color, 1.4);
        return;
    }
    let cx = rect.center().x;
    let cy = rect.center().y;
    let s = rect.width().min(rect.height()) / 18.0;
    let sw = (1.5 * s).max(1.0);
    let pt = |x: f32, y: f32| pos2(cx + x * s, cy + y * s);
    let rrect = |x: f32, y: f32, w: f32, h: f32| {
        Rect::from_min_size(pt(x, y), vec2(w * s, h * s))
    };
    let line = |a: Pos2, b: Pos2| painter.line_segment([a, b], Stroke::new(sw, color));
    let stroke = Stroke::new(sw, color);
    let rr_stroke = |rect: Rect, r: f32| {
        painter.rect_stroke(
            rect,
            CornerRadius::same(radius_u8(r * s)),
            stroke,
            StrokeKind::Middle,
        );
    };

    match kind {
        DeviceKind::Headphones => {
            line(pt(7.0, 3.2), pt(7.0, 0.0));
            let center = pt(0.0, 0.0);
            let radius = 7.0 * s;
            let steps = 24;
            let mut prev = pos2(center.x + radius, center.y);
            for i in 1..=steps {
                let a = std::f32::consts::PI * (i as f32 / steps as f32);
                let cur = pos2(center.x + a.cos() * radius, center.y - a.sin() * radius);
                painter.line_segment([prev, cur], stroke);
                prev = cur;
            }
            line(pt(-7.0, 0.0), pt(-7.0, 3.2));
            rr_stroke(rrect(-8.6, 3.2, 3.2, 6.2), 1.5);
            rr_stroke(rrect(5.4, 3.2, 3.2, 6.2), 1.5);
        }
        DeviceKind::Mouse => {
            rr_stroke(rrect(-4.4, -7.0, 8.8, 14.0), 4.4);
            line(pt(0.0, -7.0), pt(0.0, -1.8));
            line(pt(0.0, -4.2), pt(0.0, -3.0));
        }
        DeviceKind::Keyboard => {
            rr_stroke(rrect(-8.0, -4.5, 16.0, 9.0), 2.0);
            for x in [-5.4, -2.7, 0.0, 2.7, 5.4] {
                painter.circle_filled(pt(x, -1.9), 0.55 * s, color);
            }
            line(pt(-3.2, 2.0), pt(3.2, 2.0));
        }
        DeviceKind::Phone => {
            rr_stroke(rrect(-4.5, -7.0, 9.0, 14.0), 2.2);
            line(pt(-1.6, 5.0), pt(1.6, 5.0));
        }
        DeviceKind::Watch => {
            rr_stroke(rrect(-4.8, -5.0, 9.6, 10.0), 2.2);
            line(pt(-2.6, -7.6), pt(2.6, -7.6));
            line(pt(-2.6, 7.6), pt(2.6, 7.6));
            line(pt(-2.6, -7.6), pt(-2.6, -5.0));
            line(pt(2.6, 5.0), pt(2.6, 7.6));
        }
        DeviceKind::Speaker => {
            rr_stroke(rrect(-4.5, -7.0, 9.0, 14.0), 2.4);
            painter.circle_stroke(pt(0.0, -3.4), 1.1 * s, stroke);
            painter.circle_stroke(pt(0.0, 3.3), 2.1 * s, stroke);
        }
        DeviceKind::Gamepad => {
            rr_stroke(rrect(-8.0, -4.0, 16.0, 8.7), 4.2);
            line(pt(-4.2, -1.2), pt(-4.2, 2.0));
            line(pt(-5.7, 0.4), pt(-2.7, 0.4));
            painter.circle_stroke(pt(3.55, -0.55), 0.85 * s, stroke);
            painter.circle_stroke(pt(5.55, 1.25), 0.85 * s, stroke);
        }
        DeviceKind::Generic => {}
    }
}

/// 超出宽度时截断并追加省略号。
pub fn elide_text(
    painter: &Painter,
    text: &str,
    font: FontId,
    color: Color32,
    max_w: f32,
) -> Arc<Galley> {
    let full = painter.layout_no_wrap(text.to_string(), font.clone(), color);
    if full.size().x <= max_w {
        return full;
    }
    let ell = "…";
    let ell_g = painter.layout_no_wrap(ell.to_string(), font.clone(), color);
    let avail = (max_w - ell_g.size().x).max(0.0);
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let s: String = chars[..mid].iter().collect();
        let g = painter.layout_no_wrap(s, font.clone(), color);
        if g.size().x <= avail {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let s: String = chars[..lo].iter().collect::<String>() + ell;
    painter.layout_no_wrap(s, font, color)
}

pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}
