//! 关于窗口：显示版本号、简介与 GitHub 仓库链接（自绘，跟随系统深浅色）。

use std::mem::size_of;
use std::ptr;

use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Transform};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowRect,
    HWND_TOPMOST, IsWindow, LoadCursorW, RegisterClassExW, SetCursor, SetForegroundWindow,
    SetWindowPos, ShowWindow, HTCAPTION, HTCLIENT, IDC_ARROW, IDC_HAND, SW_SHOW, SW_SHOWNORMAL,
    SWP_NOMOVE, SWP_NOSIZE, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCHITTEST, WM_PAINT, WM_SETCURSOR, WNDCLASSEXW,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::app::{app_mut, App};
use crate::gfx::{self, RgbaImage};
use crate::util;
use crate::win_util;

const ABOUT_CLASS: &str = "MchoseBatteryTray.Rust.About.v1";
const ABOUT_W: f32 = 380.0;
const ABOUT_H: f32 = 274.0;
const WM_MOUSELEAVE: u32 = 0x02A3;

/// 关于窗口里的 GitHub 仓库地址（链接显示为「发布仓库：GitHub.com」，点击打开此地址）。
pub const GITHUB_URL: &str = "https://github.com/Sanye223/mchose-2.4g-battery-tray";

const HOVER_NONE: u8 = 0;
const HOVER_CLOSE: u8 = 1;
const HOVER_LINK: u8 = 2;

/// 只有按下和松开都在同一个目标上才触发。
fn release_activates(pressed: u8, released: u8) -> u8 {
    if pressed != HOVER_NONE && pressed == released {
        pressed
    } else {
        HOVER_NONE
    }
}

struct Palette {
    bg: [u8; 4],
    fg: [u8; 4],
    sub: [u8; 4],
    line: [u8; 4],
    accent: [u8; 4],
    hover: [u8; 4],
    icon_bg: [u8; 4],
}

fn palette(light: bool) -> Palette {
    if light {
        Palette {
            bg: [0xFB, 0xFB, 0xFD, 255],
            fg: [0x1B, 0x1B, 0x1F, 255],
            sub: [0x5F, 0x63, 0x6B, 255],
            line: [0, 0, 0, 22],
            accent: [0x00, 0x67, 0xC0, 255],
            hover: [0, 0, 0, 14],
            icon_bg: [0xDC, 0xEB, 0xF8, 255],
        }
    } else {
        Palette {
            bg: [0x2A, 0x2A, 0x2E, 255],
            fg: [0xF5, 0xF5, 0xF7, 255],
            sub: [0xB6, 0xB6, 0xC0, 255],
            line: [255, 255, 255, 26],
            accent: [0x60, 0xCD, 0xFF, 255],
            hover: [255, 255, 255, 20],
            icon_bg: [0x1D, 0x3B, 0x4D, 255],
        }
    }
}

fn is_inside(r: (i32, i32, i32, i32), x: i32, y: i32) -> bool {
    x >= r.0 && x <= r.2 && y >= r.1 && y <= r.3
}

