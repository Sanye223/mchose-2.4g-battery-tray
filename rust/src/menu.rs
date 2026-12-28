//! 现代风格托盘右键菜单：自绘分层窗口（圆角、柔和阴影、矢量图标、开关、子菜单）。
//! 替代原生的 TrackPopupMenuEx，外观与面板/电量记录窗口保持一致。

use std::mem::size_of;
use std::ptr;

use tiny_skia::{LineCap, LineJoin, PathBuilder, Pixmap};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BringWindowToTop, CreateWindowExW, DefWindowProcW, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetForegroundWindow, GetMessageW, IsWindow, LoadCursorW,
    PostMessageW, PostQuitMessage, RegisterClassExW, SetCursor, SetForegroundWindow, SetWindowPos,
    ShowWindow, TranslateMessage, HWND_TOPMOST, IDC_ARROW, MSG, SWP_NOMOVE, SWP_NOSIZE, SW_SHOW,
    WA_INACTIVE, WM_ACTIVATE, WM_CAPTURECHANGED, WM_CLOSE, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NULL, WM_PAINT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SYSKEYDOWN, WNDCLASSEXW,
    WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::app::{
    app_mut, App, CMD_ABOUT, CMD_AUTOSTART, CMD_DPI_BASE, CMD_HISTORY, CMD_INTERVAL_BASE,
    CMD_LOW_BASE, CMD_PANEL, CMD_QUIT, CMD_REFRESH, CMD_STYLE_BASE,
};
use crate::config;
use crate::gfx::{self, RgbaImage};
use crate::util;
use crate::win_util;

const MENU_CLASS: &str = "MchoseBatteryTray.Rust.Menu.v1";

// ---- 尺寸（逻辑像素，乘以 DPI 缩放） ----
const MENU_W: f32 = 320.0;
const HEADER_H: f32 = 86.0;
const ROW_H: f32 = 32.0;
const SEP_H: f32 = 6.0;
const PAD_V: f32 = 4.0;
const SUB_W: f32 = 224.0;
const SUB_GAP: f32 = 2.0;
const SUB_TITLE_H: f32 = 28.0;
const SUB_PAD_V: f32 = 4.0;
const SHADOW_MARGIN: f32 = 20.0;
/// 子菜单顶部与父项顶部的对齐偏移。
const SUB_TOP_OFFSET: f32 = 2.0;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Rect {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }
    pub fn w(&self) -> f32 {
        (self.x1 - self.x0) as f32
    }
    pub fn h(&self) -> f32 {
        (self.y1 - self.y0) as f32
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MenuIcon {
    Panel,
    Refresh,
    History,
    Dpi,
    Clock,
    Battery,
    Swatch,
    Power,
    Info,
    Exit,
}

#[derive(Clone)]
pub struct MenuItem {
    pub label: String,
    pub icon: MenuIcon,
    pub hint: String,
    pub checked: bool,
    pub toggle: Option<bool>,
    pub danger: bool,
    pub cmd: Option<u32>,
    pub sub: Option<usize>,
}

impl MenuItem {
    fn new(label: &str, icon: MenuIcon) -> Self {
        Self {
            label: label.to_string(),
            icon,
            hint: String::new(),
            checked: false,
            toggle: None,
            danger: false,
            cmd: None,
            sub: None,
        }
    }
    fn cmd(label: &str, icon: MenuIcon, cmd: u32) -> Self {
        Self {
            cmd: Some(cmd),
            ..Self::new(label, icon)
        }
    }
}

#[derive(Clone)]
pub enum MenuRowKind {
    Item(MenuItem),
    Separator,
}

#[derive(Clone)]
pub struct MenuRow {
    pub kind: MenuRowKind,
}

impl MenuRow {
    fn item(item: MenuItem) -> Self {
        Self {
            kind: MenuRowKind::Item(item),
        }
    }
    fn separator() -> Self {
        Self {
            kind: MenuRowKind::Separator,
        }
    }
    fn is_item(&self) -> bool {
        matches!(self.kind, MenuRowKind::Item(_))
    }
}

#[derive(Clone)]
pub struct SubMenu {
    pub title: String,
    pub rows: Vec<MenuRow>,
}

pub struct MenuHeader {
    pub device: String,
    pub subtitle: String,
    pub percent: Option<u8>,
    pub status: String,
    pub charging: bool,
    pub low: bool,
}

pub struct MenuModel {
    pub header: MenuHeader,
    pub rows: Vec<MenuRow>,
    pub subs: Vec<SubMenu>,
}

#[derive(Clone, Default)]
pub struct MenuLayout {
    pub win_x: i32,
    pub win_y: i32,
    pub win_w: i32,
    pub win_h: i32,
    pub k: f32,
    pub main: Rect,
    pub sub: Option<Rect>,
    pub row_rects: Vec<Rect>,
    pub sub_row_rects: Vec<Rect>,
}

pub struct MenuState {
    pub hwnd: HWND,
    pub visible: bool,
    pub k: f32,
    pub light: bool,
    pub model: Option<MenuModel>,
    pub layout: MenuLayout,
    pub active_sub: Option<usize>,
    pub hover_main: Option<usize>,
    pub hover_sub: Option<usize>,
    pub anchor: (i32, i32),
    pub command: u32,
    pub got_activate: bool,
    /// 鼠标左键按下时命中的菜单项；松开且仍在同一项上时才执行命令。
    pub pressed: Option<MenuHit>,
}

impl MenuState {
    pub fn new() -> Self {
        Self {
            hwnd: 0,
            visible: false,
            k: 1.0,
            light: false,
            model: None,
            layout: MenuLayout::default(),
            active_sub: None,
            hover_main: None,
            hover_sub: None,
            anchor: (0, 0),
            command: 0,
            got_activate: false,
            pressed: None,
        }
    }
}

/// 鼠标位置对应的菜单命中结果。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MenuHit {
    Main(usize),
    Sub(usize),
    Separator,
    None,
}

/// 根据当前布局与激活的子菜单计算命中的菜单行。
fn hit_menu(
    model: &MenuModel,
    layout: &MenuLayout,
    active_sub: Option<usize>,
    x: i32,
    y: i32,
) -> MenuHit {
    if let Some(i) = hit_rect(&layout.row_rects, x, y) {
        return match model.rows.get(i).map(|r| &r.kind) {
            Some(MenuRowKind::Item(_)) => MenuHit::Main(i),
            Some(MenuRowKind::Separator) => MenuHit::Separator,
            None => MenuHit::None,
        };
    }
    if let Some(i) = hit_rect(&layout.sub_row_rects, x, y) {
        let row = active_sub
            .and_then(|s| model.subs.get(s))
            .and_then(|sub| sub.rows.get(i));
        return match row.map(|r| &r.kind) {
            Some(MenuRowKind::Item(_)) => MenuHit::Sub(i),
            Some(MenuRowKind::Separator) => MenuHit::Separator,
            None => MenuHit::None,
        };
    }
    MenuHit::None
}

/// 松开鼠标时，只有按下与松开落在同一菜单项上才返回要执行的目标。
fn release_target(pressed: Option<MenuHit>, released: MenuHit) -> Option<MenuHit> {
    match (pressed, released) {
        (Some(MenuHit::Main(a)), MenuHit::Main(b)) if a == b => Some(MenuHit::Main(a)),
        (Some(MenuHit::Sub(a)), MenuHit::Sub(b)) if a == b => Some(MenuHit::Sub(a)),
        _ => None,
    }
}

pub fn register_menu_class(hinst: isize) {
    unsafe {
        let mut wc: WNDCLASSEXW = std::mem::zeroed();
        wc.cbSize = size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(menu_wndproc);
        wc.hInstance = hinst;
        wc.hCursor = LoadCursorW(0, IDC_ARROW);
        let class_w = util::wide(MENU_CLASS);
        wc.lpszClassName = class_w.as_ptr();
        RegisterClassExW(&wc);
    }
}

// ---------------------------------------------------------------- 调色板

