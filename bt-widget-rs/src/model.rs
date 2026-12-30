//! 蓝牙设备数据模型。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceKind {
    Generic,
    Headphones,
    Mouse,
    Keyboard,
    Phone,
    Watch,
    Speaker,
    Gamepad,
}

impl DeviceKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            DeviceKind::Generic => "generic",
            DeviceKind::Headphones => "headphones",
            DeviceKind::Mouse => "mouse",
            DeviceKind::Keyboard => "keyboard",
            DeviceKind::Phone => "phone",
            DeviceKind::Watch => "watch",
            DeviceKind::Speaker => "speaker",
            DeviceKind::Gamepad => "gamepad",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BtDevice {
    pub key: String,
    pub name: String,
    pub battery: Option<i32>,
    pub address: String,
    pub icon: DeviceKind,
    pub connected: bool,
}

impl BtDevice {
    pub fn address_text(&self) -> String {
        if self.address.is_empty() {
            return "—".to_string();
        }
        let a = self.address.to_uppercase();
        if a.len() == 12 {
            let bytes: Vec<&str> = (0..12).step_by(2).map(|i| &a[i..i + 2]).collect();
            bytes.join(":")
        } else {
            a
        }
    }

    pub fn battery_text(&self) -> String {
        match self.battery {
            None => "—".to_string(),
            Some(b) => format!("{}%", b),
        }
    }
}
