//! 主窗口状态机与界面（对应 bt_device_power.py）。

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, pos2, vec2, Color32, CornerRadius, CursorIcon, FontFamily, Frame, Id, Key, Pos2, Rect,
    ResizeDirection, Sense, Stroke, StrokeKind, ViewportCommand, WindowLevel,
};
use tray_icon::menu::{
    CheckMenuItem, ContextMenu, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::config::{
    autostart_enabled, interval_text, is_low, set_autostart, snap_value, Settings, APP_NAME,
    APP_VERSION, CARD_GAP, DEFAULT_WINDOW_H, DEFAULT_WINDOW_W, HIDDEN_MIN_INTERVAL,
    INTERVAL_PRESETS, LOW_RECOVER_MARGIN, MAX_CARD, MIN_WINDOW_H, MIN_WINDOW_W, OFFSCREEN_POS,
    THRESHOLD_PRESETS,
};
use crate::host::{self, HostEvent};
use crate::icons::app_icon_rgba;
use crate::model::{BtDevice, DeviceKind};
use crate::provider::BluetoothBatteryProvider;
use crate::theme::*;
use crate::ui::draw::*;
use crate::ui::empty::paint_empty;
use crate::ui::tile::{paint_tile, Tween, TileState};
use crate::win;

// ======================================================================
// 后台刷新线程
// ======================================================================

enum WorkerRequest {
    Refresh,
    Invalidate,
}

enum WorkerReply {
    Devices(Vec<BtDevice>),
    Failed(String),
}

fn spawn_worker() -> (Sender<WorkerRequest>, Receiver<WorkerReply>) {
    let (req_tx, req_rx) = mpsc::channel::<WorkerRequest>();
    let (rep_tx, rep_rx) = mpsc::channel::<WorkerReply>();
    thread::Builder::new()
        .name("bt-refresh".into())
        .spawn(move || {
            let mut provider: Option<BluetoothBatteryProvider> = None;
            while let Ok(req) = req_rx.recv() {
                match req {
                    WorkerRequest::Invalidate => {
                        if let Some(p) = provider.as_mut() {
                            p.invalidate();
                        }
                    }
                    WorkerRequest::Refresh => {
                        if provider.is_none() {
                            provider = Some(BluetoothBatteryProvider::new());
                        }
                        let p = provider.as_mut().unwrap();
                        if !p.available {
                            let msg = if p.last_error.is_empty() {
                                "蓝牙查询不可用".to_string()
                            } else {
                                p.last_error.clone()
                            };
                            let _ = rep_tx.send(WorkerReply::Failed(msg));
                            continue;
                        }
                        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| p.refresh()))
                        {
                            Ok(Ok(devices)) => {
                                let _ = rep_tx.send(WorkerReply::Devices(devices));
                            }
                            Ok(Err(e)) => {
                                log::error!("刷新蓝牙设备失败: {}", e);
                                let _ = rep_tx.send(WorkerReply::Failed(e));
                            }
                            Err(_) => {
                                log::error!("刷新蓝牙设备时发生内部错误");
                                let _ = rep_tx.send(WorkerReply::Failed("内部错误".to_string()));
                            }
                        }
                    }
                }
            }
        })
        .ok();
    (req_tx, rep_rx)
}

// ======================================================================
// 托盘
// ======================================================================

struct TrayState {
    icon: TrayIcon,
    toggle_item: MenuItem,
    autostart_item: CheckMenuItem,
    state: (Option<i32>, i32, usize),
}

fn spawn_tray_listeners() {
    use tray_icon::MouseButton;
    thread::Builder::new()
        .name("tray-events".into())
        .spawn(|| loop {
            match TrayIconEvent::receiver().recv() {
                Ok(TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: tray_icon::MouseButtonState::Up,
                    ..
                })
                | Ok(TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }) => {
                    host::post_show_request();
                }
                Ok(_) => {}
                Err(_) => break,
            }
        })
        .ok();
    thread::Builder::new()
        .name("tray-menu".into())
        .spawn(|| loop {
            match MenuEvent::receiver().recv() {
                Ok(ev) => {
                    host::send_event(HostEvent::TrayMenu(ev.id.0));
                }
                Err(_) => break,
            }
        })
        .ok();
}

// ======================================================================
// 右键菜单（使用原生 Win32 弹出菜单，避免被小组件窗口尺寸裁剪）
// ======================================================================

fn push_item(menu: &Menu, id: &str, text: impl AsRef<str>, enabled: bool) {
    menu.append(&MenuItem::with_id(id.to_string(), text, enabled, None))
        .ok();
}

fn push_check(menu: &Menu, id: &str, text: impl AsRef<str>, checked: bool, enabled: bool) {
    menu.append(&CheckMenuItem::with_id(
        id.to_string(),
        text,
        enabled,
        checked,
        None,
    ))
    .ok();
}

fn push_check_sub(menu: &Submenu, id: &str, text: impl AsRef<str>, checked: bool, enabled: bool) {
    menu.append(&CheckMenuItem::with_id(
        id.to_string(),
        text,
        enabled,
        checked,
        None,
    ))
    .ok();
}

