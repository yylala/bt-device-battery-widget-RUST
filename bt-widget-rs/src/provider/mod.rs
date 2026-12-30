//! 通过 Windows SetupAPI 读取系统缓存的蓝牙设备电量。
//!
//! Windows 会把蓝牙设备通过 GATT Battery Service / HFP 等方式上报的电量缓存到
//! PnP 设备属性 {104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2。本模块直接读取该缓存，
//! 与 Windows 设置里显示的电量一致，不建立蓝牙连接，因此资源占用极低。

pub mod classify;

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;

use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, REG_EXPAND_SZ, REG_SZ};
use winreg::RegKey;

use crate::model::{BtDevice, DeviceKind};
use crate::win::{from_wide, wide, Dll, Handle, SystemTime};
use classify::{
    aggregate_battery, classify_device, clean_service_name, decode_bluetooth_name,
    decode_bluetooth_name_bytes, extract_macs, is_generic_name, RawName,
};

const DEVPROP_TYPE_EMPTY: u32 = 0x00000000;
const DEVPROP_TYPE_BYTE: u32 = 0x00000003;
const DEVPROP_TYPE_INT16: u32 = 0x00000004;
const DEVPROP_TYPE_UINT16: u32 = 0x00000005;
const DEVPROP_TYPE_INT32: u32 = 0x00000006;
const DEVPROP_TYPE_UINT32: u32 = 0x00000007;
const DEVPROP_TYPE_GUID: u32 = 0x0000000D;
const DEVPROP_TYPE_STRING: u32 = 0x00000012;
const DIGCF_PRESENT: u32 = 0x00000002;
const DIGCF_ALLCLASSES: u32 = 0x00000004;
const SPDRP_DEVICEDESC: u32 = 0x00000000;
const SPDRP_FRIENDLYNAME: u32 = 0x0000000C;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_NO_MORE_ITEMS: u32 = 259;

const ZERO_GUID: &str = "00000000-0000-0000-0000-000000000000";

use crate::win::GetLastError;

