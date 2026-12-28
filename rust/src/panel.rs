//! 左键托盘图标弹出的 Win11 风格小面板（无边框、圆角、亚克力观感）。
//! 用 layered window + tiny-skia 自绘，坐标全部按物理像素计算。

use std::mem::size_of;
use std::time::Instant;

use tiny_skia::{FillRule, LineCap, LineJoin, Mask, PathBuilder, Pixmap, Transform};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SetFocus, TrackMouseEvent, TRACKMOUSEEVENT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BringWindowToTop, CreateWindowExW, DefWindowProcW, DestroyWindow,
    GetForegroundWindow, KillTimer, LoadCursorW, RegisterClassExW, SetForegroundWindow, SetTimer,
    SetWindowPos, ShowWindow, HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SW_HIDE, SW_SHOW, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::app::{app_mut, App, APP_NAME};
use crate::gfx::{self, RgbaImage};
use crate::util;
use crate::win_util;

const PANEL_CLASS: &str = "MchoseBatteryTray.Rust.Panel.v1";
const LOGICAL_W: f32 = 360.0;
const LOGICAL_H: f32 = 236.0;

const TIMER_FADE: usize = 2;
const TIMER_TOPMOST: usize = 3;
const TIMER_FOCUS: usize = 4;
const TIMER_REFRESH_DONE: usize = 5;

const HOVER_NONE: u8 = 0;
const HOVER_CLOSE: u8 = 1;
const HOVER_REFRESH: u8 = 2;

/// 只有按下和松开都在同一个按钮上才触发该按钮。
fn button_release_target(pressed: u8, released: u8) -> u8 {
    if pressed != HOVER_NONE && pressed == released {
        pressed
    } else {
        HOVER_NONE
    }
}

const WM_MOUSELEAVE: u32 = 0x02A3;
const TME_LEAVE: u32 = 0x0000_0002;
const WA_INACTIVE: u16 = 0;

#[derive(Clone, Copy)]
pub struct Theme {
    pub bg: [u8; 4],
    pub line: [u8; 4],
    pub fg: [u8; 4],
    pub sub: [u8; 4],
    pub track: [u8; 4],
    pub accent: [u8; 4],
    pub warn: [u8; 4],
    pub chip: [u8; 4],
    pub hover: [u8; 4],
    pub soft: [u8; 4],
    pub soft_warn: [u8; 4],
    pub btn_line: [u8; 4],
    pub tint: [u8; 4],
}

fn col(hex: u32) -> [u8; 4] {
    let c = gfx::rgb(hex);
    [c.0, c.1, c.2, 255]
}

pub fn theme(light: bool) -> Theme {
    if light {
        Theme {
            bg: col(0xF3F3F3),
            line: col(0xD5D5D5),
            fg: col(0x1B1B1B),
            sub: col(0x5D5D5D),
            track: col(0xD2D2D2),
            accent: col(0x0067C0),
            warn: col(0xC42B1C),
            chip: col(0xE8E8E8),
            hover: col(0xDCDCDC),
            soft: col(0xDCEBF8),
            soft_warn: col(0xFBE3E4),
            btn_line: col(0xC2C2C2),
            tint: [247, 247, 247, 240],
        }
    } else {
        Theme {
            bg: col(0x202020),
            line: col(0x4A4A4A),
            fg: col(0xFFFFFF),
            sub: col(0xB4B4B4),
            track: col(0x4A4A4A),
            accent: col(0x60CDFF),
            warn: col(0xFF99A4),
            chip: col(0x3A3A3A),
            hover: col(0x4A4A4A),
            soft: col(0x1D3B4D),
            soft_warn: col(0x3B2326),
            btn_line: col(0x5A5A5A),
            tint: [26, 26, 26, 210],
        }
    }
}

