//! 托盘应用：隐藏宿主窗口、原生托盘菜单、轮询调度与状态机（与 Python `TrayApp` 对齐）。
use std::mem::size_of;
use std::ptr;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, KillTimer,
    LoadCursorW, PeekMessageW, PostMessageW, PostQuitMessage, PostThreadMessageW, RegisterClassExW,
    RegisterWindowMessageW, SetTimer, TranslateMessage, CS_HREDRAW, CS_VREDRAW, IDC_ARROW, MSG,
    PM_NOREMOVE, PM_REMOVE, WM_CLOSE, WM_DESTROY, WM_ENDSESSION, WM_NULL, WM_QUERYENDSESSION,
    WM_SETTINGCHANGE, WM_THEMECHANGED, WM_TIMER, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
};

use crate::config::{self, Config, HistoryEntry, MAX_HISTORY, MAX_JUMP, RECORD_MAX_DELTA};
use crate::about::AboutState;
use crate::gfx;
use crate::hid::{self, BatteryResult, DpiConfig};
use crate::history_ui::HistoryState;
use crate::menu::MenuState;
use crate::panel::PanelState;
use crate::troubleshoot::TroubleshootState;
use crate::util;
use crate::win_util::{self, WM_APP_EVENT, WM_APP_TRAY};

pub const APP_NAME: &str = "2.4G 电量托盘";
pub const MUTEX_NAME: &str = "MchoseBatteryTray_SingleInstance_v1";

const TRAY_CLASS: &str = "MchoseBatteryTray.Rust.Host.v1";
const TIMER_POLL: usize = 1;
const TIMER_PANEL_AUTO: usize = 6;
const TIMER_HISTORY_AUTO: usize = 7;
const TIMER_MENU_AUTO: usize = 10;

pub(crate) const CMD_PANEL: u32 = 100;
pub(crate) const CMD_REFRESH: u32 = 101;
pub(crate) const CMD_HISTORY: u32 = 102;
pub(crate) const CMD_DPI_BASE: u32 = 110;
pub(crate) const CMD_INTERVAL_BASE: u32 = 120;
pub(crate) const CMD_LOW_BASE: u32 = 130;
pub(crate) const CMD_STYLE_BASE: u32 = 140;
pub(crate) const CMD_AUTOSTART: u32 = 150;
pub(crate) const CMD_ABOUT: u32 = 160;
pub(crate) const CMD_TROUBLESHOOT: u32 = 161;
pub(crate) const CMD_QUIT: u32 = 170;

static APP_PTR: AtomicPtr<App> = AtomicPtr::new(ptr::null_mut());

pub(crate) unsafe fn app_mut<'a>() -> Option<&'a mut App> {
    let p = APP_PTR.load(Ordering::Relaxed);
    if p.is_null() {
        None
    } else {
        Some(&mut *p)
    }
}

pub enum UiEvent {
    Battery(BatteryResult),
    DpiConfig(Option<DpiConfig>),
    DpiSet {
        stage: i32,
        ok: bool,
        msg: String,
        cfg: Option<DpiConfig>,
    },
}

#[derive(Default)]
pub struct BatteryState {
    pub percent: Option<u8>,
    pub charging: bool,
    pub device: String,
    pub mode: String,
    pub status: String,
    pub updated: String,
    pub last_ok: Option<Instant>,
    pub just_failed: bool,
    pub last_fail: String,
    pub pending_pct: Option<u8>,
    pub pending_hits: u32,
    pub last_rec_pct: Option<i32>,
    pub big_pct: Option<u8>,
    pub big_hits: u32,
}

pub struct App {
    pub cfg: Config,
    pub light_taskbar: bool,
    pub state: BatteryState,
    pub history: Vec<HistoryEntry>,
    pub last_drop: Option<HistoryEntry>,
    pub dpi_cfg: Option<DpiConfig>,
    pub open_panel: bool,
    pub open_history: bool,
    pub open_menu: bool,
    pub stopping: bool,

