//! 空状态 / 读取中 / 读取失败占位视图（对应 bt_widgets.py 的 EmptyState）。

use eframe::egui::{pos2, vec2, Align2, Color32, Painter, Rect, Stroke};

use crate::theme::*;
use crate::ui::draw::*;

/// pulse_t 为 0..1 的呼吸相位（对应 2600ms 循环的 InOutSine 0→1→0）。
pub fn paint_empty(
    painter: &Painter,
    rect: Rect,
    title: &str,
    hint: &str,
    pulse_t: f32,
) {
    let w = rect.width();
    let h = rect.height();
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let cx = rect.center().x;
    let cy = rect.center().y;
    let ring_color = mix_color(
        Color32::from_rgb(0x1E, 0x22, 0x2B),
        Color32::from_rgb(0x3A, 0x41, 0x50),
        pulse_t,
    );
    let rune_color = mix_color(
        Color32::from_rgb(0x3E, 0x45, 0x53),
        Color32::from_rgb(0x7D, 0x86, 0x98),
        pulse_t,
    );

    if w < 190.0 || h < 70.0 {
        let diameter = (w.min(h) * 0.58).max(24.0);
        let ring = Rect::from_center_size(pos2(cx, cy), vec2(diameter, diameter));
        painter.circle_stroke(
            ring.center(),
            diameter / 2.0,
            Stroke::new((diameter * 0.07).max(2.0), ring_color),
        );
        let rune = diameter * 0.40;
        draw_bluetooth_rune(
            painter,
            Rect::from_center_size(pos2(cx, cy), vec2(rune, rune)),
            rune_color,
            1.6,
        );
        return;
    }

    let title_font = ui_font(12.0);
    let hint_font = ui_font(10.0);
    let title_w = painter
        .layout_no_wrap(title.to_string(), title_font.clone(), C_TEXT_DIM)
        .size()
        .x;
    let hint_w = painter
        .layout_no_wrap(hint.to_string(), hint_font.clone(), C_TEXT_FAINT)
        .size()
        .x;
    let text_w = title_w.max(hint_w).max(40.0).min(w - 100.0).max(1.0);
    let circle = 48.0;
    let group_w = circle + 14.0 + text_w;
    let x0 = ((w - group_w) / 2.0).max(8.0);

    painter.circle_stroke(
        pos2(x0 + circle / 2.0, cy),
        circle / 2.0,
        Stroke::new(4.0, ring_color),
    );
    draw_bluetooth_rune(
        painter,
        Rect::from_center_size(pos2(x0 + 24.0, cy), vec2(18.0, 18.0)),
        rune_color,
        1.5,
    );

    let tx = x0 + circle + 14.0;
    let title_g = elide_text(painter, title, title_font, C_TEXT_DIM, text_w);
    let hint_g = elide_text(painter, hint, hint_font, C_TEXT_FAINT, text_w);
    painter.galley(
        pos2(tx, cy - title_g.size().y / 2.0 - 10.0),
        title_g,
        C_TEXT_DIM,
    );
    painter.galley(
        pos2(tx, cy - hint_g.size().y / 2.0 + 10.0),
        hint_g,
        C_TEXT_FAINT,
    );
    let _ = Align2::CENTER_CENTER;
}
