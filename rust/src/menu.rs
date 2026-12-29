//! 现代风格托盘右键菜单：自绘分层窗口（圆角、柔和阴影、矢量图标、开关、子菜单）。
//! 替代原生的 TrackPopupMenuEx，外观与面板/电量记录窗口保持一致。

use std::mem::size_of;
use std::ptr;

use tiny_skia::{IntSize, LineCap, LineJoin, PathBuilder, Pixmap, PixmapPaint, Transform};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BringWindowToTop, CreateWindowExW, DefWindowProcW, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetForegroundWindow, GetMessageW, IsWindow, KillTimer,
    LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassExW, SetCursor, SetForegroundWindow,
    SetTimer, SetWindowPos, ShowWindow, TranslateMessage, HWND_TOPMOST, IDC_ARROW, MSG,
    SWP_NOMOVE, SWP_NOSIZE, SW_SHOW, WA_INACTIVE, WM_ACTIVATE, WM_CAPTURECHANGED, WM_CLOSE,
    WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NULL, WM_PAINT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SYSKEYDOWN, WM_TIMER,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::app::{
    app_mut, App, CMD_ABOUT, CMD_AUTOSTART, CMD_DPI_BASE, CMD_HISTORY, CMD_INTERVAL_BASE,
    CMD_LOW_BASE, CMD_PANEL, CMD_QUIT, CMD_REFRESH, CMD_STYLE_BASE, CMD_TROUBLESHOOT,
};
use crate::config;
use crate::gfx::{self, RgbaImage};
use crate::util;
use crate::win_util;

const MENU_CLASS: &str = "MchoseBatteryTray.Rust.Menu.v1";
/// 菜单窗口的空闲预热定时器：逐块预生成子菜单阴影，不阻塞鼠标输入。
const TIMER_PREWARM: usize = 1;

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
    Help,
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

#[derive(Clone)]
pub struct MenuHeader {
    pub device: String,
    pub subtitle: String,
    pub percent: Option<u8>,
    pub status: String,
    pub charging: bool,
    pub low: bool,
}

#[derive(Clone)]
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

/// 整窗底图的键：布局、主题、缩放与激活的子菜单任一变化都要换一份底图。
#[derive(Clone, Copy, PartialEq, Eq)]
struct MenuBaseKey {
    win_x: i32,
    win_y: i32,
    win_w: i32,
    win_h: i32,
    main: Rect,
    sub: Option<Rect>,
    k_bits: u32,
    light: bool,
    active_sub: Option<usize>,
}

impl MenuBaseKey {
    fn of(state: &MenuState) -> Self {
        let l = &state.layout;
        Self {
            win_x: l.win_x,
            win_y: l.win_y,
            win_w: l.win_w,
            win_h: l.win_h,
            main: l.main,
            sub: l.sub,
            k_bits: state.k.to_bits(),
            light: state.light,
            active_sub: state.active_sub,
        }
    }
}

/// 主面板静态层（不含悬停、不含子菜单）的键：缩放、主题与主面板尺寸。
#[derive(Clone, Copy, PartialEq, Eq)]
struct MenuMainKey {
    k_bits: u32,
    light: bool,
    main_w: i32,
    main_h: i32,
}

impl MenuMainKey {
    fn of(state: &MenuState) -> Self {
        let main = state.layout.main;
        Self {
            k_bits: state.k.to_bits(),
            light: state.light,
            main_w: main.w().round() as i32,
            main_h: main.h().round() as i32,
        }
    }
}

/// 主面板的两层静态画面：只含外扩阴影的一层，以及面板、标题区和菜单文字的一层。
/// 整窗渲染时子菜单阴影夹在两者之间，分层后就能把子菜单补画到正确的位置。
struct MainLayers {
    shadow: RgbaImage,
    body: RgbaImage,
}

