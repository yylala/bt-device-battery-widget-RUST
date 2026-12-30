//! 隐藏宿主窗口：接收 WM_DEVICECHANGE 广播、单实例唤醒消息与每秒节拍；
//! 同时提供系统气泡通知。

#![allow(dead_code)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::thread;

use crate::win::{wide, GetLastError};

pub const HOST_CLASS: &str = "BluetoothBatteryWidgetHost";

const WM_DESTROY: u32 = 0x0002;
const WM_TIMER: u32 = 0x0113;
const WM_DEVICECHANGE: u32 = 0x0219;
const TIMER_ID: usize = 1;
const ERROR_ALREADY_EXISTS: u32 = 183;

const NIM_ADD: u32 = 0x0000;
const NIM_DELETE: u32 = 0x0002;
const NIF_MESSAGE: u32 = 0x0001;
const NIF_ICON: u32 = 0x0002;
const NIF_TIP: u32 = 0x0004;
const NIF_INFO: u32 = 0x0010;
const NIIF_INFO: u32 = 0x00000001;
const NIIF_WARNING: u32 = 0x00000002;
const IDI_INFORMATION: isize = 32516;
const IDI_WARNING: isize = 32515;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostEvent {
    DeviceChange,
    Tick,
    ShowRequested,
    TrayMenu(String),
}

#[repr(C)]
struct WndClassExW {
    cb_size: u32,
    style: u32,
    lpfn_wnd_proc: Option<unsafe extern "system" fn(isize, u32, usize, isize) -> isize>,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: isize,
    h_icon: isize,
    h_cursor: isize,
    h_br_background: isize,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
    h_icon_sm: isize,
}

#[repr(C)]
struct Msg {
    hwnd: isize,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    pt_x: i32,
    pt_y: i32,
}

#[repr(C)]
struct NotifyIconDataW {
    cb_size: u32,
    hwnd: isize,
    uid: u32,
    uflags: u32,
    callback_message: u32,
    h_icon: isize,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    version: u32,
    info_title: [u16; 64],
    info_flags: u32,
    guid_item: [u8; 16],
    h_balloon_icon: isize,
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassExW(wc: *const WndClassExW) -> u16;
    fn CreateWindowExW(
        ex_style: u32,
        class_name: *const u16,
        window_name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: isize,
        menu: isize,
        instance: isize,
        param: *mut c_void,
    ) -> isize;
    fn DefWindowProcW(hwnd: isize, msg: u32, wp: usize, lp: isize) -> isize;
    fn GetMessageW(msg: *mut Msg, hwnd: isize, min: u32, max: u32) -> i32;
    fn TranslateMessage(msg: *const Msg) -> i32;
    fn DispatchMessageW(msg: *const Msg) -> isize;
    fn PostMessageW(hwnd: isize, msg: u32, wp: usize, lp: isize) -> i32;
    fn PostQuitMessage(code: i32);
    fn FindWindowW(class: *const u16, title: *const u16) -> isize;
    fn RegisterWindowMessageW(name: *const u16) -> u32;
    fn SetTimer(hwnd: isize, id: usize, elapse: u32, func: isize) -> usize;
    fn DestroyWindow(hwnd: isize) -> i32;
    fn LoadIconW(instance: isize, name: isize) -> isize;
    fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, utype: u32) -> i32;
    fn SystemParametersInfoW(action: u32, param: u32, pv: *mut c_void, winini: u32) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> isize;
    fn CreateMutexW(attrs: *const c_void, initial_owner: i32, name: *const u16) -> isize;
    fn SetLastError(code: u32);
}

#[link(name = "shell32")]
extern "system" {
    fn Shell_NotifyIconW(message: u32, data: *const NotifyIconDataW) -> i32;
}

static EVENT_TX: OnceLock<Mutex<Sender<HostEvent>>> = OnceLock::new();
static WAKE_CTX: OnceLock<Mutex<Option<eframe::egui::Context>>> = OnceLock::new();
static HOST_HWND: AtomicIsize = AtomicIsize::new(0);
static SHOW_MSG: OnceLock<u32> = OnceLock::new();
static WIDGET_VISIBLE: AtomicBool = AtomicBool::new(false);