pub struct PanelState {
    pub hwnd: HWND,
    pub visible: bool,
    pub shown_at: Option<Instant>,
    pub pos: (i32, i32),
    pub size: (i32, i32),
    pub k: f32,
    pub hover: u8,
    /// 鼠标左键按下时命中的按钮；松开且仍在同一按钮上时才执行。
    pub pressed: u8,
    pub refreshing: bool,
    pub btn_close: (i32, i32, i32, i32),
    pub btn_refresh: (i32, i32, i32, i32),
    pub base_bgra: Vec<u8>,
    pub backdrop_raw: Option<Vec<u8>>,
    pub fade_step: u32,
}

impl PanelState {
    pub fn new() -> Self {
        Self {
            hwnd: 0,
            visible: false,
            shown_at: None,
            pos: (0, 0),
            size: (0, 0),
            k: 1.0,
            hover: HOVER_NONE,
            pressed: HOVER_NONE,
            refreshing: false,
            btn_close: (0, 0, 0, 0),
            btn_refresh: (0, 0, 0, 0),
            base_bgra: Vec::new(),
            backdrop_raw: None,
            fade_step: 0,
        }
    }
}

pub fn register_panel_class(hinst: isize) {
    unsafe {
        let mut wc: WNDCLASSEXW = std::mem::zeroed();
        wc.cbSize = size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(panel_wndproc);
        wc.hInstance = hinst;
        wc.hCursor = LoadCursorW(0, IDC_ARROW);
        let class_w = util::wide(PANEL_CLASS);
        wc.lpszClassName = class_w.as_ptr();
        RegisterClassExW(&wc);
    }
}