impl BatteryApp {
    fn open_context_menu(&self) {
        let tray_available = self.tray.is_some();
        let menu = Menu::new();
        if tray_available {
            push_item(
                &menu,
                "toggle",
                if self.visible {
                    "隐藏到托盘"
                } else {
                    "显示组件"
                },
                true,
            );
        }
        push_item(&menu, "refresh", "立即刷新", true);
        menu.append(&PredefinedMenuItem::separator()).ok();

        let interval_menu = Submenu::new(
            format!("刷新间隔 · {}", interval_text(self.interval)),
            true,
        );
        for &sec in &INTERVAL_PRESETS {
            push_check_sub(
                &interval_menu,
                &format!("interval:{}", sec),
                interval_text(sec),
                sec == self.interval,
                true,
            );
        }
        menu.append(&interval_menu).ok();

        let threshold_menu = Submenu::new(
            format!("低电量阈值 · ≤{}%", self.threshold),
            true,
        );
        for &val in &THRESHOLD_PRESETS {
            push_check_sub(
                &threshold_menu,
                &format!("threshold:{}", val),
                format!("≤{}%", val),
                val == self.threshold,
                true,
            );
        }
        menu.append(&threshold_menu).ok();

        menu.append(&PredefinedMenuItem::separator()).ok();
        push_check(
            &menu,
            "notifications",
            "低电量提醒",
            self.low_notifications,
            tray_available,
        );
        push_check(&menu, "show_unknown", "显示无电量设备", self.show_unknown, true);
        push_check(
            &menu,
            "show_disconnected",
            "显示未连接设备",
            self.show_disconnected,
            true,
        );
        push_check(&menu, "show_icons", "显示设备类型图标", self.show_icons, true);

        menu.append(&PredefinedMenuItem::separator()).ok();
        push_check(&menu, "topmost", "始终置顶", self.always_on_top, true);
        push_check(&menu, "lock", "锁定位置", self.position_locked, true);
        push_check(
            &menu,
            "autostart",
            "开机自动启动",
            autostart_enabled(),
            true,
        );
        push_item(&menu, "reset", "重置窗口位置与大小", true);

        menu.append(&PredefinedMenuItem::separator()).ok();
        push_item(&menu, "help", "使用说明", true);
        push_item(&menu, "quit", "退出", true);

        let hwnd = if self.main_hwnd != 0 {
            self.main_hwnd
        } else {
            host::host_hwnd()
        };
        if hwnd != 0 {
            unsafe {
                menu.show_context_menu_for_hwnd(hwnd, None);
            }
        }
    }
}

// ======================================================================
// 主应用
// ======================================================================

pub struct AppOptions {
    pub hidden: bool,
    pub demo: bool,
    pub settings: Settings,
}

pub struct BatteryApp {
    settings: Settings,
    demo: bool,
    threshold: i32,
    interval: i32,
    always_on_top: bool,
    position_locked: bool,
    low_notifications: bool,
    show_unknown: bool,
    show_disconnected: bool,
    show_icons: bool,

    started: bool,
    visible: bool,
    quitting: bool,
    hidden_hint_shown: bool,

    tiles: Vec<TileState>,
    all_devices: Vec<BtDevice>,
    loading: bool,
    error_message: Option<String>,

    worker_tx: Sender<WorkerRequest>,
    worker_rx: Receiver<WorkerReply>,
    refreshing: bool,
    refresh_pending: bool,
    baseline_done: bool,
    notified: HashSet<String>,

    tray: Option<TrayState>,
    host_rx: Receiver<HostEvent>,

    next_tick: Option<Instant>,
    debounce_deadline: Option<Instant>,
    balloon_clear_at: Option<Instant>,
    initial_refresh_done: bool,

    hint: Tween,
    hint_target: bool,
    br_hovered: bool,
    scroll_offset: f32,
    empty_pulse_origin: Instant,

    last_geom_save: Instant,
    geometry_dirty: bool,
    main_hwnd: isize,
    geom_ignore_until: Instant,
    trim_at: Option<Instant>,
}

impl BatteryApp {
    pub fn new(cc: &eframe::CreationContext<'_>, opts: AppOptions) -> Self {
        setup_fonts(&cc.egui_ctx);
        setup_style(&cc.egui_ctx);
        if let Some(gl) = &cc.gl {
            use eframe::glow::HasContext;
            unsafe {
                log::info!(
                    "OpenGL 渲染器: {} | {}",
                    gl.get_parameter_string(eframe::glow::RENDERER),
                    gl.get_parameter_string(eframe::glow::VERSION)
                );
            }
        }

        let s = opts.settings;
        let interval = snap_value(s.interval, &INTERVAL_PRESETS);
        let threshold = snap_value(s.threshold, &THRESHOLD_PRESETS);
        let mut settings = s.clone();
        settings.interval = interval;
        settings.threshold = threshold;
        let always_on_top = settings.always_on_top;
        let position_locked = settings.position_locked;
        let low_notifications = settings.low_notifications;
        let show_unknown = settings.show_unknown;
        let show_disconnected = settings.show_disconnected;
        let show_icons = settings.show_icons;

        let (worker_tx, worker_rx) = spawn_worker();
        let host_rx = host::start_host_window();
        let main_hwnd = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            match cc.window_handle() {
                Ok(h) => match h.as_raw() {
                    RawWindowHandle::Win32(w) => w.hwnd.get() as isize,
                    _ => 0,
                },
                Err(_) => 0,
            }
        };

