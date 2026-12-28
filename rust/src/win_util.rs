//! Win32 系统功能：DPI、托盘图标句柄、屏幕截图、分层窗口、自启动、主题、注册表。

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;

use windows_sys::Win32::Foundation::{GetLastError, HWND, POINT, RECT, SIZE};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC,
    ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    BLENDFUNCTION, CAPTUREBLT, DIB_RGB_COLORS, HDC, SRCCOPY,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, SetProcessDpiAwarenessContext};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyIcon, GetSystemMetrics, LoadCursorW, MessageBoxW, PeekMessageW,
    SetCursor, SystemParametersInfoW, UpdateLayeredWindow, HICON, ICONINFO, IDC_ARROW,
    MB_ICONQUESTION, MB_YESNO, MSG, PM_NOREMOVE, SPI_GETWORKAREA, ULW_ALPHA,
};
use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
use winreg::RegKey;

use crate::gfx::RgbaImage;
use crate::util;

pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const RUN_VALUE: &str = "MchoseBatteryTray";

pub const WM_APP_TRAY: u32 = 0x8000 + 101;
pub const WM_APP_EVENT: u32 = 0x8000 + 102;

pub fn ensure_dpi_aware() {
    unsafe {
        // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 == (HANDLE)-4
        if SetProcessDpiAwarenessContext(-4isize) != 0 {
            return;
        }
    }
}

pub fn dpi_scale() -> f32 {
    let dpi = unsafe { GetDpiForSystem() };
    if dpi > 0 {
        dpi as f32 / 96.0
    } else {
        1.0
    }
}

/// 通知 Windows 进程启动阶段已结束，并把光标切回普通箭头。
///
/// 托盘程序平时没有可见窗口，系统会把首次弹出的菜单/面板当作“正在启动”的窗口，
/// 在鼠标移动前一直显示转圈或忙碌光标；在首个可见窗口显示后调用本函数即可清除。
pub fn dismiss_startup_cursor() {
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        PeekMessageW(&mut msg, 0, 0, 0, PM_NOREMOVE);
        SetCursor(LoadCursorW(0, IDC_ARROW));
    }
}

pub fn tray_size() -> u32 {
    ((16.0 * dpi_scale()).round() as i32).clamp(16, 48) as u32
}

pub fn hicon_from_image(img: &RgbaImage) -> HICON {
    let w = img.width.max(1) as i32;
    let h = img.height.max(1) as i32;
    let bgra = img.to_straight_bgra();
    let mask_bits = vec![0u8; (((w as usize + 15) / 16) * 2) * h as usize];
    unsafe {
        let memdc = CreateCompatibleDC(0);
        if memdc == 0 {
            return 0;
        }
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;
        let mut bits: *mut c_void = ptr::null_mut();
        let color = CreateDIBSection(memdc, &bmi, DIB_RGB_COLORS, &mut bits, 0, 0);
        if color == 0 || bits.is_null() {
            DeleteDC(memdc);
            return 0;
        }
        ptr::copy_nonoverlapping(bgra.as_ptr(), bits as *mut u8, bgra.len());
        let old = SelectObject(memdc, color);
        let mask = CreateBitmap(w, h, 1, 1, mask_bits.as_ptr() as *const c_void);
        let icon_info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        };
        let hicon = CreateIconIndirect(&icon_info);
        if old != 0 {
            SelectObject(memdc, old);
        }
        DeleteObject(color);
        if mask != 0 {
            DeleteObject(mask);
        }
        DeleteDC(memdc);
        hicon
    }
}

pub fn destroy_icon(hicon: HICON) {
    if hicon != 0 {
        unsafe {
            DestroyIcon(hicon);
        }
    }
}