/// 主界面是否可见：可见时不需要宿主窗口每秒唤醒（输入事件和定时重绘已由 eframe 处理）。
pub fn set_widget_visible(visible: bool) {
    WIDGET_VISIBLE.store(visible, Ordering::Relaxed);
}

pub fn ensure_show_message() -> u32 {
    *SHOW_MSG.get_or_init(|| {
        let name = wide("BluetoothBatteryWidgetShow-v1");
        unsafe { RegisterWindowMessageW(name.as_ptr()) }
    })
}

fn wake() {
    if let Some(slot) = WAKE_CTX.get() {
        if let Ok(guard) = slot.lock() {
            if let Some(ctx) = guard.as_ref() {
                ctx.request_repaint();
            }
        }
    }
}

fn emit(ev: HostEvent) {
    if let Some(tx) = EVENT_TX.get() {
        if let Ok(guard) = tx.lock() {
            let _ = guard.send(ev);
        }
    }
    wake();
}

/// 供托盘事件监听线程向主线程投递事件并唤醒界面。
pub fn send_event(ev: HostEvent) {
    emit(ev);
}

pub fn set_wake_context(ctx: eframe::egui::Context) {
    let slot = WAKE_CTX.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = slot.lock() {
        *guard = Some(ctx);
    }
}

