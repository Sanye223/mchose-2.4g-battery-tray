//! 电量变化记录窗口：无边框圆角现代化窗口（自绘标题栏）+ 概览卡片 + 按天分组的记录列表。
//! 支持鼠标滚轮、拖动滚动条、清空确认、拖动边缘调整大小、最小化/最大化/关闭。
//! 数据与 Python 版 history.json 兼容。

use std::collections::{HashMap, HashSet};
use std::mem::size_of;
use std::ptr;

use crate::app::{app_mut, App};
use crate::config;
use crate::gfx::{self, Fonts, RgbaImage};
use crate::menu::{draw_menu_icon, MenuIcon};
use crate::util;
use crate::win_util;
use tiny_skia::{LineCap, LineJoin, PathBuilder, Pixmap};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromWindow, UpdateWindow,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TRACKMOUSEEVENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowRect,
    IsIconic, IsWindow, IsZoomed, KillTimer, LoadCursorW, RegisterClassExW, SetForegroundWindow,
    SetTimer, SetWindowPos, ShowWindow, HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTBOTTOM,
    HTTOPLEFT, HTTOPRIGHT, HTBOTTOMLEFT, HTBOTTOMRIGHT, HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW,
    MINMAXINFO, NCCALCSIZE_PARAMS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_MAXIMIZE,
    SW_MINIMIZE, SW_RESTORE, SW_SHOW, WM_CLOSE, WM_DESTROY, WM_DPICHANGED,
    WM_ERASEBKGND, WM_GETMINMAXINFO, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCHITTEST, WM_PAINT, WM_SIZE, WM_TIMER,
    WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
};

const HISTORY_CLASS: &str = "MchoseBatteryTray.Rust.History.v2";
const TIMER_HIST_FRAME: usize = 8;
const TIMER_HIST_TOPMOST: usize = 9;
const WM_MOUSELEAVE: u32 = 0x02A3;
const TME_LEAVE: u32 = 0x0000_0002;

const DEFAULT_W: f32 = 520.0;
const DEFAULT_H: f32 = 660.0;
const MIN_W: f32 = 430.0;
const MIN_H: f32 = 520.0;
const TITLEBAR_H: f32 = 44.0;
/// 窗口被拉宽/最大化时，内容最多铺到这么宽并居中，避免行内列被拉得太散。
const MAX_CONTENT_W: f32 = 1040.0;

const HOVER_NONE: u8 = 0;
const HOVER_CLEAR: u8 = 1;
const HOVER_CLOSE: u8 = 2;
const HOVER_MIN: u8 = 3;
const HOVER_MAX: u8 = 4;
const HOVER_TITLE_CLOSE: u8 = 5;
/// 滚动条上/下翻页（与按钮共用“按下的目标”编号，但不参与悬停高亮）。
const PRESS_SCROLL_UP: u8 = 6;
const PRESS_SCROLL_DOWN: u8 = 7;
const PRESS_THUMB: u8 = 8;
const HOVER_FOLD_ALL: u8 = 9;
/// 打开窗口时默认展开最近几天（按日期分组）。
const DEFAULT_EXPANDED_DAYS: usize = 3;

/// 只有按下和松开都落在同一个目标上才触发。
fn release_activates(pressed: u8, released: u8) -> u8 {
    if pressed != HOVER_NONE && pressed == released {
        pressed
    } else {
        HOVER_NONE
    }
}

/// 日期分组是否展开。`fold_state` 里没有记录的日期默认折叠。
fn day_expanded(fold_state: &HashMap<String, bool>, date: &str) -> bool {
    fold_state.get(date).copied().unwrap_or(false)
}

/// 最近几天默认展开；用户已手动切换过的日期保留其选择，其余日期默认折叠。
fn ensure_recent_expanded(fold_state: &mut HashMap<String, bool>, recent_dates: &[String]) {
    for date in recent_dates {
        fold_state.entry(date.clone()).or_insert(true);
    }
}

/// 历史记录中最近的若干个不同日期，按从新到旧排列。
fn recent_history_days(history: &[config::HistoryEntry], count: usize) -> Vec<String> {
    let mut days: Vec<String> = Vec::new();
    for e in history.iter().rev() {
        if days.len() >= count {
            break;
        }
        if let Some(d) = e.t.split(' ').next().filter(|d| !d.is_empty()) {
            if !days.iter().any(|x| x == d) {
                days.push(d.to_string());
            }
        }
    }
    days
}

pub struct HistoryState {
    pub hwnd: HWND,
    pub visible: bool,
    pub k: f32,
    pub scroll: f32,
    pub content_h: f32,
    pub view_h: f32,
    pub hover_btn: u8,
    /// 鼠标左键按下时命中的目标；松开且仍在同一目标上时才执行。
    pub pressed: u8,
    pub hover_row: Option<usize>,
    pub btn_clear: (i32, i32, i32, i32),
    pub btn_close: (i32, i32, i32, i32),
    pub btn_min: (i32, i32, i32, i32),
    pub btn_max: (i32, i32, i32, i32),
    pub btn_title_close: (i32, i32, i32, i32),
    pub scrollbar_rect: (i32, i32, i32, i32),
    pub thumb_rect: (i32, i32, i32, i32),
    pub dragging: bool,
    pub drag_offset: i32,
    pub icon: isize,
    pub row_rects: Vec<(i32, i32, i32, i32)>,
    /// 与 `row_rects` 对齐：日期标题行为 Some(日期)，记录行为 None。
    pub row_days: Vec<Option<String>>,
    /// 记录列表的可视区域（滚动裁剪范围），用于日期行命中与悬停判断。
    pub list_view: (i32, i32, i32, i32),
    /// 日期分组展开状态；缺省时最近三天展开，其余折叠。
    pub fold_state: HashMap<String, bool>,
    /// 左键按下时命中的日期标题；松开且仍在同一标题上时才切换折叠。
    pub pressed_day: Option<String>,
    pub btn_fold_all: (i32, i32, i32, i32),
}

impl HistoryState {
    pub fn new() -> Self {
        Self {
            hwnd: 0,
            visible: false,
            k: 1.0,
            scroll: 0.0,
            content_h: 0.0,
            view_h: 0.0,
            hover_btn: HOVER_NONE,
            pressed: HOVER_NONE,
            hover_row: None,
            btn_clear: (0, 0, 0, 0),
            btn_close: (0, 0, 0, 0),
            btn_min: (0, 0, 0, 0),
            btn_max: (0, 0, 0, 0),
            btn_title_close: (0, 0, 0, 0),
            scrollbar_rect: (0, 0, 0, 0),
            thumb_rect: (0, 0, 0, 0),
            dragging: false,
            drag_offset: 0,
            icon: 0,
            row_rects: Vec::new(),
            row_days: Vec::new(),
            list_view: (0, 0, 0, 0),
            fold_state: HashMap::new(),
            pressed_day: None,
            btn_fold_all: (0, 0, 0, 0),
        }
    }
}

pub fn register_history_class(hinst: isize) {
    unsafe {
        let mut wc: WNDCLASSEXW = std::mem::zeroed();
        wc.cbSize = size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(history_wndproc);
        wc.hInstance = hinst;
        wc.hCursor = LoadCursorW(0, IDC_ARROW);
        let class_w = util::wide(HISTORY_CLASS);
        wc.lpszClassName = class_w.as_ptr();
        RegisterClassExW(&wc);
    }
}

enum RowKind {
    Day {
        date: String,
        weekday: Option<&'static str>,
        total: usize,
        drops: usize,
    },
    Entry {
        hm: String,
        from: i32,
        to: i32,
        charging: bool,
        mode: String,
    },
}

struct Row {
    y: f32,
    h: f32,
    kind: RowKind,
}

fn is_inside(r: (i32, i32, i32, i32), x: i32, y: i32) -> bool {
    x >= r.0 && x <= r.2 && y >= r.1 && y <= r.3
}

// ---------------------------------------------------------------- 调色板

struct Palette {
    bg: [u8; 4],
    surface: [u8; 4],
    border: [u8; 4],
    divider: [u8; 4],
    fg: [u8; 4],
    sub: [u8; 4],
    faint: [u8; 4],
    accent: [u8; 4],
    accent_soft: [u8; 4],
    accent_hover: [u8; 4],
    hover: [u8; 4],
    thumb: [u8; 4],
    thumb_hover: [u8; 4],
    drop: [u8; 4],
    drop_soft: [u8; 4],
    up: [u8; 4],
    up_soft: [u8; 4],
    warn: [u8; 4],
    warn_soft: [u8; 4],
    on_accent: [u8; 4],
    close_hover: [u8; 4],
    on_close: [u8; 4],
}

