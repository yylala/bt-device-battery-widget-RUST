//! 设备名清洗、编码解码与设备类型分类（对应 bt_provider.py 中的工具函数）。

use std::sync::OnceLock;

use encoding_rs::GBK;
use regex::Regex;

use crate::model::DeviceKind;

fn braced_guid_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\{[0-9A-Fa-f-]+\}").unwrap())
}

fn service_suffix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)\s*(?:[\(\[\-–—]\s*)?(?:hands[ -]?free(?:\s+ag)?(?:\s+audio)?|avrcp\s+transport|a2dp|hfp|hsp|rfcomm|stereo|service|免提(?:音频)?|立体声(?:音频)?)(?:\s*[\)\]])?\s*$",
        )
        .unwrap()
    })
}

fn whitespace_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s+").unwrap())
}

const GENERIC_NAMES: &[&str] = &[
    "bluetooth device (rfcomm protocol tdi)",
    "microsoft bluetooth enumerator",
    "generic bluetooth adapter",
    "bluetooth device",
    "unknown device",
    "蓝牙设备",
    "蓝牙枚举器",
    "通用蓝牙适配器",
];

const NAME_ICON_RULES: &[(&str, &[&str])] = &[
    (
        "gamepad",
        &["xbox", "dualsense", "dualshock", "controller", "gamepad", "手柄"],
    ),
    (
        "watch",
        &["watch", "手表", "手环", "fitbit", "garmin", "band"],
    ),
    (
        "phone",
        &["iphone", "phone", "手机", "pixel", "galaxy s", "mate", "redmi", "oneplus"],
    ),
    (
        "headphones",
        &[
            "airpods", "buds", "earbud", "earphone", "headphone", "headset", "耳机", "wh-", "wf-",
            "qc", "quietcomfort", "beats", "soundcore", "liberty", "momentum",
        ],
    ),
    (
        "speaker",
        &[
            "speaker", "音箱", "soundlink", "wonderboom", "boom", "flip", "jbl", "marshall",
            "emberton",
        ],
    ),
    ("mouse", &["mouse", "鼠标", "mx master", "mx anywhere"]),
    (
        "keyboard",
        &[
            "keyboard", "键盘", "keychron", "k380", "k3", "mx keys", "magic keyboard",
        ],
    ),
];

fn usable(value: &str) -> bool {
    !value.is_empty() && !value.contains('\0') && value.chars().all(|c| (c as u32) >= 32)
}

fn decode_utf16_le_lossy(raw: &[u8]) -> String {
    let units: Vec<u16> = raw
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    char::decode_utf16(units.into_iter())
        .filter_map(|r| r.ok())
        .collect()
}

fn trim_nul_space(s: &str) -> String {
    s.trim_matches('\0').trim().to_string()
}

/// 对应 Python 的 _decode_bluetooth_name：字符串原样清洗，字节按 UTF-16LE / UTF-8 / GBK / latin-1 依次尝试。
pub fn decode_bluetooth_name(raw: Option<RawName>) -> String {
    match raw {
        None => String::new(),
        Some(RawName::Text(s)) => trim_nul_space(&s),
        Some(RawName::Bytes(raw)) => decode_bluetooth_name_bytes(&raw),
    }
}

#[derive(Clone, Debug)]
pub enum RawName {
    Text(String),
    Bytes(Vec<u8>),
}