unsafe extern "system" fn wnd_proc(hwnd: isize, msg: u32, wp: usize, lp: isize) -> isize {
    let show_msg = SHOW_MSG.get().copied().unwrap_or(0);
    match msg {
        WM_DEVICECHANGE => {
            emit(HostEvent::DeviceChange);
            1
        }
        WM_TIMER => {
            // 界面可见时无需每秒唤醒（减少空闲 CPU 占用）；隐藏到托盘时靠它驱动定时刷新
            if !WIDGET_VISIBLE.load(Ordering::Relaxed) {
                emit(HostEvent::Tick);
            }
            0
        }
        m if show_msg != 0 && m == show_msg => {
            emit(HostEvent::ShowRequested);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// 启动隐藏宿主窗口线程，返回事件接收端。线程在进程生命周期内常驻。
pub fn start_host_window() -> Receiver<HostEvent> {
    let (tx, rx) = mpsc::channel();
    let _ = EVENT_TX.set(Mutex::new(tx));
    let _ = WAKE_CTX.set(Mutex::new(None));
    let _ = ensure_show_message();

    thread::spawn(|| unsafe {
        let hinstance = GetModuleHandleW(std::ptr::null());
        let class_name = wide(HOST_CLASS);
        let wc = WndClassExW {
            cb_size: std::mem::size_of::<WndClassExW>() as u32,
            style: 0,
            lpfn_wnd_proc: Some(wnd_proc),
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: hinstance,
            h_icon: 0,
            h_cursor: 0,
            h_br_background: 0,
            lpsz_menu_name: std::ptr::null(),
            lpsz_class_name: class_name.as_ptr(),
            h_icon_sm: 0,
        };
        RegisterClassExW(&wc);
        let title = wide(HOST_CLASS);
        // 隐藏的顶层窗口：不显示，但能收到广播 WM_DEVICECHANGE
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            0x00CF_0000, // WS_OVERLAPPEDWINDOW，不传 WS_VISIBLE
            0,
            0,
            0,
            0,
            0,
            0,
            hinstance,
            std::ptr::null_mut(),
        );
        if hwnd == 0 {
            log::error!("创建宿主窗口失败");
            return;
        }
        HOST_HWND.store(hwnd, Ordering::SeqCst);
        SetTimer(hwnd, TIMER_ID, 1000, 0);
        let mut msg: Msg = std::mem::zeroed();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
    rx
}

pub fn host_hwnd() -> isize {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        let h = HOST_HWND.load(Ordering::SeqCst);
        if h != 0 {
            return h;
        }
        if std::time::Instant::now() > deadline {
            return 0;
        }
        thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// 已有实例时通知它显示窗口；返回 true 表示已通知成功。
pub fn signal_existing_instance() -> bool {
    let show_msg = ensure_show_message();
    unsafe {
        let name = wide(&format!("Local\\{}-mutex", crate::config::SERVER_NAME));
        SetLastError(0);
        let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if handle == 0 {
            return false;
        }
        // 句柄故意不关闭：随进程存活，保证互斥量有效
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return false;
        }
        let class_name = wide(HOST_CLASS);
        for _ in 0..30 {
            let hwnd = FindWindowW(class_name.as_ptr(), std::ptr::null());
            if hwnd != 0 {
                PostMessageW(hwnd, show_msg, 0, 0);
                return true;
            }
            thread::sleep(std::time::Duration::from_millis(50));
        }
        true
    }
}

pub fn post_show_request() {
    let hwnd = HOST_HWND.load(Ordering::SeqCst);
    if hwnd != 0 {
        let msg = ensure_show_message();
        unsafe {
            PostMessageW(hwnd, msg, 0, 0);
        }
    }
}

const NOTIFY_UID: u32 = 0x4B54;

/// 使用系统托盘气泡显示通知（临时图标，自动移除由调用方安排）。
pub fn show_balloon(title: &str, body: &str, warning: bool) {
    let hwnd = HOST_HWND.load(Ordering::SeqCst);
    if hwnd == 0 {
        return;
    }
    unsafe {
        let mut nid: NotifyIconDataW = std::mem::zeroed();
        nid.cb_size = std::mem::size_of::<NotifyIconDataW>() as u32;
        nid.hwnd = hwnd;
        nid.uid = NOTIFY_UID;
        nid.uflags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_INFO;
        nid.callback_message = 0;
        nid.h_icon = LoadIconW(0, if warning { IDI_WARNING } else { IDI_INFORMATION });
        put_wide(&mut nid.tip, crate::config::APP_NAME);
        put_wide(&mut nid.info_title, title);
        put_wide(&mut nid.info, body);
        nid.info_flags = if warning { NIIF_WARNING } else { NIIF_INFO };
        nid.version = 4; // NOTIFYICON_VERSION_4，避免 timeout 字段被误用
        Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

pub fn remove_balloon() {
    let hwnd = HOST_HWND.load(Ordering::SeqCst);
    if hwnd == 0 {
        return;
    }
    unsafe {
        let mut nid: NotifyIconDataW = std::mem::zeroed();
        nid.cb_size = std::mem::size_of::<NotifyIconDataW>() as u32;
        nid.hwnd = hwnd;
        nid.uid = NOTIFY_UID;
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

fn put_wide(dst: &mut [u16], s: &str) {
    let mut i = 0;
    for u in s.encode_utf16() {
        if i + 1 >= dst.len() {
            break;
        }
        dst[i] = u;
        i += 1;
    }
    dst[i] = 0;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RectI32 {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// 主显示器工作区（left, top, right, bottom）。
pub fn primary_work_area() -> (i32, i32, i32, i32) {
    let mut rect = RectI32::default();
    unsafe {
        SystemParametersInfoW(0x0030, 0, &mut rect as *mut RectI32 as *mut c_void, 0);
    }
    (rect.left, rect.top, rect.right, rect.bottom)
}

/// 给定矩形是否与虚拟桌面至少有 80x80 的交集。
pub fn rect_visible_on_desktop(x: i32, y: i32, w: i32, h: i32) -> bool {
    unsafe {
        let vx = GetSystemMetrics(76); // SM_XVIRTUALSCREEN
        let vy = GetSystemMetrics(77);
        let vw = GetSystemMetrics(78);
        let vh = GetSystemMetrics(79);
        let ix = (x + w).min(vx + vw) - x.max(vx);
        let iy = (y + h).min(vy + vh) - y.max(vy);
        ix >= 80 && iy >= 80
    }
}

pub fn message_box(text: &str, caption: &str) {
    let t = wide(text);
    let c = wide(caption);
    unsafe {
        MessageBoxW(0, t.as_ptr(), c.as_ptr(), 0x0000_0040); // MB_OK | MB_ICONINFORMATION
    }
}
