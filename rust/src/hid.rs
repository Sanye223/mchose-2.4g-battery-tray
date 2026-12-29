//! MCHOSE（迈从）2.4G / 有线设备的电量与 DPI 配置读取。
//!
//! 协议与 Python 版 mchose_hid.py 一致，但直接用 Win32 SetupAPI/HID API，
//! 不再依赖 hidapi 的 C 库：
//!   - 0x11 特征报告读电量：整包 XOR 0xFF，payload[9]=电量，payload[10]=充电状态
//!   - 0x12 长报文读写 DPI 配置：读命令 0x67，写命令 0x40，65 字节
//! 插线充电时无线链路会回垃圾包，所以仍采用候选放宽 + 快扫 + 深扫的策略。

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, HDEVINFO,
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetFeature, HidD_GetHidGuid,
    HidD_GetPreparsedData, HidD_GetProductString, HidD_SetFeature, HidP_GetCaps, HIDD_ATTRIBUTES,
    HIDP_CAPS, PHIDP_PREPARSED_DATA,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_IO_PENDING, ERROR_NO_MORE_ITEMS, GENERIC_READ, GENERIC_WRITE,
    HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

use crate::util;

pub const REPORT_LEN: usize = 65;
pub const CONFIG_USAGE_PAGE: u16 = 0xFF01;
const CMD_CONFIG_READ: u8 = 0x67;
const CMD_CONFIG_WRITE: u8 = 0x40;
const CMD_PROFILE_SELECT: u8 = 0x58;
pub const DPI_MIN: u16 = 100;
pub const DPI_MAX: u16 = 26000;
const READY_REPORTS: [u8; 3] = [0xE2, 0x1D, 0x13];
const HIDP_STATUS_SUCCESS: i32 = 0x0011_0000;

const KNOWN_IDS: &[(u16, u16)] = &[
    (0x5253, 0x1021), // MCHOSE A7 Pro（2.4G 接收器）
    (0x5253, 0x0010), // MCHOSE A7 Pro（插线 / 有线模式）
    (0x3837, 0x100A), // 2.4G 接收器
    (0x3837, 0x4018), // 有线
    (0xA8A5, 0x0001),
    (0xA8A4, 0x0001),
];
const KNOWN_VIDS: &[u16] = &[0x5253, 0x3837, 0xA8A5, 0xA8A4];

#[derive(Clone, Debug)]
pub struct DeviceInfo {
    pub path: Vec<u16>,
    pub vendor_id: u16,
    pub product_id: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub interface_number: Option<i32>,
    pub product_string: String,
}

impl DeviceInfo {
    pub fn describe(&self) -> &'static str {
        match (self.vendor_id, self.product_id) {
            (0x5253, 0x0010) => "有线（充电中）",
            (0x5253, 0x1021) => "2.4G 无线",
            (0x3837, 0x100A) => "2.4G 接收器",
            (0x3837, 0x4018) => "有线",
            _ => "迈从设备",
        }
    }
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct BatteryResult {
    pub ok: bool,
    pub percent: Option<u8>,
    pub charging: bool,
    pub charge_code: Option<u32>,
    pub status: String,
    pub device: String,
    pub mode: String,
    pub detail: String,
    pub raw: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DpiConfig {
    pub wired_rate: u8,
    pub wired_stage: u8,
    pub wireless_rate: u8,
    pub wireless_stage: u8,
    pub enabled: u8,
    pub dpi_x: [u16; 6],
    pub dpi_y: [u16; 6],
}

impl DpiConfig {
    /// 当前连接形态对应的档位索引；读数越界（>= 6）时返回 None。
    pub fn current_stage(&self, wired: bool) -> Option<u8> {
        let stage = if wired {
            self.wired_stage
        } else {
            self.wireless_stage
        };
        if stage < 6 {
            Some(stage)
        } else {
            None
        }
    }
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct ScanRow {
    pub mode: String,
    pub vid: String,
    pub pid: String,
    pub usage_page: String,
    pub interface: Option<i32>,
    pub product: String,
    pub percent: Option<u8>,
    pub status: String,
    pub raw: String,
}

fn hid_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn last_path() -> &'static Mutex<Option<Vec<u16>>> {
    static PATH: OnceLock<Mutex<Option<Vec<u16>>>> = OnceLock::new();
    PATH.get_or_init(|| Mutex::new(None))
}

fn get_last_path() -> Option<Vec<u16>> {
    last_path().lock().ok().and_then(|g| g.clone())
}

fn set_last_path(path: &[u16]) {
    if let Ok(mut g) = last_path().lock() {
        *g = Some(path.to_vec());
    }
}

fn xor_buf(buf: &[u8]) -> Vec<u8> {
    buf.iter().map(|b| b ^ 0xFF).collect()
}

fn hex_upper(buf: &[u8]) -> String {
    let mut out = String::with_capacity(buf.len() * 3);
    for (i, b) in buf.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(&format!("{:02X}", b));
    }
    out
}