pub fn decode_bluetooth_name_bytes(raw: &[u8]) -> String {
    if raw.is_empty() {
        return String::new();
    }
    // UTF-16LE 的 Registry 名字通常以双 NUL 结尾；普通 UTF-8/ANSI 名字只有一个尾部 NUL
    if raw.len() >= 4 && raw.len() % 2 == 0 && raw.ends_with(&[0, 0]) {
        let s = trim_nul_space(&decode_utf16_le_lossy(raw));
        if usable(&s) {
            return s;
        }
    }
    // UTF-8
    if let Ok(s) = std::str::from_utf8(raw) {
        let s = trim_nul_space(s);
        if usable(&s) {
            return s;
        }
    }
    // GBK
    let (decoded, _, had_errors) = GBK.decode(raw);
    if !had_errors {
        let s = trim_nul_space(&decoded);
        if usable(&s) {
            return s;
        }
    }
    if raw.len() % 2 == 0 {
        let s = trim_nul_space(&decode_utf16_le_lossy(raw));
        if usable(&s) {
            return s;
        }
    }
    let s: String = raw.iter().map(|&b| b as char).collect();
    let s = trim_nul_space(&s);
    if usable(&s) {
        return s;
    }
    String::new()
}

pub fn clean_service_name(name: &str) -> String {
    let n = whitespace_re()
        .replace_all(name, " ")
        .trim()
        .to_string();
    if n.is_empty() {
        return String::new();
    }
    let mut n = n;
    for _ in 0..4 {
        let new = service_suffix_re()
            .replace(&n, "")
            .trim_matches(|c| c == ' ' || c == '-' || c == '–' || c == '—')
            .to_string();
        if new.is_empty() || new == n || new.chars().count() < 2 {
            break;
        }
        n = new;
    }
    n.trim_matches(|c| c == ' ' || c == '-' || c == '–' || c == '—')
        .to_string()
}

pub fn is_generic_name(name: &str) -> bool {
    let n = name.trim().to_lowercase();
    if n.is_empty() {
        return true;
    }
    if GENERIC_NAMES.contains(&n.as_str()) {
        return true;
    }
    ["protocol tdi", "bluetooth enumerator", "蓝牙枚举器"]
        .iter()
        .any(|bad| n.contains(bad))
}

fn kind_from_str(s: &str) -> DeviceKind {
    match s {
        "headphones" => DeviceKind::Headphones,
        "mouse" => DeviceKind::Mouse,
        "keyboard" => DeviceKind::Keyboard,
        "phone" => DeviceKind::Phone,
        "watch" => DeviceKind::Watch,
        "speaker" => DeviceKind::Speaker,
        "gamepad" => DeviceKind::Gamepad,
        _ => DeviceKind::Generic,
    }
}

pub fn classify_by_cod(cod: u32) -> DeviceKind {
    let major = (cod >> 8) & 0x1F;
    let minor = (cod >> 2) & 0x3F;
    match major {
        0x04 => {
            // Audio / Video
            if matches!(minor, 0x05 | 0x08 | 0x09 | 0x0A | 0x0F) {
                DeviceKind::Speaker
            } else if minor == 0x12 {
                DeviceKind::Gamepad
            } else {
                DeviceKind::Headphones
            }
        }
        0x05 => match minor {
            0x01 | 0x03 => DeviceKind::Keyboard,
            0x02 => DeviceKind::Mouse,
            0x04 | 0x05 => DeviceKind::Gamepad,
            _ => DeviceKind::Generic,
        },
        0x02 => DeviceKind::Phone,
        0x07 => DeviceKind::Watch,
        0x08 => DeviceKind::Gamepad,
        0x09 => DeviceKind::Watch,
        _ => DeviceKind::Generic,
    }
}

/// 优先用 Bluetooth Class of Device 判断设备类型，失败再按名称猜。
pub fn classify_device(name: &str, cod: Option<u32>) -> DeviceKind {
    if let Some(c) = cod {
        if c != 0 {
            let kind = classify_by_cod(c);
            if kind != DeviceKind::Generic {
                return kind;
            }
        }
    }
    let n = name.to_lowercase();
    for (kind, words) in NAME_ICON_RULES {
        if words.iter().any(|w| n.contains(w)) {
            return kind_from_str(kind);
        }
    }
    DeviceKind::Generic
}