fn palette(light: bool) -> Palette {
    if light {
        Palette {
            bg: [0xF2, 0xF2, 0xF5, 255],
            surface: [255, 255, 255, 255],
            border: [0, 0, 0, 22],
            divider: [0, 0, 0, 10],
            fg: [0x1B, 0x1B, 0x1F, 255],
            sub: [0x4F, 0x4F, 0x5A, 255],
            faint: [0x6E, 0x6E, 0x7A, 255],
            accent: [0x00, 0x67, 0xC0, 255],
            accent_soft: [0x00, 0x67, 0xC0, 24],
            accent_hover: [0x00, 0x59, 0xA8, 255],
            hover: [0, 0, 0, 12],
            thumb: [0, 0, 0, 60],
            thumb_hover: [0, 0, 0, 104],
            drop: [0xA8, 0x56, 0x00, 255],
            drop_soft: [0xA8, 0x56, 0x00, 24],
            up: [0x0B, 0x76, 0x42, 255],
            up_soft: [0x0B, 0x76, 0x42, 22],
            warn: [0xC4, 0x2B, 0x1C, 255],
            warn_soft: [0xC4, 0x2B, 0x1C, 20],
            on_accent: [255, 255, 255, 255],
            close_hover: [0xC4, 0x2B, 0x1C, 255],
            on_close: [255, 255, 255, 255],
        }
    } else {
        Palette {
            bg: [0x1B, 0x1B, 0x1F, 255],
            surface: [0x26, 0x26, 0x2B, 255],
            border: [255, 255, 255, 20],
            divider: [255, 255, 255, 12],
            fg: [0xF5, 0xF5, 0xF7, 255],
            sub: [0xB6, 0xB6, 0xC0, 255],
            faint: [0x94, 0x94, 0xA0, 255],
            accent: [0x60, 0xCD, 0xFF, 255],
            accent_soft: [0x60, 0xCD, 0xFF, 30],
            accent_hover: [0x7D, 0xD8, 0xFF, 255],
            hover: [255, 255, 255, 14],
            thumb: [255, 255, 255, 58],
            thumb_hover: [255, 255, 255, 100],
            drop: [0xFF, 0xAD, 0x5E, 255],
            drop_soft: [0xFF, 0xAD, 0x5E, 26],
            up: [0x6E, 0xD8, 0x9B, 255],
            up_soft: [0x6E, 0xD8, 0x9B, 24],
            warn: [0xFF, 0x99, 0xA4, 255],
            warn_soft: [0xFF, 0x99, 0xA4, 24],
            on_accent: [0x00, 0x20, 0x32, 255],
            close_hover: [0xE5, 0x33, 0x2D, 255],
            on_close: [255, 255, 255, 255],
        }
    }
}

// ---------------------------------------------------------------- 绘制小工具

fn vbase(font: &gfx::Font, px: f32, cy: f32) -> f32 {
    let (asc, _, lh) = gfx::line_metrics(font, px);
    cy - lh / 2.0 + asc
}

fn text_right(
    pm: &mut Pixmap,
    font: &gfx::Font,
    text: &str,
    right: f32,
    baseline: f32,
    px: f32,
    color: [u8; 4],
) {
    let w = gfx::measure_text(font, text, px);
    gfx::draw_text(pm, font, text, right - w, baseline, px, color);
}

fn draw_trend_icon(pm: &mut Pixmap, cx: f32, cy: f32, up: bool, px: f32, color: [u8; 4]) {
    let u = px / 16.0;
    let sw = (1.5 * u).max(1.0);
    let mut pb = PathBuilder::new();
    if up {
        pb.move_to(cx, cy + 4.6 * u);
        pb.line_to(cx, cy - 4.6 * u);
        pb.move_to(cx - 3.4 * u, cy - 1.2 * u);
        pb.line_to(cx, cy - 4.6 * u);
        pb.line_to(cx + 3.4 * u, cy - 1.2 * u);
    } else {
        pb.move_to(cx, cy - 4.6 * u);
        pb.line_to(cx, cy + 4.6 * u);
        pb.move_to(cx - 3.4 * u, cy + 1.2 * u);
        pb.line_to(cx, cy + 4.6 * u);
        pb.line_to(cx + 3.4 * u, cy + 1.2 * u);
    }
    if let Some(path) = pb.finish() {
        gfx::stroke_path(pm, &path, color, sw, LineCap::Round, LineJoin::Round);
    }
}

fn draw_caption_icon(pm: &mut Pixmap, kind: u8, cx: f32, cy: f32, k: f32, color: [u8; 4], zoomed: bool) {
    let sw = (1.2 * k).max(1.0);
    match kind {
        0 => {
            gfx::draw_line(pm, cx - 5.0 * k, cy, cx + 5.0 * k, cy, color, sw);
        }
        1 => {
            if zoomed {
                gfx::stroke_rrect(pm, cx - 1.8 * k, cy - 5.0 * k, 7.0 * k, 7.0 * k, 1.4 * k, sw, color);
                gfx::stroke_rrect(pm, cx - 5.0 * k, cy - 1.8 * k, 7.0 * k, 7.0 * k, 1.4 * k, sw, color);
            } else {
                gfx::stroke_rrect(pm, cx - 4.6 * k, cy - 4.6 * k, 9.2 * k, 9.2 * k, 1.7 * k, sw, color);
            }
        }
        _ => {
            gfx::draw_line(pm, cx - 4.7 * k, cy - 4.7 * k, cx + 4.7 * k, cy + 4.7 * k, color, sw);
            gfx::draw_line(pm, cx - 4.7 * k, cy + 4.7 * k, cx + 4.7 * k, cy - 4.7 * k, color, sw);
        }
    }
}

fn draw_trash_icon(pm: &mut Pixmap, cx: f32, cy: f32, px: f32, color: [u8; 4]) {
    let u = px / 16.0;
    let sw = (1.4 * u).max(1.0);
    let mut pb = PathBuilder::new();
    // 盖
    pb.move_to(cx - 6.0 * u, cy - 3.4 * u);
    pb.line_to(cx + 6.0 * u, cy - 3.4 * u);
    // 提手
    pb.move_to(cx - 2.2 * u, cy - 3.4 * u);
    pb.line_to(cx - 2.2 * u, cy - 5.4 * u);
    pb.line_to(cx + 2.2 * u, cy - 5.4 * u);
    pb.line_to(cx + 2.2 * u, cy - 3.4 * u);
    // 桶身
    pb.move_to(cx - 4.4 * u, cy - 3.4 * u);
    pb.line_to(cx - 3.6 * u, cy + 5.4 * u);
    pb.line_to(cx + 3.6 * u, cy + 5.4 * u);
    pb.line_to(cx + 4.4 * u, cy - 3.4 * u);
    // 内部竖线
    pb.move_to(cx - 1.6 * u, cy - 1.0 * u);
    pb.line_to(cx - 1.6 * u, cy + 3.0 * u);
    pb.move_to(cx + 1.6 * u, cy - 1.0 * u);
    pb.line_to(cx + 1.6 * u, cy + 3.0 * u);
    if let Some(path) = pb.finish() {
        gfx::stroke_path(pm, &path, color, sw, LineCap::Round, LineJoin::Round);
    }
}

/// 充电次数：一次“充电 → 拔线后第一次掉电”算一个充电周期。
/// 同一轮充电里的 +1% 记录不重复计数；拔线后即使有小的回升，也等第一次掉电再计数。
pub(crate) fn charge_cycle_count(history: &[config::HistoryEntry]) -> usize {
    let mut in_charge = false;
    let mut cycles = 0usize;
    for e in history {
        let charging = e.charging || e.mode.contains("充电");
        if e.to > e.from && charging {
            in_charge = true;
        }
        if e.to < e.from && in_charge && !e.charging {
            cycles += 1;
            in_charge = false;
        }
    }
    cycles
}

/// 累计耗电百分比：只累加掉电记录（from → to 的差值）。
/// 每累计 100% 记 1 次循环，即 `discharged_percent(history) / 100`。
pub(crate) fn discharged_percent(history: &[config::HistoryEntry]) -> u32 {
    history
        .iter()
        .filter(|e| e.to < e.from)
        .map(|e| (e.from - e.to).max(0) as u32)
        .sum()
}

impl App {
    pub(crate) fn history_open(&mut self) {
        if self.hist.hwnd != 0 && unsafe { IsWindow(self.hist.hwnd) } != 0 {
            self.history_fill();
            unsafe {
                if IsIconic(self.hist.hwnd) != 0 {
                    ShowWindow(self.hist.hwnd, SW_RESTORE);
                } else {
                    ShowWindow(self.hist.hwnd, SW_SHOW);
                }
                BringWindowToTop(self.hist.hwnd);
                SetForegroundWindow(self.hist.hwnd);
                SetFocus(self.hist.hwnd);
            }
            return;
        }
        self.history_create_window();
    }

    fn history_create_window(&mut self) {
        let k = win_util::dpi_scale();
        // 无边框自绘标题栏：窗口矩形即客户区，圆角/阴影由 DWM 提供。
        let ww = (DEFAULT_W * k).round() as i32;
        let wh = (DEFAULT_H * k).round() as i32;
        let (sw, sh) = win_util::screen_size();
        let x = (sw - ww) / 2;
        let y = ((sh - wh) / 2 - (48.0 * k).round() as i32).max((30.0 * k).round() as i32);
        let who = if self.state.device.is_empty() {
            "2.4G 设备".to_string()
        } else {
            self.state.device.clone()
        };
        let title = format!("电量记录 · {who}");
        let class_w = util::wide(HISTORY_CLASS);
        let title_w = util::wide(&title);
        let hinst = unsafe { GetModuleHandleW(ptr::null()) };
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class_w.as_ptr(),
                title_w.as_ptr(),
                WS_OVERLAPPEDWINDOW,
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
            util::log("电量记录窗口创建失败");
            return;
        }
        self.hist = HistoryState::new();
        self.hist.hwnd = hwnd;
        self.hist.k = k;
        self.hist.visible = true;

