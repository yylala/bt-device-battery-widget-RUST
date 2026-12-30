#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod host;
mod icons;
mod model;
mod provider;
mod theme;
mod ui;
mod win;

use eframe::egui;

use crate::config::{
    Settings, APP_ID, APP_NAME, DEFAULT_WINDOW_H, DEFAULT_WINDOW_W, MIN_WINDOW_H, MIN_WINDOW_W,
    OFFSCREEN_POS,
};
use crate::ui::{AppOptions, BatteryApp};

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let hidden = args.iter().any(|a| a == "--hidden");
    let demo = args.iter().any(|a| a == "--demo");

    config::setup_logging();

    // 调试用：导出程序图标 .ico
    if let Some(pos) = args.iter().position(|a| a == "--export-icon") {
        if let Some(path) = args.get(pos + 1) {
            match icons::write_ico(path, 30) {
                Ok(()) => println!("icon written: {}", path),
                Err(e) => eprintln!("icon write failed: {}", e),
            }
        }
        return Ok(());
    }

    // 调试用：打印读取到的设备列表，方便与 Python 版对照
    if args.iter().any(|a| a == "--dump") {
        let mut p = provider::BluetoothBatteryProvider::new();
        match p.refresh() {
            Ok(devices) => {
                for d in devices {
                    println!(
                        "{}|{}|{}|{}|{}|{}",
                        d.key,
                        d.name,
                        d.battery_text(),
                        d.address_text(),
                        d.icon.as_str(),
                        d.connected
                    );
                }
            }
            Err(e) => println!("ERROR: {}", e),
        }
        return Ok(());
    }

    // 单实例：已有实例时通知它显示窗口，然后退出
    if host::signal_existing_instance() {
        return Ok(());
    }

    let settings = Settings::load();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(true)
        .with_taskbar(false)
        .with_drag_and_drop(false)
        .with_app_id(APP_ID)
        .with_inner_size([
            settings.win_w.max(MIN_WINDOW_W) as f32,
            settings.win_h.max(MIN_WINDOW_H) as f32,
        ])
        .with_min_inner_size([MIN_WINDOW_W as f32, MIN_WINDOW_H as f32])
        .with_icon(egui::IconData {
            rgba: icons::app_icon_rgba(None, settings.threshold, 64),
            width: 64,
            height: 64,
        });
    if settings.always_on_top {
        viewport = viewport.with_always_on_top();
    }
    if hidden {
        // 隐藏启动：窗口放到屏幕外而不是 Visible(false)，
        // 因为 winit/eframe 对真正隐藏的窗口会停止派发重绘，导致托盘/定时刷新停摆
        viewport = viewport.with_position([OFFSCREEN_POS, OFFSCREEN_POS]);
    }

    let native_options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        centered: false,
        vsync: true,
        ..Default::default()
    };

    let opts = AppOptions {
        hidden,
        demo,
        settings,
    };

    eframe::run_native(
        APP_NAME,
        native_options,
        Box::new(move |cc| Ok(Box::new(BatteryApp::new(cc, opts)))),
    )
}

#[allow(dead_code)]
fn _keep(_: f32) {
    let _ = DEFAULT_WINDOW_W;
    let _ = DEFAULT_WINDOW_H;
}