fn interface_number_from_path(path: &str) -> Option<i32> {
    let lower = path.to_ascii_lowercase();
    let idx = lower.find("&mi_")?;
    let hex: String = lower[idx + 4..]
        .chars()
        .take_while(|c| c.is_ascii_hexdigit())
        .collect();
    if hex.is_empty() {
        None
    } else {
        i32::from_str_radix(&hex, 16).ok()
    }
}

struct DevHandle(HANDLE);

impl Drop for DevHandle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn open_path(path: &[u16], flags: u32) -> Option<DevHandle> {
    open_path_access(path, flags, GENERIC_READ | GENERIC_WRITE)
}

fn open_path_access(path: &[u16], flags: u32, access: u32) -> Option<DevHandle> {
    if path.is_empty() {
        return None;
    }
    let h = unsafe {
        CreateFileW(
            path.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL | flags,
            0,
        )
    };
    if h == INVALID_HANDLE_VALUE || h == 0 {
        None
    } else {
        Some(DevHandle(h))
    }
}

fn enumerate_devices() -> Vec<DeviceInfo> {
    let mut result = Vec::new();
    let debug = std::env::var_os("MCHOSE_HID_DEBUG").is_some();
    unsafe {
        let mut guid = std::mem::zeroed();
        HidD_GetHidGuid(&mut guid);
        let hdev: HDEVINFO =
            SetupDiGetClassDevsW(&guid, ptr::null(), 0, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if hdev == INVALID_HANDLE_VALUE || hdev == 0 {
            return result;
        }
        let mut index = 0u32;
        loop {
            let mut did: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
            did.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(hdev, ptr::null(), &guid, index, &mut did) == 0 {
                if GetLastError() == ERROR_NO_MORE_ITEMS {
                    break;
                }
                break;
            }
            index += 1;
            let mut needed = 0u32;
            SetupDiGetDeviceInterfaceDetailW(
                hdev,
                &did,
                ptr::null_mut(),
                0,
                &mut needed,
                ptr::null_mut(),
            );
            if needed == 0 {
                continue;
            }
            let words = (needed as usize).div_ceil(8);
            let mut storage: Vec<u64> = vec![0; words];
            let detail = storage.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(
                hdev,
                &did,
                detail,
                needed,
                &mut needed,
                ptr::null_mut(),
            ) == 0
            {
                continue;
            }
            let path_ptr = std::ptr::addr_of!((*detail).DevicePath) as *const u16;
            let mut plen = 0usize;
            while *path_ptr.add(plen) != 0 {
                plen += 1;
                if plen > 32_768 {
                    break;
                }
            }
            let mut path = std::slice::from_raw_parts(path_ptr, plen).to_vec();
            path.push(0); // CreateFileW 需要 NUL 结尾
            drop(storage);
            if debug {
                eprintln!("HID候选路径: {}", util::from_wide(&path));
            }
            // hidapi 在枚举时用 0 权限打开，避免因为鼠标/键盘接口被独占而漏掉候选。
            let Some(handle) = open_path_access(&path, 0, 0) else {
                if debug {
                    eprintln!("  打开失败: error={}", GetLastError());
                }
                continue;
            };
            let mut attr: HIDD_ATTRIBUTES = std::mem::zeroed();
            attr.Size = size_of::<HIDD_ATTRIBUTES>() as u32;
            if HidD_GetAttributes(handle.0, &mut attr) == 0 {
                if debug {
                    eprintln!("  HidD_GetAttributes 失败: error={}", GetLastError());
                }
                continue;
            }
            let mut usage_page = 0u16;
            let mut usage = 0u16;
            let mut pp: PHIDP_PREPARSED_DATA = 0;
            if HidD_GetPreparsedData(handle.0, &mut pp) != 0 {
                let mut caps: HIDP_CAPS = std::mem::zeroed();
                if HidP_GetCaps(pp, &mut caps) == HIDP_STATUS_SUCCESS {
                    usage_page = caps.UsagePage;
                    usage = caps.Usage;
                } else if debug {
                    eprintln!("  HidP_GetCaps 失败");
                }
                HidD_FreePreparsedData(pp);
            }
            let mut name_buf = [0u16; 128];
            let ok = HidD_GetProductString(
                handle.0,
                name_buf.as_mut_ptr() as *mut c_void,
                (name_buf.len() * 2) as u32,
            );
            let product_string = if ok != 0 {
                util::from_wide(&name_buf)
            } else {
                String::new()
            };
            let path_str = util::from_wide(&path);
            let interface_number = interface_number_from_path(&path_str);
            result.push(DeviceInfo {
                path,
                vendor_id: attr.VendorID,
                product_id: attr.ProductID,
                usage_page,
                usage,
                interface_number,
                product_string,
            });
        }
        SetupDiDestroyDeviceInfoList(hdev);
    }
    result
}

fn score(info: &DeviceInfo) -> i32 {
    let mut s = 0;
    if KNOWN_IDS.contains(&(info.vendor_id, info.product_id)) {
        s += 6;
    }
    if info.usage_page == CONFIG_USAGE_PAGE {
        s += 10;
    } else if info.usage_page >= 0xFF00 {
        s += 4;
    } else if info.usage_page == 0x0001 && (info.usage == 0x02 || info.usage == 0x06) {
        s += 1;
    } else {
        s -= 3;
    }
    s
}

pub fn list_candidates() -> Vec<DeviceInfo> {
    let mut out: Vec<DeviceInfo> = enumerate_devices()
        .into_iter()
        .filter(|d| {
            KNOWN_VIDS.contains(&d.vendor_id) || KNOWN_IDS.contains(&(d.vendor_id, d.product_id))
        })
        .collect();
    let last = get_last_path();
    out.sort_by_key(|d| {
        (
            -score(d),
            if last.as_ref() == Some(&d.path) { 0 } else { 1 },
        )
    });
    out
}

fn frame_battery() -> [u8; REPORT_LEN] {
    let mut cmd = [0u8; 20];
    cmd[0] = 0x06;
    let mut frame = [0u8; REPORT_LEN];
    frame[0] = 0x11;
    for (i, b) in xor_buf(&cmd).iter().enumerate() {
        frame[1 + i] = *b;
    }
    frame
}

fn cfg_frame(body: &[u8]) -> Vec<u8> {
    let mut frame = vec![0u8; REPORT_LEN.max(1 + body.len())];
    frame[0] = 0x12;
    for (i, b) in xor_buf(body).iter().enumerate() {
        if 1 + i < REPORT_LEN {
            frame[1 + i] = *b;
        }
    }
    frame.truncate(REPORT_LEN);
    frame
}

fn set_feature(handle: &DevHandle, buf: &[u8]) -> bool {
    unsafe { HidD_SetFeature(handle.0, buf.as_ptr() as *const c_void, buf.len() as u32) != 0 }
}

fn get_feature(handle: &DevHandle, report_id: u8) -> Option<[u8; REPORT_LEN]> {
    let mut buf = [0u8; REPORT_LEN];
    buf[0] = report_id;
    let ok =
        unsafe { HidD_GetFeature(handle.0, buf.as_mut_ptr() as *mut c_void, REPORT_LEN as u32) };
    if ok != 0 {
        Some(buf)
    } else {
        None
    }
}

fn wake_long_channel(handle: &DevHandle) {
    let mut frame = [0u8; REPORT_LEN];
    frame[0] = 0x11;
    let body = [CMD_PROFILE_SELECT, 0x00];
    for (i, b) in xor_buf(&body).iter().enumerate() {
        frame[1 + i] = *b;
    }
    let _ = set_feature(handle, &frame);
}

fn charge_text(code: u32) -> String {
    match code {
        0 => "未充电".to_string(),
        1 => "充电中".to_string(),
        2 => "已充满".to_string(),
        _ => format!("充电中（状态码 {code}）"),
    }
}

fn decode_payload(buf: &[u8]) -> Option<BatteryResult> {
    if buf.len() < 13 {
        return None;
    }
    let payload = &buf[2..];
    if payload.len() < 11 {
        return None;
    }
    let percent = payload[9];
    let charge = payload[10] as u32;
    if percent == 0 || percent > 100 {
        return None;
    }
    Some(BatteryResult {
        ok: true,
        percent: Some(percent),
        charging: charge == 1,
        charge_code: Some(charge),
        status: charge_text(charge),
        raw: hex_upper(buf),
        ..Default::default()
    })
}

fn decode_short(buf: &[u8]) -> Option<BatteryResult> {
    if buf.len() < 10 {
        return None;
    }
    let percent = buf[4];
    let charge = buf[3] as u32;
    if percent == 0 || percent > 100 {
        return None;
    }
    Some(BatteryResult {
        ok: true,
        percent: Some(percent),
        charging: charge != 0,
        charge_code: Some(charge),
        status: if charge != 0 {
            "充电中"
        } else {
            "未充电"
        }
        .to_string(),
        raw: hex_upper(buf),
        ..Default::default()
    })
}

fn decode_either(raw: &[u8]) -> Option<BatteryResult> {
    let flipped = xor_buf(raw);
    decode_payload(&flipped).or_else(|| decode_payload(raw))
}

struct EventHandle(HANDLE);

impl Drop for EventHandle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn decode_short_report(report: &[u8]) -> Option<BatteryResult> {
    for cand in [xor_buf(report), report.to_vec()] {
        if cand.len() >= 10 && READY_REPORTS.contains(&cand[0]) {
            if let Some(r) = decode_short(&cand) {
                return Some(r);
            }
        }
    }
    None
}

fn read_interrupt_fallback(path: &[u16], wait: f64, tries: u32) -> Option<BatteryResult> {
    let handle = open_path(path, FILE_FLAG_OVERLAPPED)?;
    let _ = set_feature(&handle, &frame_battery());
    let event = unsafe { CreateEventW(ptr::null(), 0, 0, ptr::null()) };
    if event == 0 {
        return None;
    }
    let _event = EventHandle(event);
    let deadline = Instant::now() + Duration::from_secs_f64((wait * tries as f64 * 0.7).max(0.25));
    while Instant::now() < deadline {
        let mut buf = [0u8; REPORT_LEN];
        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        ov.hEvent = event;
        let mut got = 0u32;
        let ok = unsafe {
            ReadFile(
                handle.0,
                buf.as_mut_ptr(),
                REPORT_LEN as u32,
                &mut got,
                &mut ov,
            )
        };
        if ok != 0 {
            if got > 0 {
                if let Some(r) = decode_short_report(&buf[..got as usize]) {
                    return Some(r);
                }
            }
            continue;
        }
        let err = unsafe { GetLastError() };
        if err != ERROR_IO_PENDING {
            break;
        }
        let w = unsafe { WaitForSingleObject(event, 120) };
        if w == WAIT_OBJECT_0 {
            let mut n = 0u32;
            let ok2 = unsafe { GetOverlappedResult(handle.0, &ov, &mut n, 0) };
            if ok2 != 0 && n > 0 {
                if let Some(r) = decode_short_report(&buf[..n as usize]) {
                    return Some(r);
                }
            }
        } else {
            unsafe {
                CancelIoEx(handle.0, &ov);
                WaitForSingleObject(event, 30);
            }
        }
    }
    None
}

fn probe(info: &DeviceInfo, tries: u32, wait: f64) -> Option<BatteryResult> {
    let path = &info.path;
    {
        let handle = open_path(path, 0)?;
        let _ = set_feature(&handle, &frame_battery());
        std::thread::sleep(Duration::from_secs_f64(wait));
        for _ in 0..tries {
            let Some(resp) = get_feature(&handle, 0x11) else {
                break;
            };
            if resp.len() >= 13 && resp.iter().any(|&b| b != 0) {
                if let Some(r) = decode_either(&resp) {
                    return Some(r);
                }
            }
            std::thread::sleep(Duration::from_secs_f64(wait * 0.6));
        }
    }
    // 有些固件把回包走中断端点，而不是特征报告。
    read_interrupt_fallback(path, wait, tries)
}

fn read_battery_impl(attempts: u32, budget: f64) -> BatteryResult {
    let deadline = Instant::now() + Duration::from_secs_f64(budget.max(1.5));
    let devices = list_candidates();
    if devices.is_empty() {
        return BatteryResult {
            ok: false,
            status: "未连接".into(),
            detail: "未找到 2.4G 接收器或鼠标".into(),
            ..Default::default()
        };
    }

    let take = |info: &DeviceInfo, mut result: BatteryResult| -> BatteryResult {
        set_last_path(&info.path);
        result.ok = true;
        result.device = if info.product_string.is_empty() {
            "2.4G 设备".into()
        } else {
            info.product_string.clone()
        };
        result.mode = info.describe().into();
        result
    };

    // 第一轮：每个接口只试一次，快速排除断链的那个。
    for info in &devices {
        if Instant::now() > deadline {
            break;
        }
        if let Some(r) = probe(info, 2, 0.09) {
            return take(info, r);
        }
    }

    // 第二轮：深扫，覆盖刚唤醒 / 刚插线的情况。
    for _ in 0..attempts.max(1) {
        for info in &devices {
            if Instant::now() > deadline {
                break;
            }
            if let Some(r) = probe(info, 5, 0.16) {
                return take(info, r);
            }
        }
        if Instant::now() > deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }

    let mut modes: Vec<&str> = devices.iter().map(|d| d.describe()).collect();
    modes.sort_unstable();
    modes.dedup();
    let modes = if modes.is_empty() {
        "未知".to_string()
    } else {
        modes.join("、")
    };
    BatteryResult {
        ok: false,
        status: "设备未响应".into(),
        device: devices
            .first()
            .map(|d| d.product_string.clone())
            .unwrap_or_default(),
        mode: modes.clone(),
        detail: format!(
            "找到 {} 个接口（{}），但都没回有效电量",
            devices.len(),
            modes
        ),
        ..Default::default()
    }
}

pub fn read_battery() -> BatteryResult {
    let _guard = hid_lock().lock().unwrap_or_else(|e| e.into_inner());
    read_battery_impl(2, 6.0)
}

fn parse_config(payload: &[u8]) -> Option<DpiConfig> {
    if payload.len() < 63 || !payload.iter().any(|&b| b != 0) {
        return None;
    }
    let mut xs = [0u16; 6];
    let mut ys = [0u16; 6];
    for i in 0..6 {
        xs[i] = (payload[4 + i * 2] as u16) | ((payload[5 + i * 2] as u16) << 8);
        ys[i] = (payload[51 + i * 2] as u16) | ((payload[52 + i * 2] as u16) << 8);
    }
    for v in xs.iter().chain(ys.iter()) {
        if *v != 0 && !(DPI_MIN..=DPI_MAX).contains(v) {
            return None;
        }
    }
    if !xs.iter().any(|&v| v != 0) {
        return None;
    }
    Some(DpiConfig {
        wired_rate: (payload[1] >> 4) & 0xF,
        wired_stage: payload[1] & 0xF,
        wireless_rate: (payload[2] >> 4) & 0xF,
        wireless_stage: payload[2] & 0xF,
        enabled: payload[16],
        dpi_x: xs,
        dpi_y: ys,
    })
}

fn pick_config_device() -> Option<DeviceInfo> {
    let infos = list_candidates();
    if infos.is_empty() {
        return None;
    }
    if let Some(last) = get_last_path() {
        if let Some(d) = infos.iter().find(|d| d.path == last) {
            return Some(d.clone());
        }
    }
    Some(infos[0].clone())
}

fn read_config_impl(attempts: u32) -> Option<DpiConfig> {
    let info = pick_config_device()?;
    let handle = open_path(&info.path, 0)?;
    for attempt in 0..attempts {
        if !set_feature(&handle, &cfg_frame(&[CMD_CONFIG_READ])) {
            wake_long_channel(&handle);
            std::thread::sleep(Duration::from_millis(130));
            continue;
        }
        std::thread::sleep(Duration::from_secs_f64(0.12 + attempt as f64 * 0.04));
        let resp = get_feature(&handle, 0x12).unwrap_or([0u8; REPORT_LEN]);
        if resp.len() >= REPORT_LEN && resp[1] == (CMD_CONFIG_READ ^ 0xFF) {
            let payload = xor_buf(&resp[2..REPORT_LEN]);
            if let Some(parsed) = parse_config(&payload) {
                set_last_path(&info.path);
                return Some(parsed);
            }
        }
        wake_long_channel(&handle);
        std::thread::sleep(Duration::from_millis(130));
    }
    None
}

pub fn read_config() -> Option<DpiConfig> {
    let _guard = hid_lock().lock().unwrap_or_else(|e| e.into_inner());
    read_config_impl(3)
}

pub fn set_dpi_stage(stage_idx: i32) -> (bool, String) {
    let idx = stage_idx.clamp(0, 5) as u8;
    let _guard = hid_lock().lock().unwrap_or_else(|e| e.into_inner());
    let Some(cfg) = read_config_impl(3) else {
        return (false, "读取配置失败（设备未响应）".into());
    };

    let mut body = [0u8; 64];
    body[0] = CMD_CONFIG_WRITE;
    body[1] = idx;
    body[2] = idx;
    for i in 0..6 {
        body[4 + i * 2] = (cfg.dpi_x[i] & 0xFF) as u8;
        body[5 + i * 2] = (cfg.dpi_x[i] >> 8) as u8;
    }
    body[16] = cfg.enabled;
    body[17] = 0xFF;
    for i in 0..6 {
        body[18 + i * 2] = (cfg.dpi_y[i] & 0xFF) as u8;
        body[19 + i * 2] = (cfg.dpi_y[i] >> 8) as u8;
    }

    let Some(info) = pick_config_device() else {
        return (false, "设备未连接".into());
    };
    let Some(handle) = open_path(&info.path, 0) else {
        return (false, "打开设备失败".into());
    };
    if !set_feature(&handle, &cfg_frame(&body)) {
        return (false, "写入失败".into());
    }
    drop(handle);
    std::thread::sleep(Duration::from_millis(250));
    let Some(after) = read_config_impl(3) else {
        return (false, "写入后读回失败，请手动确认档位".into());
    };
    let took = after.wired_stage == idx || after.wireless_stage == idx;
    let intact = after.dpi_x == cfg.dpi_x && after.dpi_y == cfg.dpi_y;
    if took && intact {
        (true, format!("已切换到 {} DPI", cfg.dpi_x[idx as usize]))
    } else if took && !intact {
        (false, "档位已切换但 DPI 表读回不一致，请检查".into())
    } else {
        (false, "写入未生效".into())
    }
}

pub fn scan_rows() -> Vec<ScanRow> {
    let _guard = hid_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut rows = Vec::new();
    for info in list_candidates() {
        let mut row = ScanRow {
            mode: info.describe().to_string(),
            vid: format!("0x{:04X}", info.vendor_id),
            pid: format!("0x{:04X}", info.product_id),
            usage_page: format!("0x{:04X}", info.usage_page),
            interface: info.interface_number,
            product: info.product_string.clone(),
            percent: None,
            status: "无有效回包".into(),
            raw: String::new(),
        };
        if let Some(r) = probe(&info, 3, 0.14) {
            row.percent = r.percent;
            row.status = r.status;
            row.raw = r.raw;
        }
        rows.push(row);
    }
    rows
}

/// 诊断文本与 Python `diagnose()` 的 diag.txt 保持一致的结构。
pub fn diag_text() -> (String, usize) {
    let rows = scan_rows();
    let mut lines = vec![
        format!("时间：{}", util::now_log_stamp()),
        "（插着充电线时跑这个最有参考价值）".to_string(),
        String::new(),
    ];
    for r in &rows {
        let iface = r
            .interface
            .map(|n| n.to_string())
            .unwrap_or_else(|| "".to_string());
        lines.push(format!(
            "{:<12} VID {} PID {} 页 {} 接口 {}",
            r.mode, r.vid, r.pid, r.usage_page, iface
        ));
        let pct = r
            .percent
            .map(|p| p.to_string())
            .unwrap_or_else(|| "None".to_string());
        lines.push(format!("    电量 {}  状态 {}", pct, r.status));
        if !r.raw.is_empty() {
            lines.push(format!("    原始 {}", r.raw));
        }
        lines.push(String::new());
    }
    if rows.is_empty() {
        lines.push("没有发现任何迈从设备接口。".to_string());
    }
    (lines.join("\n"), rows.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_payload_matches_python() {
        // 真机回包形如 `EE 06 53 ...`，payload = raw[2..]，
        // payload[9]（即 raw[11]）是电量、payload[10]（raw[12]）是充电状态。
        let mut raw = vec![0u8; 20];
        raw[0] = 0xEE;
        raw[1] = 0x06;
        raw[11] = 83;
        raw[12] = 1;
        let r = decode_payload(&raw).unwrap();
        assert_eq!(r.percent, Some(83));
        assert!(r.charging);
        // decode_either 会先尝试 XOR，再尝试原包。
        let r2 = decode_either(&raw).unwrap();
        assert_eq!(r2.percent, Some(83));
    }

    #[test]
    fn garbage_packets_are_rejected() {
        let mut r = [0u8; 20];
        r[11] = 0;
        assert!(decode_payload(&r).is_none());
        r[11] = 101;
        assert!(decode_payload(&r).is_none());
        r[11] = 1;
        r[12] = 0x45;
        assert_eq!(decode_payload(&r).unwrap().percent, Some(1));
    }

    #[test]
    fn config_parse_roundtrip() {
        let mut payload = vec![0u8; 63];
        payload[1] = 0x13;
        payload[2] = 0x22;
        payload[16] = 0x3F;
        for i in 0..6 {
            let x = 400u16 * (1 << i);
            let y = 800u16 * (1 << i);
            payload[4 + i * 2] = (x & 0xFF) as u8;
            payload[5 + i * 2] = (x >> 8) as u8;
            payload[51 + i * 2] = (y & 0xFF) as u8;
            payload[52 + i * 2] = (y >> 8) as u8;
        }
        let c = parse_config(&payload).unwrap();
        assert_eq!(c.wired_stage, 3);
        assert_eq!(c.wireless_stage, 2);
        assert_eq!(c.dpi_x[0], 400);
        assert_eq!(c.dpi_y[5], 25600);
        let write = cfg_frame(&[CMD_CONFIG_WRITE]);
        assert_eq!(write.len(), 65);
        assert_eq!(write[0], 0x12);
        assert_eq!(write[1], CMD_CONFIG_WRITE ^ 0xFF);
    }

    #[test]
    fn current_dpi_stage_follows_connection_and_rejects_invalid() {
        let mut cfg = DpiConfig {
            wired_stage: 3,
            wireless_stage: 2,
            ..Default::default()
        };
        assert_eq!(cfg.current_stage(true), Some(3));
        assert_eq!(cfg.current_stage(false), Some(2));
        cfg.wired_stage = 6;
        cfg.wireless_stage = 15;
        assert_eq!(cfg.current_stage(true), None);
        assert_eq!(cfg.current_stage(false), None);
    }
}