    pub panel: PanelState,
    pub hist: HistoryState,
    pub menu: MenuState,
    pub about: AboutState,
    pub trouble: TroubleshootState,

    pub tray_hwnd: HWND,
    pub tray_icon: isize,
    pub tray_added: bool,
    pub taskbar_created_msg: u32,
    pub last_paint_key: Option<(Option<u8>, String, bool, u32, u32, bool)>,

    pub tx: Sender<UiEvent>,
    pub rx: Receiver<UiEvent>,
    pub poll_running: bool,
    pub pending_refresh: bool,
    pub dpi_reading: bool,
    pub dpi_setting: bool,
    pub first_poll_done: bool,
}

impl App {
    pub fn new(
        cfg: Config,
        history: Vec<HistoryEntry>,
        light_taskbar: bool,
        open_panel: bool,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let mut history = history;
        let before = history.len();
        history.retain(|h| h.delta().abs() <= MAX_JUMP);
        if history.len() != before {
            util::log(&format!("清理历史异常条目 {} 条", before - history.len()));
            config::save_history(&history);
        }
        let last_drop = history.iter().rev().find(|h| h.to < h.from).cloned();
        let last_rec_pct = history.last().map(|h| h.to);
        let state = BatteryState {
            percent: None,
            charging: false,
            device: String::new(),
            mode: "2.4G 无线".into(),
            status: "读取中".into(),
            updated: String::new(),
            last_ok: None,
            just_failed: false,
            last_fail: String::new(),
            pending_pct: None,
            pending_hits: 0,
            last_rec_pct,
            big_pct: None,
            big_hits: 0,
        };
        Self {
            cfg,
            light_taskbar,
            state,
            history,
            last_drop,
            dpi_cfg: None,
            open_panel,
            open_history: false,
            open_menu: false,
            stopping: false,
            panel: PanelState::new(),
            hist: HistoryState::new(),
            menu: MenuState::new(),
            about: AboutState::new(),
            trouble: TroubleshootState::new(),
            tray_hwnd: 0,
            tray_icon: 0,
            tray_added: false,
            taskbar_created_msg: 0,
            last_paint_key: None,
            tx,
            rx,
            poll_running: false,
            pending_refresh: false,
            dpi_reading: false,
            dpi_setting: false,
            first_poll_done: false,
        }
    }

    pub fn run(&mut self) -> i32 {
        APP_PTR.store(self as *mut App, Ordering::SeqCst);
        let result = self.run_inner();
        APP_PTR.store(ptr::null_mut(), Ordering::SeqCst);
        result
    }

