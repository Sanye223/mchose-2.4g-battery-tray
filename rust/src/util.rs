//! 路径、时间、日志等与业务无关的小工具。

use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::Mutex;

use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

static LOG_LOCK: Mutex<()> = Mutex::new(());

pub fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub fn from_wide(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("MCHOSE_BATTERY_DATA_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(|p| PathBuf::from(p).join("AppData").join("Roaming"))
        })
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("MchoseBattery")
}

pub fn ensure_data_dir() {
    let _ = std::fs::create_dir_all(data_dir());
}

pub fn cfg_path() -> PathBuf {
    data_dir().join("tray.json")
}

pub fn history_path() -> PathBuf {
    data_dir().join("history.json")
}

pub fn log_path() -> PathBuf {
    data_dir().join("tray.log")
}

pub fn now_local() -> SYSTEMTIME {
    unsafe {
        let mut st: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut st);
        st
    }
}

pub fn now_log_stamp() -> String {
    let st = now_local();
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

pub fn now_history_stamp() -> String {
    now_log_stamp()
}

pub fn now_hm() -> String {
    let st = now_local();
    format!("{:02}:{:02}", st.wHour, st.wMinute)
}

/// Python `datetime.strptime(d, "%Y-%m-%d").weekday()` 的等价的周一=0。
fn weekday_from_ymd(y: i32, m: u32, d: u32) -> Option<u32> {
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m as i32 - 3 } else { m as i32 + 9 };
    let doy = (153 * mp + 2) / 5 + d as i32 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    // 1970-01-01 是周四（Python weekday 3）。
    Some((days + 3).rem_euclid(7) as u32)
}

pub fn weekday_cn(stamp: &str) -> Option<&'static str> {
    const NAMES: [&str; 7] = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"];
    let date = stamp.split(' ').next()?;
    let mut it = date.split('-');
    let y: i32 = it.next()?.parse().ok()?;
    let m: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.parse().ok()?;
    NAMES.get(weekday_from_ymd(y, m, d)? as usize).copied()
}

pub fn log(msg: &str) {
    let _guard = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _ = std::fs::create_dir_all(data_dir());
    let path = log_path();
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > 200_000 {
            let _ = std::fs::rename(&path, data_dir().join("tray.log.1"));
        }
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{} [{}] {}", now_log_stamp(), std::process::id(), msg);
    }
}