struct MenuPalette {
    bg: [u8; 4],
    border: [u8; 4],
    sep: [u8; 4],
    fg: [u8; 4],
    sub: [u8; 4],
    faint: [u8; 4],
    accent: [u8; 4],
    soft: [u8; 4],
    warn: [u8; 4],
    warn_soft: [u8; 4],
    hover: [u8; 4],
    hover_danger: [u8; 4],
    track: [u8; 4],
    toggle_knob: [u8; 4],
}

fn menu_palette(light: bool) -> MenuPalette {
    if light {
        MenuPalette {
            bg: [0xFA, 0xFA, 0xFC, 255],
            border: [0, 0, 0, 24],
            sep: [0, 0, 0, 18],
            fg: [0x1B, 0x1B, 0x1F, 255],
            sub: [0x4F, 0x4F, 0x5A, 255],
            faint: [0x6E, 0x6E, 0x7A, 255],
            accent: [0x00, 0x67, 0xC0, 255],
            soft: [0xDC, 0xEB, 0xF8, 255],
            warn: [0xC4, 0x2B, 0x1C, 255],
            warn_soft: [0xFB, 0xE3, 0xE4, 255],
            hover: [0, 0, 0, 16],
            hover_danger: [0xC4, 0x2B, 0x1C, 22],
            track: [0, 0, 0, 28],
            toggle_knob: [255, 255, 255, 255],
        }
    } else {
        MenuPalette {
            bg: [0x2A, 0x2A, 0x2E, 255],
            border: [255, 255, 255, 24],
            sep: [255, 255, 255, 20],
            fg: [0xF5, 0xF5, 0xF7, 255],
            sub: [0xB6, 0xB6, 0xC0, 255],
            faint: [0x94, 0x94, 0xA0, 255],
            accent: [0x60, 0xCD, 0xFF, 255],
            soft: [0x1D, 0x3B, 0x4D, 255],
            warn: [0xFF, 0x99, 0xA4, 255],
            warn_soft: [0x3B, 0x23, 0x26, 255],
            hover: [255, 255, 255, 20],
            hover_danger: [255, 153, 164, 30],
            track: [255, 255, 255, 34],
            toggle_knob: [0x0E, 0x25, 0x33, 255],
        }
    }
}

// ---------------------------------------------------------------- 布局

fn main_height_logical(model: &MenuModel) -> f32 {
    let mut h = HEADER_H + PAD_V * 2.0;
    for row in &model.rows {
        h += match row.kind {
            MenuRowKind::Separator => SEP_H,
            MenuRowKind::Item(_) => ROW_H,
        };
    }
    h
}

fn sub_height_logical(sub: &SubMenu) -> f32 {
    let mut h = SUB_PAD_V * 2.0 + SUB_TITLE_H;
    for row in &sub.rows {
        h += match row.kind {
            MenuRowKind::Separator => SEP_H,
            MenuRowKind::Item(_) => ROW_H,
        };
    }
    h
}

/// 计算菜单整体几何：主面板锚定在光标处（越界自动翻转），子菜单贴右侧或左侧展开。
/// `work` 为屏幕工作区（物理像素，[left, top, right, bottom]）。
pub fn layout_menu(
    model: &MenuModel,
    cursor: (i32, i32),
    k: f32,
    active_sub: Option<usize>,
    work: [i32; 4],
) -> MenuLayout {
    let k = k.max(0.5);
    let mw = (MENU_W * k).round() as i32;
    let mh = (main_height_logical(model) * k).round() as i32;
    let margin = (8.0 * k).round() as i32;
    let left = work[0] + margin;
    let top = work[1] + margin;
    let right = work[2] - margin;
    let bottom = work[3] - margin;

    // 主面板：先按光标位置开，越界就移回工作区；下方放不下则向上展开。
    let mut ax = cursor.0;
    if ax + mw > right {
        ax = right - mw;
    }
    if ax < left {
        ax = left;
    }
    let mut ay = cursor.1;
    if ay + mh > bottom {
        ay = cursor.1 - mh;
    }
    if ay < top {
        ay = top;
    }
    if ay + mh > bottom {
        ay = (bottom - mh).max(top);
    }

    let header_h = (HEADER_H * k).round() as i32;
    let pad_top = (PAD_V * k).round() as i32;
    let mut row_rects = Vec::with_capacity(model.rows.len());
    let mut yl = HEADER_H + PAD_V;
    for row in &model.rows {
        let rh = match row.kind {
            MenuRowKind::Separator => SEP_H,
            MenuRowKind::Item(_) => ROW_H,
        };
        let y0 = ay + (yl * k).round() as i32;
        let y1 = ay + ((yl + rh) * k).round() as i32;
        row_rects.push(Rect {
            x0: ax,
            y0,
            x1: ax + mw,
            y1,
        });
        yl += rh;
    }
    let main = Rect {
        x0: ax,
        y0: ay,
        x1: ax + mw,
        y1: ay + mh,
    };
    let _ = (header_h, pad_top);

    let mut sub_rect = None;
    let mut sub_row_rects: Vec<Rect> = Vec::new();
    if let Some(si) = active_sub {
        if let Some(sub) = model.subs.get(si) {
            let sw = (SUB_W * k).round() as i32;
            let sh = (sub_height_logical(sub) * k).round() as i32;
            let gap = (SUB_GAP * k).round().max(1.0) as i32;
            let right_x = ax + mw + gap;
            let mut sx = right_x;
            if sx + sw > right {
                let left_x = ax - gap - sw;
                if left_x >= left {
                    sx = left_x;
                } else {
                    sx = (right - sw).max(left);
                }
            }
            let parent_idx = model.rows.iter().position(|r| {
                matches!(&r.kind, MenuRowKind::Item(it) if it.sub == Some(si))
            });
            let anchor_y = parent_idx.map(|i| row_rects[i].y0).unwrap_or(ay);
            let mut sy = anchor_y - (SUB_TOP_OFFSET * k).round() as i32;
            if sy + sh > bottom {
                sy = bottom - sh;
            }
            if sy < top {
                sy = top;
            }
            let sr = Rect {
                x0: sx,
                y0: sy,
                x1: sx + sw,
                y1: sy + sh,
            };
            let mut syl = SUB_PAD_V + SUB_TITLE_H;
            for row in &sub.rows {
                let rh = match row.kind {
                    MenuRowKind::Separator => SEP_H,
                    MenuRowKind::Item(_) => ROW_H,
                };
                sub_row_rects.push(Rect {
                    x0: sx,
                    y0: sy + (syl * k).round() as i32,
                    x1: sx + sw,
                    y1: sy + ((syl + rh) * k).round() as i32,
                });
                syl += rh;
            }
            sub_rect = Some(sr);
        }
    }

    let mut min_x = main.x0;
    let mut max_x = main.x1;
    let mut min_y = main.y0;
    let mut max_y = main.y1;
    if let Some(sr) = sub_rect {
        min_x = min_x.min(sr.x0);
        max_x = max_x.max(sr.x1);
        min_y = min_y.min(sr.y0);
        max_y = max_y.max(sr.y1);
    }
    let sp = (SHADOW_MARGIN * k).round() as i32;
    let win_x = min_x - sp;
    let win_y = min_y - sp;
    let win_w = max_x - min_x + sp * 2;
    let win_h = max_y - min_y + sp * 2;

    let shift = |r: &mut Rect| {
        r.x0 -= win_x;
        r.x1 -= win_x;
        r.y0 -= win_y;
        r.y1 -= win_y;
    };
    let mut main = main;
    shift(&mut main);
    let mut sub_rect = sub_rect;
    if let Some(sr) = sub_rect.as_mut() {
        shift(sr);
    }
    for r in row_rects.iter_mut() {
        shift(r);
    }
    for r in sub_row_rects.iter_mut() {
        shift(r);
    }

    MenuLayout {
        win_x,
        win_y,
        win_w,
        win_h,
        k,
        main,
        sub: sub_rect,
        row_rects,
        sub_row_rects,
    }
}

fn hit_rect(rects: &[Rect], x: i32, y: i32) -> Option<usize> {
    rects.iter().position(|r| r.contains(x, y))
}

// ---------------------------------------------------------------- 绘制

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