/// 悬停高亮用的底图缓存：主面板静态层只画一次；整窗底图按
/// （布局 + 当前激活子菜单）缓存，首次打开某个子菜单时只补画子菜单，
/// 不再重绘主面板、阴影与全部主菜单文字。
struct MenuCache {
    main_key: Option<MenuMainKey>,
    main_layers: Option<MainLayers>,
    bases: Vec<(MenuBaseKey, RgbaImage)>,
    /// 子菜单阴影按（宽、高、缩放）缓存；不同子菜单只要尺寸相同就共用。
    sub_shadows: Vec<((i32, i32, u32), RgbaImage)>,
}

impl MenuCache {
    fn new() -> Self {
        Self {
            main_key: None,
            main_layers: None,
            bases: Vec::new(),
            sub_shadows: Vec::new(),
        }
    }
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
    cache: MenuCache,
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
            cache: MenuCache::new(),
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
        MenuIcon::Help => {
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 2.8 * u, cy - 3.0 * u);
            pb.cubic_to(
                cx - 2.8 * u,
                cy - 6.4 * u,
                cx + 3.2 * u,
                cy - 6.4 * u,
                cx + 3.2 * u,
                cy - 2.8 * u,
            );
            pb.cubic_to(cx + 3.2 * u, cy - 0.6 * u, cx, cy - 0.4 * u, cx, cy + 1.2 * u);
            if let Some(path) = pb.finish() {
                gfx::stroke_path(pm, &path, color, sw, LineCap::Round, LineJoin::Round);
            }
            gfx::fill_circle(pm, cx, cy + 4.2 * u, 1.15 * u, color);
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
    active_sub: Option<usize>,
    hover_sub: Option<usize>,
    p: &MenuPalette,
    fonts: &gfx::Fonts,
) {
    let Some(sr) = layout.sub else { return };
    let Some(si) = active_sub else { return };
    let Some(sub) = model.subs.get(si) else { return };
    draw_submenu_content(pm, sub, sr, &layout.sub_row_rects, hover_sub, p, layout.k, fonts);
}

/// 只画子菜单自身（面板已被外层画好）：标题与各行。
fn draw_submenu_content(
    pm: &mut Pixmap,
    sub: &SubMenu,
    sr: Rect,
    row_rects: &[Rect],
    hover_sub: Option<usize>,
    p: &MenuPalette,
    k: f32,
    fonts: &gfx::Fonts,
) {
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
        let Some(r) = row_rects.get(i).copied() else {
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
                draw_menu_item(pm, r, it, hover_sub == Some(i), true, k, p, fonts);
            }
        }
    }
}

/// 画主菜单的全部行（分隔线与菜单项）。坐标由调用方给出，
/// 既能画整窗坐标，也能画主面板静态层里的本地坐标。
fn draw_main_rows(
    pm: &mut Pixmap,
    model: &MenuModel,
    row_rects: &[Rect],
    hover_main: Option<usize>,
    active_sub: Option<usize>,
    p: &MenuPalette,
    k: f32,
    fonts: &gfx::Fonts,
) {
    for (i, row) in model.rows.iter().enumerate() {
        let Some(r) = row_rects.get(i).copied() else {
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
                let highlighted =
                    hover_main == Some(i) || (it.sub.is_some() && it.sub == active_sub);
                draw_menu_item(pm, r, it, highlighted, false, k, p, fonts);
            }
        }
    }
}

/// 渲染整个菜单窗口（含透明圆角与阴影，可直接交给 UpdateLayeredWindow）。
#[cfg_attr(not(any(test, feature = "png-tools")), allow(dead_code))]
pub fn render_menu(state: &MenuState) -> Option<RgbaImage> {
    render_menu_with_hover(state, state.hover_main, state.hover_sub)
}

fn render_menu_with_hover(
    state: &MenuState,
    hover_main: Option<usize>,
    hover_sub: Option<usize>,
) -> Option<RgbaImage> {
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

    draw_main_rows(&mut pm, model, &l.row_rects, hover_main, state.active_sub, &p, k, fonts);
    if l.sub.is_some() {
        draw_submenu(&mut pm, model, l, state.active_sub, hover_sub, &p, fonts);
    }

    Some(RgbaImage::from_pixmap(&pm))
}

