#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod about;
mod app;
mod config;
mod gfx;
mod hid;
mod history_ui;
mod menu;
mod panel;
mod troubleshoot;
mod util;
mod win_util;

#[cfg(feature = "png-tools")]
mod preview;

use std::process::ExitCode;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows_sys::Win32::System::Threading::CreateMutexW;

use crate::app::{App, MUTEX_NAME};

fn attach_parent_console() {
    unsafe {
        use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn print_usage() {
    println!(
        "2.4G 电量托盘（Rust 版）\n\
         \n\
         用法：\n\
           mchose-battery-tray.exe                启动托盘\n\
           mchose-battery-tray.exe --panel        启动并直接打开面板\n\
           mchose-battery-tray.exe --history      启动并直接打开电量记录窗口\n\
           mchose-battery-tray.exe --menu         启动并直接打开右键菜单\n\
           mchose-battery-tray.exe --cli          打印一次电量后退出\n\
           mchose-battery-tray.exe --scan         打印各候选接口的诊断信息\n\
           mchose-battery-tray.exe --dpi          读取 DPI 配置\n\
           mchose-battery-tray.exe --set-dpi N    切换到第 N 档（0-5）\n\
           mchose-battery-tray.exe --interval N   本次运行使用 N 秒刷新间隔\n\
           mchose-battery-tray.exe --version      显示版本"
    );
}

fn acquire_single_instance(name: &str) -> Result<Option<HANDLE>, ()> {
    let w = util::wide(name);
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, w.as_ptr()) };
    if handle == 0 {
        util::log(&format!(
            "创建单实例互斥量失败：GetLastError={}",
            unsafe { GetLastError() }
        ));
        return Ok(None);
    }
    let err = unsafe { GetLastError() };
    if err == ERROR_ALREADY_EXISTS {
        unsafe {
            CloseHandle(handle);
        }
        return Err(());
    }
    Ok(Some(handle))
}

fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write;
        let _ = std::fs::create_dir_all(util::data_dir());
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(util::data_dir().join("crash.log"))
        {
            let _ = writeln!(f, "{} {info}", util::now_log_stamp());
        }
        default(info);
    }));
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if cfg!(not(debug_assertions)) {
        attach_parent_console();
    }

    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_usage();
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--version") {
        println!("2.4G 电量托盘 Rust 版 {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--cli") {
        let r = hid::read_battery();
        if r.ok {
            println!("{}  {}%  {}", r.device, r.percent.unwrap_or(0), r.status);
            return ExitCode::SUCCESS;
        }
        println!(
            "[失败] {}：{}",
            if r.status.is_empty() {
                "读取失败"
            } else {
                &r.status
            },
            r.detail
        );
        return ExitCode::from(1);
    }
    if args.iter().any(|a| a == "--scan") {
        let (text, _) = hid::diag_text();
        println!("{text}");
        return ExitCode::SUCCESS;
    }
    #[cfg(feature = "png-tools")]
    if args.iter().any(|a| a == "--dump-icons") {
        let dir = args
            .iter()
            .position(|a| a == "--dump-icons")
            .and_then(|p| args.get(p + 1))
            .cloned()
            .unwrap_or_else(|| "icon-dump".into());
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        for style in ["mouse", "battery", "number", "ring"] {
            for light in [false, true] {
                for pct in [None, Some(5u8), Some(50), Some(100)] {
                    let img = gfx::render_icon(pct, style, light, 20, 32, false);
                    let name = format!(
                        "{style}_{}_{}_32.png",
                        if light { "light" } else { "dark" },
                        pct.map(|p| p.to_string()).unwrap_or_else(|| "none".into())
                    );
                    let _ = gfx::save_png(&img, &dir.join(name));
                }
            }
        }
        let img = gfx::render_icon(Some(73), "ring", false, 20, 32, true);
        let _ = gfx::save_png(&img, &dir.join("ring_charging_73_dark_32.png"));
        let _ = gfx::save_png(&img, &dir.join("preview.png"));
        println!("icons dumped to {}", dir.display());
        return ExitCode::SUCCESS;
    }
    #[cfg(feature = "png-tools")]
    if let Some(pos) = args.iter().position(|a| a == "--preview-ui") {
        let dir = args
            .get(pos + 1)
            .cloned()
            .unwrap_or_else(|| "ui-preview".into());
        let ok = preview::run(std::path::Path::new(&dir));
        println!("preview -> {dir}: {}", if ok { "ok" } else { "failed" });
        return if ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(1)
        };
    }
    #[cfg(feature = "png-tools")]
    if let Some(pos) = args.iter().position(|a| a == "--capture-rect") {
        // --capture-rect X Y W H out.png（物理像素，开发验证用）
        let num = |i: usize| -> Option<i32> { args.get(pos + i).and_then(|s| s.parse().ok()) };
        let out = args.get(pos + 5).cloned();
        if let (Some(x), Some(y), Some(w), Some(h), Some(out)) =
            (num(1), num(2), num(3), num(4), out)
        {
            let ok = preview::capture_rect(x, y, w, h, std::path::Path::new(&out));
            println!("capture -> {out}: {}", if ok { "ok" } else { "failed" });
            return if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            };
        }
        print_usage();
        return ExitCode::from(2);
    }
    if args.iter().any(|a| a == "--dpi") {
        match hid::read_config() {
            Some(c) => {
                println!(
                    "有线档位 {} 2.4G 档位 {} X {:?} Y {:?}",
                    c.wired_stage, c.wireless_stage, c.dpi_x, c.dpi_y
                );
                return ExitCode::SUCCESS;
            }
            None => {
                println!("读取 DPI 配置失败");
                return ExitCode::from(1);
            }
        }
    }
    if let Some(pos) = args.iter().position(|a| a == "--set-dpi") {
        let idx: i32 = args.get(pos + 1).and_then(|s| s.parse().ok()).unwrap_or(0);
        let (ok, msg) = hid::set_dpi_stage(idx);
        println!("{msg}");
        return if ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(1)
        };
    }
    let known = |a: &String| {
        a == "--panel"
            || a == "--history"
            || a == "--menu"
            || a == "--interval"
            || a.starts_with("--interval=")
    };
    if args.iter().any(|a| !known(a)) && !args.iter().any(known) {
        print_usage();
        return ExitCode::from(2);
    }
    // 支持 `--interval=60` 与 `--interval 60` 两种写法；不认识的参数忽略（与 Python 版宽松处理一致）。
    let interval_override: Option<u64> = {
        let mut v = None;
        if let Some(pos) = args.iter().position(|a| a == "--interval") {
            v = args.get(pos + 1).and_then(|s| s.parse::<u64>().ok());
        } else if let Some(a) = args.iter().find(|a| a.starts_with("--interval=")) {
            v = a.split('=').nth(1).and_then(|s| s.parse::<u64>().ok());
        }
        v.filter(|n| *n > 0).map(|n| n.clamp(1, 86_400))
    };

    util::ensure_data_dir();
    win_util::ensure_dpi_aware();
    util::log(&format!("DPI 感知：scale={:.2}", win_util::dpi_scale()));

    let mutex_name =
        std::env::var("MCHOSE_BATTERY_MUTEX").unwrap_or_else(|_| MUTEX_NAME.to_string());
    let _mutex_handle = match acquire_single_instance(&mutex_name) {
        Ok(h) => h,
        Err(()) => {
            util::log("已有实例在跑，本次退出");
            return ExitCode::SUCCESS;
        }
    };

    install_panic_hook();
    let mut cfg = config::load_config();
    if let Some(v) = interval_override {
        cfg.interval = v;
    }
    let history = config::load_history();
    let light = win_util::taskbar_is_light();
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    util::log(&format!("启动，exe={exe}"));
    let mut app = Box::new(App::new(
        cfg,
        history,
        light,
        args.iter().any(|a| a == "--panel"),
    ));
    app.open_history = args.iter().any(|a| a == "--history");
    app.open_menu = args.iter().any(|a| a == "--menu");
    let code = app.run();
    if let Some(h) = _mutex_handle {
        unsafe {
            CloseHandle(h);
        }
    }
    ExitCode::from(code as u8)
}