fn draw_shadow(pm: &mut Pixmap, r: Rect, k: f32) {
    let x = r.x0 as f32;
    let y = r.y0 as f32;
    let w = r.w();
    let h = r.h();
    let rad = 8.0 * k;
    let layers = 14;
    for i in 0..layers {
        let t = i as f32 / (layers - 1) as f32;
        let grow = (1.0 + t * 16.0) * k;
        let alpha = ((1.0 - t).powi(2) * 13.0).round() as u8;
        if alpha == 0 {
            continue;
        }
        gfx::fill_rrect(
            pm,
            x - grow,
            y - grow + 2.0 * k,
            w + grow * 2.0,
            h + grow * 2.0,
            rad + grow,
            [0, 0, 0, alpha],
        );
    }
}

fn paint_panel(pm: &mut Pixmap, r: Rect, k: f32, p: &MenuPalette) {
    let rad = 8.0 * k;
    gfx::fill_rrect(pm, r.x0 as f32, r.y0 as f32, r.w(), r.h(), rad, p.bg);
    gfx::stroke_rrect(
        pm,
        r.x0 as f32 + 0.5,
        r.y0 as f32 + 0.5,
        r.w() - 1.0,
        r.h() - 1.0,
        (rad - 0.5).max(0.0),
        1.0,
        p.border,
    );
}