        // 窗口图标：用当前托盘图标实时渲染一张。
        let icon_img = gfx::render_icon(
            self.state.percent,
            &self.cfg.style,
            self.light_taskbar,
            self.cfg.low,
            (32.0 * k).round() as u32,
            self.state.charging,
        );
        let hicon = win_util::hicon_from_image(&icon_img);
        if hicon != 0 {
            self.hist.icon = hicon;
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW(
                    hwnd,
                    0x0080, // WM_SETICON
                    0,
                    hicon,
                );
                windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW(hwnd, 0x0080, 1, hicon);
            }
        }

        unsafe {
            ShowWindow(hwnd, SW_SHOW);
            win_util::set_dwm_round_dark(hwnd, !self.light_taskbar);
            SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            BringWindowToTop(hwnd);
            SetForegroundWindow(hwnd);
            SetFocus(hwnd);
            win_util::dismiss_startup_cursor();
            SetTimer(hwnd, TIMER_HIST_TOPMOST, 1200, None);
            SetTimer(hwnd, TIMER_HIST_FRAME, 60, None);
        }
        self.hist.dragging = false;
        self.hist.hover_btn = HOVER_NONE;
        self.hist.pressed = HOVER_NONE;
        self.hist.hover_row = None;
        self.hist.scroll = 0.0;
        self.history_fill();
    }

    pub(crate) fn history_close(&mut self) {
        if self.hist.hwnd != 0 {
            unsafe {
                DestroyWindow(self.hist.hwnd);
            }
        }
    }

    fn history_cleanup(&mut self) {
        if self.hist.icon != 0 {
            win_util::destroy_icon(self.hist.icon);
        }
        self.hist.hwnd = 0;
        self.hist.visible = false;
        self.hist.icon = 0;
        self.hist.dragging = false;
        self.hist.hover_btn = HOVER_NONE;
        self.hist.pressed = HOVER_NONE;
        self.hist.pressed_day = None;
        self.hist.hover_row = None;
        self.hist.scroll = 0.0;
        self.hist.row_rects.clear();
        self.hist.row_days.clear();
        self.hist.fold_state.clear();
        self.hist.btn_fold_all = (0, 0, 0, 0);
    }

    /// 数据变化/首次打开后刷新：回到列表顶部（与 Python `txt.see("1.0")` 一致）。
    fn history_fill(&mut self) {
        self.hist.scroll = 0.0;
        self.hist.hover_row = None;
        if self.hist.hwnd != 0 {
            unsafe {
                InvalidateRect(self.hist.hwnd, ptr::null(), 0);
                UpdateWindow(self.hist.hwnd);
            }
        }
    }

    fn history_clear_confirm(&mut self) {
        if !win_util::message_box_yes_no(self.hist.hwnd, "清空全部电量变化记录？", "电量记录")
        {
            return;
        }
        self.history.clear();
        self.hist.fold_state.clear();
        self.hist.pressed_day = None;
        self.last_drop = None;
        config::save_history(&[]);
        self.history_fill();
        if self.panel.visible {
            self.panel_on_worker_update();
        }
    }

    fn history_toggle_day(&mut self, date: &str) {
        let expanded = day_expanded(&self.hist.fold_state, date);
        self.hist.fold_state.insert(date.to_string(), !expanded);
        self.history_invalidate();
    }

    fn history_fold_all(&mut self) {
        let dates: HashSet<String> = self
            .history
            .iter()
            .filter_map(|e| e.t.split(' ').next())
            .filter(|d| !d.is_empty())
            .map(|d| d.to_string())
            .collect();
        if dates.is_empty() {
            return;
        }
        let any_expanded = dates
            .iter()
            .any(|d| day_expanded(&self.hist.fold_state, d));
        let expand = !any_expanded;
        for date in dates {
            self.hist.fold_state.insert(date, expand);
        }
        self.hist.scroll = 0.0;
        self.hist.hover_row = None;
        self.hist.pressed_day = None;
        self.history_invalidate();
    }

    fn history_day_at(&self, x: i32, y: i32) -> Option<String> {
        if !is_inside(self.hist.list_view, x, y) {
            return None;
        }
        self.hist
            .row_days
            .iter()
            .enumerate()
            .find_map(|(i, day)| match day {
                Some(date)
                    if self
                        .hist
                        .row_rects
                        .get(i)
                        .map(|r| is_inside(*r, x, y))
                        .unwrap_or(false) =>
                {
                    Some(date.clone())
                }
                _ => None,
            })
    }

    fn history_scroll_max(&self) -> f32 {
        (self.hist.content_h - self.hist.view_h).max(0.0)
    }

    fn history_clamp_scroll(&mut self) {
        let max = self.history_scroll_max();
        let s = self.hist.scroll.clamp(0.0, max);
        self.hist.scroll = s;
    }

    pub(crate) fn history_invalidate(&mut self) {
        if self.hist.hwnd != 0 {
            unsafe {
                InvalidateRect(self.hist.hwnd, ptr::null(), 0);
            }
        }
    }

    pub(crate) fn history_render(&mut self, cw: i32, ch: i32) -> Option<RgbaImage> {
        if cw <= 0 || ch <= 0 {
            return None;
        }
        let k = self.hist.k.max(0.5);
        let light = self.light_taskbar;
        let p = palette(light);
        let fonts: &'static Fonts = gfx::fonts()?;
        let mut pm = Pixmap::new(cw as u32, ch as u32)?;
        pm.fill(tiny_skia::Color::from_rgba8(p.bg[0], p.bg[1], p.bg[2], 255));

        // 最近三天默认展开，其余日期默认折叠；用户手动切换过的日期保留选择。
        let recent_days = recent_history_days(&self.history, DEFAULT_EXPANDED_DAYS);
        ensure_recent_expanded(&mut self.hist.fold_state, &recent_days);
        let mut seen_days: HashSet<&str> = HashSet::new();
        let mut any_expanded = false;
        for e in &self.history {
            if let Some(d) = e.t.split(' ').next() {
                if !d.is_empty() && seen_days.insert(d) && day_expanded(&self.hist.fold_state, d) {
                    any_expanded = true;
                    break;
                }
            }
        }
        let fold_label = if any_expanded { "全部收起" } else { "全部展开" };

        let w = cw as f32;
        let h = ch as f32;
        let m0 = 20.0 * k;
        let content_w = (w - 2.0 * m0).min(MAX_CONTENT_W * k).max(200.0 * k);
        let m = ((w - content_w) / 2.0).max(m0);
        let zoomed = unsafe { IsZoomed(self.hist.hwnd) != 0 };

        // ---------------- 自绘标题栏 ----------------
        let tb_h = TITLEBAR_H * k;
        let cap_w = 46.0 * k;
        let close_x = w - cap_w;
        let max_x = close_x - cap_w;
        let min_x = max_x - cap_w;
        self.hist.btn_min = (
            min_x.round() as i32,
            0,
            max_x.round() as i32,
            tb_h.round() as i32,
        );
        self.hist.btn_max = (
            max_x.round() as i32,
            0,
            close_x.round() as i32,
            tb_h.round() as i32,
        );
        self.hist.btn_title_close = (
            close_x.round() as i32,
            0,
            w.round() as i32,
            tb_h.round() as i32,
        );
        let caps = [
            (0u8, HOVER_MIN, min_x),
            (1u8, HOVER_MAX, max_x),
            (2u8, HOVER_TITLE_CLOSE, close_x),
        ];
        for (kind, hover_id, x0) in caps {
            let hovered = self.hist.hover_btn == hover_id;
            if hovered {
                let bg = if kind == 2 { p.close_hover } else { p.hover };
                gfx::fill_rrect(&mut pm, x0, 0.0, cap_w, tb_h, 0.0, bg);
            }
            let col = if hovered && kind == 2 {
                p.on_close
            } else if hovered {
                p.fg
            } else {
                p.sub
            };
            draw_caption_icon(
                &mut pm,
                kind,
                x0 + cap_w / 2.0,
                tb_h / 2.0,
                k,
                col,
                zoomed,
            );
        }

        // 应用图标 + 标题
        let icon_sz = 22.0 * k;
        let ix = m;
        let iy = (tb_h - icon_sz) / 2.0;
        gfx::fill_rrect(&mut pm, ix, iy, icon_sz, icon_sz, 6.0 * k, p.accent_soft);
        draw_menu_icon(
            &mut pm,
            MenuIcon::Clock,
            ix + icon_sz / 2.0,
            iy + icon_sz / 2.0,
            13.0 * k,
            p.accent,
        );
        let title_px = 14.0 * k;
        let tbase = vbase(&fonts.yahei_bold, title_px, tb_h / 2.0);
        let tx = ix + icon_sz + 8.0 * k;
        let pen = gfx::draw_text(&mut pm, &fonts.yahei_bold, "电量记录", tx, tbase, title_px, p.fg);
        let dev_text = if self.state.device.is_empty() {
            "2.4G 设备".to_string()
        } else {
            self.state.device.clone()
        };
        let dev_full = format!("· {dev_text}");
        let avail = (min_x - 10.0 * k - pen - 8.0 * k).max(0.0);
        let dev = gfx::ellipsize(&fonts.yahei, &dev_full, 12.5 * k, avail);
        gfx::draw_text(
            &mut pm,
            &fonts.yahei,
            &dev,
            pen + 8.0 * k,
            tbase,
            12.5 * k,
            p.sub,
        );
        // 标题栏底部分隔线
        gfx::fill_rrect(&mut pm, 0.0, tb_h - 1.0, w, 1.0, 0.0, p.border);

        // ---------------- 标题区 ----------------
        // 不显示大标题，直接以设备状态行开头。
        let sub_px = 13.0 * k;
        let sub_top = tb_h + 15.0 * k;
        let dev_name = if self.state.device.is_empty() {
            "2.4G 设备".to_string()
        } else {
            self.state.device.clone()
        };
        let mut subline = format!(
            "{dev_name} · {}",
            if self.state.mode.is_empty() {
                "未连接"
            } else {
                &self.state.mode
            }
        );
        if !self.state.updated.is_empty() {
            subline.push_str(&format!(" · 更新于 {}", self.state.updated));
        }
        let subline = gfx::ellipsize(&fonts.yahei, &subline, sub_px, w - 2.0 * m);
        gfx::draw_text_top(&mut pm, &fonts.yahei, &subline, m, sub_top, sub_px, p.sub);
        let (_, _, sub_lh) = gfx::line_metrics(&fonts.yahei, sub_px);

        // ---------------- 统计卡片 ----------------
        let cards_top = sub_top + sub_lh + 10.0 * k;
        let card_gap = 10.0 * k;
        let card_w = ((w - 2.0 * m - card_gap * 2.0) / 3.0).max(40.0 * k);
        let card_h = 44.0 * k;
        let total = self.history.len();
        let charge_cycles = charge_cycle_count(&self.history);
        let discharged = discharged_percent(&self.history);
        let battery_cycles = discharged / 100;
        let stats: [(&str, usize, [u8; 4]); 3] = [
            ("总变化", total, p.fg),
            ("充电次数", charge_cycles, p.up),
            ("循环次数", battery_cycles as usize, p.accent),
        ];
        for (i, (label, value, vcol)) in stats.iter().enumerate() {
            let cx0 = m + i as f32 * (card_w + card_gap);
            gfx::fill_rrect(&mut pm, cx0, cards_top, card_w, card_h, 10.0 * k, p.surface);
            gfx::stroke_rrect(
                &mut pm, cx0, cards_top, card_w, card_h, 10.0 * k, 1.0, p.border,
            );
            // 紧凑单行：标签在左，数字与「次」靠右；窄窗口时自动缩小数字字号。
            let cy = cards_top + card_h / 2.0;
            let pad = 11.0 * k;
            let label_px = 12.5 * k;
            let label_w = gfx::measure_text(&fonts.yahei, label, label_px);
            gfx::draw_text(
                &mut pm,
                &fonts.yahei,
                label,
                cx0 + pad,
                vbase(&fonts.yahei, label_px, cy),
                label_px,
                p.sub,
            );
            let num = value.to_string();
            let unit_px = 11.5 * k;
            let gap_unit = 3.0 * k;
            let unit_w = gfx::measure_text(&fonts.yahei, "次", unit_px);
            let available = card_w - pad * 2.0;
            let mut num_px = 21.0 * k;
            let mut num_w = gfx::measure_text(&fonts.seguisb, &num, num_px);
            while label_w + 5.0 * k + num_w + gap_unit + unit_w > available
                && num_px > 13.0 * k
            {
                num_px -= 1.0 * k;
                num_w = gfx::measure_text(&fonts.seguisb, &num, num_px);
            }
            let value_x = cx0 + card_w - pad - (num_w + gap_unit + unit_w);
            gfx::draw_text(
                &mut pm,
                &fonts.seguisb,
                &num,
                value_x,
                vbase(&fonts.seguisb, num_px, cy),
                num_px,
                *vcol,
            );
            gfx::draw_text(
                &mut pm,
                &fonts.yahei,
                "次",
                value_x + num_w + gap_unit,
                vbase(&fonts.yahei, unit_px, cy),
                unit_px,
                p.sub,
            );
        }

        // ---------------- 最近掉电提示条 ----------------
        let banner_y = cards_top + card_h + 10.0 * k;
        let banner_h = 34.0 * k;
        gfx::fill_rrect(&mut pm, m, banner_y, w - 2.0 * m, banner_h, 9.0 * k, p.surface);
        gfx::stroke_rrect(
            &mut pm,
            m,
            banner_y,
            w - 2.0 * m,
            banner_h,
            9.0 * k,
            1.0,
            p.border,
        );
        let bcy = banner_y + banner_h / 2.0;
        if let Some(last) = self.last_drop.clone() {
            let ts = last.t.get(5..).unwrap_or(&last.t);
            gfx::fill_circle(&mut pm, m + 19.0 * k, bcy, 11.0 * k, p.drop_soft);
            draw_trend_icon(&mut pm, m + 19.0 * k, bcy, false, 12.0 * k, p.drop);
            let px = 12.5 * k;
            let x = gfx::draw_text(
                &mut pm,
                &fonts.yahei_bold,
                "最近掉电",
                m + 37.0 * k,
                vbase(&fonts.yahei_bold, px, bcy),
                px,
                p.drop,
            );
            let val = format!("{ts}  ·  {}% → {}%", last.from, last.to);
            let val_end = gfx::draw_text(
                &mut pm,
                &fonts.yahei,
                &val,
                x + 10.0 * k,
                vbase(&fonts.yahei, px, bcy),
                px,
                p.fg,
            );
            // 右侧补充“累计耗电”，让“循环次数 = 累计耗电 ÷ 100”的含义一目了然。
            let consumed = format!("累计耗电 {discharged}%");
            let cw = gfx::measure_text(&fonts.yahei, &consumed, 10.5 * k);
            let right = m + (w - 2.0 * m) - 14.0 * k;
            if val_end + 14.0 * k + cw < right {
                text_right(
                    &mut pm,
                    &fonts.yahei,
                    &consumed,
                    right,
                    vbase(&fonts.yahei, 11.5 * k, bcy),
                    11.5 * k,
                    p.sub,
                );
            }
        } else {
            gfx::fill_circle(&mut pm, m + 19.0 * k, bcy, 11.0 * k, p.accent_soft);
            draw_menu_icon(
                &mut pm,
                MenuIcon::Clock,
                m + 19.0 * k,
                bcy,
                12.0 * k,
                p.accent,
            );
            gfx::draw_text(
                &mut pm,
                &fonts.yahei,
                "还没有掉电记录",
                m + 37.0 * k,
                vbase(&fonts.yahei, 12.5 * k, bcy),
                12.5 * k,
                p.sub,
            );
        }

        // ---------------- 记录列表卡片 ----------------
        let footer_h = 70.0 * k;
        let list_top = banner_y + banner_h + 12.0 * k;
        let list_bottom = (h - footer_h).max(list_top + 80.0 * k).min(h - 8.0 * k);
        let card_x = m;
        let card_w2 = w - 2.0 * m;
        gfx::fill_rrect(
            &mut pm,
            card_x,
            list_top,
            card_w2,
            list_bottom - list_top,
            12.0 * k,
            p.surface,
        );
        gfx::stroke_rrect(
            &mut pm,
            card_x,
            list_top,
            card_w2,
            list_bottom - list_top,
            12.0 * k,
            1.0,
            p.border,
        );

        // 收紧表头区域：列标题上移，靠近「变化明细」标题。
        let head_h = 62.0 * k;
        let title_cy = list_top + 22.0 * k;
        gfx::draw_text(
            &mut pm,
            &fonts.yahei_bold,
            "变化明细",
            card_x + 16.0 * k,
            vbase(&fonts.yahei_bold, 14.5 * k, title_cy),
            14.5 * k,
            p.fg,
        );
        // 标题行右侧：全部展开 / 全部收起 文字按钮，以及时间排序提示。
        let sort_right = card_x + card_w2 - 16.0 * k;
        if self.history.is_empty() {
            text_right(
                &mut pm,
                &fonts.yahei,
                "按时间倒序",
                sort_right,
                vbase(&fonts.yahei, 11.5 * k, title_cy),
                11.5 * k,
                p.faint,
            );
            self.hist.btn_fold_all = (0, 0, 0, 0);
        } else {
            let fold_px = 12.0 * k;
            let fold_w = gfx::measure_text(&fonts.yahei, fold_label, fold_px);
            let fold_right = sort_right;
            let fold_hovered = self.hist.hover_btn == HOVER_FOLD_ALL;
            gfx::draw_text(
                &mut pm,
                &fonts.yahei,
                fold_label,
                fold_right - fold_w,
                vbase(&fonts.yahei, fold_px, title_cy),
                fold_px,
                if fold_hovered { p.accent_hover } else { p.accent },
            );
            text_right(
                &mut pm,
                &fonts.yahei,
                "按时间倒序",
                fold_right - fold_w - 12.0 * k,
                vbase(&fonts.yahei, 11.5 * k, title_cy),
                11.5 * k,
                p.faint,
            );
            self.hist.btn_fold_all = (
                (fold_right - fold_w - 6.0 * k).round() as i32,
                (title_cy - 12.0 * k).round() as i32,
                (fold_right + 6.0 * k).round() as i32,
                (title_cy + 12.0 * k).round() as i32,
            );
        }

        let card_pad = 14.0 * k;
        let sb_w = 12.0 * k;
        let view_x = (card_x + card_pad).round() as i32;
        let view_w = ((card_w2 - card_pad * 2.0 - sb_w).round() as i32).max(10);
        let view_y = (list_top + head_h).round() as i32;
        let view_h = ((list_bottom - view_y as f32 - 8.0 * k).round() as i32).max(10);
        let view_xf = view_x as f32;
        let view_wf = view_w as f32;
        let view_yf = view_y as f32;
        let view_hf = view_h as f32;

        // 列标题（与行内列对齐）
        // 时间列与日期标题文字左对齐（日期从 22k 处开始），其余列按加大后的字宽留足间距。
        let col_time = 22.0 * k;
        let col_change = 88.5 * k;
        let col_delta = 197.5 * k;
        let col_kind = 251.5 * k;
        let col_px = 12.0 * k;
        let col_cy = list_top + head_h - 15.0 * k;
        let col_base = vbase(&fonts.yahei, col_px, col_cy);
        gfx::draw_text(&mut pm, &fonts.yahei, "时间", view_xf + col_time, col_base, col_px, p.faint);
        gfx::draw_text(&mut pm, &fonts.yahei, "电量变化", view_xf + col_change, col_base, col_px, p.faint);
        gfx::draw_text(&mut pm, &fonts.yahei, "幅度", view_xf + col_delta, col_base, col_px, p.faint);
        gfx::draw_text(&mut pm, &fonts.yahei, "类型", view_xf + col_kind, col_base, col_px, p.faint);
        text_right(
            &mut pm,
            &fonts.yahei,
            "连接方式",
            view_xf + view_wf - 4.0 * k,
            col_base,
            col_px,
            p.faint,
        );
        gfx::fill_rrect(
            &mut pm,
            view_xf - 1.0,
            list_top + head_h - 1.0,
            view_wf + 2.0 + sb_w,
            1.0,
            0.0,
            p.border,
        );

        // ---------------- 构建行 ----------------
        // 收紧日期分组与条目的行高，减少列表里上下留白。
        let day_h = 26.0;
        let entry_h = 32.0;
        let top_pad = 0.0;
        let mut rows: Vec<Row> = Vec::new();
        let mut y = top_pad;
        if !self.history.is_empty() {
            let mut day = String::new();
            for e in self.history.iter().rev() {
                let d = e.t.split(' ').next().unwrap_or("").to_string();
                if d != day {
                    day = d.clone();
                    let day_total = self.history.iter().filter(|r| r.t.starts_with(&d)).count();
                    let day_drops = self
                        .history
                        .iter()
                        .filter(|r| r.t.starts_with(&d) && r.to < r.from)
                        .count();
                    rows.push(Row {
                        y,
                        h: day_h,
                        kind: RowKind::Day {
                            date: d,
                            weekday: util::weekday_cn(&e.t),
                            total: day_total,
                            drops: day_drops,
                        },
                    });
                    y += day_h;
                }
                if day_expanded(&self.hist.fold_state, &day) {
                    rows.push(Row {
                        y,
                        h: entry_h,
                        kind: RowKind::Entry {
                            hm: e.t.split(' ').nth(1).unwrap_or("").to_string(),
                            from: e.from,
                            to: e.to,
                            charging: e.charging,
                            mode: e.mode.clone(),
                        },
                    });
                    y += entry_h;
                }
            }
        }
        let total_h = y;
        let view_h_log = view_hf / k;
        let max_scroll = (total_h - view_h_log).max(0.0);
        let scroll = self.hist.scroll.clamp(0.0, max_scroll);

        // ---------------- 绘制内容（离屏，便于裁剪/滚动） ----------------
        let mut cpm = Pixmap::new(view_w as u32, view_h as u32)?;
        let mut row_rects: Vec<(i32, i32, i32, i32)> = Vec::with_capacity(rows.len());
        let mut row_days: Vec<Option<String>> = Vec::with_capacity(rows.len());

        if self.history.is_empty() {
            let cx = view_wf / 2.0;
            let cy0 = (view_hf * 0.30).max(64.0 * k);
            gfx::fill_circle(&mut cpm, cx, cy0, 30.0 * k, p.accent_soft);
            draw_menu_icon(&mut cpm, MenuIcon::Clock, cx, cy0, 28.0 * k, p.accent);
            gfx::draw_text_center(
                &mut cpm,
                &fonts.yahei_bold,
                "还没有电量记录",
                cx,
                cy0 + 50.0 * k,
                15.0 * k,
                p.fg,
            );
            let line_px = 13.0 * k;
            gfx::draw_text_center(
                &mut cpm,
                &fonts.yahei,
                "电量每变化 1% 就会记一条（掉电、充电都记），",
                cx,
                cy0 + 78.0 * k,
                line_px,
                p.sub,
            );
            gfx::draw_text_center(
                &mut cpm,
                &fonts.yahei,
                "插线充电时每 10 秒检查一次，掉电时间精确到秒。",
                cx,
                cy0 + 98.0 * k,
                line_px,
                p.sub,
            );
        } else {
            for (idx, row) in rows.iter().enumerate() {
                let ry = (row.y - scroll) * k;
                let rh = row.h * k;
                let visible = ry + rh > 0.0 && ry < view_hf;
                if visible {
                    match &row.kind {
                        RowKind::Day {
                            date,
                            weekday,
                            total,
                            drops,
                        } => {
                            let cy = ry + rh / 2.0;
                            let hovered = self.hist.hover_row == Some(idx);
                            if hovered {
                                gfx::fill_rrect(
                                    &mut cpm,
                                    0.0,
                                    ry + 1.0 * k,
                                    view_wf,
                                    rh - 2.0 * k,
                                    7.0 * k,
                                    p.hover,
                                );
                            }
                            // 折叠箭头：向右表示已折叠，向下表示已展开。
                            let chev_col = if hovered { p.fg } else { p.sub };
                            let sw = 1.6 * k;
                            if day_expanded(&self.hist.fold_state, date) {
                                gfx::draw_line(
                                    &mut cpm,
                                    6.0 * k,
                                    cy - 2.5 * k,
                                    10.5 * k,
                                    cy + 2.0 * k,
                                    chev_col,
                                    sw,
                                );
                                gfx::draw_line(
                                    &mut cpm,
                                    10.5 * k,
                                    cy + 2.0 * k,
                                    15.0 * k,
                                    cy - 2.5 * k,
                                    chev_col,
                                    sw,
                                );
                            } else {
                                gfx::draw_line(
                                    &mut cpm,
                                    9.0 * k,
                                    cy - 4.0 * k,
                                    13.0 * k,
                                    cy,
                                    chev_col,
                                    sw,
                                );
                                gfx::draw_line(
                                    &mut cpm,
                                    13.0 * k,
                                    cy,
                                    9.0 * k,
                                    cy + 4.0 * k,
                                    chev_col,
                                    sw,
                                );
                            }
                            let date_px = 16.0 * k;
                            let x = gfx::draw_text(
                                &mut cpm,
                                &fonts.yahei_bold,
                                date,
                                22.0 * k,
                                vbase(&fonts.yahei_bold, date_px, cy),
                                date_px,
                                p.accent,
                            );
                            if let Some(wd) = weekday {
                                let chip_px = 12.0 * k;
                                let cw = gfx::measure_text(&fonts.yahei, wd, chip_px) + 16.0 * k;
                                let chh = 21.0 * k;
                                let cx0 = x + 8.0 * k;
                                gfx::fill_rrect(
                                    &mut cpm,
                                    cx0,
                                    cy - chh / 2.0,
                                    cw,
                                    chh,
                                    6.0 * k,
                                    p.accent_soft,
                                );
                                gfx::draw_text_center(
                                    &mut cpm,
                                    &fonts.yahei,
                                    wd,
                                    cx0 + cw / 2.0,
                                    cy,
                                    chip_px,
                                    p.accent,
                                );
                            }
                            let count_txt = format!("{total} 条变化 · 掉电 {drops}");
                            text_right(
                                &mut cpm,
                                &fonts.yahei,
                                &count_txt,
                                view_wf - 6.0 * k,
                                vbase(&fonts.yahei, 12.0 * k, cy),
                                12.0 * k,
                                p.faint,
                            );
                        }
                        RowKind::Entry {
                            hm,
                            from,
                            to,
                            charging,
                            mode,
                        } => {
                            if self.hist.hover_row == Some(idx) {
                                gfx::fill_rrect(
                                    &mut cpm,
                                    0.0,
                                    ry + 1.0 * k,
                                    view_wf,
                                    rh - 2.0 * k,
                                    7.0 * k,
                                    p.hover,
                                );
                            }
                            let cy = ry + rh / 2.0;
                            let time_px = 14.5 * k;
                            gfx::draw_text(
                                &mut cpm,
                                &fonts.seguisb,
                                hm,
                                col_time,
                                vbase(&fonts.seguisb, time_px, cy),
                                time_px,
                                p.sub,
                            );

                            let val_px = 15.0 * k;
                            let vbase_v = vbase(&fonts.seguisb, val_px, cy);
                            let x = gfx::draw_text(
                                &mut cpm,
                                &fonts.seguisb,
                                &format!("{from}%"),
                                col_change,
                                vbase_v,
                                val_px,
                                p.sub,
                            );
                            let x = gfx::draw_text(
                                &mut cpm,
                                &fonts.seguisb,
                                " → ",
                                x,
                                vbase_v,
                                val_px,
                                p.faint,
                            );
                            gfx::draw_text(
                                &mut cpm,
                                &fonts.seguisb,
                                &format!("{to}%"),
                                x,
                                vbase_v,
                                val_px,
                                p.fg,
                            );

                            let delta = *to - *from;
                            let (dcol, dsoft) = if delta < 0 {
                                (p.drop, p.drop_soft)
                            } else if delta > 0 {
                                (p.up, p.up_soft)
                            } else {
                                (p.sub, p.hover)
                            };
                            let dtxt = format!("{delta:+}%");
                            let dpx = 13.5 * k;
                            let dw = gfx::measure_text(&fonts.seguisb, &dtxt, dpx);
                            let pw = dw + 14.0 * k;
                            let ph = 22.0 * k;
                            gfx::fill_rrect(
                                &mut cpm,
                                col_delta,
                                cy - ph / 2.0,
                                pw,
                                ph,
                                6.0 * k,
                                dsoft,
                            );
                            gfx::draw_text_center(
                                &mut cpm,
                                &fonts.seguisb,
                                &dtxt,
                                col_delta + pw / 2.0,
                                cy,
                                dpx,
                                dcol,
                            );

                            let kind = if delta < 0 {
                                "掉电"
                            } else if *charging {
                                "充电"
                            } else {
                                "回升"
                            };
                            gfx::draw_text(
                                &mut cpm,
                                &fonts.yahei_bold,
                                kind,
                                col_kind,
                                vbase(&fonts.yahei_bold, 13.0 * k, cy),
                                13.0 * k,
                                dcol,
                            );

                            if !mode.is_empty() {
                                let mpx = 13.5 * k;
                                let mw = gfx::measure_text(&fonts.yahei_bold, mode, mpx);
                                // 给类型列（约 26k 字宽）与间距留出 30k，窄窗口下连接方式尽量完整显示。
                                let max_w = (view_wf - 6.0 * k - col_kind - 30.0 * k).max(40.0 * k);
                                let mtxt = if mw > max_w {
                                    gfx::ellipsize(&fonts.yahei_bold, mode, mpx, max_w)
                                } else {
                                    mode.clone()
                                };
                                text_right(
                                    &mut cpm,
                                    &fonts.yahei_bold,
                                    &mtxt,
                                    view_wf - 6.0 * k,
                                    vbase(&fonts.yahei_bold, mpx, cy),
                                    mpx,
                                    p.sub,
                                );
                            }

                            // 条目之间的细分隔线
                            if let Some(next) = rows.get(idx + 1) {
                                if matches!(next.kind, RowKind::Entry { .. }) {
                                    gfx::fill_rrect(
                                        &mut cpm,
                                        4.0 * k,
                                        ry + rh - 1.0,
                                        view_wf - 8.0 * k,
                                        1.0,
                                        0.0,
                                        p.divider,
                                    );
                                }
                            }
                        }
                    }
                }
                row_rects.push((
                    view_x,
                    view_y + ry.round() as i32,
                    view_x + view_w,
                    view_y + (ry + rh).round() as i32,
                ));
                row_days.push(match &row.kind {
                    RowKind::Day { date, .. } => Some(date.clone()),
                    RowKind::Entry { .. } => None,
                });
            }
        }

        let content_img = RgbaImage::from_pixmap(&cpm);
        gfx::draw_image(&mut pm, &content_img, view_x, view_y, 1.0);

        // ---------------- 滚动条 ----------------
        let sb_x = view_x + view_w;
        let sb_xf = sb_x as f32;
        let track_top = view_yf;
        let track_h = view_hf.max(1.0);
        let thumb_h = if max_scroll > 0.0 {
            (track_h * view_h_log / total_h.max(1.0)).max(28.0 * k).min(track_h)
        } else {
            track_h
        };
        let thumb_top = if max_scroll > 0.0 {
            track_top + (track_h - thumb_h) * (scroll / max_scroll)
        } else {
            track_top
        };
        let thumb_w = 4.0 * k;
        if max_scroll > 0.0 {
            gfx::fill_rrect(
                &mut pm,
                sb_xf + (sb_w - thumb_w) / 2.0,
                thumb_top,
                thumb_w,
                thumb_h,
                thumb_w / 2.0,
                if self.hist.dragging { p.thumb_hover } else { p.thumb },
            );
        }
        self.hist.scrollbar_rect = (
            sb_x,
            view_y,
            sb_x + sb_w.round() as i32,
            view_y + view_h,
        );
        self.hist.list_view = (view_x, view_y, view_x + view_w, view_y + view_h);
        self.hist.thumb_rect = (
            sb_x,
            thumb_top.round() as i32,
            sb_x + sb_w.round() as i32,
            (thumb_top + thumb_h.min(track_h)).round() as i32,
        );

        // ---------------- 底部按钮 ----------------
        let btn_h = 36.0 * k;
        let btn_y = h - 16.0 * k - btn_h;
        let clear_w = 112.0 * k;
        let clear_x = m;
        let close_w = 96.0 * k;
        let close_xb = w - m - close_w;
        self.hist.btn_clear = (
            clear_x.round() as i32,
            btn_y.round() as i32,
            (clear_x + clear_w).round() as i32,
            (btn_y + btn_h).round() as i32,
        );
        self.hist.btn_close = (
            close_xb.round() as i32,
            btn_y.round() as i32,
            (close_xb + close_w).round() as i32,
            (btn_y + btn_h).round() as i32,
        );

        // 清空记录（次要按钮 / 危险态）
        let clear_hover = self.hist.hover_btn == HOVER_CLEAR;
        gfx::fill_rrect(
            &mut pm,
            clear_x,
            btn_y,
            clear_w,
            btn_h,
            8.0 * k,
            if clear_hover { p.warn_soft } else { p.surface },
        );
        gfx::stroke_rrect(
            &mut pm,
            clear_x,
            btn_y,
            clear_w,
            btn_h,
            8.0 * k,
            1.0,
            if clear_hover { p.warn } else { p.border },
        );
        let clear_fg = if clear_hover { p.warn } else { p.fg };
        let cpx = 13.5 * k;
        let label_w = gfx::measure_text(&fonts.yahei, "清空记录", cpx);
        let content_w = 16.0 * k + 8.0 * k + label_w;
        let c0 = clear_x + (clear_w - content_w) / 2.0;
        draw_trash_icon(&mut pm, c0 + 8.0 * k, btn_y + btn_h / 2.0, 16.0 * k, clear_fg);
        gfx::draw_text(
            &mut pm,
            &fonts.yahei,
            "清空记录",
            c0 + 24.0 * k,
            vbase(&fonts.yahei, cpx, btn_y + btn_h / 2.0),
            cpx,
            clear_fg,
        );

        // 关闭（主按钮）
        let close_hover = self.hist.hover_btn == HOVER_CLOSE;
        gfx::fill_rrect(
            &mut pm,
            close_xb,
            btn_y,
            close_w,
            btn_h,
            8.0 * k,
            if close_hover { p.accent_hover } else { p.accent },
        );
        gfx::draw_text_center(
            &mut pm,
            &fonts.yahei_bold,
            "关闭",
            close_xb + close_w / 2.0,
            btn_y + btn_h / 2.0,
            14.0 * k,
            p.on_accent,
        );

        self.hist.scroll = scroll.clamp(0.0, max_scroll);
        self.hist.content_h = total_h;
        self.hist.view_h = view_h_log;
        self.hist.row_rects = row_rects;
        self.hist.row_days = row_days;
        Some(RgbaImage::from_pixmap(&pm))
    }

    fn history_nchittest(&self, hwnd: HWND, x: i32, y: i32) -> LRESULT {
        let k = self.hist.k.max(0.5);
        let zoomed = unsafe { IsZoomed(hwnd) != 0 };
        if !zoomed {
            let mut rc: RECT = unsafe { std::mem::zeroed() };
            unsafe {
                GetClientRect(hwnd, &mut rc);
            }
            let w = rc.right;
            let h = rc.bottom;
            let border = (6.0 * k).round().max(4.0) as i32;
            let corner = border + (6.0 * k).round() as i32;
            let left = x < border;
            let right = x >= w - border;
            let top = y < border;
            let bottom = y >= h - border;
            let left_c = x < corner;
            let right_c = x >= w - corner;
            let top_c = y < corner;
            let bottom_c = y >= h - corner;
            if (top && left_c) || (left && top_c) {
                return HTTOPLEFT as LRESULT;
            }
            if (top && right_c) || (right && top_c) {
                return HTTOPRIGHT as LRESULT;
            }
            if (bottom && left_c) || (left && bottom_c) {
                return HTBOTTOMLEFT as LRESULT;
            }
            if (bottom && right_c) || (right && bottom_c) {
                return HTBOTTOMRIGHT as LRESULT;
            }
            if left {
                return HTLEFT as LRESULT;
            }
            if right {
                return HTRIGHT as LRESULT;
            }
            if top {
                return HTTOP as LRESULT;
            }
            if bottom {
                return HTBOTTOM as LRESULT;
            }
        }
        // 自绘标题栏按钮要当客户端处理，才能收到悬停与点击
        for b in [self.hist.btn_min, self.hist.btn_max, self.hist.btn_title_close] {
            if is_inside(b, x, y) {
                return HTCLIENT as LRESULT;
            }
        }
        let tb = (TITLEBAR_H * k).round() as i32;
        if y < tb && x < self.hist.btn_min.0 {
            return HTCAPTION as LRESULT;
        }
        HTCLIENT as LRESULT
    }

    /// 左键按下/松开时的目标：标题栏按钮、清空/关闭按钮，或滚动条滑块/翻页区。
    fn history_mouse_target(&self, x: i32, y: i32) -> u8 {
        if is_inside(self.hist.btn_min, x, y) {
            return HOVER_MIN;
        }
        if is_inside(self.hist.btn_max, x, y) {
            return HOVER_MAX;
        }
        if is_inside(self.hist.btn_title_close, x, y) {
            return HOVER_TITLE_CLOSE;
        }
        if is_inside(self.hist.btn_clear, x, y) {
            return HOVER_CLEAR;
        }
        if is_inside(self.hist.btn_close, x, y) {
            return HOVER_CLOSE;
        }
        if is_inside(self.hist.btn_fold_all, x, y) {
            return HOVER_FOLD_ALL;
        }
        if self.history_scroll_max() > 0.0 && is_inside(self.hist.scrollbar_rect, x, y) {
            if is_inside(self.hist.thumb_rect, x, y) {
                return PRESS_THUMB;
            }
            return if y < self.hist.thumb_rect.1 {
                PRESS_SCROLL_UP
            } else {
                PRESS_SCROLL_DOWN
            };
        }
        HOVER_NONE
    }

    fn history_handle_message(
        &mut self,
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_NCCALCSIZE => {
                if wparam != 0 && unsafe { IsZoomed(hwnd) } != 0 {
                    let lp = lparam as *mut NCCALCSIZE_PARAMS;
                    if !lp.is_null() {
                        unsafe {
                            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                            let mut mi: MONITORINFO = std::mem::zeroed();
                            mi.cbSize = size_of::<MONITORINFO>() as u32;
                            if GetMonitorInfoW(monitor, &mut mi) != 0 {
                                (*lp).rgrc[0] = mi.rcWork;
                            }
                        }
                    }
                }
                0
            }
            WM_NCACTIVATE => 1,
            WM_NCHITTEST => {
                let sx = (lparam & 0xFFFF) as i16 as i32;
                let sy = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let mut rc: RECT = unsafe { std::mem::zeroed() };
                unsafe {
                    GetWindowRect(hwnd, &mut rc);
                }
                self.history_nchittest(hwnd, sx - rc.left, sy - rc.top)
            }
            WM_GETMINMAXINFO => {
                let mi = lparam as *mut MINMAXINFO;
                if !mi.is_null() {
                    let k = self.hist.k.max(0.5);
                    unsafe {
                        (*mi).ptMinTrackSize.x = (MIN_W * k).round() as i32;
                        (*mi).ptMinTrackSize.y = (MIN_H * k).round() as i32;
                    }
                }
                0
            }
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
                let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
                let mut rc: RECT = unsafe { std::mem::zeroed() };
                unsafe {
                    GetClientRect(hwnd, &mut rc);
                }
                let cw = rc.right - rc.left;
                let ch = rc.bottom - rc.top;
                if let Some(img) = self.history_render(cw, ch) {
                    win_util::blit_rgba_to_hdc(hdc, &img.data, cw, ch);
                }
                unsafe {
                    EndPaint(hwnd, &ps);
                }
                0
            }
            WM_ERASEBKGND => 1,
            WM_SIZE => {
                self.history_clamp_scroll();
                self.history_invalidate();
                0
            }
            WM_MOUSEMOVE => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                if self.hist.dragging {
                    let track_top = self.hist.scrollbar_rect.1 as f32;
                    let track_bottom = self.hist.scrollbar_rect.3 as f32;
                    let thumb_h = (self.hist.thumb_rect.3 - self.hist.thumb_rect.1) as f32;
                    let new_top = (y as f32 - self.hist.drag_offset as f32)
                        .clamp(track_top, (track_bottom - thumb_h).max(track_top));
                    let track_h = (track_bottom - track_top).max(1.0);
                    let denom = (track_h - thumb_h).max(1.0);
                    let max = self.history_scroll_max();
                    self.hist.scroll = ((new_top - track_top) / denom * max).clamp(0.0, max);
                    self.history_invalidate();
                } else {
                    let mut hover = HOVER_NONE;
                    if is_inside(self.hist.btn_clear, x, y) {
                        hover = HOVER_CLEAR;
                    } else if is_inside(self.hist.btn_close, x, y) {
                        hover = HOVER_CLOSE;
                    } else if is_inside(self.hist.btn_min, x, y) {
                        hover = HOVER_MIN;
                    } else if is_inside(self.hist.btn_max, x, y) {
                        hover = HOVER_MAX;
                    } else if is_inside(self.hist.btn_title_close, x, y) {
                        hover = HOVER_TITLE_CLOSE;
                    } else if is_inside(self.hist.btn_fold_all, x, y) {
                        hover = HOVER_FOLD_ALL;
                    }
                    let mut changed = hover != self.hist.hover_btn;
                    self.hist.hover_btn = hover;
                    let new_row = if hover == HOVER_NONE
                        && is_inside(self.hist.list_view, x, y)
                    {
                        self.hist
                            .row_rects
                            .iter()
                            .enumerate()
                            .find(|(_, r)| is_inside(**r, x, y))
                            .map(|(i, _)| i)
                    } else {
                        None
                    };
                    if new_row != self.hist.hover_row {
                        self.hist.hover_row = new_row;
                        changed = true;
                    }
                    if changed {
                        self.history_invalidate();
                    }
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
                self.hist.pressed = HOVER_NONE;
                self.hist.pressed_day = None;
                if !self.hist.dragging && (self.hist.hover_btn != HOVER_NONE || self.hist.hover_row.is_some())
                {
                    self.hist.hover_btn = HOVER_NONE;
                    self.hist.hover_row = None;
                    self.history_invalidate();
                }
                0
            }
            WM_LBUTTONDOWN => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let target = self.history_mouse_target(x, y);
                if target == PRESS_THUMB {
                    // 拖动滑块需要按住即时响应，按下即开始拖动，松开时结束。
                    self.hist.pressed = HOVER_NONE;
                    self.hist.pressed_day = None;
                    self.hist.dragging = true;
                    self.hist.drag_offset = y - self.hist.thumb_rect.1;
                    unsafe {
                        SetCapture(hwnd);
                    }
                } else if let Some(date) = self.history_day_at(x, y) {
                    // 日期标题：按下只记录日期，松开且仍在同一标题上时才切换折叠。
                    self.hist.pressed = HOVER_NONE;
                    self.hist.pressed_day = Some(date);
                } else {
                    // 按钮与滚动条翻页：按下只记录目标，松开在同一目标上时才执行。
                    self.hist.pressed = target;
                    self.hist.pressed_day = None;
                }
                0
            }
            WM_LBUTTONUP => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                if self.hist.dragging {
                    self.hist.dragging = false;
                    unsafe {
                        ReleaseCapture();
                    }
                    self.history_invalidate();
                } else {
                    let pressed = std::mem::replace(&mut self.hist.pressed, HOVER_NONE);
                    let pressed_day = self.hist.pressed_day.take();
                    let target = release_activates(pressed, self.history_mouse_target(x, y));
                    match target {
                        HOVER_MIN => unsafe {
                            ShowWindow(hwnd, SW_MINIMIZE);
                        },
                        HOVER_MAX => {
                            let z = unsafe { IsZoomed(hwnd) } != 0;
                            unsafe {
                                ShowWindow(hwnd, if z { SW_RESTORE } else { SW_MAXIMIZE });
                            }
                        }
                        HOVER_TITLE_CLOSE | HOVER_CLOSE => self.history_close(),
                        HOVER_CLEAR => self.history_clear_confirm(),
                        HOVER_FOLD_ALL => self.history_fold_all(),
                        PRESS_SCROLL_UP => {
                            self.hist.scroll = (self.hist.scroll - self.hist.view_h).max(0.0);
                            self.history_invalidate();
                        }
                        PRESS_SCROLL_DOWN => {
                            let max = self.history_scroll_max();
                            self.hist.scroll = (self.hist.scroll + self.hist.view_h).min(max);
                            self.history_invalidate();
                        }
                        _ => {}
                    }
                    if let Some(day) = pressed_day {
                        if self.history_day_at(x, y).as_deref() == Some(day.as_str()) {
                            self.history_toggle_day(&day);
                        }
                    }
                }
                0
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam >> 16) & 0xFFFF) as i16 as i32;
                let notches = delta as f32 / 120.0;
                let max = self.history_scroll_max();
                self.hist.scroll = (self.hist.scroll - notches * 70.0).clamp(0.0, max);
                self.hist.hover_row = None;
                self.history_invalidate();
                0
            }
            WM_KEYDOWN => {
                let vk = wparam & 0xFF;
                if vk == 0x1B {
                    self.history_close();
                    return 0;
                }
                // PageUp / PageDown / Home / End / 上下方向键，与 Tk Text 的常用浏览按键保持一致。
                let max = self.history_scroll_max();
                let page = (self.hist.view_h * 0.9).max(1.0);
                let new_scroll = match vk {
                    0x21 => Some((self.hist.scroll - page).max(0.0)),
                    0x22 => Some((self.hist.scroll + page).min(max)),
                    0x23 => Some(max),
                    0x24 => Some(0.0),
                    0x26 => Some((self.hist.scroll - 40.0).max(0.0)),
                    0x28 => Some((self.hist.scroll + 40.0).min(max)),
                    _ => None,
                };
                if let Some(s) = new_scroll {
                    self.hist.scroll = s;
                    self.hist.hover_row = None;
                    self.history_invalidate();
                    0
                } else {
                    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
                }
            }
            WM_TIMER => {
                let id = wparam;
                if id == TIMER_HIST_TOPMOST {
                    unsafe {
                        KillTimer(hwnd, id);
                        SetWindowPos(
                            hwnd,
                            HWND_NOTOPMOST,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                } else if id == TIMER_HIST_FRAME {
                    unsafe {
                        KillTimer(hwnd, id);
                    }
                    win_util::set_dwm_round_dark(hwnd, !self.light_taskbar);
                }
                0
            }
            WM_DPICHANGED => {
                let new_dpi = ((wparam >> 16) & 0xFFFF) as u32;
                if new_dpi > 0 {
                    self.hist.k = new_dpi as f32 / 96.0;
                }
                let suggested = lparam as *const RECT;
                if !suggested.is_null() {
                    unsafe {
                        let r = *suggested;
                        SetWindowPos(
                            hwnd,
                            0,
                            r.left,
                            r.top,
                            r.right - r.left,
                            r.bottom - r.top,
                            SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                }
                self.history_invalidate();
                0
            }
            WM_CLOSE => {
                unsafe {
                    DestroyWindow(hwnd);
                }
                0
            }
            WM_DESTROY => {
                unsafe {
                    KillTimer(hwnd, TIMER_HIST_TOPMOST);
                    KillTimer(hwnd, TIMER_HIST_FRAME);
                }
                self.history_cleanup();
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }
}

unsafe extern "system" fn history_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some(app) = (unsafe { app_mut() }) else {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    app.history_handle_message(hwnd, msg, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::config::HistoryEntry;

    fn e(from: i32, to: i32, charging: bool, mode: &str) -> HistoryEntry {
        HistoryEntry {
            t: "2026-12-27 12:00:00".into(),
            from,
            to,
            mode: mode.into(),
            charging,
        }
    }

    #[test]
    fn charge_cycle_is_counted_on_first_drop_after_charge() {
        // 20% → 80% 充了 60 条 +1% 记录，拔线后第一次掉到 79% 才算 1 次。
        let mut rows = Vec::new();
        for v in 20..80 {
            rows.push(e(v, v + 1, true, "有线（充电中）"));
        }
        rows.push(e(80, 79, false, "2.4G 无线"));
        rows.push(e(79, 78, false, "2.4G 无线"));
        assert_eq!(charge_cycle_count(&rows), 1);

        // 拔线后先回升 1% 再掉电，仍然只算 1 次。
        let mut rows2 = rows[..60].to_vec();
        rows2.push(e(80, 81, false, "2.4G 无线"));
        rows2.push(e(81, 80, false, "2.4G 无线"));
        rows2.push(e(80, 79, false, "2.4G 无线"));
        assert_eq!(charge_cycle_count(&rows2), 1);

        // 满电的最后一条记录 charging=false 但 mode 仍是“充电中”，不影响周期计数。
        let mut rows3 = Vec::new();
        for v in 99..100 {
            rows3.push(e(v, v + 1, false, "有线（充电中）"));
        }
        rows3.push(e(100, 99, false, "2.4G 无线"));
        assert_eq!(charge_cycle_count(&rows3), 1);
    }

    #[test]
    fn charge_cycles_do_not_merge_or_double_count() {
        let rows = vec![
            e(20, 21, true, "有线（充电中）"),
            e(21, 22, true, "有线（充电中）"),
            e(22, 21, false, "2.4G 无线"), // 第 1 个周期
            e(21, 20, false, "2.4G 无线"), // 同一次掉电，不重复计数
            e(20, 19, false, "2.4G 无线"),
            e(19, 20, true, "有线（充电中）"),
            e(20, 21, true, "有线（充电中）"),
            e(21, 20, false, "2.4G 无线"), // 第 2 个周期
        ];
        assert_eq!(charge_cycle_count(&rows), 2);
    }

    #[test]
    fn discharged_percent_sums_drops_only() {
        let rows = vec![
            e(20, 21, true, "有线（充电中）"),
            e(21, 22, true, "有线（充电中）"),
            e(22, 20, false, "2.4G 无线"),
            e(20, 19, false, "2.4G 无线"),
            e(19, 20, false, "2.4G 无线"),
        ];
        // 掉电 2% + 1% = 3%，充电不算。
        assert_eq!(discharged_percent(&rows), 3);
        assert_eq!(discharged_percent(&rows) / 100, 0);
    }

    #[test]
    fn hundred_percent_discharge_is_one_cycle() {
        let mut rows = Vec::new();
        for v in (1..=100).rev() {
            rows.push(e(v, v - 1, false, "2.4G 无线"));
        }
        assert_eq!(discharged_percent(&rows), 100);
        assert_eq!(discharged_percent(&rows) / 100, 1);
    }

    #[test]
    fn history_actions_wait_for_release_on_same_target() {
        // 按下与松开在同一按钮/滚动条翻页区上：触发。
        assert_eq!(release_activates(HOVER_CLOSE, HOVER_CLOSE), HOVER_CLOSE);
        assert_eq!(release_activates(HOVER_TITLE_CLOSE, HOVER_TITLE_CLOSE), HOVER_TITLE_CLOSE);
        assert_eq!(release_activates(HOVER_CLEAR, HOVER_CLEAR), HOVER_CLEAR);
        assert_eq!(release_activates(HOVER_MIN, HOVER_MIN), HOVER_MIN);
        assert_eq!(release_activates(HOVER_MAX, HOVER_MAX), HOVER_MAX);
        assert_eq!(release_activates(PRESS_SCROLL_UP, PRESS_SCROLL_UP), PRESS_SCROLL_UP);
        assert_eq!(release_activates(PRESS_SCROLL_DOWN, PRESS_SCROLL_DOWN), PRESS_SCROLL_DOWN);
        assert_eq!(release_activates(HOVER_FOLD_ALL, HOVER_FOLD_ALL), HOVER_FOLD_ALL);
        // 按下后移到别的目标、滑块或窗口外再松开：不触发。
        assert_eq!(release_activates(HOVER_CLOSE, HOVER_CLEAR), HOVER_NONE);
        assert_eq!(release_activates(HOVER_CLOSE, PRESS_THUMB), HOVER_NONE);
        assert_eq!(release_activates(HOVER_CLOSE, HOVER_NONE), HOVER_NONE);
        assert_eq!(release_activates(PRESS_SCROLL_UP, PRESS_SCROLL_DOWN), HOVER_NONE);
        // 没有在本窗口按下就直接松开：不触发。
        assert_eq!(release_activates(HOVER_NONE, HOVER_CLOSE), HOVER_NONE);
    }

    #[test]
    fn fold_defaults_to_recent_three_days_expanded_and_keeps_user_choices() {
        let mut rows = Vec::new();
        for (day, hour) in [
            ("2026-12-25", "08:00:00"),
            ("2026-12-26", "08:00:00"),
            ("2026-12-27", "08:00:00"),
            ("2026-12-28", "08:00:00"),
            ("2026-12-29", "08:00:00"),
            ("2026-12-29", "09:00:00"),
        ] {
            let mut row = e(80, 79, false, "2.4G 无线");
            row.t = format!("{day} {hour}");
            rows.push(row);
        }
        let recent = recent_history_days(&rows, DEFAULT_EXPANDED_DAYS);
        assert_eq!(recent, vec!["2026-12-29", "2026-12-28", "2026-12-27"]);

        let mut fold = HashMap::new();
        ensure_recent_expanded(&mut fold, &recent);
        assert!(day_expanded(&fold, "2026-12-29"));
        assert!(day_expanded(&fold, "2026-12-28"));
        assert!(day_expanded(&fold, "2026-12-27"));
        assert!(!day_expanded(&fold, "2026-12-26"));
        assert!(!day_expanded(&fold, "2026-12-25"));

        // 用户手动折叠最近一天、展开更早一天。
        fold.insert("2026-12-29".into(), false);
        fold.insert("2026-12-25".into(), true);
        // 再次渲染不应覆盖用户选择。
        ensure_recent_expanded(&mut fold, &recent);
        assert!(!day_expanded(&fold, "2026-12-29"));
        assert!(day_expanded(&fold, "2026-12-25"));

        // 跨天：新出现的一天自动展开，旧的展开状态保持不变。
        let mut next = rows.clone();
        let mut newer = e(79, 78, false, "2.4G 无线");
        newer.t = "2026-12-30 08:00:00".into();
        next.push(newer);
        let recent_next = recent_history_days(&next, DEFAULT_EXPANDED_DAYS);
        assert_eq!(recent_next, vec!["2026-12-30", "2026-12-29", "2026-12-28"]);
        ensure_recent_expanded(&mut fold, &recent_next);
        assert!(day_expanded(&fold, "2026-12-30"));
        assert!(!day_expanded(&fold, "2026-12-29"));
        assert!(day_expanded(&fold, "2026-12-28"));
        assert!(day_expanded(&fold, "2026-12-27"));
        assert!(day_expanded(&fold, "2026-12-25"));
        assert!(!day_expanded(&fold, "2026-12-26"));
    }

    #[test]
    fn recent_history_days_skips_duplicates_and_handles_empty() {
        let mut rows = Vec::new();
        for (day, hour) in [
            ("2026-12-26", "08:00:00"),
            ("2026-12-26", "09:00:00"),
            ("2026-12-28", "09:00:00"),
        ] {
            let mut row = e(80, 79, false, "2.4G 无线");
            row.t = format!("{day} {hour}");
            rows.push(row);
        }
        assert_eq!(
            recent_history_days(&rows, DEFAULT_EXPANDED_DAYS),
            vec!["2026-12-28", "2026-12-26"]
        );
        assert!(recent_history_days(&[], DEFAULT_EXPANDED_DAYS).is_empty());
    }
}