/// GitHub 标志（Octicons mark-github，16×16，MIT License）。
fn draw_github_mark(pm: &mut Pixmap, cx: f32, cy: f32, size: f32, color: [u8; 4]) {
    let s = size / 16.0;
    let px = |v: f32| cx + (v - 8.0) * s;
    let py = |v: f32| cy + (v - 8.0) * s;
    let mut pb = PathBuilder::new();
    pb.move_to(px(8.0), py(0.0));
    pb.cubic_to(px(3.58), py(0.0), px(0.0), py(3.58), px(0.0), py(8.0));
    pb.cubic_to(px(0.0), py(11.54), px(2.29), py(14.53), px(5.47), py(15.59));
    pb.cubic_to(px(5.87), py(15.66), px(6.02), py(15.42), px(6.02), py(15.21));
    pb.cubic_to(px(6.02), py(15.02), px(6.01), py(14.39), px(6.01), py(13.72));
    pb.cubic_to(px(4.0), py(14.09), px(3.48), py(13.23), px(3.32), py(12.78));
    pb.cubic_to(px(3.23), py(12.55), px(2.84), py(11.84), px(2.5), py(11.65));
    pb.cubic_to(px(2.22), py(11.5), px(1.82), py(11.13), px(2.49), py(11.12));
    pb.cubic_to(px(3.12), py(11.11), px(3.57), py(11.7), px(3.72), py(11.94));
    pb.cubic_to(px(4.44), py(13.15), px(5.59), py(12.81), px(6.05), py(12.6));
    pb.cubic_to(px(6.12), py(12.08), px(6.33), py(11.73), px(6.56), py(11.53));
    pb.cubic_to(px(4.78), py(11.33), px(2.92), py(10.64), px(2.92), py(7.58));
    pb.cubic_to(px(2.92), py(6.71), px(3.23), py(5.99), px(3.74), py(5.43));
    pb.cubic_to(px(3.66), py(5.23), px(3.38), py(4.41), px(3.82), py(3.31));
    pb.cubic_to(px(3.82), py(3.31), px(4.49), py(3.1), px(6.02), py(4.13));
    pb.cubic_to(px(6.66), py(3.95), px(7.34), py(3.86), px(8.02), py(3.86));
    pb.cubic_to(px(8.7), py(3.86), px(9.38), py(3.95), px(10.02), py(4.13));
    pb.cubic_to(px(11.55), py(3.09), px(12.22), py(3.31), px(12.22), py(3.31));
    pb.cubic_to(px(12.66), py(4.41), px(12.38), py(5.23), px(12.3), py(5.43));
    pb.cubic_to(px(12.81), py(5.99), px(13.12), py(6.7), px(13.12), py(7.58));
    pb.cubic_to(px(13.12), py(10.65), px(11.25), py(11.33), px(9.47), py(11.53));
    pb.cubic_to(px(9.76), py(11.78), px(10.01), py(12.26), px(10.01), py(13.01));
    pb.cubic_to(px(10.01), py(14.08), px(10.0), py(14.94), px(10.0), py(15.21));
    pb.cubic_to(px(10.0), py(15.42), px(10.15), py(15.67), px(10.55), py(15.59));
    pb.cubic_to(px(13.81), py(14.49), px(16.0), py(11.44), px(16.0), py(8.0));
    pb.cubic_to(px(16.0), py(3.58), px(12.42), py(0.0), px(8.0), py(0.0));
    pb.close();
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(color[0], color[1], color[2], color[3]);
        paint.anti_alias = true;
        pm.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

pub struct AboutState {
    pub hwnd: HWND,
    pub k: f32,
    pub hover: u8,
    /// 鼠标左键按下时命中的目标；松开且仍在同一目标上时才执行。
    pub pressed: u8,
    pub btn_close: (i32, i32, i32, i32),
    pub link_rect: (i32, i32, i32, i32),
}

impl AboutState {
    pub fn new() -> Self {
        Self {
            hwnd: 0,
            k: 1.0,
            hover: HOVER_NONE,
            pressed: HOVER_NONE,
            btn_close: (0, 0, 0, 0),
            link_rect: (0, 0, 0, 0),
        }
    }
}

pub fn register_about_class(hinst: isize) {
    unsafe {
        let mut wc: WNDCLASSEXW = std::mem::zeroed();
        wc.cbSize = size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(about_wndproc);
        wc.hInstance = hinst;
        wc.hCursor = LoadCursorW(0, IDC_ARROW);
        let class_w = util::wide(ABOUT_CLASS);
        wc.lpszClassName = class_w.as_ptr();
        RegisterClassExW(&wc);
    }
}

impl App {
    pub(crate) fn about_open(&mut self) {
        if self.about.hwnd != 0 && unsafe { IsWindow(self.about.hwnd) } != 0 {
            unsafe {
                ShowWindow(self.about.hwnd, SW_SHOW);
                SetForegroundWindow(self.about.hwnd);
                SetFocus(self.about.hwnd);
            }
            return;
        }
        self.about_create_window();
    }

    fn about_create_window(&mut self) {
        let k = win_util::dpi_scale();
        let ww = (ABOUT_W * k).round() as i32;
        let wh = (ABOUT_H * k).round() as i32;
        let area = win_util::work_area();
        let x = area[0] + ((area[2] - area[0]) - ww) / 2;
        let y = area[1] + ((area[3] - area[1]) - wh) / 2;
        let hinst = unsafe { GetModuleHandleW(ptr::null()) };
        let class_w = util::wide(ABOUT_CLASS);
        let title_w = util::wide("关于 2.4G 电量托盘");
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class_w.as_ptr(),
                title_w.as_ptr(),
                WS_POPUP,
                x,
                y,
                ww,
                wh,
                0,
                0,
                hinst,
                ptr::null(),
            )
        };
        if hwnd == 0 {
            util::log("关于窗口创建失败");
            return;
        }
        self.about = AboutState::new();
        self.about.hwnd = hwnd;
        self.about.k = k;
        unsafe {
            ShowWindow(hwnd, SW_SHOW);
            win_util::set_dwm_round_dark(hwnd, !self.light_taskbar);
            SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            BringWindowToTop(hwnd);
            SetForegroundWindow(hwnd);
            SetFocus(hwnd);
            win_util::dismiss_startup_cursor();
        }
        self.about_invalidate();
        util::log(&format!(
            "打开关于窗口 version={}",
            env!("CARGO_PKG_VERSION")
        ));
    }

    pub(crate) fn about_close(&mut self) {
        if self.about.hwnd != 0 {
            unsafe {
                DestroyWindow(self.about.hwnd);
            }
        }
    }

    pub(crate) fn about_invalidate(&mut self) {
        if self.about.hwnd != 0 {
            unsafe {
                InvalidateRect(self.about.hwnd, ptr::null(), 0);
            }
        }
    }

    fn about_hit(&self, x: i32, y: i32) -> u8 {
        if is_inside(self.about.btn_close, x, y) {
            HOVER_CLOSE
        } else if is_inside(self.about.link_rect, x, y) {
            HOVER_LINK
        } else {
            HOVER_NONE
        }
    }

    pub(crate) fn about_open_github(&self) {
        let url = util::wide(GITHUB_URL);
        let op = util::wide("open");
        let r = unsafe {
            ShellExecuteW(
                0,
                op.as_ptr(),
                url.as_ptr(),
                ptr::null(),
                ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if (r as isize) <= 32 {
            util::log(&format!("打开 GitHub 链接失败: [{r}]"));
        }
    }

    fn about_render(&mut self, cw: i32, ch: i32) -> Option<RgbaImage> {
        if cw <= 0 || ch <= 0 {
            return None;
        }
        let k = self.about.k.max(0.5);
        let light = self.light_taskbar;
        let c = palette(light);
        let fonts = gfx::fonts()?;
        let mut pm = Pixmap::new(cw as u32, ch as u32)?;
        pm.fill(tiny_skia::Color::from_rgba8(c.bg[0], c.bg[1], c.bg[2], 255));

        let w = cw as f32;
        let h = ch as f32;
        let m = 24.0 * k;
        let hover = self.about.hover;

        // 头部：图标背板 + 满电鼠标图标（与菜单头部保持同一套尺寸与字体）
        let tile = 64.0 * k;
        let tile_y = 22.0 * k;
        gfx::fill_rrect(&mut pm, m, tile_y, tile, tile, 12.0 * k, c.icon_bg);
        let mw = (30.0 * k).round() as u32;
        let mh = (42.0 * k).round() as u32;
        let mouse = gfx::mouse_photo(mw, mh, c.fg, Some(100));
        gfx::draw_image(
            &mut pm,
            &mouse,
            (m + (tile - mw as f32) / 2.0).round() as i32,
            (tile_y + (tile - mh as f32) / 2.0).round() as i32,
            1.0,
        );

        // 字体与右键菜单对齐：标题 16px 粗体、副标题 13px、正文/按钮 14px、提示 12.5px，均为微软雅黑 UI。
        let tx = m + tile + 16.0 * k;
        gfx::draw_text_top(&mut pm, &fonts.yahei_bold, "2.4G 电量托盘", tx, 22.0 * k, 16.0 * k, c.fg);
        gfx::draw_text_top(
            &mut pm,
            &fonts.yahei,
            "MCHOSE 无线鼠标电量托盘 · Rust 版",
            tx,
            47.0 * k,
            13.0 * k,
            c.sub,
        );
        let version = format!("版本 v{}", env!("CARGO_PKG_VERSION"));
        gfx::draw_text_top(&mut pm, &fonts.yahei, &version, tx, 71.0 * k, 12.5 * k, c.accent);

        // 分隔线
        gfx::draw_line(&mut pm, m, 106.0 * k, w - m, 106.0 * k, c.line, 1.0);

        // 简介（14px，与菜单项文字一致）
        let line1 = gfx::ellipsize(
            &fonts.yahei,
            "查看 MCHOSE 无线鼠标电量，支持 DPI 档位切换",
            14.0 * k,
            (w - 2.0 * m).max(0.0),
        );
        gfx::draw_text_top(&mut pm, &fonts.yahei, &line1, m, 118.0 * k, 14.0 * k, c.fg);
        gfx::draw_text_top(
            &mut pm,
            &fonts.yahei,
            "刷新间隔、低电量提醒与电量变化记录。",
            m,
            142.0 * k,
            14.0 * k,
            c.fg,
        );

        // GitHub 超链接：发布仓库：[GitHub 标志] GitHub.com，整行可点击
        let link_prefix = "发布仓库：";
        let link_text = "GitHub.com";
        let link_px = 14.0 * k;
        let link_y0 = 172.0 * k;
        let link_h = 34.0 * k;
        let link_icon = 18.0 * k;
        let prefix_w = gfx::measure_text(&fonts.yahei, link_prefix, link_px);
        let icon_x = m + prefix_w + 6.0 * k;
        let text_x = icon_x + link_icon + 8.0 * k;
        let text_w = gfx::measure_text(&fonts.yahei, link_text, link_px);
        let link_x0 = m - 6.0 * k;
        let link_x1 = text_x + text_w + 8.0 * k;
        self.about.link_rect = (
            link_x0.round() as i32,
            link_y0.round() as i32,
            link_x1.round() as i32,
            (link_y0 + link_h).round() as i32,
        );
        if hover == HOVER_LINK {
            gfx::fill_rrect(
                &mut pm,
                link_x0,
                link_y0,
                link_x1 - link_x0,
                link_h,
                6.0 * k,
                c.hover,
            );
        }
        draw_github_mark(
            &mut pm,
            icon_x + link_icon / 2.0,
            link_y0 + link_h / 2.0,
            link_icon,
            c.accent,
        );
        let (asc, desc, _) = gfx::line_metrics(&fonts.yahei, link_px);
        let baseline = link_y0 + link_h / 2.0 + (asc + desc) / 2.0;
        gfx::draw_text(
            &mut pm,
            &fonts.yahei,
            link_prefix,
            m,
            baseline,
            link_px,
            c.fg,
        );
        gfx::draw_text(
            &mut pm,
            &fonts.yahei,
            link_text,
            text_x,
            baseline,
            link_px,
            c.accent,
        );
        // 下划线：看起来就是超链接
        let underline_y = (baseline + 2.5 * k).round();
        gfx::draw_line(
            &mut pm,
            text_x,
            underline_y,
            text_x + text_w,
            underline_y,
            c.accent,
            (1.0 * k).max(1.0),
        );

        // 底部：License 署名 + 关闭按钮
        let btn_w = 88.0 * k;
        let btn_h = 34.0 * k;
        let btn_y1 = h - 22.0 * k;
        let btn_y0 = btn_y1 - btn_h;
        let btn_x1 = w - m;
        let btn_x0 = btn_x1 - btn_w;
        self.about.btn_close = (
            btn_x0.round() as i32,
            btn_y0.round() as i32,
            btn_x1.round() as i32,
            btn_y1.round() as i32,
        );
        if hover == HOVER_CLOSE {
            gfx::fill_rrect(&mut pm, btn_x0, btn_y0, btn_w, btn_h, 6.0 * k, c.hover);
        }
        gfx::stroke_rrect(&mut pm, btn_x0, btn_y0, btn_w, btn_h, 6.0 * k, 1.0, c.line);
        gfx::draw_text_center(
            &mut pm,
            &fonts.yahei,
            "关闭",
            (btn_x0 + btn_x1) / 2.0,
            (btn_y0 + btn_y1) / 2.0,
            14.0 * k,
            c.fg,
        );
        gfx::draw_text_top(
            &mut pm,
            &fonts.yahei,
            "MIT License · © 2026 Sanye233",
            m,
            btn_y0 + 9.0 * k,
            12.5 * k,
            c.sub,
        );

        Some(RgbaImage::from_pixmap(&pm))
    }

    fn about_handle_message(
        &mut self,
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
                let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
                let mut rc: RECT = unsafe { std::mem::zeroed() };
                unsafe {
                    GetClientRect(hwnd, &mut rc);
                }
                let cw = rc.right - rc.left;
                let ch = rc.bottom - rc.top;
                if let Some(img) = self.about_render(cw, ch) {
                    win_util::blit_rgba_to_hdc(hdc, &img.data, cw, ch);
                }
                unsafe {
                    EndPaint(hwnd, &ps);
                }
                0
            }
            WM_ERASEBKGND => 1,
            WM_NCHITTEST => {
                let sx = (lparam & 0xFFFF) as i16 as i32;
                let sy = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let mut rc: RECT = unsafe { std::mem::zeroed() };
                unsafe {
                    GetWindowRect(hwnd, &mut rc);
                }
                if self.about_hit(sx - rc.left, sy - rc.top) != HOVER_NONE {
                    HTCLIENT as LRESULT
                } else {
                    // 其余区域可按住拖动窗口。
                    HTCAPTION as LRESULT
                }
            }
            WM_SETCURSOR => {
                // 链接上显示手型光标，其余位置保持箭头。
                let id = if self.about.hover == HOVER_LINK {
                    IDC_HAND
                } else {
                    IDC_ARROW
                };
                unsafe {
                    SetCursor(LoadCursorW(0, id));
                }
                1
            }
            WM_MOUSEMOVE => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let hover = self.about_hit(x, y);
                if hover != self.about.hover {
                    self.about.hover = hover;
                    self.about_invalidate();
                }
                unsafe {
                    let mut tme: TRACKMOUSEEVENT = std::mem::zeroed();
                    tme.cbSize = size_of::<TRACKMOUSEEVENT>() as u32;
                    tme.dwFlags = TME_LEAVE;
                    tme.hwndTrack = hwnd;
                    TrackMouseEvent(&mut tme);
                }
                0
            }
            WM_MOUSELEAVE => {
                self.about.pressed = HOVER_NONE;
                if self.about.hover != HOVER_NONE {
                    self.about.hover = HOVER_NONE;
                    self.about_invalidate();
                }
                0
            }
            WM_LBUTTONDOWN => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                self.about.pressed = self.about_hit(x, y);
                0
            }
            WM_LBUTTONUP => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let pressed = std::mem::replace(&mut self.about.pressed, HOVER_NONE);
                match release_activates(pressed, self.about_hit(x, y)) {
                    HOVER_CLOSE => self.about_close(),
                    HOVER_LINK => self.about_open_github(),
                    _ => {}
                }
                0
            }
            WM_KEYDOWN => {
                if (wparam & 0xFF) == 0x1B {
                    self.about_close();
                }
                0
            }
            WM_CLOSE => {
                self.about_close();
                0
            }
            WM_DESTROY => {
                self.about = AboutState::new();
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }
}

unsafe extern "system" fn about_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some(app) = (unsafe { app_mut() }) else {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    app.about_handle_message(hwnd, msg, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn about_actions_wait_for_release_on_same_target() {
        assert_eq!(release_activates(HOVER_CLOSE, HOVER_CLOSE), HOVER_CLOSE);
        assert_eq!(release_activates(HOVER_LINK, HOVER_LINK), HOVER_LINK);
        assert_eq!(release_activates(HOVER_CLOSE, HOVER_LINK), HOVER_NONE);
        assert_eq!(release_activates(HOVER_LINK, HOVER_NONE), HOVER_NONE);
        assert_eq!(release_activates(HOVER_NONE, HOVER_CLOSE), HOVER_NONE);
    }
}
