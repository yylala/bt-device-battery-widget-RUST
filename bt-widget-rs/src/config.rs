//! 应用常量、设置读写、开机自启与日志。

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
use winreg::RegKey;

pub const APP_NAME: &str = "蓝牙电量";
pub const APP_ID: &str = "BluetoothBatteryWidget";
pub const APP_VERSION: &str = "1.1.2";

pub const DEFAULT_WINDOW_W: i32 = 360;
pub const DEFAULT_WINDOW_H: i32 = 116;
pub const MIN_WINDOW_W: i32 = 100;
pub const MIN_WINDOW_H: i32 = 100;
pub const CARD_GAP: f32 = 8.0;
pub const MAX_CARD: f32 = 104.0;
/// 卡片达到该尺寸时，常显设备名，而不是只在悬停时显示
pub const CARD_NAME_MIN: f32 = 96.0;

pub const DEFAULT_INTERVAL: i32 = 30;
pub const DEFAULT_THRESHOLD: i32 = 30;
pub const INTERVAL_PRESETS: [i32; 5] = [10, 30, 60, 120, 300];
pub const THRESHOLD_PRESETS: [i32; 5] = [10, 20, 30, 40, 50];
pub const HIDDEN_MIN_INTERVAL: i32 = 120;
pub const LOW_RECOVER_MARGIN: i32 = 5;

pub const SERVER_NAME: &str = "BluetoothBatteryWidget-v1";
pub const RUN_VALUE_NAME: &str = "BluetoothBatteryWidget";
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// 隐藏到托盘时把窗口移到该屏幕外坐标（winit 隐藏窗口会停止重绘派发）
pub const OFFSCREEN_POS: f32 = -30000.0;

/// 电量小于等于阈值即视为低电量（阈值 30 时，30% 也算低电量）。
pub fn is_low(battery: Option<i32>, threshold: i32) -> bool {
    matches!(battery, Some(b) if b <= threshold)
}

pub fn interval_text(seconds: i32) -> String {
    if seconds < 60 {
        format!("{} 秒", seconds)
    } else if seconds % 60 == 0 {
        format!("{} 分钟", seconds / 60)
    } else {
        format!("{} 分 {} 秒", seconds / 60, seconds % 60)
    }
}

pub fn snap_value(value: i32, presets: &[i32]) -> i32 {
    *presets
        .iter()
        .min_by_key(|&&p| (p - value).abs())
        .unwrap_or(&value)
}

pub fn settings_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let folder = base.join(APP_ID);
    let _ = fs::create_dir_all(&folder);
    folder
}

pub fn settings_path() -> PathBuf {
    settings_dir().join("settings.ini")
}

// ======================================================================
// 设置：与 Python 版的 settings.ini（QSettings IniFormat）兼容
// ======================================================================

#[derive(Clone, Debug)]
pub struct Settings {
    pub interval: i32,
    pub threshold: i32,
    pub always_on_top: bool,
    pub position_locked: bool,
    pub low_notifications: bool,
    pub show_unknown: bool,
    pub show_disconnected: bool,
    pub show_icons: bool,
    pub win_w: i32,
    pub win_h: i32,
    pub pos_x: Option<i32>,
    pub pos_y: Option<i32>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            interval: DEFAULT_INTERVAL,
            threshold: DEFAULT_THRESHOLD,
            always_on_top: true,
            position_locked: false,
            low_notifications: true,
            show_unknown: true,
            show_disconnected: true,
            show_icons: true,
            win_w: DEFAULT_WINDOW_W,
            win_h: DEFAULT_WINDOW_H,
            pos_x: None,
            pos_y: None,
        }
    }
}

fn parse_ini(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') || line.starts_with('[')
        {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let v = v.trim();
            // QSettings 偶尔会给含特殊字符的值加引号
            let v = if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
                &v[1..v.len() - 1]
            } else {
                v
            };
            out.push((k.trim().to_string(), v.to_string()));
        }
    }
    out
}

fn to_bool(v: &str, default: bool) -> bool {
    match v.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => true,
        "0" | "false" | "no" | "off" => false,
        _ => default,
    }
}

impl Settings {
    pub fn load() -> Self {
        let mut s = Settings::default();
        let path = settings_path();
        let text = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(_) => return s,
        };
        let map = parse_ini(&text);
        let get = |key: &str| -> Option<&str> {
            map.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
        };
        let get_int = |key: &str, def: i32, lo: i32, hi: i32| -> i32 {
            get(key)
                .and_then(|v| v.trim().parse::<i32>().ok())
                .unwrap_or(def)
                .clamp(lo, hi)
        };
        let get_bool = |key: &str, def: bool| -> bool {
            get(key).map(|v| to_bool(v, def)).unwrap_or(def)
        };