/// 把一行先恢复成面板底色再画成高亮版本，避免底图里的旧文字透出来。
fn draw_row_highlight(
    pm: &mut Pixmap,
    r: Rect,
    it: &MenuItem,
    in_sub: bool,
    k: f32,
    p: &MenuPalette,
    fonts: &gfx::Fonts,
) {
    gfx::fill_rrect(
        pm,
        r.x0 as f32 + 6.0 * k,
        r.y0 as f32 + 1.0 * k,
        r.w() - 12.0 * k,
        r.h() - 2.0 * k,
        6.0 * k,
        p.bg,
    );
    draw_menu_item(pm, r, it, true, in_sub, k, p, fonts);
}

/// 把悬停行画到已有的底图上：先恢复该行的面板底色，再画高亮版本，
/// 这样底图里未高亮的文字不会透过半透明高亮叠出重影。
fn draw_hover_overlay(state: &MenuState, pm: &mut Pixmap, fonts: &gfx::Fonts) {
    let Some(model) = state.model.as_ref() else {
        return;
    };
    let l = &state.layout;
    let k = state.k.max(0.5);
    let p = menu_palette(state.light);
    if let Some(i) = state.hover_main {
        if let (Some(MenuRowKind::Item(it)), Some(r)) =
            (model.rows.get(i).map(|row| &row.kind), l.row_rects.get(i).copied())
        {
            // 子菜单父项在底图里已按 active_sub 高亮过，无须重复绘制。
            let already_highlighted = it.sub.is_some() && it.sub == state.active_sub;
            if !already_highlighted {
                draw_row_highlight(pm, r, it, false, k, &p, fonts);
            }
        }
    }
    if let (Some(si), Some(i)) = (state.active_sub, state.hover_sub) {
        if let (Some(MenuRowKind::Item(it)), Some(r)) = (
            model.subs.get(si).and_then(|sub| sub.rows.get(i)).map(|row| &row.kind),
            l.sub_row_rects.get(i).copied(),
        ) {
            draw_row_highlight(pm, r, it, true, k, &p, fonts);
        }
    }
}

fn shadow_margin(k: f32) -> i32 {
    (SHADOW_MARGIN * k.max(0.5)).round() as i32
}

/// 主面板静态画面：只含外扩阴影的一层，以及面板、标题区与全部主菜单行的一层
/// （均无悬停、无子菜单）。坐标以主面板左上角在层内 (sp, sp) 为准。
fn render_main_layers(state: &MenuState) -> Option<MainLayers> {
    let model = state.model.as_ref()?;
    let l = &state.layout;
    let mw = l.main.w().round() as i32;
    let mh = l.main.h().round() as i32;
    if mw <= 0 || mh <= 0 {
        return None;
    }
    let k = state.k.max(0.5);
    let sp = shadow_margin(k);
    let p = menu_palette(state.light);
    let fonts = gfx::fonts()?;
    let lw = (mw + sp * 2) as u32;
    let lh = (mh + sp * 2) as u32;
    let main = Rect {
        x0: sp,
        y0: sp,
        x1: sp + mw,
        y1: sp + mh,
    };

    let mut shadow_pm = Pixmap::new(lw, lh)?;
    draw_shadow(&mut shadow_pm, main, k);

    let mut body_pm = Pixmap::new(lw, lh)?;
    paint_panel(&mut body_pm, main, k, &p);
    draw_header(&mut body_pm, main, &model.header, &p, k, fonts);

    let dx = sp - l.main.x0;
    let dy = sp - l.main.y0;
    let row_rects: Vec<Rect> = l
        .row_rects
        .iter()
        .map(|r| Rect {
            x0: r.x0 + dx,
            y0: r.y0 + dy,
            x1: r.x1 + dx,
            y1: r.y1 + dy,
        })
        .collect();
    draw_main_rows(&mut body_pm, model, &row_rects, None, None, &p, k, fonts);
    Some(MainLayers {
        shadow: RgbaImage::from_pixmap(&shadow_pm),
        body: RgbaImage::from_pixmap(&body_pm),
    })
}