        let visible = !opts.hidden;
        let now = Instant::now();
        Self {
            settings,
            demo: opts.demo,
            threshold,
            interval,
            always_on_top,
            position_locked,
            low_notifications,
            show_unknown,
            show_disconnected,
            show_icons,
            started: false,
            visible,
            quitting: false,
            hidden_hint_shown: false,
            tiles: Vec::new(),
            all_devices: Vec::new(),
            loading: true,
            error_message: None,
            worker_tx,
            worker_rx,
            refreshing: false,
            refresh_pending: false,
            baseline_done: false,
            notified: HashSet::new(),
            tray: None,
            host_rx,
            next_tick: None,
            debounce_deadline: None,
            balloon_clear_at: None,
            initial_refresh_done: false,
            hint: Tween::new(0.0),
            hint_target: false,
            br_hovered: false,
            scroll_offset: 0.0,
            empty_pulse_origin: now,
            last_geom_save: now - Duration::from_secs(10),
            geometry_dirty: false,
            main_hwnd,
            geom_ignore_until: now + Duration::from_millis(600),
            trim_at: Some(now + Duration::from_millis(1500)),
        }
    }

    // ---------- 托盘 ----------

    fn setup_tray(&mut self) {
        let icon = match tray_icon::Icon::from_rgba(app_icon_rgba(None, self.threshold, 64), 64, 64)
        {
            Ok(i) => i,
            Err(e) => {
                log::warn!("生成托盘图标失败: {}", e);
                return;
            }
        };
        let toggle = MenuItem::with_id(
            "toggle",
            if self.visible {
                "隐藏组件"
            } else {
                "显示组件"
            },
            true,
            None,
        );
        let refresh = MenuItem::with_id("refresh", "立即刷新", true, None);
        let sep1 = PredefinedMenuItem::separator();
        let autostart = CheckMenuItem::with_id(
            "autostart",
            "开机自动启动",
            true,
            autostart_enabled(),
            None,
        );
        let sep2 = PredefinedMenuItem::separator();
        let quit = MenuItem::with_id("quit", "退出", true, None);
        let menu = match Menu::with_items(&[&toggle, &refresh, &sep1, &autostart, &sep2, &quit]) {
            Ok(m) => m,
            Err(e) => {
                log::warn!("构建托盘菜单失败: {}", e);
                return;
            }
        };
        let builder = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip(format!("{} · 正在读取", APP_NAME))
            .with_icon(icon)
            .with_menu_on_left_click(false);
        match builder.build() {
            Ok(tray) => {
                self.tray = Some(TrayState {
                    icon: tray,
                    toggle_item: toggle,
                    autostart_item: autostart,
                    state: (None, i32::MIN, usize::MAX),
                });
                spawn_tray_listeners();
            }
            Err(e) => log::warn!("创建托盘图标失败: {}", e),
        }
    }

    fn set_toggle_text(&self) {
        if let Some(t) = &self.tray {
            t.toggle_item.set_text(if self.visible {
                "隐藏组件"
            } else {
                "显示组件"
            });
        }
    }

    fn notify(&mut self, title: &str, body: &str, warning: bool, now: Instant) {
        if self.tray.is_none() {
            return;
        }
        host::show_balloon(title, body, warning);
        self.balloon_clear_at = Some(now + Duration::from_secs(6));
    }

    fn update_tray(&mut self) {
        let threshold = self.threshold;
        let devices = self.all_devices.clone();
        let Some(tray) = self.tray.as_mut() else {
            return;
        };
        let known: Vec<i32> = devices.iter().filter_map(|d| d.battery).collect();
        let lowest = known.iter().copied().min();
        let state = (lowest, threshold, devices.len());
        if state != tray.state {
            tray.state = state;
            if let Ok(icon) =
                tray_icon::Icon::from_rgba(app_icon_rgba(lowest, threshold, 64), 64, 64)
            {
                let _ = tray.icon.set_icon(Some(icon));
            }
        }
        let parts: Vec<String> = devices
            .iter()
            .filter(|d| d.battery.is_some())
            .map(|d| format!("{} {}%", d.name, d.battery.unwrap()))
            .collect();
        let st = win::local_time();
        let stamp = format!("{:02}:{:02}", st.hour, st.minute);
        let tip = if !parts.is_empty() {
            truncate_chars(
                &format!("{} · 更新于 {} · {}", APP_NAME, stamp, parts.join(" · ")),
                120,
            )
        } else if devices.iter().any(|d| d.connected) {
            format!("{} · 更新于 {} · 已连接设备未上报电量", APP_NAME, stamp)
        } else if !devices.is_empty() {
            format!("{} · 更新于 {} · 无已连接设备", APP_NAME, stamp)
        } else {
            format!("{} · 更新于 {} · 无设备", APP_NAME, stamp)
        };
        let _ = tray.icon.set_tooltip(Some(tip));
    }

    // ---------- 启动 / 显示 / 隐藏 ----------

    fn saved_window_pos(&self, ctx: &egui::Context) -> Pos2 {
        let ppp = ctx.pixels_per_point();
        // 恢复窗口位置；无效时使用主显示器右侧居中的默认位置
        let (_, top, right, bottom) = host::primary_work_area();
        let w = self.settings.win_w;
        let h = self.settings.win_h;
        let default_pos = pos2(
            ((right as f32 - (w as f32) * ppp - 24.0) / ppp).max(8.0),
            (top as f32 + ((bottom - top) as f32 - (h as f32 * ppp)) / 2.0).max(8.0) / ppp,
        );
        match (self.settings.pos_x, self.settings.pos_y) {
            (Some(x), Some(y))
                if host::rect_visible_on_desktop(
                    (x as f32 * ppp) as i32,
                    (y as f32 * ppp) as i32,
                    (w as f32 * ppp) as i32,
                    (h as f32 * ppp) as i32,
                ) =>
            {
                pos2(x as f32, y as f32)
            }
            _ => default_pos,
        }
    }

    fn start(&mut self, ctx: &egui::Context, now: Instant) {
        self.started = true;
        self.geom_ignore_until = now + Duration::from_millis(600);
        self.setup_tray();
        if !self.visible && self.tray.is_none() {
            self.visible = true;
        }
        host::set_widget_visible(self.visible);
        if self.visible {
            let pos = self.saved_window_pos(ctx);
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos));
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        } else {
            // 用移出屏幕代替隐藏窗口：winit/eframe 对真正隐藏的窗口不派发重绘，托盘和定时刷新会停摆
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos2(
                OFFSCREEN_POS,
                OFFSCREEN_POS,
            )));
        }
        self.set_toggle_text();
        self.reset_tick(now);
        self.refresh_now(now);
        self.initial_refresh_done = true;
    }

    fn show_widget(&mut self, ctx: &egui::Context, now: Instant) {
        if !self.visible {
            self.visible = true;
            host::set_widget_visible(true);
            if self.tray.is_none() {
                // 无托盘时无法隐藏，保持当前逻辑
            }
            let pos = self.saved_window_pos(ctx);
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos));
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            self.set_toggle_text();
            self.reset_tick(now);
            // 位置从屏幕外移回后再记录几何，避免把屏幕外坐标写进设置
            self.geom_ignore_until = now + Duration::from_millis(600);
            self.trim_at = Some(now + Duration::from_millis(1500));
            self.refresh_now(now);
        }
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }

    fn hide_to_tray(&mut self, ctx: &egui::Context, now: Instant) {
        if self.tray.is_none() {
            self.quit_app(ctx);
            return;
        }
        // 隐藏前先把当前可见位置/尺寸写回设置，之后移出屏幕不会污染坐标
        self.save_geometry_now(ctx);
        self.visible = false;
        host::set_widget_visible(false);
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos2(
            OFFSCREEN_POS,
            OFFSCREEN_POS,
        )));
        self.set_toggle_text();
        self.reset_tick(now);
        self.trim_at = Some(now + Duration::from_millis(500));
        if !self.hidden_hint_shown {
            self.hidden_hint_shown = true;
            self.notify(
                APP_NAME,
                "组件已隐藏到系统托盘，单击托盘图标可重新显示。",
                false,
                now,
            );
        }
    }

    fn toggle_visibility(&mut self, ctx: &egui::Context, now: Instant) {
        if self.visible {
            self.hide_to_tray(ctx, now);
        } else {
            self.show_widget(ctx, now);
        }
    }

    fn quit_app(&mut self, ctx: &egui::Context) {
        if self.quitting {
            return;
        }
        log::info!("退出应用");
        self.quitting = true;
        self.save_geometry_now(ctx);
        host::remove_balloon();
        self.next_tick = None;
        self.tray = None;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    // ---------- 窗口几何 ----------

    fn save_geometry_now(&mut self, ctx: &egui::Context) {
        // 隐藏（移出屏幕）状态下不要记录屏幕外坐标
        if self.visible {
            let outer = ctx.input(|i| i.viewport().outer_rect);
            if let Some(r) = outer {
                self.settings.pos_x = Some(r.left().round() as i32);
                self.settings.pos_y = Some(r.top().round() as i32);
                self.settings.win_w = r.width().round() as i32;
                self.settings.win_h = r.height().round() as i32;
            }
        }
        self.sync_settings();
        self.settings.save();
        self.geometry_dirty = false;
        self.last_geom_save = Instant::now();
    }

    fn track_geometry(&mut self, ctx: &egui::Context, now: Instant) {
        if self.quitting || !self.visible {
            return;
        }
        // 启动 / 从托盘显示初期窗口位置命令尚未生效，等窗口稳定后再记录，避免把过渡坐标写回设置
        if now < self.geom_ignore_until {
            return;
        }
        if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
            let x = r.left().round() as i32;
            let y = r.top().round() as i32;
            let w = r.width().round() as i32;
            let h = r.height().round() as i32;
            if w >= MIN_WINDOW_W && h >= MIN_WINDOW_H {
                if self.settings.pos_x != Some(x)
                    || self.settings.pos_y != Some(y)
                    || self.settings.win_w != w
                    || self.settings.win_h != h
                {
                    self.settings.pos_x = Some(x);
                    self.settings.pos_y = Some(y);
                    self.settings.win_w = w;
                    self.settings.win_h = h;
                    self.geometry_dirty = true;
                }
                if self.geometry_dirty
                    && (ctx.input(|i| i.pointer.any_released())
                        || now.saturating_duration_since(self.last_geom_save).as_secs_f32()
                            > 2.0)
                {
                    self.sync_settings();
                    self.settings.save();
                    self.geometry_dirty = false;
                    self.last_geom_save = now;
                }
            }
        }
    }

    fn sync_settings(&mut self) {
        self.settings.interval = self.interval;
        self.settings.threshold = self.threshold;
        self.settings.always_on_top = self.always_on_top;
        self.settings.position_locked = self.position_locked;
        self.settings.low_notifications = self.low_notifications;
        self.settings.show_unknown = self.show_unknown;
        self.settings.show_disconnected = self.show_disconnected;
        self.settings.show_icons = self.show_icons;
    }

    fn persist(&mut self) {
        self.sync_settings();
        self.settings.save();
    }

    // ---------- 定时刷新 ----------

    fn reset_tick(&mut self, now: Instant) {
        if !self.started || self.quitting {
            self.next_tick = None;
            return;
        }
        if !self.visible && !self.low_notifications {
            self.next_tick = None;
            return;
        }
        let interval = if self.visible {
            self.interval
        } else {
            HIDDEN_MIN_INTERVAL.max(self.interval)
        };
        self.next_tick = Some(now + Duration::from_secs(interval.max(1) as u64));
    }

    fn refresh_now(&mut self, now: Instant) {
        if self.quitting {
            return;
        }
        if self.demo {
            self.apply_devices(self.demo_devices(), now);
            return;
        }
        if self.refreshing {
            self.refresh_pending = true;
            return;
        }
        self.refreshing = true;
        let _ = self.worker_tx.send(WorkerRequest::Refresh);
    }

    fn demo_devices(&self) -> Vec<BtDevice> {
        let mk = |key: &str, name: &str, battery: Option<i32>, addr: &str, icon: DeviceKind, connected: bool| BtDevice {
            key: key.to_string(),
            name: name.to_string(),
            battery,
            address: addr.to_string(),
            icon,
            connected,
        };
        vec![
            mk("demo-1", "WH-1000XM4", Some(86), "001122334455", DeviceKind::Headphones, true),
            mk("demo-2", "AirPods Pro", Some(24), "AABBCCDDEEFF", DeviceKind::Headphones, true),
            mk("demo-3", "MX Master 3S", Some(61), "112233445566", DeviceKind::Mouse, true),
            mk("demo-4", "Xbox 控制器", Some(30), "66778899AABB", DeviceKind::Gamepad, true),
            mk("demo-5", "Galaxy Watch", None, "CCDDEEFF0011", DeviceKind::Watch, true),
            mk("demo-6", "Keychron K3", Some(43), "998877665544", DeviceKind::Keyboard, true),
            mk("demo-7", "Galaxy Buds2", None, "DDEEFF001122", DeviceKind::Headphones, false),
        ]
    }

    // ---------- 设备数据 ----------

    fn visible_devices(&self, devices: &[BtDevice]) -> Vec<BtDevice> {
        devices
            .iter()
            .filter(|d| {
                if !self.show_disconnected && !d.connected {
                    return false;
                }
                if !self.show_unknown && d.connected && d.battery.is_none() {
                    return false;
                }
                true
            })
            .cloned()
            .collect()
    }

    fn render_from_all(&mut self, now: Instant) {
        let visible = self.visible_devices(&self.all_devices);
        self.render_devices(&visible, false, None, now);
    }

    fn apply_devices(&mut self, devices: Vec<BtDevice>, now: Instant) {
        self.all_devices = devices;
        self.error_message = None;
        self.loading = false;
        self.render_from_all(now);
        self.update_tray();
        self.handle_low_battery(now);
    }

    fn render_devices(
        &mut self,
        devices: &[BtDevice],
        loading: bool,
        error_message: Option<&str>,
        now: Instant,
    ) {
        self.loading = loading;
        self.error_message = error_message.map(|s| s.to_string());
        if loading || error_message.is_some() || devices.is_empty() {
            self.tiles.clear();
            return;
        }
        let mut old: HashMap<String, TileState> = self
            .tiles
            .drain(..)
            .map(|t| (t.key().to_string(), t))
            .collect();
        let mut new_tiles = Vec::with_capacity(devices.len());
        for d in devices {
            if let Some(mut tile) = old.remove(&d.key) {
                tile.update_device(d.clone(), now);
                new_tiles.push(tile);
            } else {
                new_tiles.push(TileState::new(d.clone(), now));
            }
        }
        self.tiles = new_tiles;
    }

    fn empty_texts(&self) -> (&'static str, &'static str) {
        if self.loading {
            ("正在读取蓝牙设备…", "请稍候")
        } else if self.error_message.is_some() {
            ("无法读取蓝牙设备", "点击重试；请确认蓝牙服务正常")
        } else if !self.all_devices.is_empty() {
            (
                "没有可显示的设备",
                "可在右键菜单显示未连接 / 无电量设备 · 点击刷新",
            )
        } else {
            (
                "暂无已连接的蓝牙设备",
                "连接设备后自动显示 · 点击刷新",
            )
        }
    }

    fn handle_low_battery(&mut self, now: Instant) {
        let current: HashSet<String> = self
            .all_devices
            .iter()
            .filter(|d| d.battery.is_some())
            .map(|d| d.key.clone())
            .collect();
        self.notified.retain(|k| current.contains(k));

        let mut newly_low: Vec<BtDevice> = Vec::new();
        for d in &self.all_devices {
            let Some(b) = d.battery else { continue };
            if b > self.threshold + LOW_RECOVER_MARGIN {
                self.notified.remove(&d.key);
            } else if is_low(Some(b), self.threshold) && !self.notified.contains(&d.key) {
                self.notified.insert(d.key.clone());
                newly_low.push(d.clone());
            }
        }

        if !newly_low.is_empty()
            && self.baseline_done
            && self.low_notifications
            && self.tray.is_some()
        {
            let body = if newly_low.len() == 1 {
                let d = &newly_low[0];
                format!("{} 剩余 {}%，请及时充电。", d.name, d.battery.unwrap_or(0))
            } else {
                let mut names = newly_low
                    .iter()
                    .take(3)
                    .map(|d| format!("{} {}%", d.name, d.battery.unwrap_or(0)))
                    .collect::<Vec<_>>()
                    .join("、");
                if newly_low.len() > 3 {
                    names += &format!(" 等 {} 台设备", newly_low.len());
                }
                format!("{} 电量偏低，请及时充电。", names)
            };
            self.notify("蓝牙设备电量偏低", &body, true, now);
        }
        self.baseline_done = true;
    }

    // ---------- 设置操作 ----------

    fn set_interval(&mut self, seconds: i32, now: Instant) {
        self.interval = seconds;
        self.persist();
        self.reset_tick(now);
        self.refresh_now(now);
    }

    fn set_threshold(&mut self, value: i32, now: Instant) {
        self.threshold = value;
        self.persist();
        self.notified = self
            .all_devices
            .iter()
            .filter(|d| is_low(d.battery, self.threshold))
            .map(|d| d.key.clone())
            .collect();
        self.render_from_all(now);
        self.update_tray();
        self.refresh_now(now);
    }

    fn toggle_topmost(&mut self, ctx: &egui::Context) {
        self.always_on_top = !self.always_on_top;
        self.persist();
        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(if self.always_on_top {
            WindowLevel::AlwaysOnTop
        } else {
            WindowLevel::Normal
        }));
    }

    fn toggle_position_lock(&mut self, now: Instant) {
        self.position_locked = !self.position_locked;
        self.persist();
        if self.position_locked && self.hint_target {
            self.hint_target = false;
            self.hint.set(0.0, 160.0, now);
        }
    }

    fn toggle_notifications(&mut self, now: Instant) {
        self.low_notifications = !self.low_notifications;
        self.persist();
        self.notified = self
            .all_devices
            .iter()
            .filter(|d| is_low(d.battery, self.threshold))
            .map(|d| d.key.clone())
            .collect();
        self.reset_tick(now);
    }

    fn toggle_autostart(&mut self, now: Instant) {
        let enabled = !autostart_enabled();
        match set_autostart(enabled) {
            Ok(()) => {
                self.notify(
                    APP_NAME,
                    if enabled {
                        "已开启开机自动启动。"
                    } else {
                        "已关闭开机自动启动。"
                    },
                    false,
                    now,
                );
            }
            Err(e) => {
                log::warn!("修改开机启动失败: {}", e);
                self.notify("无法修改开机启动", &e.to_string(), true, now);
            }
        }
        if let Some(t) = &self.tray {
            t.autostart_item.set_checked(autostart_enabled());
        }
    }

    fn reset_position(&mut self, ctx: &egui::Context, now: Instant) {
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(
            DEFAULT_WINDOW_W as f32,
            DEFAULT_WINDOW_H as f32,
        )));
        let ppp = ctx.pixels_per_point();
        let (_, top, right, bottom) = host::primary_work_area();
        let pos = pos2(
            ((right as f32 - DEFAULT_WINDOW_W as f32 * ppp - 24.0) / ppp).max(8.0),
            ((top as f32 + ((bottom - top) as f32 - DEFAULT_WINDOW_H as f32 * ppp) / 2.0) / ppp)
                .max(8.0),
        );
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos));
        self.settings.pos_x = Some(pos.x.round() as i32);
        self.settings.pos_y = Some(pos.y.round() as i32);
        self.settings.win_w = DEFAULT_WINDOW_W;
        self.settings.win_h = DEFAULT_WINDOW_H;
        self.persist();
        let _ = now;
    }

    fn show_help(&self) {
        host::message_box(
            &format!(
                "蓝牙电量 v{}\n\n\
                 按住任意设备卡片或深色边框拖动组件\n\
                 拖动窗口四边或四角调整大小（最小 100×100）\n\
                 大卡片直接显示设备名，小卡片悬停显示\n\
                 紫色渐变卡片表示设备已连接，深灰卡片表示已配对但未连接\n\
                 右键任意位置打开设置；空白处单击可刷新\n\
                 Esc 隐藏到托盘，F5 刷新，Ctrl+Q 退出\n\
                 关闭/隐藏后单击托盘图标可重新显示\n\
                 开机自动启动可在右键菜单中开启\n\n\
                 电量低于或等于 {}% 即视为低电量；\n\
                 未向 Windows 上报电量的设备会显示“—”。\n\
                 电量数据来自 Windows 系统缓存，不是主动扫描蓝牙。",
                APP_VERSION, self.threshold
            ),
            "使用说明",
        );
    }

    fn handle_menu_id(&mut self, id: &str, ctx: &egui::Context, now: Instant) {
        log::info!("菜单项: {}", id);
        match id {
            "toggle" => self.toggle_visibility(ctx, now),
            "refresh" => self.refresh_now(now),
            "autostart" => self.toggle_autostart(now),
            "quit" => self.quit_app(ctx),
            "notifications" => self.toggle_notifications(now),
            "show_unknown" => {
                self.show_unknown = !self.show_unknown;
                self.persist();
                self.render_from_all(now);
            }
            "show_disconnected" => {
                self.show_disconnected = !self.show_disconnected;
                self.persist();
                self.render_from_all(now);
            }
            "show_icons" => {
                self.show_icons = !self.show_icons;
                self.persist();
            }
            "topmost" => self.toggle_topmost(ctx),
            "lock" => self.toggle_position_lock(now),
            "reset" => self.reset_position(ctx, now),
            "help" => self.show_help(),
            other => {
                if let Some(v) = other.strip_prefix("interval:") {
                    if let Ok(sec) = v.parse::<i32>() {
                        self.set_interval(sec, now);
                    }
                } else if let Some(v) = other.strip_prefix("threshold:") {
                    if let Ok(val) = v.parse::<i32>() {
                        self.set_threshold(val, now);
                    }
                }
            }
        }
    }
}

