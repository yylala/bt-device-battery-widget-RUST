//! 以代码生成的托盘 / 窗口图标（对应 bt_theme.py 中 _render_app_icon 的绘制）。

use eframe::egui::Color32;

use crate::config::is_low;

fn round_rect_sdf(x: f32, y: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = (x - cx).abs() - (hw - r);
    let qy = (y - cy).abs() - (hh - r);
    let ax = qx.max(0.0);
    let ay = qy.max(0.0);
    (ax * ax + ay * ay).sqrt() + qx.max(qy).min(0.0) - r
}

fn blend(dst: &mut [f32; 4], src: [f32; 4], alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let out_a = a + dst[3] * (1.0 - a);
    if out_a <= 0.0 {
        return;
    }
    // 直通 alpha 混合
    for i in 0..3 {
        dst[i] = (src[i] * a + dst[i] * dst[3] * (1.0 - a)) / out_a;
    }
    dst[3] = out_a;
}

/// 生成 size x size 的 RGBA 图标，绘制在 64x64 的逻辑坐标内（3x3 超采样抗锯齿）。
pub fn app_icon_rgba(level: Option<i32>, threshold: i32, size: u32) -> Vec<u8> {
    let mut out = vec![0u8; (size * size * 4) as usize];
    let scale = 64.0 / size as f32;
    let fill: [f32; 4] = if is_low(level, threshold) {
        [1.0, 0x45 as f32 / 255.0, 0x3A as f32 / 255.0, 1.0]
    } else {
        [0x30 as f32 / 255.0, 0xD1 as f32 / 255.0, 0x58 as f32 / 255.0, 1.0]
    };
    let ink: [f32; 4] = [0xE9 as f32 / 255.0, 0xEB as f32 / 255.0, 0xF0 as f32 / 255.0, 1.0];
    let bg: [f32; 4] = [0x1B as f32 / 255.0, 0x1E as f32 / 255.0, 0x25 as f32 / 255.0, 1.0];

    for py in 0..size {
        for px in 0..size {
            let mut acc = [0.0f32; 4];
            for sy in 0..3 {
                for sx in 0..3 {
                    let x = (px as f32 + (sx as f32 + 0.5) / 3.0) * scale;
                    let y = (py as f32 + (sy as f32 + 0.5) / 3.0) * scale;
                    let mut c = [0.0f32; 4];

                    // 圆角背景 2..62
                    let d_bg = round_rect_sdf(x, y, 32.0, 32.0, 30.0, 30.0, 14.0);
                    if d_bg <= 0.0 {
                        c = [bg[0], bg[1], bg[2], 1.0];
                        // 1.2 宽的浅色描边
                        if d_bg > -1.2 {
                            blend(&mut c, [1.0, 1.0, 1.0, 1.0], 26.0 / 255.0);
                        }
                    }

                    // 电池外壳 13.5,21 - 45.5,43，线宽 3
                    let d_body = round_rect_sdf(x, y, 29.5, 32.0, 16.0, 11.0, 5.0);
                    if d_body.abs() <= 1.5 {
                        blend(&mut c, ink, 1.0);
                    }
                    // 电池正极 46.5,27 - 52,37
                    let d_term = round_rect_sdf(x, y, 49.25, 32.0, 2.75, 5.0, 2.0);
                    if d_term <= 0.0 {
                        blend(&mut c, ink, 1.0);
                    }
                    // 电量填充
                    if let Some(lv) = level {
                        let inner_w = 25.0 * lv.clamp(0, 100) as f32 / 100.0;
                        if inner_w > 0.0 {
                            let w = inner_w.max(1.5);
                            let d_fill = round_rect_sdf(x, y, 17.5 + w / 2.0, 32.0, w / 2.0, 7.0, 2.5);
                            if d_fill <= 0.0 {
                                blend(&mut c, fill, 1.0);
                            }
                        }
                    }

                    for i in 0..4 {
                        acc[i] += c[i];
                    }
                }
            }
            for i in 0..4 {
                acc[i] /= 9.0;
            }
            let idx = ((py * size + px) * 4) as usize;
            out[idx] = (acc[0].clamp(0.0, 1.0) * 255.0).round() as u8;
            out[idx + 1] = (acc[1].clamp(0.0, 1.0) * 255.0).round() as u8;
            out[idx + 2] = (acc[2].clamp(0.0, 1.0) * 255.0).round() as u8;
            out[idx + 3] = (acc[3].clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    out
}

/// 将应用图标导出为多尺寸 .ico（32 位 BMP 条目），用于嵌入 exe 资源。
pub fn write_ico(path: &str, threshold: i32) -> std::io::Result<()> {
    use std::io::Write;
    let sizes = [16u32, 20, 24, 32, 48, 64, 128, 256];
    let mut images: Vec<(u32, Vec<u8>)> = Vec::new();
    for &size in &sizes {
        let rgba = app_icon_rgba(None, threshold, size);
        let mut img = Vec::new();
        // BITMAPINFOHEADER
        img.extend_from_slice(&40u32.to_le_bytes());
        img.extend_from_slice(&(size as i32).to_le_bytes());
        img.extend_from_slice(&((size as i32) * 2).to_le_bytes());
        img.extend_from_slice(&1u16.to_le_bytes());
        img.extend_from_slice(&32u16.to_le_bytes());
        img.extend_from_slice(&0u32.to_le_bytes());
        img.extend_from_slice(&0u32.to_le_bytes());
        img.extend_from_slice(&0i32.to_le_bytes());
        img.extend_from_slice(&0i32.to_le_bytes());
        img.extend_from_slice(&0u32.to_le_bytes());
        img.extend_from_slice(&0u32.to_le_bytes());
        // XOR 像素：自下而上，BGRA，预乘 alpha
        for y in (0..size).rev() {
            for x in 0..size {
                let i = ((y * size + x) * 4) as usize;
                let a = rgba[i + 3] as u32;
                let pr = (rgba[i] as u32 * a / 255) as u8;
                let pg = (rgba[i + 1] as u32 * a / 255) as u8;
                let pb = (rgba[i + 2] as u32 * a / 255) as u8;
                img.push(pb);
                img.push(pg);
                img.push(pr);
                img.push(rgba[i + 3]);
            }
        }
        // AND 掩码：每行按 4 字节对齐，全 0
        let row_bytes = ((size + 31) / 32) * 4;
        img.extend(std::iter::repeat(0u8).take((row_bytes * size) as usize));
        images.push((size, img));
    }
    let mut ico = Vec::new();
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (size, img) in &images {
        ico.push(if *size >= 256 { 0 } else { *size as u8 });
        ico.push(if *size >= 256 { 0 } else { *size as u8 });
        ico.push(0);
        ico.push(0);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(img.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += img.len() as u32;
    }
    for (_, img) in &images {
        ico.extend_from_slice(img);
    }
    let mut f = std::fs::File::create(path)?;
    f.write_all(&ico)?;
    Ok(())
}