impl App {
    fn panel_create(&mut self) {
        if self.panel.hwnd != 0 {
            return;
        }
        let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
        let class_w = util::wide(PANEL_CLASS);
        let title_w = util::wide(APP_NAME);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                class_w.as_ptr(),
                title_w.as_ptr(),
                WS_POPUP,
                0,
                0,
                10,
                10,
                0,
                0,
                hinst,
                std::ptr::null(),
            )
        };
        if hwnd == 0 {
            util::log("面板窗口创建失败");
            return;
        }
        self.panel.hwnd = hwnd;
    }

    pub(crate) fn panel_toggle(&mut self) {
        if self.panel.hwnd == 0 {
            self.panel_create();
        }
        if self.panel.hwnd == 0 {
            return;
        }
        if self.panel.visible {
            self.panel_hide();
        } else {
            self.panel_show();
        }
    }

    fn panel_hide(&mut self) {
        self.panel.visible = false;
        self.panel.hover = HOVER_NONE;
        self.panel.pressed = HOVER_NONE;
        if self.panel.hwnd != 0 {
            unsafe {
                KillTimer(self.panel.hwnd, TIMER_FADE);
                KillTimer(self.panel.hwnd, TIMER_FOCUS);
                KillTimer(self.panel.hwnd, TIMER_TOPMOST);
                ShowWindow(self.panel.hwnd, SW_HIDE);
            }
        }
    }

    pub(crate) fn panel_destroy(&mut self) {
        if self.panel.hwnd != 0 {
            unsafe {
                KillTimer(self.panel.hwnd, TIMER_FADE);
                KillTimer(self.panel.hwnd, TIMER_FOCUS);
                KillTimer(self.panel.hwnd, TIMER_TOPMOST);
                KillTimer(self.panel.hwnd, TIMER_REFRESH_DONE);
                DestroyWindow(self.panel.hwnd);
            }
        }
        self.panel.hwnd = 0;
        self.panel.visible = false;
        self.panel.hover = HOVER_NONE;
        self.panel.pressed = HOVER_NONE;
        self.panel.base_bgra.clear();
        self.panel.backdrop_raw = None;
    }

    fn panel_show(&mut self) {
        let hwnd = self.panel.hwnd;
        if hwnd == 0 {
            return;
        }
        let k = win_util::dpi_scale();
        let w = (LOGICAL_W * k).round() as i32;
        let h = (LOGICAL_H * k).round() as i32;
        let area = win_util::work_area();
        let pad = (14.0 * k).round() as i32;
        let x = area[2] - w - pad;
        let y = area[3] - h - pad;
        self.panel.k = k.max(0.5);
        self.panel.pos = (x, y);
        self.panel.size = (w, h);
        self.panel.hover = HOVER_NONE;
        self.panel.pressed = HOVER_NONE;
        self.panel.fade_step = 0;

        let mut backdrop = win_util::capture_rect(x, y, w, h);
        if let Some(buf) = backdrop.as_mut() {
            gfx::blur_rgba(buf, w as usize, h as usize, 18.0 * k);
        }
        self.panel.backdrop_raw = backdrop;

        self.panel_render_layer();
        self.panel_apply_alpha(0.0);
        unsafe {
            ShowWindow(hwnd, SW_SHOW);
            SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            AllowSetForegroundWindow(u32::MAX);
            SetForegroundWindow(hwnd);
            BringWindowToTop(hwnd);
            SetFocus(hwnd);
            win_util::dismiss_startup_cursor();
            SetTimer(hwnd, TIMER_FADE, 20, None);
            SetTimer(hwnd, TIMER_TOPMOST, 1400, None);
        }
        self.panel.shown_at = Some(Instant::now());
        self.panel.visible = true;

        let stale = self
            .state
            .last_ok
            .map(|t| t.elapsed() > std::time::Duration::from_secs(10))
            .unwrap_or(true);
        if stale {
            self.request_refresh();
        }
    }

    pub(crate) fn panel_on_worker_update(&mut self) {
        if !self.panel.visible || self.panel.hwnd == 0 {
            return;
        }
        self.panel_render_layer();
        let step = self.panel.fade_step.clamp(0, 6);
        self.panel_apply_alpha(step as f32 / 6.0);
    }

    fn panel_apply_alpha(&self, factor: f32) {
        let p = &self.panel;
        if p.hwnd == 0 || p.base_bgra.is_empty() {
            return;
        }
        let f = factor.clamp(0.0, 1.0);
        let scaled;
        let bytes: &[u8] = if f >= 0.999 {
            &p.base_bgra
        } else {
            scaled = p
                .base_bgra
                .iter()
                .map(|b| (*b as f32 * f).round() as u8)
                .collect::<Vec<u8>>();
            &scaled
        };
        win_util::update_layered_window(p.hwnd, bytes, p.size.0, p.size.1, p.pos.0, p.pos.1);
    }

    fn panel_render_layer(&mut self) {
        let w = self.panel.size.0;
        let h = self.panel.size.1;
        if w <= 0 || h <= 0 {
            return;
        }
        let k = self.panel.k;
        let light = self.light_taskbar;
        let c = theme(light);
        let pct = self.state.percent;
        let low = pct.map(|v| v as u32 <= self.cfg.low).unwrap_or(false);
        let charging = self.state.charging;
        let device = if self.state.device.is_empty() {
            "2.4G 设备".to_string()
        } else {
            self.state.device.clone()
        };
        let mode = &self.state.mode;
        let mode_text = if mode.contains("有线") {
            format!("鼠标 · 有线{}", if charging { "（充电中）" } else { "" })
        } else if mode.contains("2.4G") {
            "鼠标 · 2.4G 无线".to_string()
        } else if mode.is_empty() {
            "鼠标".to_string()
        } else {
            mode.clone()
        };
        let status = if self.state.status.is_empty() {
            "读取中".to_string()
        } else {
            self.state.status.clone()
        };
        let updated = self.state.updated.clone();
        let last_drop = self.last_drop.clone();
        let hover = self.panel.hover;
        let refreshing = self.panel.refreshing;

        let mut pm = if let Some(raw) = &self.panel.backdrop_raw {
            if let Some(size) = tiny_skia::IntSize::from_wh(w as u32, h as u32) {
                if let Some(mut p) = Pixmap::from_vec(raw.clone(), size) {
                    let a = c.tint[3] as f32 / 255.0;
                    let inv = 1.0 - a;
                    for px in p.data_mut().chunks_exact_mut(4) {
                        for i in 0..3 {
                            px[i] = (px[i] as f32 * inv + c.tint[i] as f32 * a).round() as u8;
                        }
                        px[3] = 255;
                    }
                    p
                } else {
                    let mut p = Pixmap::new(w as u32, h as u32).unwrap();
                    p.fill(tiny_skia::Color::from_rgba8(c.bg[0], c.bg[1], c.bg[2], 255));
                    p
                }
            } else {
                Pixmap::new(w as u32, h as u32).unwrap()
            }
        } else {
            let mut p = Pixmap::new(w as u32, h as u32).unwrap();
            p.fill(tiny_skia::Color::from_rgba8(c.bg[0], c.bg[1], c.bg[2], 255));
            p
        };

        let m = 16.0 * k;
        // 头部图标背板
        gfx::fill_rrect(
            &mut pm,
            m,
            m,
            48.0 * k,
            48.0 * k,
            8.0 * k,
            if low { c.soft_warn } else { c.soft },
        );
        let mouse = gfx::mouse_photo(
            (30.0 * k).round() as u32,
            (41.0 * k).round() as u32,
            if low { c.warn } else { c.fg },
            pct,
        );
        gfx::draw_image(
            &mut pm,
            &mouse,
            ((16.0 + 9.0) * k).round() as i32,
            ((16.0 + 3.0) * k).round() as i32,
            1.0,
        );
        if charging && pct.is_some() {
            let bs = 22.0 * k;
            let badge = gfx::bolt_badge(bs.round() as u32, c.accent, c.bg);
            gfx::draw_image(
                &mut pm,
                &badge,
                ((16.0 + 48.0 - 11.0) * k).round() as i32,
                ((16.0 + 48.0 - 11.0) * k).round() as i32,
                1.0,
            );
        }

        if let Some(fonts) = gfx::fonts() {
            gfx::draw_text_top(
                &mut pm,
                &fonts.yahei_bold,
                &device,
                76.0 * k,
                18.0 * k,
                14.0 * k,
                c.fg,
            );
            gfx::draw_text_top(
                &mut pm,
                &fonts.yahei,
                &mode_text,
                76.0 * k,
                43.0 * k,
                12.0 * k,
                c.sub,
            );

            // 关闭按钮
            let bx0 = ((LOGICAL_W - 16.0 - 28.0) * k).round();
            let by0 = (16.0 * k).round();
            let bw = (28.0 * k).round();
            self.panel.btn_close = (bx0 as i32, by0 as i32, (bx0 + bw) as i32, (by0 + bw) as i32);
            if hover == HOVER_CLOSE {
                gfx::fill_rrect(&mut pm, bx0, by0, bw, bw, 4.0 * k, c.hover);
            }
            let cx = bx0 + bw / 2.0;
            let cy = by0 + bw / 2.0;
            if let Some(icon_font) = &fonts.segmdl {
                gfx::draw_text_center(&mut pm, icon_font, "\u{E711}", cx, cy, 11.0 * k, c.fg);
            } else {
                let mut pb = PathBuilder::new();
                pb.move_to(cx - 4.0 * k, cy - 4.0 * k);
                pb.line_to(cx + 4.0 * k, cy + 4.0 * k);
                pb.move_to(cx - 4.0 * k, cy + 4.0 * k);
                pb.line_to(cx + 4.0 * k, cy - 4.0 * k);
                if let Some(path) = pb.finish() {
                    gfx::stroke_path(
                        &mut pm,
                        &path,
                        c.sub,
                        (2.0 * k).max(1.0),
                        LineCap::Round,
                        LineJoin::Round,
                    );
                }
            }

            // 大号电量
            let text = match pct {
                Some(v) => v.to_string(),
                None => "--".to_string(),
            };
            let num_font = &fonts.seguisb;
            let num_px = 48.0 * k;
            gfx::draw_text_top(
                &mut pm,
                num_font,
                &text,
                16.0 * k,
                76.0 * k,
                num_px,
                if low { c.warn } else { c.fg },
            );
            let num_w = gfx::measure_text(num_font, &text, num_px);
            gfx::draw_text_top(
                &mut pm,
                &fonts.segoe,
                "%",
                16.0 * k + num_w + 6.0 * k,
                116.0 * k,
                12.0 * k,
                c.sub,
            );

            // 状态标签（右对齐胶囊）
            let chip_px = 12.0 * k;
            let chip_text_w = gfx::measure_text(&fonts.yahei, &status, chip_px);
            let chip_h = 24.0 * k;
            let chip_w = chip_text_w + 24.0 * k;
            let cx1 = (LOGICAL_W - 16.0) * k;
            let cx0 = cx1 - chip_w;
            let cy0 = 98.0 * k;
            let (bg, fg) = if pct.is_none() {
                (c.chip, c.sub)
            } else if low {
                (c.soft_warn, c.warn)
            } else {
                (c.soft, c.accent)
            };
            gfx::fill_rrect(&mut pm, cx0, cy0, chip_w, chip_h, 4.0 * k, bg);
            gfx::draw_text_center(
                &mut pm,
                &fonts.yahei,
                &status,
                (cx0 + cx1) / 2.0,
                cy0 + chip_h / 2.0,
                chip_px,
                fg,
            );

            // 进度条
            let bx0 = 16.0 * k;
            let bx1 = (LOGICAL_W - 16.0) * k;
            let by0 = 158.0 * k;
            let bh = 4.0 * k;
            gfx::fill_rrect(&mut pm, bx0, by0, bx1 - bx0, bh, bh / 2.0, c.track);
            if let Some(v) = pct {
                if v > 0 {
                    let fill_w = ((bx1 - bx0) * v as f32 / 100.0).max(bh);
                    gfx::fill_rrect(
                        &mut pm,
                        bx0,
                        by0,
                        fill_w,
                        bh,
                        bh / 2.0,
                        if low { c.warn } else { c.accent },
                    );
                }
            }

            // 页脚
            let mut foot = if updated.is_empty() {
                String::new()
            } else {
                format!("更新于 {updated}")
            };
            if let Some(drop) = &last_drop {
                if drop.t.len() >= 19 {
                    let extra = format!(" · 掉电 {}", &drop.t[11..]);
                    if gfx::measure_text(&fonts.yahei, &(foot.clone() + &extra), 12.0 * k)
                        < 200.0 * k
                    {
                        foot.push_str(&extra);
                    }
                }
            }
            gfx::draw_text_top(
                &mut pm,
                &fonts.yahei,
                &foot,
                16.0 * k,
                194.0 * k,
                12.0 * k,
                c.sub,
            );

            // 立即刷新按钮
            let bw2 = 112.0 * k;
            let bh2 = 32.0 * k;
            let rx1 = (LOGICAL_W - 16.0) * k;
            let rx0 = rx1 - bw2;
            let ry0 = 188.0 * k;
            self.panel.btn_refresh = (rx0 as i32, ry0 as i32, rx1 as i32, (ry0 + bh2) as i32);
            if hover == HOVER_REFRESH {
                gfx::fill_rrect(&mut pm, rx0, ry0, bw2, bh2, 4.0 * k, c.hover);
            } else {
                gfx::stroke_rrect(&mut pm, rx0, ry0, bw2, bh2, 4.0 * k, 1.0, c.btn_line);
            }
            let label = if refreshing {
                "刷新中…"
            } else {
                "立即刷新"
            };
            let cy = ry0 + bh2 / 2.0;
            if let Some(icon_font) = &fonts.segmdl {
                gfx::draw_text_center(
                    &mut pm,
                    icon_font,
                    "\u{E72C}",
                    rx0 + 18.0 * k,
                    cy,
                    11.0 * k,
                    c.fg,
                );
                gfx::draw_text_center(
                    &mut pm,
                    &fonts.yahei,
                    label,
                    (rx0 + 30.0 * k + rx1) / 2.0,
                    cy,
                    12.0 * k,
                    c.fg,
                );
            } else {
                gfx::draw_text_center(
                    &mut pm,
                    &fonts.yahei,
                    label,
                    (rx0 + rx1) / 2.0,
                    cy,
                    12.0 * k,
                    c.fg,
                );
            }
        } else {
            // 没有字体时仍保留可点击区域
            let bx0 = ((LOGICAL_W - 16.0 - 28.0) * k).round() as i32;
            self.panel.btn_close = (
                bx0,
                16 * k as i32,
                bx0 + (28.0 * k) as i32,
                16 * k as i32 + (28.0 * k) as i32,
            );
            let rx1 = (LOGICAL_W - 16.0) * k;
            let rx0 = rx1 - 112.0 * k;
            self.panel.btn_refresh = (
                rx0 as i32,
                (188.0 * k) as i32,
                rx1 as i32,
                (220.0 * k) as i32,
            );
        }

        // 外轮廓：1px 描边 + 圆角蒙版
        gfx::stroke_rrect(
            &mut pm,
            0.5,
            0.5,
            w as f32 - 1.0,
            h as f32 - 1.0,
            8.0 * k,
            1.0,
            c.line,
        );
        if let Some(path) = gfx::rrect_path(0.0, 0.0, w as f32, h as f32, 8.0 * k) {
            if let Some(mut mask) = Mask::new(w as u32, h as u32) {
                mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
                pm.apply_mask(&mask);
            }
        }

        let img = RgbaImage::from_pixmap(&pm);
        self.panel.base_bgra = img.to_premul_bgra();
    }

    fn panel_hit(&self, x: i32, y: i32) -> u8 {
        let inside = |b: (i32, i32, i32, i32)| x >= b.0 && x <= b.2 && y >= b.1 && y <= b.3;
        if inside(self.panel.btn_close) {
            HOVER_CLOSE
        } else if inside(self.panel.btn_refresh) {
            HOVER_REFRESH
        } else {
            HOVER_NONE
        }
    }

    fn panel_set_hover(&mut self, tag: u8) {
        if self.panel.hover == tag {
            return;
        }
        self.panel.hover = tag;
        if self.panel.visible {
            self.panel_render_layer();
            let step = self.panel.fade_step.clamp(0, 6);
            self.panel_apply_alpha(step as f32 / 6.0);
        }
    }

    fn panel_handle_message(
        &mut self,
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            windows_sys::Win32::UI::WindowsAndMessaging::WM_ACTIVATE => {
                if (wparam & 0xFFFF) as u16 == WA_INACTIVE {
                    if self.panel.visible {
                        unsafe {
                            SetTimer(hwnd, TIMER_FOCUS, 220, None);
                        }
                    }
                } else {
                    unsafe {
                        KillTimer(hwnd, TIMER_FOCUS);
                    }
                }
                0
            }
            windows_sys::Win32::UI::WindowsAndMessaging::WM_TIMER => {
                let id = wparam;
                match id {
                    TIMER_FADE => {
                        if self.panel.visible {
                            self.panel.fade_step = (self.panel.fade_step + 1).min(6);
                            let f = self.panel.fade_step as f32 / 6.0;
                            self.panel_apply_alpha(f);
                            if self.panel.fade_step >= 6 {
                                unsafe {
                                    KillTimer(hwnd, TIMER_FADE);
                                }
                            }
                        } else {
                            unsafe {
                                KillTimer(hwnd, TIMER_FADE);
                            }
                        }
                    }
                    TIMER_TOPMOST => unsafe {
                        KillTimer(hwnd, TIMER_TOPMOST);
                        SetWindowPos(
                            hwnd,
                            HWND_NOTOPMOST,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    },
                    TIMER_FOCUS => {
                        unsafe {
                            KillTimer(hwnd, TIMER_FOCUS);
                        }
                        if self.panel.visible {
                            let young = self
                                .panel
                                .shown_at
                                .map(|t| t.elapsed() < std::time::Duration::from_millis(800))
                                .unwrap_or(false);
                            if young {
                                unsafe {
                                    SetTimer(hwnd, TIMER_FOCUS, 250, None);
                                }
                            } else {
                                let fg = unsafe { GetForegroundWindow() };
                                if fg != hwnd {
                                    self.panel_hide();
                                }
                            }
                        }
                    }
                    TIMER_REFRESH_DONE => {
                        unsafe {
                            KillTimer(hwnd, TIMER_REFRESH_DONE);
                        }
                        self.panel.refreshing = false;
                        if self.panel.visible {
                            self.panel_render_layer();
                            let step = self.panel.fade_step.clamp(0, 6);
                            self.panel_apply_alpha(step as f32 / 6.0);
                        }
                    }
                    _ => {}
                }
                0
            }
            windows_sys::Win32::UI::WindowsAndMessaging::WM_MOUSEMOVE => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let tag = self.panel_hit(x, y);
                self.panel_set_hover(tag);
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
                self.panel.pressed = HOVER_NONE;
                self.panel_set_hover(HOVER_NONE);
                0
            }
            windows_sys::Win32::UI::WindowsAndMessaging::WM_LBUTTONDOWN => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                // 按下时只记录目标按钮，松开在同一按钮上时才执行。
                self.panel.pressed = self.panel_hit(x, y);
                0
            }
            windows_sys::Win32::UI::WindowsAndMessaging::WM_LBUTTONUP => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let pressed = std::mem::replace(&mut self.panel.pressed, HOVER_NONE);
                let target = button_release_target(pressed, self.panel_hit(x, y));
                match target {
                    HOVER_CLOSE => self.panel_hide(),
                    HOVER_REFRESH => {
                        self.panel.refreshing = true;
                        self.panel_render_layer();
                        let step = self.panel.fade_step.clamp(0, 6);
                        self.panel_apply_alpha(step as f32 / 6.0);
                        self.request_refresh();
                        unsafe {
                            SetTimer(hwnd, TIMER_REFRESH_DONE, 1400, None);
                        }
                    }
                    _ => {}
                }
                0
            }
            windows_sys::Win32::UI::WindowsAndMessaging::WM_KEYDOWN => {
                if wparam == 0x1B {
                    self.panel_hide();
                }
                0
            }
            windows_sys::Win32::UI::WindowsAndMessaging::WM_CLOSE => {
                self.panel_hide();
                0
            }
            windows_sys::Win32::UI::WindowsAndMessaging::WM_DESTROY => {
                self.panel.visible = false;
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_button_actions_wait_for_release_on_same_button() {
        // 按下与松开在同一按钮上：触发。
        assert_eq!(button_release_target(HOVER_CLOSE, HOVER_CLOSE), HOVER_CLOSE);
        assert_eq!(button_release_target(HOVER_REFRESH, HOVER_REFRESH), HOVER_REFRESH);
        // 按下后移到别的按钮或空白处再松开：不触发。
        assert_eq!(button_release_target(HOVER_CLOSE, HOVER_REFRESH), HOVER_NONE);
        assert_eq!(button_release_target(HOVER_REFRESH, HOVER_NONE), HOVER_NONE);
        // 没有按下（例如按下发生在窗外）：松开不触发。
        assert_eq!(button_release_target(HOVER_NONE, HOVER_CLOSE), HOVER_NONE);
        assert_eq!(button_release_target(HOVER_NONE, HOVER_NONE), HOVER_NONE);
    }
}

unsafe extern "system" fn panel_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some(app) = (unsafe { app_mut() }) else {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    app.panel_handle_message(hwnd, msg, wparam, lparam)
}