        s.interval = snap_value(get_int("interval", DEFAULT_INTERVAL, 5, 3600), &INTERVAL_PRESETS);
        s.threshold = snap_value(get_int("threshold", DEFAULT_THRESHOLD, 1, 99), &THRESHOLD_PRESETS);
        s.always_on_top = get_bool("always_on_top", true);
        s.position_locked = get_bool("position_locked", false);
        s.low_notifications = get_bool("low_notifications", true);
        s.show_unknown = get_bool("show_unknown", true);
        s.show_disconnected = get_bool("show_disconnected", true);
        s.show_icons = get_bool("show_icons", true);
        s.win_w = get_int("win_w", DEFAULT_WINDOW_W, MIN_WINDOW_W, 4000);
        s.win_h = get_int("win_h", DEFAULT_WINDOW_H, MIN_WINDOW_H, 3000);
        let px = get("pos_x").and_then(|v| v.trim().parse::<i32>().ok());
        let py = get("pos_y").and_then(|v| v.trim().parse::<i32>().ok());
        if px != Some(-100000) && py != Some(-100000) {
            s.pos_x = px;
            s.pos_y = py;
        }
        s
    }

    pub fn save(&self) {
        let b = |v: bool| if v { "true" } else { "false" };
        let mut text = String::new();
        text.push_str(&format!("interval={}\n", self.interval));
        text.push_str(&format!("threshold={}\n", self.threshold));
        text.push_str(&format!("always_on_top={}\n", b(self.always_on_top)));
        text.push_str(&format!("position_locked={}\n", b(self.position_locked)));
        text.push_str(&format!("low_notifications={}\n", b(self.low_notifications)));
        text.push_str(&format!("show_unknown={}\n", b(self.show_unknown)));
        text.push_str(&format!("show_disconnected={}\n", b(self.show_disconnected)));
        text.push_str(&format!("show_icons={}\n", b(self.show_icons)));
        text.push_str(&format!("win_w={}\n", self.win_w));
        text.push_str(&format!("win_h={}\n", self.win_h));
        if let Some(x) = self.pos_x {
            text.push_str(&format!("pos_x={}\n", x));
        }
        if let Some(y) = self.pos_y {
            text.push_str(&format!("pos_y={}\n", y));
        }
        let path = settings_path();
        let tmp = path.with_extension("ini.tmp");
        if fs::write(&tmp, text).is_ok() {
            if fs::rename(&tmp, &path).is_err() {
                let _ = fs::write(&path, fs::read_to_string(&tmp).unwrap_or_default());
                let _ = fs::remove_file(&tmp);
            }
        }
    }
}

// ======================================================================
// 开机自启
// ======================================================================

pub fn autostart_enabled() -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    match hkcu.open_subkey_with_flags(RUN_KEY, KEY_READ) {
        Ok(key) => key.get_value::<String, _>(RUN_VALUE_NAME).is_ok(),
        Err(_) => false,
    }
}

pub fn startup_command() -> String {
    match std::env::current_exe() {
        Ok(p) => format!("\"{}\"", p.display()),
        Err(_) => String::new(),
    }
}

pub fn set_autostart(enabled: bool) -> std::io::Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu.create_subkey(RUN_KEY)?;
    let _ = KEY_SET_VALUE;
    if enabled {
        key.set_value(RUN_VALUE_NAME, &startup_command())?;
    } else {
        match key.delete_value(RUN_VALUE_NAME) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

// ======================================================================
// 日志
// ======================================================================

struct FileLogger {
    file: Mutex<Option<fs::File>>,
}

impl log::Log for FileLogger {
    fn enabled(&self, _metadata: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let st = crate::win::local_time();
        let line = format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {} {}: {}\n",
            st.year,
            st.month,
            st.day,
            st.hour,
            st.minute,
            st.second,
            record.level(),
            record.target(),
            record.args()
        );
        if let Ok(mut guard) = self.file.lock() {
            if let Some(f) = guard.as_mut() {
                let _ = f.write_all(line.as_bytes());
                let _ = f.flush();
            }
        }
    }

    fn flush(&self) {
        if let Ok(mut guard) = self.file.lock() {
            if let Some(f) = guard.as_mut() {
                let _ = f.flush();
            }
        }
    }
}

struct LoggerGuard;

static LOGGER_GUARD: Mutex<Option<LoggerGuard>> = Mutex::new(None);

pub fn setup_logging() {
    let dir = settings_dir();
    let path = dir.join("app.log");
    // 简单轮转：超过 256KB 时改名备份一份
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > 256_000 {
            let backup = dir.join("app.log.1");
            let _ = fs::remove_file(&backup);
            let _ = fs::rename(&path, &backup);
        }
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .ok();
    let logger = FileLogger {
        file: Mutex::new(file),
    };
    if log::set_boxed_logger(Box::new(logger)).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    if let Ok(mut g) = LOGGER_GUARD.lock() {
        *g = Some(LoggerGuard);
    }
    log::info!("启动 {} v{}", APP_NAME, APP_VERSION);
}