/// 15×15 的线性菜单图标（按物理像素绘制）。
pub(crate) fn draw_menu_icon(pm: &mut Pixmap, icon: MenuIcon, cx: f32, cy: f32, px: f32, color: [u8; 4]) {
    let u = px / 16.0;
    let sw = (1.45 * u).max(1.0);
    match icon {
        MenuIcon::Panel => {
            if let Some(path) = gfx::rrect_path(cx - 7.0 * u, cy - 5.6 * u, 14.0 * u, 11.2 * u, 2.6 * u)
            {
                gfx::stroke_path(pm, &path, color, sw, LineCap::Round, LineJoin::Round);
            }
            gfx::draw_line(pm, cx - 6.6 * u, cy - 1.9 * u, cx + 6.6 * u, cy - 1.9 * u, color, sw * 0.9);
            gfx::fill_circle(pm, cx - 4.6 * u, cy - 3.6 * u, 0.9 * u, color);
        }
        MenuIcon::Refresh => {
            let r = 5.7 * u;
            let a0 = (-40.0f32).to_radians();
            let sweep = 300.0f32.to_radians();
            let n = 22;
            let mut pb = PathBuilder::new();
            for i in 0..=n {
                let a = a0 + sweep * i as f32 / n as f32;
                let x = cx + r * a.cos();
                let y = cy + r * a.sin();
                if i == 0 {
                    pb.move_to(x, y);
                } else {
                    pb.line_to(x, y);
                }
            }
            if let Some(path) = pb.finish() {
                gfx::stroke_path(pm, &path, color, sw, LineCap::Round, LineJoin::Round);
            }
            let a1 = a0 + sweep;
            let ex = cx + r * a1.cos();
            let ey = cy + r * a1.sin();
            let dx = -a1.sin();
            let dy = a1.cos();
            let bx = ex - dx * 3.3 * u;
            let by = ey - dy * 3.3 * u;
            let nx = -dy;
            let ny = dx;
            gfx::fill_polygon(
                pm,
                &[
                    (ex, ey),
                    (bx + nx * 2.2 * u, by + ny * 2.2 * u),
                    (bx - nx * 2.2 * u, by - ny * 2.2 * u),
                ],
                color,
            );
        }
        MenuIcon::History => {
            for i in 0..3 {
                let y = cy + (i as f32 - 1.0) * 4.5 * u;
                gfx::fill_circle(pm, cx - 5.5 * u, y, 1.05 * u, color);
                gfx::draw_line(pm, cx - 2.6 * u, y, cx + 6.4 * u, y, color, sw);
            }
        }
        MenuIcon::Dpi => {
            if let Some(path) = gfx::circle_path(cx, cy, 4.0 * u) {
                gfx::stroke_path(pm, &path, color, sw, LineCap::Round, LineJoin::Round);
            }
            gfx::fill_circle(pm, cx, cy, 1.15 * u, color);
            gfx::draw_line(pm, cx - 7.2 * u, cy, cx - 5.0 * u, cy, color, sw);
            gfx::draw_line(pm, cx + 5.0 * u, cy, cx + 7.2 * u, cy, color, sw);
            gfx::draw_line(pm, cx, cy - 7.2 * u, cx, cy - 5.0 * u, color, sw);
            gfx::draw_line(pm, cx, cy + 5.0 * u, cx, cy + 7.2 * u, color, sw);
        }
        MenuIcon::Clock => {
            if let Some(path) = gfx::circle_path(cx, cy, 5.8 * u) {
                gfx::stroke_path(pm, &path, color, sw, LineCap::Round, LineJoin::Round);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(cx, cy - 3.4 * u);
            pb.line_to(cx, cy);
            pb.line_to(cx + 2.8 * u, cy + 1.5 * u);
            if let Some(path) = pb.finish() {
                gfx::stroke_path(pm, &path, color, sw, LineCap::Round, LineJoin::Round);
            }
        }
        MenuIcon::Battery => {
            if let Some(path) =
                gfx::rrect_path(cx - 7.5 * u, cy - 4.4 * u, 13.6 * u, 8.8 * u, 2.4 * u)
            {
                gfx::stroke_path(pm, &path, color, sw, LineCap::Round, LineJoin::Round);
            }
            gfx::draw_line(pm, cx + 6.9 * u, cy - 1.8 * u, cx + 6.9 * u, cy + 1.8 * u, color, sw);
            gfx::fill_rrect(pm, cx - 5.4 * u, cy - 2.0 * u, 3.0 * u, 4.0 * u, 0.9 * u, color);
        }
        MenuIcon::Swatch => {
            for (ox, oy) in [(-6.6f32, -6.6f32), (1.0, -6.6), (-6.6, 1.0), (1.0, 1.0)] {
                gfx::fill_rrect(
                    pm,
                    cx + ox * u,
                    cy + oy * u,
                    5.6 * u,
                    5.6 * u,
                    1.6 * u,
                    color,
                );
            }
        }
        MenuIcon::Power => {
            let r = 5.5 * u;
            let a0 = (-48.0f32).to_radians();
            let a1 = (228.0f32).to_radians();
            let n = 22;
            let mut pb = PathBuilder::new();
            for i in 0..=n {
                let a = a0 + (a1 - a0) * i as f32 / n as f32;
                let x = cx + r * a.cos();
                let y = cy + r * a.sin();
                if i == 0 {
                    pb.move_to(x, y);
                } else {
                    pb.line_to(x, y);
                }
            }
            if let Some(path) = pb.finish() {
                gfx::stroke_path(pm, &path, color, sw, LineCap::Round, LineJoin::Round);
            }
            gfx::draw_line(pm, cx, cy - 6.6 * u, cx, cy - 0.8 * u, color, sw);
        }
        MenuIcon::Info => {
            if let Some(path) = gfx::circle_path(cx, cy, 6.2 * u) {
                gfx::stroke_path(pm, &path, color, sw, LineCap::Round, LineJoin::Round);
            }
            gfx::fill_circle(pm, cx, cy - 3.2 * u, 1.05 * u, color);
            gfx::draw_line(pm, cx, cy - 0.8 * u, cx, cy + 3.6 * u, color, sw);
        }
        MenuIcon::Exit => {
            let mut pb = PathBuilder::new();
            pb.move_to(cx + 1.2 * u, cy - 5.6 * u);
            pb.line_to(cx - 3.6 * u, cy - 5.6 * u);
            pb.quad_to(cx - 5.8 * u, cy - 5.6 * u, cx - 5.8 * u, cy - 3.4 * u);
            pb.line_to(cx - 5.8 * u, cy + 3.4 * u);
            pb.quad_to(cx - 5.8 * u, cy + 5.6 * u, cx - 3.6 * u, cy + 5.6 * u);
            pb.line_to(cx + 1.2 * u, cy + 5.6 * u);
            pb.move_to(cx - 2.2 * u, cy);
            pb.line_to(cx + 6.4 * u, cy);
            pb.move_to(cx + 3.4 * u, cy - 3.0 * u);
            pb.line_to(cx + 6.4 * u, cy);
            pb.line_to(cx + 3.4 * u, cy + 3.0 * u);
            if let Some(path) = pb.finish() {
                gfx::stroke_path(pm, &path, color, sw, LineCap::Round, LineJoin::Round);
            }
        }
    }
}

fn draw_check(pm: &mut Pixmap, cx: f32, cy: f32, px: f32, color: [u8; 4], k: f32) {
    let u = px / 16.0;
    let mut pb = PathBuilder::new();
    pb.move_to(cx - 4.3 * u, cy + 0.2 * u);
    pb.line_to(cx - 1.4 * u, cy + 3.2 * u);
    pb.line_to(cx + 4.5 * u, cy - 3.4 * u);
    if let Some(path) = pb.finish() {
        gfx::stroke_path(
            pm,
            &path,
            color,
            (1.8 * u).max(1.0 * k),
            LineCap::Round,
            LineJoin::Round,
        );
    }
}

fn draw_chevron(pm: &mut Pixmap, cx: f32, cy: f32, px: f32, color: [u8; 4]) {
    let u = px / 16.0;
    let mut pb = PathBuilder::new();
    pb.move_to(cx - 1.9 * u, cy - 3.5 * u);
    pb.line_to(cx + 1.9 * u, cy);
    pb.line_to(cx - 1.9 * u, cy + 3.5 * u);
    if let Some(path) = pb.finish() {
        gfx::stroke_path(pm, &path, color, (1.5 * u).max(1.0), LineCap::Round, LineJoin::Round);
    }
}

fn draw_switch(pm: &mut Pixmap, cx: f32, cy: f32, k: f32, on: bool, p: &MenuPalette) {
    let w = 38.0 * k;
    let h = 20.0 * k;
    let x0 = cx - w / 2.0;
    let y0 = cy - h / 2.0;
    gfx::fill_rrect(pm, x0, y0, w, h, h / 2.0, if on { p.accent } else { p.track });
    if !on {
        gfx::stroke_rrect(pm, x0 + 0.5, y0 + 0.5, w - 1.0, h - 1.0, h / 2.0 - 0.5, 1.0, p.border);
    }
    let kr = h / 2.0 - 3.0 * k;
    let kx = if on {
        cx + w / 2.0 - h / 2.0
    } else {
        cx - w / 2.0 + h / 2.0
    };
    gfx::fill_circle(pm, kx, cy, kr, if on { p.toggle_knob } else { p.sub });
}

fn draw_menu_item(
    pm: &mut Pixmap,
    r: Rect,
    item: &MenuItem,
    highlighted: bool,
    in_sub: bool,
    k: f32,
    p: &MenuPalette,
    fonts: &gfx::Fonts,
) {
    let x0 = r.x0 as f32;
    let y0 = r.y0 as f32;
    let w = r.w();
    let h = r.h();
    let cy = y0 + h / 2.0;

    if highlighted {
        gfx::fill_rrect(
            pm,
            x0 + 6.0 * k,
            y0 + 1.0 * k,
            w - 12.0 * k,
            h - 2.0 * k,
            6.0 * k,
            if item.danger { p.hover_danger } else { p.hover },
        );
    }

    let label_px = 14.0 * k;
    let hint_px = 12.5 * k;
    let label_x;
    let mut label_max_right = x0 + w - 18.0 * k;
    if in_sub {
        label_x = x0 + 18.0 * k;
        if item.checked {
            draw_check(pm, x0 + w - 22.0 * k, cy, 17.0 * k, p.accent, k);
            label_max_right = x0 + w - 40.0 * k;
        }
    } else {
        let icon_col = if item.danger {
            p.warn
        } else if highlighted {
            p.accent
        } else {
            p.sub
        };
        draw_menu_icon(pm, item.icon, x0 + 28.0 * k, cy, 18.0 * k, icon_col);
        label_x = x0 + 52.0 * k;

        if let Some(on) = item.toggle {
            draw_switch(pm, x0 + w - 20.0 * k - 19.0 * k, cy, k, on, p);
            label_max_right = x0 + w - 20.0 * k - 38.0 * k - 10.0 * k;
        } else if item.sub.is_some() {
            let chev_col = if highlighted { p.accent } else { p.faint };
            draw_chevron(pm, x0 + w - 20.0 * k, cy, 16.0 * k, chev_col);
            let hint_right = x0 + w - 34.0 * k;
            if !item.hint.is_empty() {
                let hw = gfx::measure_text(&fonts.yahei, &item.hint, hint_px);
                text_right(pm, &fonts.yahei, &item.hint, hint_right, vbase(&fonts.yahei, hint_px, cy), hint_px, p.sub);
                label_max_right = hint_right - hw - 8.0 * k;
            } else {
                label_max_right = hint_right - 4.0 * k;
            }
        } else if !item.hint.is_empty() {
            let hw = gfx::measure_text(&fonts.yahei, &item.hint, hint_px);
            text_right(
                pm,
                &fonts.yahei,
                &item.hint,
                x0 + w - 18.0 * k,
                vbase(&fonts.yahei, hint_px, cy),
                hint_px,
                p.sub,
            );
            label_max_right = x0 + w - 18.0 * k - hw - 8.0 * k;
        }
    }

    let label_color = if item.checked {
        p.accent
    } else if item.danger {
        p.warn
    } else {
        p.fg
    };
    let label = gfx::ellipsize(&fonts.yahei, &item.label, label_px, (label_max_right - label_x).max(0.0));
    gfx::draw_text(
        pm,
        &fonts.yahei,
        &label,
        label_x,
        vbase(&fonts.yahei, label_px, cy),
        label_px,
        label_color,
    );
}

fn draw_header(pm: &mut Pixmap, main: Rect, h: &MenuHeader, p: &MenuPalette, k: f32, fonts: &gfx::Fonts) {
    let x0 = main.x0 as f32;
    let y0 = main.y0 as f32;
    let w = main.w();
    let pad = 15.0 * k;
    let icon_box = 44.0 * k;
    let bx = x0 + pad;
    let by = y0 + 16.0 * k;
    gfx::fill_rrect(
        pm,
        bx,
        by,
        icon_box,
        icon_box,
        10.0 * k,
        if h.low { p.warn_soft } else { p.soft },
    );
    let photo = gfx::mouse_photo(
        (22.0 * k).round().max(1.0) as u32,
        (30.0 * k).round().max(1.0) as u32,
        if h.low { p.warn } else { p.fg },
        h.percent,
    );
    gfx::draw_image(
        pm,
        &photo,
        (bx + (icon_box - photo.width as f32) / 2.0).round() as i32,
        (by + (icon_box - photo.height as f32) / 2.0).round() as i32,
        1.0,
    );

    let text_x = bx + icon_box + 12.0 * k;
    let right = x0 + w - pad;
    let pct_px = 23.0 * k;
    let status_px = 12.5 * k;
    let pct_text = match h.percent {
        Some(v) => format!("{v}%"),
        None => "--".to_string(),
    };
    let pct_w = gfx::measure_text(&fonts.seguisb, &pct_text, pct_px);
    let status_w = gfx::measure_text(&fonts.yahei, &h.status, status_px);
    let right_w = pct_w.max(status_w);
    let max_text_w = (right - right_w - 10.0 * k - text_x).max(20.0 * k);

    let name_px = 16.0 * k;
    let sub_px = 13.0 * k;
    let name = gfx::ellipsize(&fonts.yahei_bold, &h.device, name_px, max_text_w);
    gfx::draw_text(pm, &fonts.yahei_bold, &name, text_x, y0 + 35.0 * k, name_px, p.fg);
    let subtitle = gfx::ellipsize(&fonts.yahei, &h.subtitle, sub_px, max_text_w);
    gfx::draw_text(pm, &fonts.yahei, &subtitle, text_x, y0 + 57.0 * k, sub_px, p.sub);

    text_right(pm, &fonts.seguisb, &pct_text, right, y0 + 36.0 * k, pct_px, p.fg);
    let status_col = if h.percent.is_none() {
        p.sub
    } else if h.charging {
        p.accent
    } else if h.low {
        p.warn
    } else {
        p.sub
    };
    text_right(pm, &fonts.yahei, &h.status, right, y0 + 57.0 * k, status_px, status_col);

    // 电量条
    let bar_x = x0 + pad;
    let bar_w = w - pad * 2.0;
    let bar_y = y0 + 73.0 * k;
    let bar_h = 4.0 * k;
    gfx::fill_rrect(pm, bar_x, bar_y, bar_w, bar_h, bar_h / 2.0, p.track);
    if let Some(v) = h.percent {
        let fill_w = (bar_w * v as f32 / 100.0).max(bar_h);
        gfx::fill_rrect(
            pm,
            bar_x,
            bar_y,
            fill_w.min(bar_w),
            bar_h,
            bar_h / 2.0,
            if h.low { p.warn } else { p.accent },
        );
    }

    gfx::fill_rrect(
        pm,
        x0 + 1.0,
        y0 + (HEADER_H * k).round() - 1.0,
        w - 2.0,
        1.0,
        0.0,
        p.sep,
    );
}

fn draw_submenu(
    pm: &mut Pixmap,
    model: &MenuModel,
    layout: &MenuLayout,
    state: &MenuState,
    p: &MenuPalette,
    fonts: &gfx::Fonts,
) {
    let Some(sr) = layout.sub else { return };
    let Some(si) = state.active_sub else { return };
    let Some(sub) = model.subs.get(si) else { return };
    let k = layout.k;
    let title_cy = sr.y0 as f32 + (SUB_PAD_V + SUB_TITLE_H / 2.0) * k;
    gfx::draw_text(
        pm,
        &fonts.yahei_bold,
        &sub.title,
        sr.x0 as f32 + 16.0 * k,
        vbase(&fonts.yahei_bold, 12.0 * k, title_cy),
        12.0 * k,
        p.sub,
    );
    for (i, row) in sub.rows.iter().enumerate() {
        let Some(r) = layout.sub_row_rects.get(i).copied() else {
            continue;
        };
        match &row.kind {
            MenuRowKind::Separator => {
                let cy = (r.y0 + r.y1) as f32 / 2.0;
                gfx::draw_line(
                    pm,
                    r.x0 as f32 + 16.0 * k,
                    cy,
                    r.x1 as f32 - 16.0 * k,
                    cy,
                    p.sep,
                    1.0,
                );
            }
            MenuRowKind::Item(it) => {
                draw_menu_item(pm, r, it, state.hover_sub == Some(i), true, k, p, fonts);
            }
        }
    }
}

/// 渲染整个菜单窗口（含透明圆角与阴影，可直接交给 UpdateLayeredWindow）。
pub fn render_menu(state: &MenuState) -> Option<RgbaImage> {
    let model = state.model.as_ref()?;
    let l = &state.layout;
    if l.win_w <= 0 || l.win_h <= 0 {
        return None;
    }
    let k = state.k.max(0.5);
    let p = menu_palette(state.light);
    let fonts = gfx::fonts()?;
    let mut pm = Pixmap::new(l.win_w as u32, l.win_h as u32)?;

    draw_shadow(&mut pm, l.main, k);
    if let Some(sr) = l.sub {
        draw_shadow(&mut pm, sr, k);
    }
    paint_panel(&mut pm, l.main, k, &p);
    if let Some(sr) = l.sub {
        paint_panel(&mut pm, sr, k, &p);
    }

    draw_header(&mut pm, l.main, &model.header, &p, k, fonts);

    for (i, row) in model.rows.iter().enumerate() {
        let Some(r) = l.row_rects.get(i).copied() else {
            continue;
        };
        match &row.kind {
            MenuRowKind::Separator => {
                let cy = (r.y0 + r.y1) as f32 / 2.0;
                gfx::draw_line(
                    &mut pm,
                    r.x0 as f32 + 16.0 * k,
                    cy,
                    r.x1 as f32 - 16.0 * k,
                    cy,
                    p.sep,
                    1.0,
                );
            }
            MenuRowKind::Item(it) => {
                let highlighted = state.hover_main == Some(i)
                    || (it.sub.is_some() && it.sub == state.active_sub);
                draw_menu_item(&mut pm, r, it, highlighted, false, k, &p, fonts);
            }
        }
    }
    if l.sub.is_some() {
        draw_submenu(&mut pm, model, l, state, &p, fonts);
    }

    Some(RgbaImage::from_pixmap(&pm))
}

// ---------------------------------------------------------------- 构建菜单模型

impl App {
    pub(crate) fn menu_build_model(&self) -> MenuModel {
        let st = &self.state;
        let device = if st.device.is_empty() {
            "2.4G 设备".to_string()
        } else {
            st.device.clone()
        };
        let mut subtitle = if st.mode.is_empty() {
            "未连接".to_string()
        } else {
            st.mode.clone()
        };
        if !st.updated.is_empty() {
            subtitle.push_str(" · 更新于 ");
            subtitle.push_str(&st.updated);
        }
        let status = if st.status.is_empty() {
            "读取中".to_string()
        } else {
            st.status.clone()
        };
        let low = st.percent.map(|v| v as u32 <= self.cfg.low).unwrap_or(false);
        let header = MenuHeader {
            device,
            subtitle,
            percent: st.percent,
            status,
            charging: st.charging,
            low,
        };

        let mut subs: Vec<SubMenu> = Vec::new();

        // DPI 档位
        let stage = self
            .dpi_cfg
            .as_ref()
            .map(|cfg| if st.mode.contains("有线") { cfg.wired_stage } else { cfg.wireless_stage } as i32);
        let mut dpi_rows = Vec::new();
        for k in 0..6usize {
            let mut it = MenuItem::new(&self.dpi_label(k), MenuIcon::Dpi);
            it.checked = stage == Some(k as i32);
            it.cmd = Some(CMD_DPI_BASE + k as u32);
            dpi_rows.push(MenuRow::item(it));
        }
        let dpi_hint = stage
            .map(|s| self.dpi_label(s.max(0) as usize))
            .unwrap_or_else(|| "未读取".to_string());
        subs.push(SubMenu {
            title: "DPI 档位".into(),
            rows: dpi_rows,
        });

        // 刷新间隔
        let mut int_rows = Vec::new();
        for (i, &(sec, label)) in config::INTERVALS.iter().enumerate() {
            let mut it = MenuItem::new(label, MenuIcon::Clock);
            it.checked = self.cfg.interval == sec;
            it.cmd = Some(CMD_INTERVAL_BASE + i as u32);
            int_rows.push(MenuRow::item(it));
        }
        let int_hint = config::INTERVALS
            .iter()
            .find(|(sec, _)| *sec == self.cfg.interval)
            .map(|(_, label)| (*label).to_string())
            .unwrap_or_else(|| format!("{} 秒", self.cfg.interval));
        subs.push(SubMenu {
            title: "刷新间隔".into(),
            rows: int_rows,
        });

        // 低电量阈值
        let mut low_rows = Vec::new();
        for (i, &(val, label)) in config::THRESHOLDS.iter().enumerate() {
            let mut it = MenuItem::new(label, MenuIcon::Battery);
            it.checked = self.cfg.low == val;
            it.cmd = Some(CMD_LOW_BASE + i as u32);
            low_rows.push(MenuRow::item(it));
        }
        subs.push(SubMenu {
            title: "低电量阈值".into(),
            rows: low_rows,
        });

        // 图标样式
        let mut style_rows = Vec::new();
        for (i, &(key, label)) in config::STYLES.iter().enumerate() {
            let mut it = MenuItem::new(label, MenuIcon::Swatch);
            it.checked = self.cfg.style == key;
            it.cmd = Some(CMD_STYLE_BASE + i as u32);
            style_rows.push(MenuRow::item(it));
        }
        let style_hint = config::STYLES
            .iter()
            .find(|(key, _)| *key == self.cfg.style)
            .map(|(_, label)| (*label).to_string())
            .unwrap_or_else(|| self.cfg.style.clone());
        subs.push(SubMenu {
            title: "图标样式".into(),
            rows: style_rows,
        });

        let mut rows = Vec::with_capacity(12);
        rows.push(MenuRow::item(MenuItem::cmd("打开面板", MenuIcon::Panel, CMD_PANEL)));
        rows.push(MenuRow::item(MenuItem::cmd("立即刷新", MenuIcon::Refresh, CMD_REFRESH)));
        rows.push(MenuRow::item(MenuItem::cmd("电量记录…", MenuIcon::History, CMD_HISTORY)));
        rows.push(MenuRow::separator());

        let mut dpi = MenuItem::new("DPI 档位", MenuIcon::Dpi);
        dpi.sub = Some(0);
        dpi.hint = dpi_hint;
        rows.push(MenuRow::item(dpi));

        let mut interval = MenuItem::new("刷新间隔", MenuIcon::Clock);
        interval.sub = Some(1);
        interval.hint = int_hint;
        rows.push(MenuRow::item(interval));

        let mut low_item = MenuItem::new("低电量阈值", MenuIcon::Battery);
        low_item.sub = Some(2);
        low_item.hint = format!("{}%", self.cfg.low);
        rows.push(MenuRow::item(low_item));

        let mut style = MenuItem::new("图标样式", MenuIcon::Swatch);
        style.sub = Some(3);
        style.hint = style_hint;
        rows.push(MenuRow::item(style));

        let mut autostart = MenuItem::new("开机自启", MenuIcon::Power);
        autostart.toggle = Some(win_util::autostart_enabled());
        autostart.cmd = Some(CMD_AUTOSTART);
        rows.push(MenuRow::item(autostart));

        rows.push(MenuRow::separator());
        let mut about = MenuItem::new("关于", MenuIcon::Info);
        about.hint = format!("v{}", env!("CARGO_PKG_VERSION"));
        about.cmd = Some(CMD_ABOUT);
        rows.push(MenuRow::item(about));
        let mut quit = MenuItem::new("退出", MenuIcon::Exit);
        quit.danger = true;
        quit.cmd = Some(CMD_QUIT);
        rows.push(MenuRow::item(quit));

        MenuModel {
            header,
            rows,
            subs,
        }
    }

    pub(crate) fn show_tray_menu(&mut self) {
        if self.menu.hwnd != 0 {
            return;
        }
        let model = self.menu_build_model();
        let k = win_util::dpi_scale().max(0.5);
        let mut pt = POINT { x: 0, y: 0 };
        unsafe {
            GetCursorPos(&mut pt);
        }
        let hinst = unsafe { GetModuleHandleW(ptr::null()) };
        let class_w = util::wide(MENU_CLASS);
        let title_w = util::wide("2.4G 电量托盘菜单");
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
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
                ptr::null(),
            )
        };
        if hwnd == 0 {
            return;
        }

        self.menu = MenuState::new();
        self.menu.hwnd = hwnd;
        self.menu.k = k;
        self.menu.light = self.light_taskbar;
        self.menu.model = Some(model);
        self.menu.anchor = (pt.x, pt.y);
        self.menu.visible = true;
        self.menu_relayout();

        let prev_fg = unsafe { GetForegroundWindow() };
        unsafe {
            SetForegroundWindow(self.tray_hwnd);
            ShowWindow(hwnd, SW_SHOW);
            SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            AllowSetForegroundWindow(u32::MAX);
            SetForegroundWindow(hwnd);
            BringWindowToTop(hwnd);
            SetFocus(hwnd);
            SetCapture(hwnd);
            // 菜单通常是进程的第一个可见窗口：激活并抓取鼠标后立刻清除
            // “正在启动”的转圈光标，不等下一条鼠标移动消息。
            win_util::dismiss_startup_cursor();
        }

        // 菜单自身的模态消息循环（类似 TrackPopupMenuEx）。
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        while self.menu.visible {
            let ret = unsafe { GetMessageW(&mut msg, 0, 0, 0) };
            if ret <= 0 {
                if ret == 0 {
                    // 主循环的 WM_QUIT 被我们取走了，重新投递。
                    unsafe {
                        PostQuitMessage(msg.wParam as i32);
                    }
                }
                break;
            }
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        self.menu.visible = false;
        let hwnd = self.menu.hwnd;
        if hwnd != 0 {
            unsafe {
                if GetCapture() == hwnd {
                    ReleaseCapture();
                }
                DestroyWindow(hwnd);
            }
        }
        self.menu.hwnd = 0;
        self.menu.model = None;
        self.menu.layout = MenuLayout::default();
        let cmd = self.menu.command;
        self.menu.command = 0;
        unsafe {
            PostMessageW(self.tray_hwnd, WM_NULL, 0, 0);
        }
        // 托盘菜单关闭后，把焦点还给打开菜单前的窗口（原生菜单也是这个行为）。
        if prev_fg != 0 && prev_fg != self.tray_hwnd && unsafe { IsWindow(prev_fg) } != 0 {
            unsafe {
                SetForegroundWindow(prev_fg);
            }
        }
        if cmd != 0 && !self.stopping {
            self.handle_menu_command(cmd);
        }
    }

    fn menu_relayout(&mut self) {
        let work = win_util::work_area();
        let Some(model) = self.menu.model.as_ref() else {
            return;
        };
        let layout = layout_menu(model, self.menu.anchor, self.menu.k, self.menu.active_sub, work);
        self.menu.layout = layout;
        self.menu_apply();
    }

    fn menu_apply(&mut self) {
        if self.menu.hwnd == 0 {
            return;
        }
        let Some(img) = render_menu(&self.menu) else {
            return;
        };
        let bgra = img.to_premul_bgra();
        let l = &self.menu.layout;
        win_util::update_layered_window(self.menu.hwnd, &bgra, l.win_w, l.win_h, l.win_x, l.win_y);
    }

    fn menu_close(&mut self) {
        if !self.menu.visible {
            return;
        }
        self.menu.visible = false;
        let hwnd = self.menu.hwnd;
        if hwnd != 0 {
            unsafe {
                if GetCapture() == hwnd {
                    ReleaseCapture();
                }
            }
        }
    }

    fn menu_update_hover(&mut self, x: i32, y: i32) {
        if !self.menu.visible || self.menu.hwnd == 0 {
            return;
        }
        let (hm, hs, asub) = {
            let m = &self.menu;
            let Some(model) = m.model.as_ref() else {
                return;
            };
            let mut hm = m.hover_main;
            let mut hs = m.hover_sub;
            let mut asub = m.active_sub;
            if m.layout.main.contains(x, y) {
                if let Some(i) = hit_rect(&m.layout.row_rects, x, y) {
                    match &model.rows[i].kind {
                        MenuRowKind::Item(it) => {
                            hm = Some(i);
                            hs = None;
                            asub = match it.sub {
                                Some(s) => Some(s),
                                None => None,
                            };
                        }
                        MenuRowKind::Separator => {}
                    }
                } else {
                    hm = None;
                    hs = None;
                }
            } else if m
                .layout
                .sub
                .map(|r| r.contains(x, y))
                .unwrap_or(false)
            {
                hs = hit_rect(&m.layout.sub_row_rects, x, y);
            } else {
                hm = None;
                hs = None;
            }
            (hm, hs, asub)
        };
        let changed = hm != self.menu.hover_main || hs != self.menu.hover_sub || asub != self.menu.active_sub;
        if changed {
            self.menu.hover_main = hm;
            self.menu.hover_sub = hs;
            if asub != self.menu.active_sub {
                self.menu.active_sub = asub;
                self.menu_relayout();
            } else {
                self.menu_apply();
            }
        }
    }

    fn menu_activate_main(&mut self, idx: usize) {
        let (sub, cmd) = {
            let Some(model) = self.menu.model.as_ref() else {
                return;
            };
            let Some(row) = model.rows.get(idx) else {
                return;
            };
            match &row.kind {
                MenuRowKind::Item(it) => (it.sub, it.cmd),
                MenuRowKind::Separator => return,
            }
        };
        if let Some(s) = sub {
            let default_sub = self
                .menu
                .model
                .as_ref()
                .and_then(|m| m.subs.get(s))
                .and_then(|sub| {
                    sub.rows
                        .iter()
                        .position(|r| matches!(&r.kind, MenuRowKind::Item(it) if it.checked))
                        .or_else(|| sub.rows.iter().position(|r| r.is_item()))
                });
            self.menu.active_sub = Some(s);
            self.menu.hover_sub = default_sub;
            self.menu.hover_main = Some(idx);
            self.menu_relayout();
        } else if let Some(c) = cmd {
            self.menu.command = c;
            self.menu_close();
        }
    }

    fn menu_activate_sub(&mut self, idx: usize) {
        let cmd = {
            let Some(model) = self.menu.model.as_ref() else {
                return;
            };
            let Some(s) = self.menu.active_sub else {
                return;
            };
            let Some(sub) = model.subs.get(s) else {
                return;
            };
            match sub.rows.get(idx).map(|r| &r.kind) {
                Some(MenuRowKind::Item(it)) => it.cmd,
                _ => None,
            }
        };
        if let Some(c) = cmd {
            self.menu.command = c;
            self.menu_close();
        }
    }

    fn menu_hit_at(&self, x: i32, y: i32) -> MenuHit {
        let Some(model) = self.menu.model.as_ref() else {
            return MenuHit::None;
        };
        hit_menu(model, &self.menu.layout, self.menu.active_sub, x, y)
    }

    /// 鼠标左键按下：只记录按下的目标，等松开时再执行或关闭。
    fn menu_press(&mut self, x: i32, y: i32) {
        match self.menu_hit_at(x, y) {
            MenuHit::Main(i) => self.menu.pressed = Some(MenuHit::Main(i)),
            MenuHit::Sub(i) => self.menu.pressed = Some(MenuHit::Sub(i)),
            MenuHit::Separator => self.menu.pressed = None,
            // 点在菜单内容之外：记下“待关闭”，松开左键时再关闭菜单。
            MenuHit::None => self.menu.pressed = Some(MenuHit::None),
        }
    }

    /// 鼠标左键松开：按下与松开在同一项上才执行该项命令；
    /// 在菜单外按下后松开则关闭菜单。
    fn menu_release(&mut self, x: i32, y: i32) {
        let pressed = self.menu.pressed.take();
        if pressed == Some(MenuHit::None) {
            self.menu_close();
            return;
        }
        let released = self.menu_hit_at(x, y);
        match release_target(pressed, released) {
            Some(MenuHit::Main(i)) => self.menu_activate_main(i),
            Some(MenuHit::Sub(i)) => self.menu_activate_sub(i),
            _ => {}
        }
    }

    fn menu_key(&mut self, vk: u32) -> bool {
        match vk {
            0x1B => {
                self.menu_close();
                true
            }
            0x28 | 0x26 => {
                let dir: i32 = if vk == 0x28 { 1 } else { -1 };
                let next = {
                    let m = &self.menu;
                    let Some(model) = m.model.as_ref() else {
                        return true;
                    };
                    if let Some(si) = m.active_sub {
                        model.subs.get(si).and_then(|sub| step_item(&sub.rows, m.hover_sub, dir))
                    } else {
                        step_item(&model.rows, m.hover_main, dir)
                    }
                };
                if self.menu.active_sub.is_some() {
                    if next != self.menu.hover_sub {
                        if next.is_some() {
                            self.menu.hover_sub = next;
                            self.menu_apply();
                        }
                    }
                } else if next.is_some() && next != self.menu.hover_main {
                    self.menu.hover_main = next;
                    self.menu_apply();
                }
                true
            }
            0x27 => {
                // 右方向键：展开子菜单
                if self.menu.active_sub.is_some() {
                    return true;
                }
                let Some(i) = self.menu.hover_main else {
                    return true;
                };
                let sub = {
                    let Some(model) = self.menu.model.as_ref() else {
                        return true;
                    };
                    match &model.rows[i].kind {
                        MenuRowKind::Item(it) => it.sub,
                        _ => None,
                    }
                };
                if let Some(s) = sub {
                    let default_sub = self
                        .menu
                        .model
                        .as_ref()
                        .and_then(|m| m.subs.get(s))
                        .and_then(|sub| {
                            sub.rows
                                .iter()
                                .position(|r| matches!(&r.kind, MenuRowKind::Item(it) if it.checked))
                                .or_else(|| sub.rows.iter().position(|r| r.is_item()))
                        });
                    self.menu.active_sub = Some(s);
                    self.menu.hover_sub = default_sub;
                    self.menu_relayout();
                }
                true
            }
            0x25 => {
                // 左方向键：回到主菜单
                if self.menu.active_sub.is_some() {
                    self.menu.active_sub = None;
                    self.menu.hover_sub = None;
                    self.menu_relayout();
                }
                true
            }
            0x0D => {
                if let Some(si) = self.menu.active_sub {
                    if let Some(i) = self.menu.hover_sub {
                        self.menu_activate_sub(i);
                    } else {
                        let first = {
                            let m = &self.menu;
                            m.model
                                .as_ref()
                                .and_then(|model| model.subs.get(si))
                                .and_then(|sub| sub.rows.iter().position(|r| r.is_item()))
                        };
                        if let Some(i) = first {
                            self.menu.hover_sub = Some(i);
                            self.menu_apply();
                        }
                    }
                } else if let Some(i) = self.menu.hover_main {
                    self.menu_activate_main(i);
                }
                true
            }
            _ => false,
        }
    }

    fn menu_handle_message(
        &mut self,
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_MOUSEMOVE => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                self.menu_update_hover(x, y);
                unsafe {
                    let mut tme: TRACKMOUSEEVENT = std::mem::zeroed();
                    tme.cbSize = size_of::<TRACKMOUSEEVENT>() as u32;
                    tme.dwFlags = TME_LEAVE;
                    tme.hwndTrack = hwnd;
                    TrackMouseEvent(&mut tme);
                }
                0
            }
            0x02A3 => {
                // WM_MOUSELEAVE
                if self.menu.visible && (self.menu.hover_main.is_some() || self.menu.hover_sub.is_some()) {
                    self.menu.hover_main = None;
                    self.menu.hover_sub = None;
                    self.menu_apply();
                }
                0
            }
            WM_LBUTTONDOWN => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                self.menu_press(x, y);
                0
            }
            WM_LBUTTONUP => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                self.menu_release(x, y);
                0
            }
            WM_RBUTTONDOWN | WM_MBUTTONDOWN => 0,
            WM_RBUTTONUP | WM_MBUTTONUP => {
                self.menu_close();
                0
            }
            WM_MOUSEWHEEL => 0,
            WM_SETCURSOR => {
                // 菜单没有标题栏或可缩放边框，光标始终用箭头。
                // DefWindowProc 的默认处理在首次弹出/带捕获的多层窗口上可能保留
                // 系统等待光标，因此显式设置并吞掉该消息。
                unsafe {
                    SetCursor(LoadCursorW(0, IDC_ARROW));
                }
                1
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if self.menu_key(wparam as u32) {
                    0
                } else {
                    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
                }
            }
            WM_ACTIVATE => {
                if (wparam & 0xFFFF) as u16 == WA_INACTIVE as u16 {
                    // 只有在真正激活过之后失活才关闭；激活失败的极端情况下菜单仍可点击关闭。
                    if !self.menu.got_activate {
                        return 0;
                    }
                    self.menu_close();
                } else {
                    self.menu.got_activate = true;
                }
                0
            }
            WM_CAPTURECHANGED => {
                if self.menu.visible && lparam as HWND != self.menu.hwnd {
                    self.menu_close();
                }
                0
            }
            WM_PAINT => {
                let mut ps: windows_sys::Win32::Graphics::Gdi::PAINTSTRUCT =
                    unsafe { std::mem::zeroed() };
                unsafe {
                    windows_sys::Win32::Graphics::Gdi::BeginPaint(hwnd, &mut ps);
                    windows_sys::Win32::Graphics::Gdi::EndPaint(hwnd, &mut ps);
                }
                0
            }
            WM_ERASEBKGND => 1,
            WM_CLOSE => {
                self.menu_close();
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }
}