/// 把图层像素复制到画布指定位置（画布该区域此前为透明）。
fn copy_layer(pm: &mut Pixmap, layer: &RgbaImage, ox: i32, oy: i32) {
    let dw = pm.width() as i32;
    let dh = pm.height() as i32;
    let sw = layer.width as i32;
    let sh = layer.height as i32;
    let x0 = ox.max(0);
    let x1 = (ox + sw).min(dw);
    let y0 = oy.max(0);
    let y1 = (oy + sh).min(dh);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let data = pm.data_mut();
    let stride = dw as usize * 4;
    let sstride = sw as usize * 4;
    for y in y0..y1 {
        let drow = y as usize * stride;
        let srow = (y - oy) as usize * sstride;
        for x in x0..x1 {
            let si = srow + (x - ox) as usize * 4;
            let di = drow + x as usize * 4;
            data[di..di + 4].copy_from_slice(&layer.data[si..si + 4]);
        }
    }
}

/// 把图层按预乘 alpha 的 SourceOver 叠到画布指定位置。
fn draw_layer(pm: &mut Pixmap, layer: &RgbaImage, ox: i32, oy: i32) -> Option<()> {
    let size = IntSize::from_wh(layer.width, layer.height)?;
    let src = Pixmap::from_vec(layer.data.clone(), size)?;
    pm.draw_pixmap(
        ox,
        oy,
        src.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
    Some(())
}

/// 生成一块圆角矩形阴影的独立图层（四周已含阴影边距），可整块贴到任意位置重复使用。
fn render_shadow_layer(w: i32, h: i32, k: f32) -> Option<RgbaImage> {
    if w <= 0 || h <= 0 {
        return None;
    }
    let sp = shadow_margin(k);
    let mut pm = Pixmap::new((w + sp * 2) as u32, (h + sp * 2) as u32)?;
    draw_shadow(
        &mut pm,
        Rect {
            x0: sp,
            y0: sp,
            x1: sp + w,
            y1: sp + h,
        },
        k,
    );
    Some(RgbaImage::from_pixmap(&pm))
}

/// 取子菜单阴影：按（宽、高、缩放）命中缓存，缺失时生成一次；返回克隆以便缓存可继续可变借用。
fn get_sub_shadow(cache: &mut MenuCache, w: i32, h: i32, k: f32) -> Option<RgbaImage> {
    let key = (w, h, k.to_bits());
    if let Some(pos) = cache.sub_shadows.iter().position(|(ky, _)| *ky == key) {
        return Some(cache.sub_shadows[pos].1.clone());
    }
    let img = render_shadow_layer(w, h, k)?;
    cache.sub_shadows.push((key, img.clone()));
    Some(img)
}

/// 合成当前激活子菜单对应的整窗底图（不含悬停，父项按 active_sub 高亮）。
/// 绘制顺序与整窗渲染一致：主阴影 → 子菜单阴影/面板/文字 → 主面板内容 → 父项高亮。
fn compose_base(
    state: &MenuState,
    layers: &MainLayers,
    fonts: &gfx::Fonts,
    sub_shadow: Option<&RgbaImage>,
) -> Option<RgbaImage> {
    let model = state.model.as_ref()?;
    let l = &state.layout;
    if l.win_w <= 0 || l.win_h <= 0 {
        return None;
    }
    let k = state.k.max(0.5);
    let p = menu_palette(state.light);
    let sp = shadow_margin(k);
    let mut pm = Pixmap::new(l.win_w as u32, l.win_h as u32)?;
    // 图层在窗口内的位置：主面板窗口坐标再向外扩一圈阴影边距。
    let ox = l.main.x0 - sp;
    let oy = l.main.y0 - sp;
    copy_layer(&mut pm, &layers.shadow, ox, oy);
    if let (Some(si), Some(sr)) = (state.active_sub, l.sub) {
        let sub = model.subs.get(si)?;
        match sub_shadow {
            // 子菜单阴影要与已有的主阴影叠加，因此用 SourceOver 贴图而不是直接拷贝。
            Some(shadow) => draw_layer(&mut pm, shadow, sr.x0 - sp, sr.y0 - sp)?,
            None => draw_shadow(&mut pm, sr, k),
        }
        paint_panel(&mut pm, sr, k, &p);
        draw_submenu_content(&mut pm, sub, sr, &l.sub_row_rects, None, &p, k, fonts);
    }
    // 主面板（含标题区与全部行）叠在阴影与子菜单之上；子菜单面板在右侧，不会被盖住。
    draw_layer(&mut pm, &layers.body, ox, oy)?;
    if let (Some(si), Some(_)) = (state.active_sub, l.sub) {
        let parent = model
            .rows
            .iter()
            .position(|row| matches!(&row.kind, MenuRowKind::Item(it) if it.sub == Some(si)));
        if let Some(pi) = parent {
            if let (Some(MenuRowKind::Item(it)), Some(r)) = (
                model.rows.get(pi).map(|row| &row.kind),
                l.row_rects.get(pi).copied(),
            ) {
                draw_row_highlight(&mut pm, r, it, false, k, &p, fonts);
            }
        }
    }
    Some(RgbaImage::from_pixmap(&pm))
}

/// 交互路径专用：主面板静态层只画一次；整窗底图按（布局、激活子菜单）缓存。
/// 切换子菜单时只补画尚未缓存的子菜单，悬停切换只重画受影响的行。
fn render_menu_cached(state: &mut MenuState) -> Option<RgbaImage> {
    let l = &state.layout;
    if l.win_w <= 0 || l.win_h <= 0 {
        return None;
    }
    let fonts = gfx::fonts()?;
    let main_key = MenuMainKey::of(state);
    if state.cache.main_key != Some(main_key) || state.cache.main_layers.is_none() {
        // 缩放变化后旧的阴影图层不再适用；仅换主题或布局时仍可复用。
        if state.cache.main_key.map(|k| k.k_bits) != Some(main_key.k_bits) {
            state.cache.sub_shadows.clear();
        }
        let layers = render_main_layers(state)?;
        state.cache.main_layers = Some(layers);
        state.cache.main_key = Some(main_key);
        state.cache.bases.clear();
    }
    let key = MenuBaseKey::of(state);
    let pos = match state.cache.bases.iter().position(|(k, _)| *k == key) {
        Some(pos) => pos,
        None => {
            let sub_shadow = match (state.active_sub, state.layout.sub) {
                (Some(_), Some(sr)) => {
                    get_sub_shadow(&mut state.cache, sr.w() as i32, sr.h() as i32, state.k.max(0.5))
                }
                _ => None,
            };
            let base = {
                let layers = state.cache.main_layers.as_ref()?;
                compose_base(state, layers, fonts, sub_shadow.as_ref())?
            };
            state.cache.bases.push((key, base));
            state.cache.bases.len() - 1
        }
    };
    let base = &state.cache.bases[pos].1;
    if state.hover_main.is_none() && state.hover_sub.is_none() {
        return Some(base.clone());
    }
    let size = IntSize::from_wh(l.win_w as u32, l.win_h as u32)?;
    let mut pm = Pixmap::from_vec(base.data.clone(), size)?;
    draw_hover_overlay(state, &mut pm, fonts);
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
            .and_then(|cfg| cfg.current_stage(st.mode.contains("有线")))
            .map(i32::from);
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
        let mut trouble = MenuItem::new("鼠标识别不到？", MenuIcon::Help);
        trouble.cmd = Some(CMD_TROUBLESHOOT);
        rows.push(MenuRow::item(trouble));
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
        // 打开菜单时立即后台读取一次 DPI：鼠标本体切换档位后不必等下一次电量轮询。
        // 读到结果后若菜单还开着，会由 DpiConfig 事件就地重建菜单。
        self.start_dpi_refresh();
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
            // 菜单显示后利用空闲时刻预热各子菜单阴影，避免第一次划过子菜单时卡一下。
            SetTimer(hwnd, TIMER_PREWARM, 30, None);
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

    /// 菜单显示期间状态变化（例如后台读到新的 DPI 当前档位）时重建模型并重绘。
    /// 保留当前展开的子菜单与悬停位置；仅影响内容的缓存失效，子菜单阴影按尺寸复用。
    pub(crate) fn menu_refresh_model(&mut self) {
        let model = self.menu_build_model();
        self.menu.model = Some(model);
        self.menu.cache.main_key = None;
        self.menu.cache.main_layers = None;
        self.menu.cache.bases.clear();
        self.menu_relayout();
    }

    fn menu_apply(&mut self) {
        if self.menu.hwnd == 0 {
            return;
        }
        let Some(img) = render_menu_cached(&mut self.menu) else {
            return;
        };
        let bgra = img.to_premul_bgra();
        let l = &self.menu.layout;
        win_util::update_layered_window(self.menu.hwnd, &bgra, l.win_w, l.win_h, l.win_x, l.win_y);
    }

    /// 菜单显示后利用空闲消息逐块预生成子菜单阴影（每种尺寸只生成一次）。
    /// 返回 `false` 表示所有尺寸都已缓存，定时器可以停止。
    fn menu_prewarm_step(&mut self) -> bool {
        if !self.menu.visible || self.menu.hwnd == 0 {
            return false;
        }
        let k = self.menu.k.max(0.5);
        let w = (SUB_W * k).round() as i32;
        let sizes: Vec<(i32, i32, u32)> = match self.menu.model.as_ref() {
            Some(model) => model
                .subs
                .iter()
                .filter(|sub| !sub.rows.is_empty())
                .map(|sub| (w, (sub_height_logical(sub) * k).round() as i32, k.to_bits()))
                .collect(),
            None => return false,
        };
        for (w, h, k_bits) in sizes {
            let key = (w, h, k_bits);
            if self.menu.cache.sub_shadows.iter().any(|(ky, _)| *ky == key) {
                continue;
            }
            if let Some(img) = render_shadow_layer(w, h, k) {
                self.menu.cache.sub_shadows.push((key, img));
            }
            return true;
        }
        false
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
            WM_TIMER => {
                if wparam == TIMER_PREWARM && !self.menu_prewarm_step() {
                    unsafe {
                        KillTimer(hwnd, TIMER_PREWARM);
                    }
                }
                0
            }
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

    /// 分层/缓存合成会经过 8 位预乘 alpha 贴图，与整窗直接绘制相比
    /// 允许至多 3 级取整差（肉眼不可见）；任何漏画、错行或错位都会远超该阈值。
    const MAX_CHANNEL_DIFF: i32 = 3;

    fn max_channel_diff(a: &RgbaImage, b: &RgbaImage) -> (usize, i32) {
        assert_eq!((a.width, a.height), (b.width, b.height));
        let mut cnt = 0usize;
        let mut maxd = 0i32;
        for (x, y) in a.data.iter().zip(b.data.iter()) {
            let d = (*x as i32 - *y as i32).abs();
            if d > 0 {
                cnt += 1;
                maxd = maxd.max(d);
            }
        }
        (cnt, maxd)
    }

    fn assert_same_render(st: &MenuState, label: &str) {
        let full = render_menu(st).unwrap();
        let mut copy = MenuState {
            hwnd: st.hwnd,
            visible: st.visible,
            k: st.k,
            light: st.light,
            model: st.model.clone(),
            layout: st.layout.clone(),
            active_sub: st.active_sub,
            hover_main: st.hover_main,
            hover_sub: st.hover_sub,
            anchor: st.anchor,
            command: st.command,
            got_activate: st.got_activate,
            pressed: st.pressed,
            cache: MenuCache::new(),
        };
        let cached = render_menu_cached(&mut copy).unwrap();
        let (cnt, maxd) = max_channel_diff(&full, &cached);
        assert!(maxd <= MAX_CHANNEL_DIFF, "{label}: 最大差 {maxd}，差异通道 {cnt}");
    }

    #[test]
    fn cached_hover_render_matches_full_render() {
        let mut st = MenuState::new();
        st.model = Some(simple_model(true));
        st.k = 1.25;
        st.light = true;
        st.visible = true;
        st.active_sub = None;
        st.layout = layout_menu(st.model.as_ref().unwrap(), (100, 100), 1.25, None, [0, 0, 1920, 1080]);
        for hover in [None, Some(0), Some(1), Some(2), Some(3), Some(4)] {
            st.hover_main = hover;
            st.hover_sub = None;
            assert_same_render(&st, &format!("主菜单 hover={hover:?}"));
        }

        // 子菜单打开后：普通状态、父项悬停与子项悬停都应与整窗重绘一致。
        st.active_sub = Some(0);
        st.layout = layout_menu(st.model.as_ref().unwrap(), (100, 100), 1.25, Some(0), [0, 0, 1920, 1080]);
        for (hm, hs) in [(None, None), (Some(3), Some(0)), (Some(3), Some(1)), (Some(0), None), (None, Some(0))] {
            st.hover_main = hm;
            st.hover_sub = hs;
            assert_same_render(&st, &format!("子菜单 hover_main={hm:?} hover_sub={hs:?}"));
        }

        // 在同一菜单状态上连续切换子菜单 / 关闭子菜单 / 悬停，
        // 命中缓存后的结果仍必须与整窗重绘一致。
        let mut live = MenuState::new();
        live.model = Some(simple_model(true));
        live.k = 1.25;
        live.light = true;
        live.visible = true;
        live.active_sub = None;
        live.layout = layout_menu(live.model.as_ref().unwrap(), (100, 100), 1.25, None, [0, 0, 1920, 1080]);
        render_menu_cached(&mut live).unwrap();
        for (active, hm, hs) in [
            (Some(0usize), Some(3usize), None),
            (Some(0), Some(3), Some(0)),
            (Some(0), Some(3), Some(1)),
            (None, Some(0), None),
            (None, Some(2), None),
            (Some(0), Some(3), Some(1)),
            (None, Some(1), None),
        ] {
            live.active_sub = active;
            live.hover_main = hm;
            live.hover_sub = hs;
            live.layout = layout_menu(live.model.as_ref().unwrap(), (100, 100), 1.25, active, [0, 0, 1920, 1080]);
            let full = render_menu(&live).unwrap();
            let cached = render_menu_cached(&mut live).unwrap();
            assert_eq!((full.width, full.height), (cached.width, cached.height));
            let (cnt, maxd) = max_channel_diff(&full, &cached);
            assert!(maxd <= MAX_CHANNEL_DIFF, "连续切换 active={active:?} hm={hm:?} hs={hs:?}: 最大差 {maxd}，差异通道 {cnt}");
        }
        // 同一激活子菜单内悬停不应重新合成整窗底图。
        let bases_before = live.cache.bases.len();
        live.active_sub = Some(0);
        live.layout = layout_menu(live.model.as_ref().unwrap(), (100, 100), 1.25, Some(0), [0, 0, 1920, 1080]);
        live.hover_main = Some(3);
        live.hover_sub = Some(0);
        render_menu_cached(&mut live).unwrap();
        live.hover_main = Some(3);
        live.hover_sub = Some(1);
        render_menu_cached(&mut live).unwrap();
        assert_eq!(live.cache.bases.len(), bases_before, "悬停切换不应重建整窗底图");

        // 主题或布局变化会触发底图重建，重建后仍需与整窗重绘一致。
        live.light = false;
        live.hover_main = Some(0);
        live.hover_sub = None;
        live.active_sub = None;
        live.layout = layout_menu(live.model.as_ref().unwrap(), (100, 100), 1.25, None, [0, 0, 1920, 1080]);
        let full = render_menu(&live).unwrap();
        let cached = render_menu_cached(&mut live).unwrap();
        let (cnt, maxd) = max_channel_diff(&full, &cached);
        assert!(maxd <= MAX_CHANNEL_DIFF, "切换主题后缓存底图未重建: 最大差 {maxd}，差异通道 {cnt}");
    }

    #[test]
    fn submenu_shadow_cache_reuses_same_size() {
        // 两个不同子菜单，只要尺寸相同就共用一份阴影图层。
        let mut model = simple_model(true);
        model.subs.push(SubMenu {
            title: "另一组".into(),
            rows: vec![
                MenuRow::item(MenuItem::cmd("甲", MenuIcon::Swatch, 10)),
                MenuRow::item(MenuItem::cmd("乙", MenuIcon::Swatch, 11)),
            ],
        });
        if let Some(MenuRowKind::Item(it)) = model.rows.get_mut(0).map(|r| &mut r.kind) {
            it.sub = Some(1);
            it.cmd = None;
        }
        let mut st = MenuState::new();
        st.model = Some(model);
        st.k = 1.25;
        st.visible = true;
        st.layout = layout_menu(st.model.as_ref().unwrap(), (100, 100), 1.25, None, [0, 0, 1920, 1080]);
        render_menu_cached(&mut st).unwrap();
        assert!(st.cache.sub_shadows.is_empty());
        assert_eq!(st.cache.bases.len(), 1);

        for sub in [0usize, 1] {
            st.active_sub = Some(sub);
            st.hover_main = None;
            st.hover_sub = None;
            st.layout = layout_menu(st.model.as_ref().unwrap(), (100, 100), 1.25, Some(sub), [0, 0, 1920, 1080]);
            assert_same_render(&st, &format!("子菜单 {sub}"));
            let _ = render_menu_cached(&mut st).unwrap();
        }
        // 两个子菜单高度一致，只应生成过一份阴影；整窗底图则各缓存一份。
        assert_eq!(st.cache.sub_shadows.len(), 1);
        assert_eq!(st.cache.bases.len(), 3);
    }

    #[test]
    fn rebuilding_model_updates_checked_dpi_stage() {
        use crate::hid::DpiConfig;

        let mut app = App::new(crate::config::Config::default(), Vec::new(), true, false);
        app.state.mode = "2.4G 无线".into();
        app.state.percent = Some(80);
        app.state.status = "未充电".into();
        app.dpi_cfg = Some(DpiConfig {
            wired_stage: 1,
            wireless_stage: 4,
            dpi_x: [400, 800, 1600, 3200, 6400, 26000],
            dpi_y: [400, 800, 1600, 3200, 6400, 26000],
            ..Default::default()
        });
        let model = app.menu_build_model();
        app.menu.model = Some(model);
        app.menu.visible = true;

        let checked_stage = |model: &MenuModel| -> Option<usize> {
            let sub = model.subs.iter().find(|s| s.title == "DPI 档位")?;
            sub.rows.iter().position(|r| matches!(&r.kind, MenuRowKind::Item(it) if it.checked))
        };
        assert_eq!(checked_stage(app.menu.model.as_ref().unwrap()), Some(4));

        // 模拟后台读到鼠标本体切到了新档位：就地重建模型后勾选与提示都应更新。
        if let Some(cfg) = app.dpi_cfg.as_mut() {
            cfg.wireless_stage = 5;
        }
        app.menu.hover_main = Some(3);
        app.menu.active_sub = Some(0);
        app.menu_relayout();
        app.menu_refresh_model();
        let model = app.menu.model.as_ref().unwrap();
        assert_eq!(checked_stage(model), Some(5));
        let dpi_hint = model.rows.iter().find_map(|r| match &r.kind {
            MenuRowKind::Item(it) if it.hint.contains("DPI") => Some(it.hint.clone()),
            _ => None,
        });
        assert_eq!(dpi_hint.as_deref(), Some("26000 DPI"));
        // 展开的子菜单与悬停项保持不变。
        assert_eq!(app.menu.active_sub, Some(0));
        assert_eq!(app.menu.hover_main, Some(3));
    }
}
