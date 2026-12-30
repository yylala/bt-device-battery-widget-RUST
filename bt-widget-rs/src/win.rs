//! 少量 Win32 基础类型与动态加载辅助。

#![allow(dead_code)]

use std::ffi::c_void;

pub type Handle = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SystemTime {
    pub year: u16,
    pub month: u16,
    pub day_of_week: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub milliseconds: u16,
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

#[link(name = "kernel32")]
extern "system" {
    pub fn LoadLibraryW(name: *const u16) -> *mut c_void;
    pub fn GetProcAddress(module: *mut c_void, name: *const u8) -> *const c_void;
    pub fn GetLastError() -> u32;
    pub fn GetLocalTime(st: *mut SystemTime);
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        attrs: *const c_void,
        disposition: u32,
        flags: u32,
        template: *mut c_void,
    ) -> *mut c_void;
    fn GetFileSizeEx(file: *mut c_void, size: *mut i64) -> i32;
    fn CreateFileMappingW(
        file: *mut c_void,
        attrs: *const c_void,
        protect: u32,
        max_high: u32,
        max_low: u32,
        name: *const u16,
    ) -> *mut c_void;
    fn MapViewOfFile(
        mapping: *mut c_void,
        access: u32,
        off_high: u32,
        off_low: u32,
        bytes_to_map: usize,
    ) -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn GetCurrentProcess() -> *mut c_void;
    fn SetProcessWorkingSetSize(
        process: *mut c_void,
        min_working_set_size: usize,
        max_working_set_size: usize,
    ) -> i32;
}

/// 请求系统把本进程的工作集裁剪到最小（页面换出到备用列表/页面文件）。
/// 适合开机常驻、大部分时间不活跃的小工具，可显著降低任务管理器里显示的内存占用。
pub fn trim_working_set() {
    unsafe {
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// 以只读方式把文件映射进内存并返回 `'static` 切片。
/// 字体文件这样映射后是文件页（共享页），不会像 Vec 读取那样占用大量进程私有内存。
/// 映射在进程生命周期内不解除（仅用于常驻字体等只读资源）。
pub fn map_file_readonly(path: &str) -> Option<&'static [u8]> {
    const GENERIC_READ: u32 = 0x8000_0000;
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    const OPEN_EXISTING: u32 = 3;
    const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
    const PAGE_READONLY: u32 = 0x02;
    const FILE_MAP_READ: u32 = 0x0004;
    let invalid = (-1isize) as *mut c_void;
    unsafe {
        let w = wide(path);
        let h = CreateFileW(
            w.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        );
        if h.is_null() || h == invalid {
            return None;
        }
        let mut size: i64 = 0;
        if GetFileSizeEx(h, &mut size) == 0 || size <= 0 {
            CloseHandle(h);
            return None;
        }
        let mapping = CreateFileMappingW(
            h,
            std::ptr::null(),
            PAGE_READONLY,
            0,
            0,
            std::ptr::null(),
        );
        if mapping.is_null() {
            CloseHandle(h);
            return None;
        }
        let ptr = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
        if ptr.is_null() {
            CloseHandle(mapping);
            CloseHandle(h);
            return None;
        }
        // 文件句柄/mapping 故意保持打开，随进程结束释放
        let slice: &'static [u8] = std::slice::from_raw_parts(ptr as *const u8, size as usize);
        let leaked: &'static &'static [u8] = Box::leak(Box::new(slice));
        Some(*leaked)
    }
}

pub struct Dll(pub *mut c_void);

// 动态库句柄只在本进程内使用，不涉及跨线程释放。
unsafe impl Send for Dll {}
unsafe impl Sync for Dll {}

impl Dll {
    pub fn load(name: &str) -> Option<Dll> {
        let w = wide(name);
        let h = unsafe { LoadLibraryW(w.as_ptr()) };
        if h.is_null() {
            None
        } else {
            Some(Dll(h))
        }
    }

    /// 按函数名解析符号；调用方负责保证签名与真实函数一致。
    pub unsafe fn sym<T: Copy>(&self, name: &str) -> Option<T> {
        let mut c = name.as_bytes().to_vec();
        c.push(0);
        let p = GetProcAddress(self.0, c.as_ptr());
        if p.is_null() {
            return None;
        }
        Some(std::mem::transmute_copy(&p))
    }
}

pub fn local_time() -> SystemTime {
    let mut st = SystemTime::default();
    unsafe { GetLocalTime(&mut st) };
    st
}