    fn run_inner(&mut self) -> i32 {
        let hinst = unsafe { GetModuleHandleW(ptr::null()) };
        if !unsafe { self.register_tray_class(hinst) } {
            util::log("注册托盘窗口类失败");
            return 1;
        }
        crate::panel::register_panel_class(hinst);
        crate::history_ui::register_history_class(hinst);
        crate::menu::register_menu_class(hinst);
        crate::about::register_about_class(hinst);
        crate::troubleshoot::register_troubleshoot_class(hinst);
        self.taskbar_created_msg =
            unsafe { RegisterWindowMessageW(util::wide("TaskbarCreated").as_ptr()) };

        let class_w = util::wide(TRAY_CLASS);
        let title_w = util::wide(APP_NAME);
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class_w.as_ptr(),
                title_w.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                0,
                0,
                0,
                0,
                hinst,
                ptr::null(),
            )
        };
        if hwnd == 0 {
            util::log("创建托盘宿主窗口失败");
            return 1;
        }
        self.tray_hwnd = hwnd;

        // 通知 Windows 进程启动已完成：否则系统会一直显示“正在启动”的转圈光标
        // （IDC_APPSTARTING），并延续到第一次弹出菜单/面板时。
        let mut startup_msg: MSG = unsafe { std::mem::zeroed() };
        unsafe {
            PeekMessageW(&mut startup_msg, 0, 0, 0, PM_NOREMOVE);
            PostThreadMessageW(GetCurrentThreadId(), WM_NULL, 0, 0);
            PeekMessageW(&mut startup_msg, 0, WM_NULL, WM_NULL, PM_REMOVE);
        }

        self.light_taskbar = win_util::taskbar_is_light();
        self.paint_tray(true);
        self.add_tray_icon();
        self.start_poll();
        // 首次打开面板前先在后台把字体读好，避免第一次点击时卡顿。
        std::thread::spawn(|| {
            let _ = gfx::fonts();
        });
        if self.open_panel {
            unsafe {
                SetTimer(self.tray_hwnd, TIMER_PANEL_AUTO, 1200, None);
            }
        }
        if self.open_history {
            unsafe {
                SetTimer(self.tray_hwnd, TIMER_HISTORY_AUTO, 1800, None);
            }
        }
        if self.open_menu {
            unsafe {
                SetTimer(self.tray_hwnd, TIMER_MENU_AUTO, 1200, None);
            }
        }

        let mut msg: MSG = unsafe { std::mem::zeroed() };
        loop {
            let ret = unsafe { GetMessageW(&mut msg, 0, 0, 0) };
            if ret <= 0 {
                break;
            }
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        self.shutdown_resources();
        0
    }

    unsafe fn register_tray_class(&self, hinst: isize) -> bool {
        let mut wc: WNDCLASSEXW = std::mem::zeroed();
        wc.cbSize = size_of::<WNDCLASSEXW>() as u32;
        wc.style = CS_HREDRAW | CS_VREDRAW;
        wc.lpfnWndProc = Some(tray_wndproc);
        wc.hInstance = hinst;
        wc.hCursor = LoadCursorW(0, IDC_ARROW);
        let class_w = util::wide(TRAY_CLASS);
        wc.lpszClassName = class_w.as_ptr();
        let atom = RegisterClassExW(&wc);
        if atom == 0 && GetLastError() != 1410 {
            return false;
        }
        true
    }

    fn shutdown_resources(&mut self) {
        if self.tray_added && self.tray_hwnd != 0 {
            unsafe {
                let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = self.tray_hwnd;
                nid.uID = 1;
                Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            self.tray_added = false;
        }
        if self.tray_icon != 0 {
            win_util::destroy_icon(self.tray_icon);
            self.tray_icon = 0;
        }
    }

    fn notif_data(&self) -> NOTIFYICONDATAW {
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = self.tray_hwnd;
        nid.uID = 1;
        nid.uCallbackMessage = WM_APP_TRAY;
        nid.hIcon = self.tray_icon;
        let tip = self.tooltip();
        let utf16: Vec<u16> = tip.encode_utf16().take(127).collect();
        nid.szTip[..utf16.len()].copy_from_slice(&utf16);
        nid
    }

    fn add_tray_icon(&mut self) {
        if self.tray_hwnd == 0 || self.tray_added {
            return;
        }
        let mut nid = self.notif_data();
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) } != 0;
        if ok {
            self.tray_added = true;
            util::log("托盘图标已添加");
        } else {
            util::log(&format!("托盘图标添加失败：GetLastError={}", unsafe {
                GetLastError()
            }));
        }
    }

    fn update_tray(&mut self, flags: u32) {
        if self.tray_hwnd == 0 || !self.tray_added {
            return;
        }
        let mut nid = self.notif_data();
        nid.uFlags = flags;
        let ok = unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) } != 0;
        if !ok {
            // explorer 重启后可能丢失注册，尝试重新添加。
            self.tray_added = false;
            self.add_tray_icon();
        }
    }

    pub fn tooltip(&self) -> String {
        if self.state.percent.is_none() {
            return format!("{APP_NAME} · {}", self.state.status);
        }
        let who = if self.state.device.is_empty() {
            "2.4G 设备"
        } else {
            &self.state.device
        };
        let flag = if self.state.charging && !self.state.mode.contains("充电") {
            "，充电中"
        } else {
            ""
        };
        let mut dpi = String::new();
        if let Some(cfg) = &self.dpi_cfg {
            if let Some(stage) = cfg.current_stage(self.state.mode.contains("有线")) {
                let stage = stage as usize;
                let vx = cfg.dpi_x[stage];
                let vy = cfg.dpi_y[stage];
                if vx != 0 {
                    if vy != 0 && vy != vx {
                        dpi = format!(" · DPI {vx}/{vy}");
                    } else {
                        dpi = format!(" · DPI {vx}");
                    }
                }
            }
        }
        format!(
            "{who} · 电量 {}%{flag}{dpi} · {} · {}",
            self.state.percent.unwrap_or(0),
            self.state.mode,
            self.state.updated
        )
    }

    fn paint_tray(&mut self, force: bool) {
        let size = win_util::tray_size();
        let key = (
            self.state.percent,
            self.cfg.style.clone(),
            self.light_taskbar,
            self.cfg.low,
            size,
            self.state.charging,
        );
        if !force && self.last_paint_key.as_ref() == Some(&key) {
            return;
        }
        self.last_paint_key = Some(key);
        let img = gfx::render_icon(
            self.state.percent,
            &self.cfg.style,
            self.light_taskbar,
            self.cfg.low,
            size,
            self.state.charging,
        );
        let new_icon = win_util::hicon_from_image(&img);
        if new_icon == 0 {
            return;
        }
        let old = self.tray_icon;
        self.tray_icon = new_icon;
        let flags = NIF_ICON | NIF_TIP;
        self.update_tray(flags);
        if old != 0 {
            win_util::destroy_icon(old);
        }
    }

    pub fn start_poll(&mut self) {
        if self.stopping {
            return;
        }
        if self.poll_running {
            self.pending_refresh = true;
            return;
        }
        self.poll_running = true;
        let tx = self.tx.clone();
        let hwnd = self.tray_hwnd;
        std::thread::spawn(move || {
            let r = hid::read_battery();
            if tx.send(UiEvent::Battery(r)).is_ok() {
                unsafe {
                    PostMessageW(hwnd, WM_APP_EVENT, 0, 0);
                }
            }
        });
    }

    pub fn request_refresh(&mut self) {
        if self.poll_running {
            self.pending_refresh = true;
        } else {
            unsafe {
                KillTimer(self.tray_hwnd, TIMER_POLL);
            }
            self.start_poll();
        }
    }

    fn schedule_next_poll(&mut self) {
        if self.stopping {
            return;
        }
        let mut wait_s: u64 = if self.state.charging {
            10
        } else {
            self.cfg.interval.max(10)
        };
        if self.state.percent.is_none() || self.state.just_failed {
            wait_s = wait_s.min(if self.state.just_failed { 6 } else { 15 });
        }
        unsafe {
            KillTimer(self.tray_hwnd, TIMER_POLL);
            SetTimer(self.tray_hwnd, TIMER_POLL, (wait_s * 1000) as u32, None);
        }
    }

    fn drain_events(&mut self) {
        loop {
            match self.rx.try_recv() {
                Ok(ev) => self.handle_event(ev),
                Err(_) => break,
            }
        }
    }

    fn handle_event(&mut self, ev: UiEvent) {
        match ev {
            UiEvent::Battery(r) => {
                self.poll_running = false;
                self.handle_battery(r);
                if self.pending_refresh && !self.stopping {
                    self.pending_refresh = false;
                    self.start_poll();
                } else {
                    self.schedule_next_poll();
                }
            }
            UiEvent::DpiConfig(cfg) => {
                self.dpi_reading = false;
                if let Some(cfg) = cfg {
                    if self.dpi_cfg.as_ref() != Some(&cfg) {
                        util::log(&format!(
                            "DPI 配置更新：USB 档位 {}，2.4G 档位 {}",
                            cfg.wired_stage, cfg.wireless_stage
                        ));
                        self.dpi_cfg = Some(cfg);
                        self.update_tray(NIF_TIP);
                        // 菜单显示期间读到新档位时，就地重建菜单，不必等重新打开。
                        if self.menu.visible {
                            self.menu_refresh_model();
                        }
                    }
                }
            }
            UiEvent::DpiSet {
                stage,
                ok,
                msg,
                cfg,
            } => {
                self.dpi_setting = false;
                util::log(&format!("切换 DPI 档位 {stage}：{msg}"));
                if ok {
                    if let Some(cfg) = cfg {
                        self.dpi_cfg = Some(cfg);
                    }
                    self.request_refresh();
                }
            }
        }
    }

    fn handle_battery(&mut self, result: BatteryResult) {
        let before_pct = self.state.percent;
        let before_charging = self.state.charging;
        let before_device = self.state.device.clone();
        let before_mode = self.state.mode.clone();
        let now = Instant::now();

        if result.ok && result.percent.is_some() {
            let new_pct = result.percent.unwrap();
            let mut plausible = match before_pct {
                None => true,
                Some(old) => (new_pct as i32 - old as i32).abs() <= MAX_JUMP,
            };
            let mut confirmed_jump = false;
            if !plausible {
                if self.state.pending_pct == Some(new_pct) {
                    self.state.pending_hits += 1;
                } else {
                    self.state.pending_pct = Some(new_pct);
                    self.state.pending_hits = 1;
                }
                plausible = self.state.pending_hits >= 2;
                confirmed_jump = plausible;
                if !plausible {
                    util::log(&format!(
                        "忽略可疑读数 {}%（上次 {}%，跳变 {}%）",
                        new_pct,
                        before_pct.unwrap_or(0),
                        (new_pct as i32 - before_pct.unwrap_or(0) as i32).abs()
                    ));
                }
            }
            if plausible {
                self.state.pending_pct = None;
                self.state.pending_hits = 0;
                self.state.percent = Some(new_pct);
                self.state.charging = result.charging;
                self.state.device = result.device.clone();
                self.state.mode = if result.mode.is_empty() {
                    self.state.mode.clone()
                } else {
                    result.mode.clone()
                };
                self.state.status = if result.status.is_empty() {
                    "正常".into()
                } else {
                    result.status.clone()
                };
                self.state.updated = util::now_hm();
                self.state.last_ok = Some(now);
                self.state.just_failed = false;

                let base = self.state.last_rec_pct;
                match base {
                    None => self.state.last_rec_pct = Some(new_pct as i32),
                    Some(base) if new_pct as i32 != base => {
                        if (new_pct as i32 - base).abs() <= RECORD_MAX_DELTA {
                            self.record_change(base, new_pct as i32);
                            self.state.big_pct = None;
                            self.state.big_hits = 0;
                        } else if confirmed_jump {
                            util::log(&format!(
                                "电量基准静默更新 {}% → {}%（跨度 {}%，超过 {}%，不记录）",
                                base,
                                new_pct,
                                (new_pct as i32 - base).abs(),
                                RECORD_MAX_DELTA
                            ));
                            self.state.last_rec_pct = Some(new_pct as i32);
                            self.state.big_pct = None;
                            self.state.big_hits = 0;
                        } else {
                            if self.state.big_pct == Some(new_pct) {
                                self.state.big_hits += 1;
                            } else {
                                self.state.big_pct = Some(new_pct);
                                self.state.big_hits = 1;
                            }
                            if self.state.big_hits >= 2 {
                                util::log(&format!(
                                    "电量基准静默更新 {}% → {}%（跨度 {}%，超过 {}%，不记录）",
                                    base,
                                    new_pct,
                                    (new_pct as i32 - base).abs(),
                                    RECORD_MAX_DELTA
                                ));
                                self.state.last_rec_pct = Some(new_pct as i32);
                                self.state.big_pct = None;
                                self.state.big_hits = 0;
                            }
                        }
                    }
                    _ => {}
                }
                if self.state.charging != before_charging {
                    if self.state.charging {
                        util::log("插线充电：轮询间隔临时调整为 10 秒");
                    } else {
                        util::log(&format!("已拔线：恢复轮询间隔 {} 秒", self.cfg.interval));
                    }
                }
            } else {
                self.state.status = "读数异常，显示上次电量".into();
                self.state.updated = util::now_hm();
                self.state.last_ok = Some(now);
                self.state.just_failed = false;
            }
        } else if self.state.percent.is_some()
            && self
                .state
                .last_ok
                .map(|t| now.duration_since(t) < Duration::from_secs(300))
                .unwrap_or(false)
        {
            self.state.status = "暂未响应，显示上次读数".into();
        } else {
            self.state.percent = None;
            self.state.charging = false;
            self.state.status = if result.status.is_empty() {
                "未连接".into()
            } else {
                result.status.clone()
            };
            self.state.updated = util::now_hm();
        }

        if !result.ok {
            self.state.just_failed = true;
            let reason = if !result.detail.is_empty() {
                result.detail.clone()
            } else if !result.status.is_empty() {
                result.status.clone()
            } else {
                String::new()
            };
            if reason != self.state.last_fail {
                self.state.last_fail = reason.clone();
                util::log(&format!("读取失败：{reason}"));
            }
        }

        // 每次电量读取成功都刷新 DPI 配置与当前档位，不再额外限流。
        if result.ok {
            self.start_dpi_refresh();
        }

        self.light_taskbar = win_util::taskbar_is_light();
        let changed = before_pct != self.state.percent
            || before_charging != self.state.charging
            || before_device != self.state.device
            || before_mode != self.state.mode;
        self.paint_tray(changed);
        self.update_tray(NIF_TIP);
        if self.panel.visible {
            self.panel_on_worker_update();
        }
        if self.hist.visible {
            self.history_invalidate();
        }

        if !self.first_poll_done {
            self.first_poll_done = true;
            util::log(&format!(
                "首次轮询完成 percent={} status={}",
                pct_display(self.state.percent),
                self.state.status
            ));
            win_util::promote_tray_icon();
            if self.tray_added {
                self.update_tray(NIF_TIP);
            }
            util::log("托盘图标固定检查完成");
        }
        util::log(&format!(
            "轮询 percent={} status={} icon={}",
            pct_display(self.state.percent),
            self.state.status,
            self.tray_added
        ));
    }

    fn record_change(&mut self, old: i32, new: i32) {
        let entry = HistoryEntry {
            t: util::now_history_stamp(),
            from: old,
            to: new,
            mode: self.state.mode.clone(),
            charging: self.state.charging,
        };
        self.history.push(entry.clone());
        if self.history.len() > MAX_HISTORY {
            let drop = self.history.len() - MAX_HISTORY;
            self.history.drain(0..drop);
        }
        config::save_history(&self.history);
        self.state.last_rec_pct = Some(new);
        if new < old {
            self.last_drop = Some(entry);
        }
        if self.hist.visible {
            self.history_invalidate();
        }
        util::log(&format!("电量变化 {old}% → {new}%（{}）", self.state.mode));
    }

    fn refresh_theme_if_needed(&mut self) {
        let light = win_util::taskbar_is_light();
        if light != self.light_taskbar {
            self.light_taskbar = light;
            self.paint_tray(true);
            if self.panel.visible {
                self.panel_on_worker_update();
            }
            if self.about.hwnd != 0 {
                self.about_invalidate();
            }
        }
    }

    fn on_tray_left(&mut self) {
        self.panel_toggle();
    }

    pub(crate) fn dpi_label(&self, k: usize) -> String {
        if let Some(cfg) = &self.dpi_cfg {
            let v = cfg.dpi_x.get(k).copied().unwrap_or(0);
            if v != 0 {
                return format!("{v} DPI");
            }
        }
        format!("档位 {}", k + 1)
    }

    pub(crate) fn handle_menu_command(&mut self, cmd: u32) {
        match cmd {
            CMD_PANEL => self.panel_toggle(),
            CMD_REFRESH => self.request_refresh(),
            CMD_HISTORY => self.history_open(),
            CMD_AUTOSTART => {
                win_util::set_autostart(!win_util::autostart_enabled());
            }
            CMD_ABOUT => self.about_open(),
            CMD_TROUBLESHOOT => self.troubleshoot_open(),
            CMD_QUIT => self.quit(),
            c if (CMD_DPI_BASE..CMD_DPI_BASE + 6).contains(&c) => {
                self.set_dpi_stage_async((c - CMD_DPI_BASE) as i32);
            }
            c if (CMD_INTERVAL_BASE..CMD_INTERVAL_BASE + config::INTERVALS.len() as u32)
                .contains(&c) =>
            {
                let idx = (c - CMD_INTERVAL_BASE) as usize;
                self.set_interval(config::INTERVALS[idx].0);
            }
            c if (CMD_LOW_BASE..CMD_LOW_BASE + config::THRESHOLDS.len() as u32).contains(&c) => {
                let idx = (c - CMD_LOW_BASE) as usize;
                self.set_threshold(config::THRESHOLDS[idx].0);
            }
            c if (CMD_STYLE_BASE..CMD_STYLE_BASE + config::STYLES.len() as u32).contains(&c) => {
                let idx = (c - CMD_STYLE_BASE) as usize;
                self.set_style(config::STYLES[idx].0);
            }
            _ => {}
        }
    }

    fn set_interval(&mut self, seconds: u64) {
        self.cfg.interval = seconds;
        config::save_config(&self.cfg);
        self.request_refresh();
    }

    fn set_threshold(&mut self, value: u32) {
        self.cfg.low = value;
        config::save_config(&self.cfg);
        self.paint_tray(true);
        if self.panel.visible {
            self.panel_on_worker_update();
        }
    }

    fn set_style(&mut self, style: &str) {
        self.cfg.style = style.to_string();
        config::save_config(&self.cfg);
        self.paint_tray(true);
        if self.panel.visible {
            self.panel_on_worker_update();
        }
    }

    fn set_dpi_stage_async(&mut self, stage: i32) {
        if self.dpi_setting {
            return;
        }
        self.dpi_setting = true;
        let tx = self.tx.clone();
        let hwnd = self.tray_hwnd;
        std::thread::spawn(move || {
            let (ok, msg) = hid::set_dpi_stage(stage);
            let cfg = if ok { hid::read_config() } else { None };
            if tx
                .send(UiEvent::DpiSet {
                    stage,
                    ok,
                    msg,
                    cfg,
                })
                .is_ok()
            {
                unsafe {
                    PostMessageW(hwnd, WM_APP_EVENT, 0, 0);
                }
            }
        });
    }

    /// 后台读取一次 DPI 配置（含 USB / 2.4G 当前档位），读完后通过 UI 事件更新界面。
    /// 已有读数在途或正在写入 DPI 时跳过，避免重复读取与读写交错。
    pub(crate) fn start_dpi_refresh(&mut self) {
        if self.dpi_reading || self.dpi_setting {
            return;
        }
        self.dpi_reading = true;
        let tx = self.tx.clone();
        let hwnd = self.tray_hwnd;
        std::thread::spawn(move || {
            let cfg = hid::read_config();
            if tx.send(UiEvent::DpiConfig(cfg)).is_ok() {
                unsafe {
                    PostMessageW(hwnd, WM_APP_EVENT, 0, 0);
                }
            }
        });
    }

    pub fn quit(&mut self) {
        if self.stopping {
            return;
        }
        self.stopping = true;
        self.panel_destroy();
        self.history_close();
        self.about_close();
        if self.tray_hwnd != 0 {
            unsafe {
                DestroyWindow(self.tray_hwnd);
            }
        }
        self.shutdown_resources();
        unsafe {
            PostQuitMessage(0);
        }
        util::log("主函数结束");
    }

    fn on_taskbar_created(&mut self) {
        self.tray_added = false;
        self.paint_tray(true);
        self.add_tray_icon();
        util::log("TaskbarCreated：已重新添加托盘图标");
    }
}