// ======================================================================
// Win32 结构体 / 属性键
// ======================================================================

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct DevPropKey {
    fmtid: Guid,
    pid: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SpDevinfoData {
    cb_size: u32,
    class_guid: Guid,
    dev_inst: u32,
    reserved: usize,
}

impl SpDevinfoData {
    fn new() -> Self {
        Self {
            cb_size: std::mem::size_of::<Self>() as u32,
            class_guid: Guid::default(),
            dev_inst: 0,
            reserved: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct BtAddress {
    ull_long: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct BtDeviceInfo {
    dw_size: u32,
    address: BtAddress,
    class_of_device: u32,
    connected: i32,
    remembered: i32,
    authenticated: i32,
    last_seen: SystemTime,
    last_used: SystemTime,
    name: [u16; 248],
}

#[repr(C)]
struct BtSearchParams {
    dw_size: u32,
    return_authenticated: i32,
    return_remembered: i32,
    return_unknown: i32,
    return_connected: i32,
    issue_inquiry: i32,
    timeout_multiplier: u8,
    h_radio: *mut c_void,
}

const DEVPKEY_DEVICE_CONTAINER_ID: DevPropKey = DevPropKey {
    fmtid: Guid {
        data1: 0x8C7ED206,
        data2: 0x3F8A,
        data3: 0x4827,
        data4: [0xB3, 0xAB, 0xAE, 0x9E, 0x1F, 0xAE, 0xFC, 0x6C],
    },
    pid: 2,
};

const DEVPKEY_BLUETOOTH_BATTERY: DevPropKey = DevPropKey {
    fmtid: Guid {
        data1: 0x104EA319,
        data2: 0x6EE2,
        data3: 0x4701,
        data4: [0xBD, 0x47, 0x8D, 0xDB, 0xF4, 0x25, 0xBB, 0xE5],
    },
    pid: 2,
};

fn guid_to_string(g: &Guid) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        g.data4[2],
        g.data4[3],
        g.data4[4],
        g.data4[5],
        g.data4[6],
        g.data4[7]
    )
}

fn guid_from_bytes_le(raw: &[u8]) -> Option<Guid> {
    if raw.len() < 16 {
        return None;
    }
    Some(Guid {
        data1: u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]),
        data2: u16::from_le_bytes([raw[4], raw[5]]),
        data3: u16::from_le_bytes([raw[6], raw[7]]),
        data4: [raw[8], raw[9], raw[10], raw[11], raw[12], raw[13], raw[14], raw[15]],
    })
}

fn decode_utf16_z(raw: &[u8]) -> String {
    let units: Vec<u16> = raw
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    from_wide(&units)
}

// ======================================================================
// 动态加载的 Win32 API
// ======================================================================

#[derive(Clone, Copy)]
struct SetupApi {
    get_class_devs: unsafe extern "system" fn(*const Guid, *const u16, *mut c_void, u32) -> Handle,
    enum_device_info: unsafe extern "system" fn(Handle, u32, *mut SpDevinfoData) -> i32,
    destroy_device_info_list: unsafe extern "system" fn(Handle) -> i32,
    get_instance_id: unsafe extern "system" fn(Handle, *const SpDevinfoData, *mut u16, u32, *mut u32) -> i32,
    get_device_property: unsafe extern "system" fn(
        Handle,
        *const SpDevinfoData,
        *const DevPropKey,
        *mut u32,
        *mut c_void,
        u32,
        *mut u32,
        u32,
    ) -> i32,
    get_registry_property: unsafe extern "system" fn(
        Handle,
        *const SpDevinfoData,
        u32,
        *mut u32,
        *mut c_void,
        u32,
        *mut u32,
    ) -> i32,
}

impl SetupApi {
    fn load() -> Option<Self> {
        let dll = Dll::load("setupapi.dll")?;
        unsafe {
            Some(Self {
                get_class_devs: dll.sym("SetupDiGetClassDevsW")?,
                enum_device_info: dll.sym("SetupDiEnumDeviceInfo")?,
                destroy_device_info_list: dll.sym("SetupDiDestroyDeviceInfoList")?,
                get_instance_id: dll.sym("SetupDiGetDeviceInstanceIdW")?,
                get_device_property: dll.sym("SetupDiGetDevicePropertyW")?,
                get_registry_property: dll.sym("SetupDiGetDeviceRegistryPropertyW")?,
            })
        }
    }
}

#[derive(Clone, Copy)]
struct BluetoothApi {
    find_first: unsafe extern "system" fn(*const BtSearchParams, *mut BtDeviceInfo) -> Handle,
    find_next: unsafe extern "system" fn(Handle, *mut BtDeviceInfo) -> i32,
    find_close: unsafe extern "system" fn(Handle) -> i32,
}

impl BluetoothApi {
    fn load() -> Option<Self> {
        let dll = Dll::load("BluetoothApis.dll")?;
        unsafe {
            Some(Self {
                find_first: dll.sym("BluetoothFindFirstDevice")?,
                find_next: dll.sym("BluetoothFindNextDevice")?,
                find_close: dll.sym("BluetoothFindDeviceClose")?,
            })
        }
    }
}

enum PropValue {
    Int(i64),
    Text(String),
    Guid(String),
    Raw(Vec<u8>),
}

type Prop = (u32, PropValue);

// ======================================================================
// 中间数据结构
// ======================================================================

#[derive(Clone)]
struct Node {
    instance_id: String,
    container_id: String,
    data: SpDevinfoData,
    friendly: String,
    battery: Option<i32>,
}

#[derive(Default)]
struct Group {
    iids: Vec<String>,
    names: Vec<String>,
    batteries: Vec<i32>,
}

struct BtApiDevice {
    mac: String,
    name: String,
    cod: u32,
    connected: bool,
    remembered: bool,
}

// ======================================================================
// 读取器
// ======================================================================

/// 通过 SetupAPI 读取 Windows 缓存的蓝牙设备电量。
///
/// `refresh()` 只应在同一个工作线程中调用；`invalidate()` 用于在设备增删后
/// 清空 container / 名称缓存。
pub struct BluetoothBatteryProvider {
    pub available: bool,
    pub last_error: String,
    setup: Option<SetupApi>,
    bth: Option<BluetoothApi>,
    paired_names: HashMap<String, String>,
    paired_cod: HashMap<String, u32>,
    paired_macs: Vec<String>,
    paired_loaded: bool,
    container_cache: HashMap<String, String>,
    name_cache: HashMap<String, String>,
}

impl BluetoothBatteryProvider {
    pub fn new() -> Self {
        let mut p = Self {
            available: false,
            last_error: String::new(),
            setup: None,
            bth: None,
            paired_names: HashMap::new(),
            paired_cod: HashMap::new(),
            paired_macs: Vec::new(),
            paired_loaded: false,
            container_cache: HashMap::new(),
            name_cache: HashMap::new(),
        };
        match SetupApi::load() {
            Some(api) => {
                p.setup = Some(api);
                p.bth = BluetoothApi::load();
                if p.bth.is_none() {
                    log::debug!("BluetoothApis.dll 不可用，连接状态退回 PnP");
                }
                p.available = true;
            }
            None => {
                p.last_error = "初始化蓝牙查询失败：无法加载 setupapi.dll".to_string();
                log::error!("{}", p.last_error);
            }
        }
        p
    }

    pub fn invalidate(&mut self) {
        self.paired_names.clear();
        self.paired_cod.clear();
        self.paired_macs.clear();
        self.paired_loaded = false;
        self.container_cache.clear();
        self.name_cache.clear();
    }

    // ---------- SetupAPI 属性读取 ----------

    unsafe fn get_prop(&self, api: &SetupApi, h: Handle, data: &SpDevinfoData, pk: &DevPropKey) -> Option<Prop> {
        let mut typ: u32 = 0;
        let mut size: u32 = 0;
        let mut buf = vec![0u8; 1024];
        let mut ok = (api.get_device_property)(
            h,
            data,
            pk,
            &mut typ,
            buf.as_mut_ptr() as *mut c_void,
            buf.len() as u32,
            &mut size,
            0,
        );
        if ok == 0 && GetLastError() == ERROR_INSUFFICIENT_BUFFER && size as usize > buf.len() {
            buf = vec![0u8; size as usize];
            ok = (api.get_device_property)(
                h,
                data,
                pk,
                &mut typ,
                buf.as_mut_ptr() as *mut c_void,
                buf.len() as u32,
                &mut size,
                0,
            );
        }
        if ok == 0 {
            return None;
        }
        let len = (size as usize).min(buf.len());
        let raw = &buf[..len];
        let t = typ;
        match t {
            DEVPROP_TYPE_EMPTY => None,
            DEVPROP_TYPE_BYTE if !raw.is_empty() => Some((t, PropValue::Int(raw[0] as i64))),
            DEVPROP_TYPE_INT16 if raw.len() >= 2 => {
                Some((t, PropValue::Int(i16::from_le_bytes([raw[0], raw[1]]) as i64)))
            }
            DEVPROP_TYPE_UINT16 if raw.len() >= 2 => {
                Some((t, PropValue::Int(u16::from_le_bytes([raw[0], raw[1]]) as i64)))
            }
            DEVPROP_TYPE_INT32 if raw.len() >= 4 => Some((
                t,
                PropValue::Int(i32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as i64),
            )),
            DEVPROP_TYPE_UINT32 if raw.len() >= 4 => Some((
                t,
                PropValue::Int(u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as i64),
            )),
            DEVPROP_TYPE_STRING => {
                let s = decode_utf16_z(raw).trim_end_matches('\0').to_string();
                Some((t, PropValue::Text(s)))
            }
            DEVPROP_TYPE_GUID => {
                let g = guid_from_bytes_le(raw)?;
                Some((t, PropValue::Guid(guid_to_string(&g))))
            }
            _ => Some((t, PropValue::Raw(raw.to_vec()))),
        }
    }

    unsafe fn get_battery(&self, api: &SetupApi, h: Handle, data: &SpDevinfoData) -> Option<i32> {
        let (typ, value) = self.get_prop(api, h, data, &DEVPKEY_BLUETOOTH_BATTERY)?;
        let v: i64 = match value {
            PropValue::Text(s) => match s.trim().parse::<i64>() {
                Ok(n) => n,
                Err(_) => return None,
            },
            PropValue::Int(n) => n,
            _ => return None,
        };
        let _ = typ;
        if (0..=100).contains(&v) {
            Some(v as i32)
        } else {
            None
        }
    }

    unsafe fn get_container_id(&self, api: &SetupApi, h: Handle, data: &SpDevinfoData) -> String {
        match self.get_prop(api, h, data, &DEVPKEY_DEVICE_CONTAINER_ID) {
            Some((_, PropValue::Guid(s))) => s.trim().to_lowercase(),
            _ => String::new(),
        }
    }

    unsafe fn get_instance_id(&self, api: &SetupApi, h: Handle, data: &SpDevinfoData) -> String {
        let mut buf = vec![0u16; 512];
        let mut need: u32 = 0;
        if (api.get_instance_id)(h, data, buf.as_mut_ptr(), buf.len() as u32, &mut need) != 0 {
            return from_wide(&buf);
        }
        if need as usize > buf.len() {
            buf = vec![0u16; need as usize + 1];
            if (api.get_instance_id)(h, data, buf.as_mut_ptr(), buf.len() as u32, &mut need) != 0 {
                return from_wide(&buf);
            }
        }
        String::new()
    }

    unsafe fn get_registry_name(&self, api: &SetupApi, h: Handle, data: &SpDevinfoData, prop: u32) -> String {
        let mut typ: u32 = 0;
        let mut size: u32 = 0;
        let mut buf = vec![0u16; 1024];
        let ok = (api.get_registry_property)(
            h,
            data,
            prop,
            &mut typ,
            buf.as_mut_ptr() as *mut c_void,
            (buf.len() * 2) as u32,
            &mut size,
        );
        if ok == 0 {
            return String::new();
        }
        from_wide(&buf).trim().to_string()
    }

    unsafe fn container_for(&mut self, api: &SetupApi, h: Handle, data: &SpDevinfoData, iid: &str) -> String {
        if let Some(cached) = self.container_cache.get(iid) {
            return cached.clone();
        }
        let container = self.get_container_id(api, h, data);
        self.container_cache.insert(iid.to_string(), container.clone());
        container
    }

    unsafe fn name_for(&mut self, api: &SetupApi, h: Handle, data: &SpDevinfoData, iid: &str) -> String {
        if let Some(cached) = self.name_cache.get(iid) {
            return cached.clone();
        }
        let mut name = self.get_registry_name(api, h, data, SPDRP_FRIENDLYNAME);
        if name.is_empty() {
            name = self.get_registry_name(api, h, data, SPDRP_DEVICEDESC);
        }
        if !name.is_empty() {
            self.name_cache.insert(iid.to_string(), name.clone());
        }
        name
    }

    // ---------- 已配对设备名称（注册表） ----------

    fn load_paired_names(&mut self) {
        if self.paired_loaded {
            return;
        }
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        let root = match hklm.open_subkey_with_flags(
            r"SYSTEM\CurrentControlSet\Services\BTHPORT\Parameters\Devices",
            KEY_READ,
        ) {
            Ok(k) => k,
            Err(_) => return,
        };
        self.paired_loaded = true;
        for raw_mac_res in root.enum_keys() {
            let raw_mac = match raw_mac_res {
                Ok(n) => n,
                Err(_) => continue,
            };
            let mac = raw_mac.to_uppercase();
            if !self.paired_macs.contains(&mac) {
                self.paired_macs.push(mac.clone());
            }
            let sub = match root.open_subkey_with_flags(&raw_mac, KEY_READ) {
                Ok(k) => k,
                Err(_) => continue,
            };
            let mut values: HashMap<String, (winreg::enums::RegType, Vec<u8>)> = HashMap::new();
            for v in sub.enum_values().flatten() {
                values.insert(v.0.to_lowercase(), (v.1.vtype, v.1.bytes));
            }
            let mut name = String::new();
            for val_name in ["name", "devicename", "friendlyname"] {
                if let Some((vtype, bytes)) = values.get(val_name) {
                    let raw = if *vtype == REG_SZ || *vtype == REG_EXPAND_SZ {
                        RawName::Text(decode_utf16_z(bytes))
                    } else {
                        RawName::Bytes(bytes.clone())
                    };
                    let decoded = decode_bluetooth_name(Some(raw));
                    if !decoded.is_empty() && !is_generic_name(&decoded) {
                        name = decoded;
                        break;
                    }
                }
            }
            if let Some((_, bytes)) = values.get("cod") {
                if bytes.len() >= 4 {
                    let cod = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                    if cod > 0 {
                        self.paired_cod.insert(mac.clone(), cod);
                    }
                }
            }
            // 只在确实读到名字时缓存，避免一次失败把名称永久“污染”为空
            if !name.is_empty() {
                self.paired_names.insert(mac, name);
            }
        }
    }

    // ---------- 蓝牙 API：连接状态 / 已配对列表 ----------

    /// 通过 BluetoothApis.dll 枚举已配对/已连接设备。
    /// 返回 None 表示 API 不可用或调用失败，调用方应退回 PnP + 注册表判断。
    fn enumerate_bluetooth_devices(&self) -> Option<Vec<BtApiDevice>> {
        let api = self.bth.as_ref()?;
        unsafe {
            let mut params: BtSearchParams = std::mem::zeroed();
            params.dw_size = std::mem::size_of::<BtSearchParams>() as u32;
            params.return_authenticated = 1;
            params.return_remembered = 1;
            params.return_unknown = 0;
            params.return_connected = 1;
            params.issue_inquiry = 0;
            params.timeout_multiplier = 0;
            params.h_radio = std::ptr::null_mut();

            let mut info: BtDeviceInfo = std::mem::zeroed();
            info.dw_size = std::mem::size_of::<BtDeviceInfo>() as u32;
            let handle = (api.find_first)(&params, &mut info);
            if handle.is_null() {
                let err = GetLastError();
                if err == ERROR_NO_MORE_ITEMS {
                    return Some(Vec::new());
                }
                log::debug!("BluetoothFindFirstDevice 失败：{}", err);
                return None;
            }
            let mut found = Vec::new();
            loop {
                let raw = info.address.ull_long & 0xFFFF_FFFF_FFFF;
                // ullLong 的十六进制文本正好是注册表/InstanceId 中的 MAC 顺序
                let mac = format!("{:012X}", raw);
                if mac != "000000000000" {
                    found.push(BtApiDevice {
                        mac,
                        name: from_wide(&info.name).trim().to_string(),
                        cod: info.class_of_device,
                        connected: info.connected != 0,
                        remembered: info.remembered != 0,
                    });
                }
                if (api.find_next)(handle, &mut info) == 0 {
                    break;
                }
            }
            (api.find_close)(handle);
            Some(found)
        }
    }

    /// 以蓝牙 API 的连接状态为准，PnP 只提供电量与备用名称。
    fn merge_api_devices(&self, api_devices: &[BtApiDevice], pnp_devices: &[BtDevice]) -> Vec<BtDevice> {
        let pnp_by_mac: HashMap<&str, &BtDevice> = pnp_devices
            .iter()
            .filter(|d| !d.address.is_empty())
            .map(|d| (d.address.as_str(), d))
            .collect();
        let api_macs: HashSet<&str> = api_devices.iter().map(|i| i.mac.as_str()).collect();
        let mut merged: Vec<BtDevice> = Vec::new();

        for item in api_devices {
            if !item.remembered && !item.connected {
                continue;
            }
            let pnp = pnp_by_mac.get(item.mac.as_str()).copied();
            let mut name = clean_service_name(&item.name);
            if name.is_empty() || is_generic_name(&name) {
                name = pnp.map(|p| p.name.clone()).unwrap_or_default();
            }
            if name.is_empty() || is_generic_name(&name) {
                name = clean_service_name(
                    self.paired_names.get(&item.mac).map(|s| s.as_str()).unwrap_or(""),
                );
            }
            if name.is_empty() || is_generic_name(&name) {
                name = "蓝牙设备".to_string();
            }
            let battery = match pnp {
                Some(p) if item.connected => p.battery,
                _ => None,
            };
            let cod = if item.cod != 0 {
                Some(item.cod)
            } else {
                self.paired_cod.get(&item.mac).copied()
            };
            let icon = classify_device(&name, cod);
            let key = format!("mac:{}", item.mac);
            let dev = BtDevice {
                key: key.clone(),
                name,
                battery,
                address: item.mac.clone(),
                icon,
                connected: item.connected,
            };
            if let Some(slot) = merged.iter_mut().find(|d| d.key == key) {
                *slot = dev;
            } else {
                merged.push(dev);
            }
        }

        // 蓝牙 API 覆盖不到的已连接设备（例如部分 BLE 设备）仍保留
        for d in pnp_devices {
            if !d.address.is_empty() && api_macs.contains(d.address.as_str()) {
                continue;
            }
            if d.address.is_empty() && d.battery.is_none() {
                continue;
            }
            if let Some(slot) = merged.iter_mut().find(|x| x.key == d.key) {
                *slot = d.clone();
            } else {
                merged.push(d.clone());
            }
        }
        merged
    }

    // ---------- 主流程 ----------

    pub fn refresh(&mut self) -> Result<Vec<BtDevice>, String> {
        let api = match self.setup {
            Some(a) if self.available => a,
            _ => {
                return Err(if self.last_error.is_empty() {
                    "蓝牙查询不可用".to_string()
                } else {
                    self.last_error.clone()
                })
            }
        };
        self.load_paired_names();

        let invalid: Handle = (-1isize) as Handle;
        let h = unsafe {
            (api.get_class_devs)(
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut(),
                DIGCF_PRESENT | DIGCF_ALLCLASSES,
            )
        };
        if h.is_null() || h == invalid {
            return Err("无法枚举系统蓝牙设备".to_string());
        }

        let mut nodes: Vec<Node> = Vec::new();
        let mut bt_containers: HashSet<String> = HashSet::new();
        unsafe {
            let mut data = SpDevinfoData::new();
            let mut index: u32 = 0;
            while (api.enum_device_info)(h, index, &mut data) != 0 {
                index += 1;
                let iid = self.get_instance_id(&api, h, &data);
                if iid.is_empty() {
                    continue;
                }
                let cid = self.container_for(&api, h, &data, &iid);
                nodes.push(Node {
                    instance_id: iid,
                    container_id: cid,
                    data,
                    friendly: String::new(),
                    battery: None,
                });
            }
            bt_containers = Self::bluetooth_containers(&nodes);
            if !bt_containers.is_empty() {
                for node in nodes.iter_mut() {
                    if bt_containers.contains(&node.container_id) {
                        node.friendly = self.name_for(&api, h, &node.data, &node.instance_id);
                        node.battery = self.get_battery(&api, h, &node.data);
                    }
                }
            }
            (api.destroy_device_info_list)(h);
        }

        let groups = if bt_containers.is_empty() {
            HashMap::new()
        } else {
            self.group_nodes(&nodes, &bt_containers)
        };
        let pnp_devices = self.build_devices(&groups);
        let devices = match self.enumerate_bluetooth_devices() {
            None => self.include_paired_devices(pnp_devices),
            Some(api_devices) => self.merge_api_devices(&api_devices, &pnp_devices),
        };
        let mut devices = devices;
        devices.sort_by(|a: &BtDevice, b: &BtDevice| {
            (a.connected, a.battery.is_none(), a.name.to_lowercase())
                .cmp(&(b.connected, b.battery.is_none(), b.name.to_lowercase()))
                .reverse()
        });
        // 上面整体 reverse 不符合预期，重新按 Python 的排序键排序
        devices.sort_by(|a, b| {
            (!a.connected, a.battery.is_none(), a.name.to_lowercase())
                .cmp(&(!b.connected, b.battery.is_none(), b.name.to_lowercase()))
        });
        Ok(devices)
    }

    fn bluetooth_containers(nodes: &[Node]) -> HashSet<String> {
        let mut containers = HashSet::new();
        for node in nodes {
            let upper = node.instance_id.to_uppercase();
            if node.container_id.is_empty() || node.container_id == ZERO_GUID {
                continue;
            }
            // 排除蓝牙适配器自身的 BTH\MS_* 服务节点，其余 BTH* 节点都算蓝牙设备
            if upper.starts_with("BTH") && !upper.starts_with("BTH\\MS_") {
                containers.insert(node.container_id.clone());
            }
        }
        containers
    }

    fn group_nodes(&self, nodes: &[Node], bt_containers: &HashSet<String>) -> HashMap<String, Group> {
        let mut groups: HashMap<String, Group> = HashMap::new();
        for node in nodes {
            if !bt_containers.contains(&node.container_id) {
                continue;
            }
            let g = groups.entry(node.container_id.clone()).or_default();
            g.iids.push(node.instance_id.clone());
            let cleaned = clean_service_name(&node.friendly);
            if !cleaned.is_empty() && !is_generic_name(&cleaned) {
                g.names.push(cleaned);
            }
            if let Some(b) = node.battery {
                g.batteries.push(b);
            }
        }
        groups
    }

    fn pick_mac(&self, iids: &[String]) -> String {
        let mut macs: Vec<String> = Vec::new();
        for iid in iids {
            for mac in extract_macs(iid) {
                if !macs.contains(&mac) {
                    macs.push(mac);
                }
            }
        }
        for cand in macs.iter().rev() {
            if self.paired_names.get(cand).map(|s| !s.is_empty()).unwrap_or(false) {
                return cand.clone();
            }
        }
        macs.last().cloned().unwrap_or_default()
    }

    fn build_devices(&self, groups: &HashMap<String, Group>) -> Vec<BtDevice> {
        let mut order: Vec<String> = Vec::new();
        let mut devices: HashMap<String, BtDevice> = HashMap::new();
        for (container, g) in groups {
            let mac = self.pick_mac(&g.iids);
            let reg_name = if !mac.is_empty() {
                clean_service_name(self.paired_names.get(&mac).map(|s| s.as_str()).unwrap_or(""))
            } else {
                String::new()
            };
            let friendly = if !g.names.is_empty() {
                g.names
                    .iter()
                    .min_by_key(|s| (s.chars().count(), s.to_lowercase()))
                    .cloned()
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let mut name = if !reg_name.is_empty() { reg_name } else { friendly };
            let battery = aggregate_battery(&g.batteries);
            if name.is_empty() && battery.is_none() {
                continue;
            }
            if name.is_empty() || is_generic_name(&name) {
                if battery.is_none() {
                    continue;
                }
                name = "蓝牙设备".to_string();
            }
            let key = if !mac.is_empty() {
                format!("mac:{}", mac)
            } else {
                format!("container:{}", container)
            };
            let cod = if !mac.is_empty() {
                self.paired_cod.get(&mac).copied()
            } else {
                None
            };
            let icon = classify_device(&name, cod);
            if let Some(existing) = devices.get_mut(&key) {
                // 极少数情况下不同 container 指向同一台设备，合并电量并保留较短的名字
                let mut vals = Vec::new();
                if let Some(v) = existing.battery {
                    vals.push(v);
                }
                if let Some(v) = battery {
                    vals.push(v);
                }
                let bat = aggregate_battery(&vals);
                if name.chars().count() < existing.name.chars().count() {
                    devices.insert(
                        key.clone(),
                        BtDevice {
                            key: key.clone(),
                            name,
                            battery: bat,
                            address: mac,
                            icon,
                            connected: true,
                        },
                    );
                } else if bat != existing.battery {
                    existing.battery = bat;
                }
                continue;
            }
            order.push(key.clone());
            devices.insert(
                key.clone(),
                BtDevice {
                    key,
                    name,
                    battery,
                    address: mac,
                    icon,
                    connected: true,
                },
            );
        }
        order
            .into_iter()
            .filter_map(|k| devices.remove(&k))
            .collect()
    }

    /// 把已配对但当前未连接的设备补成灰色（未连接）卡片。
    fn include_paired_devices(&self, devices: Vec<BtDevice>) -> Vec<BtDevice> {
        let known_macs: HashSet<String> = devices
            .iter()
            .filter(|d| !d.address.is_empty())
            .map(|d| d.address.clone())
            .collect();
        let mut result = devices;
        for mac in &self.paired_macs {
            if known_macs.contains(mac) {
                continue;
            }
            let mut name = clean_service_name(
                self.paired_names.get(mac).map(|s| s.as_str()).unwrap_or(""),
            );
            if name.is_empty() || is_generic_name(&name) {
                name = "蓝牙设备".to_string();
            }
            let cod = self.paired_cod.get(mac).copied();
            let icon = classify_device(&name, cod);
            result.push(BtDevice {
                key: format!("mac:{}", mac),
                name,
                battery: None,
                address: mac.clone(),
                icon,
                connected: false,
            });
        }
        result
    }
}

// 仅用于屏蔽未使用警告（decode_bluetooth_name_bytes 等工具函数保留给测试/后续扩展）
#[allow(dead_code)]
fn _keep_helpers() {
    let _ = decode_bluetooth_name_bytes(&[]);
    let _ = DeviceKind::Generic;
    let _ = wide("");
}