/// 同一设备可能有多个节点上报电量（例如左右耳）。
/// 取其中较低值更接近真实剩余电量；但 0 常常是辅助节点未上报时的占位值，存在正值时忽略 0。
pub fn aggregate_battery(values: &[i32]) -> Option<i32> {
    if values.is_empty() {
        return None;
    }
    let positive: Vec<i32> = values.iter().copied().filter(|&v| v > 0).collect();
    if positive.is_empty() {
        Some(0)
    } else {
        positive.into_iter().min()
    }
}

/// 从 InstanceId 中提取 12 位十六进制 MAC（去重、大写，排除全 0）。
/// 等价于 Python 的 `(?<![0-9A-Fa-f])([0-9A-Fa-f]{12})(?![0-9A-Fa-f])`：
/// 找出所有长度恰好为 12 的连续十六进制片段。
pub fn extract_macs(iid: &str) -> Vec<String> {
    let cleaned = braced_guid_re().replace_all(iid, "");
    let bytes = cleaned.as_bytes();
    let mut macs: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_hexdigit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_hexdigit() {
                i += 1;
            }
            if i - start == 12 {
                let mac = cleaned[start..i].to_uppercase();
                if mac != "000000000000" && !macs.contains(&mac) {
                    macs.push(mac);
                }
            }
        } else {
            i += 1;
        }
    }
    macs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_service_names() {
        assert_eq!(clean_service_name("WH-1000XM4 Hands-Free AG Audio"), "WH-1000XM4");
        assert_eq!(clean_service_name("AirPods Pro - Stereo"), "AirPods Pro");
        assert_eq!(clean_service_name("Galaxy Buds2 免提音频"), "Galaxy Buds2");
        assert_eq!(clean_service_name("  Bluetooth   Device  "), "Bluetooth Device");
    }

    #[test]
    fn generic_names() {
        assert!(is_generic_name("Bluetooth Device (RFCOMM Protocol TDI)"));
        assert!(is_generic_name("Bluetooth Device"));
        assert!(!is_generic_name("小米音箱"));
    }

    #[test]
    fn decode_names() {
        assert_eq!(
            decode_bluetooth_name(Some(RawName::Text("Galaxy Buds\0".into()))),
            "Galaxy Buds"
        );
        assert_eq!(decode_bluetooth_name_bytes(b"AirPods Pro\0"), "AirPods Pro");
        let gbk = GBK.encode("蓝牙耳机\0").0.into_owned();
        assert_eq!(decode_bluetooth_name_bytes(&gbk), "蓝牙耳机");
        let utf16: Vec<u8> = "Xbox\0".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        assert_eq!(decode_bluetooth_name_bytes(&utf16), "Xbox");
    }

    #[test]
    fn classify_devices() {
        assert_eq!(classify_device("WH-1000XM4", None), DeviceKind::Headphones);
        assert_eq!(classify_device("Unknown", Some(0x240404)), DeviceKind::Headphones);
        assert_eq!(classify_device("Descriptor", Some(0x000580)), DeviceKind::Generic);
        assert_eq!(classify_device("Magic Mouse", None), DeviceKind::Mouse);
        assert_eq!(classify_device("Bluetooth Device", None), DeviceKind::Generic);
        assert_eq!(classify_by_cod(0x240414), DeviceKind::Speaker);
        assert_eq!(classify_by_cod(0x000508), DeviceKind::Mouse);
        assert_eq!(classify_by_cod(0x000580), DeviceKind::Generic);
    }

    #[test]
    fn aggregate() {
        assert_eq!(aggregate_battery(&[0, 80, 60]), Some(60));
        assert_eq!(aggregate_battery(&[0, 0]), Some(0));
        assert_eq!(aggregate_battery(&[]), None);
    }

    #[test]
    fn macs() {
        let iid = r"BTHENUM\{0000110b-0000-1000-8000-00805f9b34fb}_VID&0001000b_PID&1234\7&1a2b3c4d&0&AABBCCDDEEFF_C00000000";
        assert_eq!(extract_macs(iid), vec!["AABBCCDDEEFF".to_string()]);
    }
}