unsafe extern "system" fn tray_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some(app) = (unsafe { app_mut() }) else {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    match msg {
        WM_APP_TRAY => {
            match lparam as u32 {
                windows_sys::Win32::UI::WindowsAndMessaging::WM_LBUTTONUP => app.on_tray_left(),
                windows_sys::Win32::UI::WindowsAndMessaging::WM_RBUTTONUP => app.show_tray_menu(),
                _ => {}
            }
            0
        }
        WM_APP_EVENT => {
            app.drain_events();
            0
        }
        WM_TIMER => {
            let id = wparam;
            if id == TIMER_POLL {
                unsafe {
                    KillTimer(hwnd, id);
                }
                app.start_poll();
            } else if id == TIMER_PANEL_AUTO {
                unsafe {
                    KillTimer(hwnd, id);
                }
                app.panel_toggle();
            } else if id == TIMER_HISTORY_AUTO {
                unsafe {
                    KillTimer(hwnd, id);
                }
                app.history_open();
            } else if id == TIMER_MENU_AUTO {
                unsafe {
                    KillTimer(hwnd, id);
                }
                app.show_tray_menu();
            }
            0
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED => {
            app.refresh_theme_if_needed();
            0
        }
        WM_QUERYENDSESSION => 1,
        WM_ENDSESSION => {
            if wparam != 0 {
                app.quit();
            }
            0
        }
        WM_CLOSE => {
            app.quit();
            0
        }
        WM_DESTROY => {
            unsafe {
                PostQuitMessage(0);
            }
            0
        }
        m if m == app.taskbar_created_msg && m != 0 => {
            app.on_taskbar_created();
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn pct_display(p: Option<u8>) -> String {
    match p {
        Some(v) => v.to_string(),
        None => "None".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_for_dpi_test() -> App {
        let mut app = App::new(Config::default(), Vec::new(), true, false);
        app.state.mode = "2.4G 无线".into();
        app.state.percent = Some(80);
        app.state.status = "未充电".into();
        app.dpi_cfg = Some(DpiConfig {
            wired_stage: 1,
            wireless_stage: 2,
            dpi_x: [400, 800, 1600, 3200, 6400, 26000],
            dpi_y: [400, 800, 1600, 3200, 6400, 26000],
            ..Default::default()
        });
        let model = app.menu_build_model();
        app.menu.model = Some(model);
        app.menu.visible = true;
        app
    }

    fn checked_dpi_stage(app: &App) -> Option<usize> {
        let model = app.menu.model.as_ref()?;
        let sub = model.subs.iter().find(|s| s.title == "DPI 档位")?;
        sub.rows.iter().position(|r| {
            matches!(&r.kind, crate::menu::MenuRowKind::Item(it) if it.checked)
        })
    }

    #[test]
    fn dpi_config_event_refreshes_open_menu_live() {
        let mut app = app_for_dpi_test();
        assert_eq!(checked_dpi_stage(&app), Some(2));
        let mut cfg = app.dpi_cfg.clone().unwrap();
        cfg.wireless_stage = 4;
        app.dpi_reading = true;
        app.handle_event(UiEvent::DpiConfig(Some(cfg)));
        assert!(!app.dpi_reading);
        assert_eq!(app.dpi_cfg.as_ref().unwrap().wireless_stage, 4);
        assert_eq!(checked_dpi_stage(&app), Some(4));

        // 菜单关闭时同样更新缓存，但不重建（也不渲染）菜单。
        app.menu.visible = false;
        let mut cfg = app.dpi_cfg.clone().unwrap();
        cfg.wireless_stage = 5;
        app.dpi_reading = true;
        app.handle_event(UiEvent::DpiConfig(Some(cfg)));
        assert_eq!(app.dpi_cfg.as_ref().unwrap().wireless_stage, 5);
        assert_eq!(checked_dpi_stage(&app), Some(4));

        // 读取失败时保留上次档位。
        app.dpi_reading = true;
        app.handle_event(UiEvent::DpiConfig(None));
        assert!(!app.dpi_reading);
        assert_eq!(app.dpi_cfg.as_ref().unwrap().wireless_stage, 5);
    }
}