/// 把预乘 BGRA 像素（top-down）通过 UpdateLayeredWindow 写到分层窗口。
pub fn update_layered_window(
    hwnd: HWND,
    bgra_premul: &[u8],
    w: i32,
    h: i32,
    x: i32,
    y: i32,
) -> bool {
    if w <= 0 || h <= 0 || bgra_premul.len() < (w as usize) * (h as usize) * 4 {
        return false;
    }
    unsafe {
        let screen_dc = GetDC(0);
        if screen_dc == 0 {
            return false;
        }
        let memdc = CreateCompatibleDC(screen_dc);
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;
        let mut bits: *mut c_void = ptr::null_mut();
        let dib = CreateDIBSection(memdc, &bmi, DIB_RGB_COLORS, &mut bits, 0, 0);
        if dib == 0 || bits.is_null() {
            DeleteDC(memdc);
            ReleaseDC(0, screen_dc);
            return false;
        }
        ptr::copy_nonoverlapping(
            bgra_premul.as_ptr(),
            bits as *mut u8,
            (w as usize) * (h as usize) * 4,
        );
        let old = SelectObject(memdc, dib);
        let dst = POINT { x, y };
        let size = SIZE { cx: w, cy: h };
        let src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let ok = UpdateLayeredWindow(
            hwnd, screen_dc, &dst, &size, memdc, &src, 0, &blend, ULW_ALPHA,
        ) != 0;
        if old != 0 {
            SelectObject(memdc, old);
        }
        DeleteObject(dib);
        DeleteDC(memdc);
        ReleaseDC(0, screen_dc);
        ok
    }
}

/// 用 GDI BitBlt 抓取屏幕矩形，返回预乘 RGBA（A=255）。
pub fn capture_rect(x: i32, y: i32, w: i32, h: i32) -> Option<Vec<u8>> {
    if w <= 0 || h <= 0 {
        return None;
    }
    unsafe {
        let screen_dc = GetDC(0);
        if screen_dc == 0 {
            return None;
        }
        let memdc = CreateCompatibleDC(screen_dc);
        if memdc == 0 {
            ReleaseDC(0, screen_dc);
            return None;
        }
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;
        let mut bits: *mut c_void = ptr::null_mut();
        let dib = CreateDIBSection(memdc, &bmi, DIB_RGB_COLORS, &mut bits, 0, 0);
        if dib == 0 || bits.is_null() {
            DeleteDC(memdc);
            ReleaseDC(0, screen_dc);
            return None;
        }
        let old = SelectObject(memdc, dib);
        let ok = BitBlt(memdc, 0, 0, w, h, screen_dc, x, y, SRCCOPY | CAPTUREBLT);
        if ok == 0 {
            if old != 0 {
                SelectObject(memdc, old);
            }
            DeleteObject(dib);
            DeleteDC(memdc);
            ReleaseDC(0, screen_dc);
            util::log(&format!("屏幕截图失败：GetLastError={}", GetLastError()));
            return None;
        }
        let src = std::slice::from_raw_parts(bits as *const u8, (w as usize) * (h as usize) * 4);
        let mut out = vec![0u8; src.len()];
        for (d, s) in out.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = 255;
        }
        if old != 0 {
            SelectObject(memdc, old);
        }
        DeleteObject(dib);
        DeleteDC(memdc);
        ReleaseDC(0, screen_dc);
        Some(out)
    }
}

/// 把预乘 RGBA 缓冲（通常 alpha=255）画到普通窗口 HDC 上。
pub fn blit_rgba_to_hdc(hdc: HDC, rgba: &[u8], w: i32, h: i32) -> bool {
    if w <= 0 || h <= 0 || rgba.len() < (w as usize) * (h as usize) * 4 {
        return false;
    }
    unsafe {
        let memdc = CreateCompatibleDC(hdc);
        if memdc == 0 {
            return false;
        }
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;
        let mut bits: *mut c_void = ptr::null_mut();
        let dib = CreateDIBSection(memdc, &bmi, DIB_RGB_COLORS, &mut bits, 0, 0);
        if dib == 0 || bits.is_null() {
            DeleteDC(memdc);
            return false;
        }
        let dst = std::slice::from_raw_parts_mut(bits as *mut u8, rgba.len());
        for (d, s) in dst.chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = 255;
        }
        let old = SelectObject(memdc, dib);
        let ok = BitBlt(hdc, 0, 0, w, h, memdc, 0, 0, SRCCOPY);
        if old != 0 {
            SelectObject(memdc, old);
        }
        DeleteObject(dib);
        DeleteDC(memdc);
        ok != 0
    }
}