// ======================================================================
// eframe::App
// ======================================================================

impl eframe::App for BatteryApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = Instant::now();
        host::set_wake_context(ctx.clone());

        if !self.started {
            self.start(ctx, now);
        }

        // 关闭请求：有托盘时改为隐藏到托盘
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.quitting {
                self.save_geometry_now(ctx);
            } else if self.tray.is_some() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.hide_to_tray(ctx, now);
            }
        }

        // 宿主窗口事件
        while let Ok(ev) = self.host_rx.try_recv() {
            match ev {
                HostEvent::DeviceChange => {
                    if !self.quitting
                        && self.started
                        && (self.visible || self.low_notifications)
                    {
                        self.debounce_deadline = Some(now + Duration::from_millis(1600));
                    }
                }
                HostEvent::ShowRequested => {
                    if !self.quitting {
                        self.show_widget(ctx, now);
                    }
                }
                HostEvent::Tick => {
                    log::debug!("宿主节拍");
                }
                HostEvent::TrayMenu(id) => {
                    if !self.quitting {
                        self.handle_menu_id(&id, ctx, now);
                    }
                }
            }
        }

        // 后台刷新结果
        while let Ok(reply) = self.worker_rx.try_recv() {
            if self.quitting {
                break;
            }
            self.refreshing = false;
            match reply {
                WorkerReply::Devices(devices) => {
                    self.apply_devices(devices, now);
                }
                WorkerReply::Failed(msg) => {
                    if self.all_devices.is_empty() {
                        self.loading = false;
                        self.render_devices(&[], false, Some(&msg), now);
                    }
                    let safe = truncate_chars(&msg.replace('\n', " "), 60);
                    if let Some(t) = &self.tray {
                        let _ = t
                            .icon
                            .set_tooltip(Some(format!("{} · 读取失败：{}", APP_NAME, safe)));
                    }
                }
            }
            if self.refresh_pending {
                self.refresh_pending = false;
                self.refresh_now(now);
            }
        }

        // 快捷键
        if self.visible && !self.quitting {
            let (f5, ctrl_q, esc) = ctx.input(|i| {
                (
                    i.key_pressed(Key::F5),
                    i.modifiers.command && i.key_pressed(Key::Q),
                    i.key_pressed(Key::Escape),
                )
            });
            if f5 {
                self.refresh_now(now);
            }
            if ctrl_q {
                self.quit_app(ctx);
            }
            if esc && !self.quitting {
                self.hide_to_tray(ctx, now);
            }
        }

        // 设备变更防抖
        if let Some(dl) = self.debounce_deadline {
            if now >= dl {
                self.debounce_deadline = None;
                if !self.quitting && (self.visible || self.low_notifications) {
                    if !self.demo {
                        let _ = self.worker_tx.send(WorkerRequest::Invalidate);
                    }
                    self.refresh_now(now);
                }
            }
        }

        // 清除临时气泡图标
        if let Some(t) = self.balloon_clear_at {
            if now >= t {
                host::remove_balloon();
                self.balloon_clear_at = None;
            }
        }

        // 启动完成 / 隐藏到托盘后裁剪工作集，降低常驻内存占用
        if let Some(t) = self.trim_at {
            if now >= t {
                log::info!("裁剪工作集 (visible={})", self.visible);
                win::trim_working_set();
                self.trim_at = None;
            }
        }

        // 定时刷新
        if let Some(t) = self.next_tick {
            if now >= t {
                if !self.quitting {
                    self.refresh_now(now);
                    self.reset_tick(now);
                } else {
                    self.next_tick = None;
                }
            }
        }

        self.track_geometry(ctx, now);

        // ---------- 绘制 ----------
        let mut want_menu = false;
        if self.visible && !self.quitting {
        let screen = ctx.screen_rect();
        let threshold = self.threshold;
        let show_icons = self.show_icons;
        let position_locked = self.position_locked;

        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(Color32::TRANSPARENT))
            .show(ctx, |ui| {
                let painter = ui.painter().clone();
                draw_window_bg(&painter, screen, self.hint.value(now), position_locked);

                let vp = screen.shrink(8.0);

                // 背景交互：拖动窗口 / 单击刷新 / 右键菜单
                let bg = ui.interact(screen, Id::new("widget-bg"), Sense::click_and_drag());
                if bg.is_pointer_button_down_on()
                    && ctx.input(|i| i.pointer.primary_pressed())
                    && !position_locked
                {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                if bg.clicked() {
                    self.refresh_now(now);
                }
                if bg.secondary_clicked() {
                    want_menu = true;
                }

                if self.tiles.is_empty() {
                    let (title, hint) = self.empty_texts();
                    let t = (now.saturating_duration_since(self.empty_pulse_origin).as_secs_f32()
                        / 2.6)
                        % 1.0;
                    let pulse = 0.5 * (1.0 - (std::f32::consts::TAU * t).cos());
                    let clipped = painter.with_clip_rect(vp);
                    paint_empty(&clipped, vp, title, hint, pulse);
                } else {
                    let vp_w = vp.width().max(1.0);
                    let vp_h = vp.height().max(1.0);
                    let count = self.tiles.len();
                    let card = MAX_CARD.min(vp_w).min(vp_h).max(24.0);
                    let max_cols = (((vp_w + CARD_GAP) / (card + CARD_GAP)).floor() as usize).max(1);
                    let cols = count.min(max_cols).max(1);
                    let rows = (count + cols - 1) / cols;
                    let content_h =
                        rows as f32 * card + rows.saturating_sub(1) as f32 * CARD_GAP;
                    let total_h = vp_h.max(content_h).ceil();
                    let y0 = if total_h > content_h {
                        (total_h - content_h) / 2.0
                    } else {
                        0.0
                    };
                    let scrollable = total_h > vp_h + 0.5;
                    if scrollable {
                        let hovered_inside = ctx
                            .input(|i| i.pointer.hover_pos())
                            .map(|p| screen.contains(p))
                            .unwrap_or(false);
                        if hovered_inside {
                            let delta = ctx.input(|i| i.smooth_scroll_delta.y);
                            if delta != 0.0 {
                                self.scroll_offset = (self.scroll_offset - delta)
                                    .clamp(0.0, (total_h - vp_h).max(0.0));
                            }
                        }
                    } else {
                        self.scroll_offset = 0.0;
                    }
                    let scroll = self.scroll_offset;
                    let clipped = painter.with_clip_rect(vp);
                    for i in 0..count {
                        let row = i / cols;
                        let col = i % cols;
                        let row_count = cols.min(count - row * cols);
                        let row_w = row_count as f32 * card
                            + row_count.saturating_sub(1) as f32 * CARD_GAP;
                        let x0 = (vp_w - row_w) / 2.0;
                        let tx = vp.left() + (x0 + col as f32 * (card + CARD_GAP)).round();
                        let ty =
                            vp.top() + (y0 + row as f32 * (card + CARD_GAP) - scroll).round();
                        let rect = Rect::from_min_size(
                            pos2(tx, ty),
                            vec2(card.round(), card.round()),
                        );
                        let id = Id::new(("tile", self.tiles[i].key()));
                        let resp = if rect.intersects(vp) {
                            Some(ui.interact(rect, id, Sense::click_and_drag()))
                        } else {
                            None
                        };
                        let tile = &mut self.tiles[i];
                        let hovered = resp.as_ref().map(|r| r.hovered()).unwrap_or(false);
                        tile.set_hovered(hovered, now);
                        if let Some(r) = &resp {
                            if r.is_pointer_button_down_on()
                                && ctx.input(|i| i.pointer.primary_pressed())
                                && !position_locked
                            {
                                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                            }
                            if r.secondary_clicked() {
                                want_menu = true;
                            }
                        }
                        paint_tile(&clipped, rect, tile, threshold, show_icons, now);
                    }
                    if scrollable {
                        let sb_h = (vp_h * vp_h / total_h).max(20.0).min(vp_h);
                        let track = (vp_h - sb_h).max(0.0);
                        let frac = if total_h > vp_h {
                            (scroll / (total_h - vp_h)).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let sb_y = vp.top() + frac * track;
                        let sb_rect = Rect::from_min_size(
                            pos2(vp.right() - 4.0, sb_y),
                            vec2(4.0, sb_h),
                        );
                        clipped.rect_filled(
                            sb_rect,
                            CornerRadius::same(2),
                            rgba(255, 255, 255, 46),
                        );
                    }
                }

                // 缩放手柄
                let (l, t, r, b) = (screen.left(), screen.top(), screen.right(), screen.bottom());
                let edge = 5.0;
                let corner = 9.0;
                let handles: [(&str, Rect, CursorIcon, ResizeDirection); 8] = [
                    (
                        "l",
                        Rect::from_min_max(pos2(l, t + corner), pos2(l + edge, b - corner)),
                        CursorIcon::ResizeHorizontal,
                        ResizeDirection::West,
                    ),
                    (
                        "r",
                        Rect::from_min_max(pos2(r - edge, t + corner), pos2(r, b - corner)),
                        CursorIcon::ResizeHorizontal,
                        ResizeDirection::East,
                    ),
                    (
                        "t",
                        Rect::from_min_max(pos2(l + corner, t), pos2(r - corner, t + edge)),
                        CursorIcon::ResizeVertical,
                        ResizeDirection::North,
                    ),
                    (
                        "b",
                        Rect::from_min_max(pos2(l + corner, b - edge), pos2(r - corner, b)),
                        CursorIcon::ResizeVertical,
                        ResizeDirection::South,
                    ),
                    (
                        "tl",
                        Rect::from_min_max(pos2(l, t), pos2(l + corner, t + corner)),
                        CursorIcon::ResizeNwSe,
                        ResizeDirection::NorthWest,
                    ),
                    (
                        "br",
                        Rect::from_min_max(pos2(r - corner, b - corner), pos2(r, b)),
                        CursorIcon::ResizeNwSe,
                        ResizeDirection::SouthEast,
                    ),
                    (
                        "tr",
                        Rect::from_min_max(pos2(r - corner, t), pos2(r, t + corner)),
                        CursorIcon::ResizeNeSw,
                        ResizeDirection::NorthEast,
                    ),
                    (
                        "bl",
                        Rect::from_min_max(pos2(l, b - corner), pos2(l + corner, b)),
                        CursorIcon::ResizeNeSw,
                        ResizeDirection::SouthWest,
                    ),
                ];
                for (name, rect, cursor, dir) in handles {
                    let resp = ui.interact(rect, Id::new(("resize", name)), Sense::click_and_drag());
                    let hov = resp.hovered();
                    if hov {
                        ctx.set_cursor_icon(cursor);
                    }
                    if resp.is_pointer_button_down_on()
                        && ctx.input(|i| i.pointer.primary_pressed())
                    {
                        ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
                    }
                    if resp.secondary_clicked() {
                        want_menu = true;
                    }
                    if name == "br" {
                        self.br_hovered = hov;
                    }
                }
                let target = self.br_hovered && !position_locked;
                if target != self.hint_target {
                    self.hint_target = target;
                    self.hint.set(if target { 1.0 } else { 0.0 }, 160.0, now);
                }
            });

        if want_menu && !self.quitting {
            self.open_context_menu();
        }
        }

        // ---------- 重绘调度 ----------
        let mut fast = false;
        let mut pulse_slow = false;
        let mut empty_slow = false;
        if self.visible && !self.quitting {
            if self.tiles.is_empty() {
                // 空状态呼吸动画
                empty_slow = true;
            } else {
                for t in &self.tiles {
                    if t.fast_animations_active(now) {
                        fast = true;
                    }
                    if t.pulse_active(self.threshold, self.visible) {
                        pulse_slow = true;
                    }
                }
            }
            if self.hint.active(now) {
                fast = true;
            }
        }
        if fast {
            ctx.request_repaint_after(Duration::from_millis(16));
        } else if pulse_slow {
            // 低电量呼吸变化很慢，约 10fps 足够平滑且 CPU 占用极低
            ctx.request_repaint_after(Duration::from_millis(100));
        } else if empty_slow {
            // 空状态呼吸约 10fps，足够平滑且 CPU 占用极低
            ctx.request_repaint_after(Duration::from_millis(100));
        } else {
            // 空闲时不定期重绘，只在有定时事件时唤醒
            let mut wait: Option<Duration> = None;
            for t in [
                self.next_tick,
                self.debounce_deadline,
                self.balloon_clear_at,
                self.trim_at,
            ]
            .into_iter()
            .flatten()
            {
                let d = t.saturating_duration_since(now);
                wait = Some(match wait {
                    Some(w) => w.min(d),
                    None => d,
                });
            }
            if !self.visible {
                // 隐藏到托盘时由宿主窗口每秒唤醒，这里再兜底安排一次
                let d = Duration::from_secs(1);
                wait = Some(match wait {
                    Some(w) => w.min(d),
                    None => d,
                });
            }
            if let Some(w) = wait {
                ctx.request_repaint_after(w.max(Duration::from_millis(5)));
            }
        }
    }
}