/// 从当前选中项出发找一个可选项（跳过分隔线，到头则停在原地）。
fn step_item(rows: &[MenuRow], cur: Option<usize>, dir: i32) -> Option<usize> {
    let n = rows.len();
    if n == 0 {
        return None;
    }
    match cur {
        None => {
            if dir > 0 {
                (0..n).find(|&i| rows[i].is_item())
            } else {
                (0..n).rev().find(|&i| rows[i].is_item())
            }
        }
        Some(c) => {
            let mut i = c as i32 + dir;
            while i >= 0 && (i as usize) < n {
                if rows[i as usize].is_item() {
                    return Some(i as usize);
                }
                i += dir;
            }
            Some(c)
        }
    }
}

unsafe extern "system" fn menu_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some(app) = (unsafe { app_mut() }) else {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    app.menu_handle_message(hwnd, msg, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn simple_model(with_sub: bool) -> MenuModel {
        let mut rows = vec![
            MenuRow::item(MenuItem::cmd("打开面板", MenuIcon::Panel, 1)),
            MenuRow::item(MenuItem::cmd("立即刷新", MenuIcon::Refresh, 2)),
            MenuRow::separator(),
        ];
        if with_sub {
            let mut it = MenuItem::new("图标样式", MenuIcon::Swatch);
            it.sub = Some(0);
            it.hint = "鼠标样式".into();
            rows.push(MenuRow::item(it));
        }
        rows.push(MenuRow::item(MenuItem::cmd("退出", MenuIcon::Exit, 3)));
        let mut subs = Vec::new();
        if with_sub {
            let mut a = MenuItem::new("鼠标样式", MenuIcon::Swatch);
            a.checked = true;
            subs.push(SubMenu {
                title: "图标样式".into(),
                rows: vec![
                    MenuRow::item(a),
                    MenuRow::item(MenuItem::new("电池样式", MenuIcon::Swatch)),
                ],
            });
        }
        MenuModel {
            header: MenuHeader {
                device: "MCHOSE A7 Pro".into(),
                subtitle: "2.4G 无线".into(),
                percent: Some(93),
                status: "未充电".into(),
                charging: false,
                low: false,
            },
            rows,
            subs,
        }
    }

    #[test]
    fn layout_flips_above_cursor_and_stays_in_work_area() {
        let model = simple_model(false);
        let work = [0, 0, 1920, 1080];
        let l = layout_menu(&model, (1900, 1070), 1.0, None, work);
        let sx0 = l.win_x + l.main.x0;
        let sx1 = l.win_x + l.main.x1;
        let sy0 = l.win_y + l.main.y0;
        let sy1 = l.win_y + l.main.y1;
        assert!(sx0 >= 8 && sx1 <= 1920 - 8, "main panel outside work area: {sx0}..{sx1}");
        assert!(sy0 >= 8 && sy1 <= 1080 - 8, "main panel outside work area: {sy0}..{sy1}");
        // 光标在屏幕下方：菜单整体在光标上方
        assert!(sy1 <= 1070);
        assert_eq!(l.row_rects.len(), model.rows.len());
        // 布局里的 rect 是窗口内坐标（物理像素），窗口再按 win_x/win_y 放到屏幕上。
        assert!(l.main.x0 >= 0 && l.main.y0 >= 0);
        assert!(l.main.x1 <= l.win_w && l.main.y1 <= l.win_h);
    }

    #[test]
    fn submenu_opens_right_or_flips_left_near_edge() {
        let model = simple_model(true);
        let work = [0, 0, 1000, 800];
        let l = layout_menu(&model, (100, 200), 1.0, Some(0), work);
        let sub = l.sub.expect("submenu should be shown");
        assert!(sub.x0 >= l.main.x1, "submenu should sit to the right");
        assert!(sub.x1 <= 1000 - 8);
        assert_eq!(l.sub_row_rects.len(), 2);

        let l2 = layout_menu(&model, (980, 200), 1.0, Some(0), work);
        let sub2 = l2.sub.expect("submenu should be shown");
        assert!(sub2.x1 <= l2.main.x0, "submenu should flip to the left");
        assert!(sub2.x0 >= 0);
        // 子菜单的每一行都在窗口范围内
        for r in &l2.sub_row_rects {
            assert!(r.x0 >= 0 && r.x1 <= l2.win_w);
            assert!(r.y0 >= 0 && r.y1 <= l2.win_h);
        }
    }

    #[test]
    fn row_hit_rects_align_with_rendering_geometry() {
        let model = simple_model(true);
        let l = layout_menu(&model, (100, 100), 1.0, None, [0, 0, 1200, 900]);
        let i = hit_rect(&l.row_rects, 40, l.row_rects[0].y0 + 4).expect("first row hit");
        assert_eq!(i, 0);
        let sep = &l.row_rects[2];
        assert_eq!(hit_rect(&l.row_rects, 40, sep.y0 + 2), Some(2));
        let last = l.row_rects.len() - 1;
        let r = l.row_rects[last];
        assert_eq!(hit_rect(&l.row_rects, 40, r.y1 - 3), Some(last));
        assert_eq!(hit_rect(&l.row_rects, 40, r.y1 + 1), None);
    }

    #[test]
    fn step_item_skips_separators_and_stops_at_edges() {
        let model = simple_model(true); // [item, item, sep, item, item]
        assert_eq!(step_item(&model.rows, None, 1), Some(0));
        assert_eq!(step_item(&model.rows, None, -1), Some(4));
        assert_eq!(step_item(&model.rows, Some(1), 1), Some(3));
        assert_eq!(step_item(&model.rows, Some(3), -1), Some(1));
        assert_eq!(step_item(&model.rows, Some(4), 1), Some(4));
        assert_eq!(step_item(&model.rows, Some(0), -1), Some(0));
    }

    #[test]
    fn menu_hit_identifies_items_separators_and_blank_area() {
        let model = simple_model(true); // [打开面板, 立即刷新, sep, 图标样式, 退出]
        let l = layout_menu(&model, (100, 100), 1.0, None, [0, 0, 1200, 900]);
        let first = l.row_rects[0];
        assert_eq!(
            hit_menu(&model, &l, None, first.x0 + 4, first.y0 + 4),
            MenuHit::Main(0)
        );
        let sep = l.row_rects[2];
        assert_eq!(
            hit_menu(&model, &l, None, sep.x0 + 4, sep.y0 + 2),
            MenuHit::Separator
        );
        assert_eq!(
            hit_menu(&model, &l, None, l.win_w + 10, l.win_h + 10),
            MenuHit::None
        );

        // 子菜单行只有在其对应子菜单处于激活状态时才能命中。
        let open = layout_menu(&model, (100, 100), 1.0, Some(0), [0, 0, 1200, 900]);
        assert!(open.sub.is_some());
        let sr = open.sub_row_rects[0];
        assert_eq!(
            hit_menu(&model, &open, Some(0), sr.x0 + 4, sr.y0 + 4),
            MenuHit::Sub(0)
        );
    }

    #[test]
    fn menu_item_activates_only_on_release_on_same_item() {
        // 左键按下本身不执行命令。
        assert_eq!(release_target(None, MenuHit::Main(0)), None);
        // 按下与松开在同一项：执行。
        assert_eq!(
            release_target(Some(MenuHit::Main(0)), MenuHit::Main(0)),
            Some(MenuHit::Main(0))
        );
        assert_eq!(
            release_target(Some(MenuHit::Sub(1)), MenuHit::Sub(1)),
            Some(MenuHit::Sub(1))
        );
        // 松开到别的项、分隔线或菜单外：不执行。
        assert_eq!(release_target(Some(MenuHit::Main(0)), MenuHit::Main(1)), None);
        assert_eq!(release_target(Some(MenuHit::Main(0)), MenuHit::Sub(0)), None);
        assert_eq!(release_target(Some(MenuHit::Main(0)), MenuHit::Separator), None);
        assert_eq!(release_target(Some(MenuHit::Sub(0)), MenuHit::Main(0)), None);
        assert_eq!(release_target(Some(MenuHit::Sub(0)), MenuHit::None), None);
        assert_eq!(release_target(Some(MenuHit::Separator), MenuHit::Separator), None);
    }
}