pub fn set_dwm_round_dark(hwnd: HWND, dark: bool) {
    unsafe {
        let pref: u32 = 2; // DWMWCP_ROUND
        let _ = DwmSetWindowAttribute(hwnd, 33, &pref as *const _ as *const c_void, 4);
        let d: i32 = if dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(hwnd, 20, &d as *const _ as *const c_void, 4);
        let _ = DwmSetWindowAttribute(hwnd, 19, &d as *const _ as *const c_void, 4);
    }
}

pub fn work_area() -> [i32; 4] {
    let mut rect: RECT = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut rect as *mut RECT as *mut c_void, 0)
    };
    if ok != 0 {
        [rect.left, rect.top, rect.right, rect.bottom]
    } else {
        unsafe {
            [
                0,
                0,
                GetSystemMetrics(0), // SM_CXSCREEN
                GetSystemMetrics(1), // SM_CYSCREEN
            ]
        }
    }
}

pub fn screen_size() -> (i32, i32) {
    unsafe { (GetSystemMetrics(0), GetSystemMetrics(1)) }
}

pub fn taskbar_is_light() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|k| k.get_value::<u32, _>("SystemUsesLightTheme"))
        .map(|v| v != 0)
        .unwrap_or(false)
}

pub fn autostart_enabled() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .and_then(|k| k.get_value::<String, _>(RUN_VALUE))
        .map(|v| !v.is_empty())
        .unwrap_or(false)
}

pub fn autostart_command() -> String {
    match std::env::current_exe() {
        Ok(p) => format!("\"{}\"", p.display()),
        Err(_) => String::new(),
    }
}

pub fn set_autostart(enable: bool) {
    let result = (|| -> std::io::Result<()> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let key = hkcu.open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE)?;
        if enable {
            key.set_value(RUN_VALUE, &autostart_command())?;
        } else {
            match key.delete_value(RUN_VALUE) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    })();
    if let Err(e) = result {
        util::log(&format!("设置开机自启失败：{e}"));
    }
}

fn normalize_path(p: &str) -> String {
    let mut s = p.replace('/', "\\").to_lowercase();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        s = rest.to_string();
    }
    s
}

/// Win11 把新托盘图标塞进溢出面板；找到本 exe 对应的项并设为常驻显示。
pub fn promote_tray_icon() {
    let exe = match std::env::current_exe() {
        Ok(p) => normalize_path(&p.to_string_lossy()),
        Err(_) => return,
    };
    let base = r"Control Panel\NotifyIconSettings";
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(root) = hkcu.open_subkey(base) else {
        return;
    };
    let subkeys: Vec<String> = root.enum_keys().filter_map(|r| r.ok()).collect();
    for sub in subkeys {
        let Ok(key) = root.open_subkey(&sub) else {
            continue;
        };
        let Ok(path) = key.get_value::<String, _>("ExecutablePath") else {
            continue;
        };
        if normalize_path(&path) != exe {
            continue;
        }
        if key.get_value::<u32, _>("IsPromoted").unwrap_or(0) == 1 {
            return;
        }
        if let Ok(wkey) = root.open_subkey_with_flags(&sub, KEY_SET_VALUE) {
            let _ = wkey.set_value("IsPromoted", &1u32);
        }
        return;
    }
}

pub fn message_box_yes_no(parent: HWND, text: &str, caption: &str) -> bool {
    let text_w = util::wide(text);
    let caption_w = util::wide(caption);
    let r = unsafe {
        MessageBoxW(
            parent,
            text_w.as_ptr(),
            caption_w.as_ptr(),
            MB_YESNO | MB_ICONQUESTION,
        )
    };
    r == 6 // IDYES
}