// ======================================================================
// 窗口背景与字体 / 样式
// ======================================================================

fn draw_window_bg(painter: &egui::Painter, screen: Rect, hint_alpha: f32, position_locked: bool) {
    let w = screen.width();
    let h = screen.height();
    let radius = (w.min(h) * 0.10).clamp(14.0, 20.0);
    gradient_rounded_rect(painter, screen, radius, |t| {
        mix_color(
            Color32::from_rgb(0x0D, 0x0F, 0x12),
            Color32::from_rgb(0x05, 0x06, 0x08),
            t,
        )
    });
    painter.rect_stroke(
        screen.shrink(0.5),
        CornerRadius::same(radius_u8(radius)),
        Stroke::new(1.0, rgba(255, 255, 255, 20)),
        StrokeKind::Middle,
    );

    // 右下角缩放提示：平时淡出，鼠标靠近右下手柄时淡入
    if hint_alpha > 0.01 && !position_locked {
        let alpha = (32.0 * hint_alpha).round().max(1.0) as u8;
        let color = rgba(255, 255, 255, alpha);
        for offset in [0.0f32, 3.0] {
            painter.line_segment(
                [
                    pos2(screen.right() - 9.0 - offset, screen.bottom() - 4.0),
                    pos2(screen.right() - 4.0, screen.bottom() - 9.0 - offset),
                ],
                Stroke::new(1.0, color),
            );
        }
    }
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    // 优先用内存映射读取系统字体（不占用进程私有内存），失败时再退回到整体读入
    let load_font = |path: &str| -> Option<egui::FontData> {
        if let Some(mapped) = crate::win::map_file_readonly(path) {
            return Some(egui::FontData::from_static(mapped));
        }
        std::fs::read(path)
            .ok()
            .map(egui::FontData::from_owned)
    };

    let cjk_candidates = [
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\msyh.ttf",
        r"C:\Windows\Fonts\simhei.ttf",
        r"C:\Windows\Fonts\simsun.ttc",
    ];
    let mut loaded_cjk = false;
    for path in cjk_candidates {
        if let Some(data) = load_font(path) {
            fonts
                .font_data
                .insert("cjk".into(), std::sync::Arc::new(data));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "cjk".into());
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .push("cjk".into());
            loaded_cjk = true;
            break;
        }
    }
    if !loaded_cjk {
        log::warn!("未找到中文字体，界面中文可能无法显示");
    }

    if let Some(data) = load_font(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts
            .font_data
            .insert("num".into(), std::sync::Arc::new(data));
        fonts.families.insert(
            FontFamily::Name("num".into()),
            vec!["num".into(), "cjk".into()],
        );
    } else if let Some(cjk) = fonts.font_data.get("cjk") {
        let _ = cjk;
        fonts.families.insert(
            FontFamily::Name("num".into()),
            vec!["cjk".into()],
        );
    }
    ctx.set_fonts(fonts);
}

fn setup_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = Color32::TRANSPARENT;
    visuals.window_fill = Color32::from_rgb(0x1C, 0x1F, 0x26);
    visuals.window_stroke = Stroke::new(1.0, rgba(255, 255, 255, 26));
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.menu_corner_radius = CornerRadius::same(10);
    visuals.override_text_color = Some(Color32::from_rgb(0xE9, 0xEA, 0xEE));
    visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(0x1C, 0x1F, 0x26);
    visuals.widgets.inactive.bg_fill = Color32::TRANSPARENT;
    visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(0x2B, 0x30, 0x40);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x2B, 0x30, 0x40);
    visuals.widgets.active.bg_fill = Color32::from_rgb(0x2B, 0x30, 0x40);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(0x2B, 0x30, 0x40);
    visuals.selection.bg_fill = rgba(255, 255, 255, 20);
    visuals.selection.stroke = Stroke::new(1.0, C_TEXT);
    visuals.window_shadow = egui::epaint::Shadow::NONE;
    visuals.popup_shadow = egui::epaint::Shadow::NONE;

    let mut style = (*ctx.style()).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = vec2(6.0, 6.0);
    style.spacing.menu_margin = egui::Margin::same(6);
    style.spacing.button_padding = vec2(8.0, 5.0);
    ctx.set_style(style);
}

// 避免未使用导入警告（配置常量保留给界面与菜单使用）
#[allow(dead_code)]
fn _unused(_: Pos2) {
    let _ = DEFAULT_WINDOW_W;
    let _ = DEFAULT_WINDOW_H;
    let _ = MIN_WINDOW_H;
}
