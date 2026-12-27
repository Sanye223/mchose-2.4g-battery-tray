//! `png-tools` 特性下的离屏界面预览：不弹窗、不需要真实托盘，用于视觉回归检查。
//! 用法：`cargo run --features png-tools -- --preview-ui <输出目录>`

use std::path::Path;

use tiny_skia::{FillRule, IntSize, Mask, Pixmap, Transform};

use crate::app::App;
use crate::config::{self, HistoryEntry};
use crate::gfx::{self, RgbaImage};
use crate::hid::DpiConfig;
use crate::menu::{layout_menu, render_menu, MenuState};

/// 浏览器/图片查看器里看 RGB 更自然：把透明菜单叠到一张伪桌面背景上。
fn backdrop(w: u32, h: u32, light: bool) -> Pixmap {
    let mut pm = Pixmap::new(w.max(1), h.max(1)).unwrap();
    for y in 0..h {
        let t = y as f32 / (h.max(2) - 1) as f32;
        let c = if light {
            [
                (224.0 + 10.0 * t) as u8,
                (231.0 + 7.0 * t) as u8,
                (240.0 - 4.0 * t) as u8,
            ]
        } else {
            [
                (26.0 + 16.0 * t) as u8,
                (33.0 + 20.0 * t) as u8,
                (47.0 + 27.0 * t) as u8,
            ]
        };
        gfx::fill_rrect(&mut pm, 0.0, y as f32, w as f32, 1.0, 0.0, [c[0], c[1], c[2], 255]);
    }
    let blobs: [(f32, f32, f32, [u8; 4]); 4] = if light {
        [
            (0.20, 0.18, 0.26, [120, 166, 224, 42]),
            (0.82, 0.30, 0.22, [160, 140, 220, 30]),
            (0.62, 0.82, 0.30, [110, 190, 200, 30]),
            (0.12, 0.78, 0.20, [220, 180, 140, 26]),
        ]
    } else {
        [
            (0.20, 0.18, 0.26, [70, 130, 200, 38]),
            (0.82, 0.30, 0.22, [120, 90, 180, 30]),
            (0.62, 0.82, 0.30, [50, 150, 160, 28]),
            (0.12, 0.78, 0.20, [160, 110, 70, 22]),
        ]
    };
    for (fx, fy, fr, color) in blobs {
        gfx::fill_circle(&mut pm, fx * w as f32, fy * h as f32, fr * w as f32, color);
    }
    pm
}

fn compose(img: &RgbaImage, light: bool, pad: u32) -> RgbaImage {
    let w = img.width + pad * 2;
    let h = img.height + pad * 2;
    let mut pm = backdrop(w, h, light);
    gfx::draw_image(&mut pm, img, pad as i32, pad as i32, 1.0);
    RgbaImage::from_pixmap(&pm)
}

/// 预览没有 DWM，手动加一层与真实窗口一致的圆角裁切。
fn round_corners(img: &RgbaImage, radius: f32) -> RgbaImage {
    let Some(size) = IntSize::from_wh(img.width, img.height) else {
        return img.clone();
    };
    let Some(mut pm) = Pixmap::from_vec(img.data.clone(), size) else {
        return img.clone();
    };
    if let Some(path) = gfx::rrect_path(0.0, 0.0, img.width as f32, img.height as f32, radius) {
        if let Some(mut mask) = Mask::new(img.width, img.height) {
            mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
            pm.apply_mask(&mask);
            return RgbaImage::from_pixmap(&pm);
        }
    }
    img.clone()
}

fn sample_history() -> Vec<HistoryEntry> {
    let mut hist = config::load_history();
    if hist.is_empty() {
        for (i, (from, to, charging, mode)) in [
            (94, 93, false, "2.4G 无线"),
            (95, 94, false, "2.4G 无线"),
            (96, 95, false, "2.4G 无线"),
            (97, 96, false, "2.4G 无线"),
            (36, 37, true, "有线（充电中）"),
            (37, 38, true, "有线（充电中）"),
            (38, 39, true, "有线（充电中）"),
            (98, 97, false, "2.4G 无线"),
            (99, 98, false, "2.4G 无线"),
            (100, 99, false, "2.4G 无线"),
            (98, 97, false, "2.4G 无线"),
            (97, 96, false, "2.4G 无线"),
        ]
        .iter()
        .enumerate()
        {
            let day = 27 - (i / 4) as u32;
            let hour = 18u32.saturating_sub(i as u32 % 4 * 3) % 24;
            hist.push(HistoryEntry {
                t: format!("2026-12-{day:02} {hour:02}:{:02}:00", 10 + i * 7 % 49),
                from: *from,
                to: *to,
                mode: mode.to_string(),
                charging: *charging,
            });
        }
    }
    hist
}

fn sample_app(light: bool) -> App {
    let cfg = config::load_config();
    let hist = sample_history();
    let mut app = App::new(cfg, hist, light, false);
    app.state.percent = Some(93);
    app.state.charging = false;
    app.state.device = "MCHOSE A7 Pro".into();
    app.state.mode = "2.4G 无线".into();
    app.state.status = "未充电".into();
    app.state.updated = "18:28".into();
    app.state.last_ok = Some(std::time::Instant::now());
    app.state.last_rec_pct = Some(93);
    app.dpi_cfg = Some(DpiConfig {
        wired_rate: 1,
        wired_stage: 1,
        wireless_rate: 1,
        wireless_stage: 1,
        enabled: 1,
        dpi_x: [400, 800, 1600, 3200, 6400, 26000],
        dpi_y: [400, 800, 1600, 3200, 6400, 26000],
    });
    app.last_drop = app.history.iter().rev().find(|h| h.to < h.from).cloned();
    app
}

fn save(dir: &Path, name: &str, img: &RgbaImage) -> bool {
    let path = dir.join(name);
    match gfx::save_png(img, &path) {
        Ok(()) => {
            println!("预览：{}", path.display());
            true
        }
        Err(e) => {
            eprintln!("保存预览失败 {}：{e}", path.display());
            false
        }
    }
}

fn menu_preview(app: &App, light: bool, active_sub: Option<usize>, hover_main: Option<usize>, hover_sub: Option<usize>) -> RgbaImage {
    let model = app.menu_build_model();
    let k = 1.25;
    let work = [0, 0, 1600, 1000];
    let layout = layout_menu(&model, (300, 160), k, active_sub, work);
    let mut state = MenuState::new();
    state.k = k;
    state.light = light;
    state.model = Some(model);
    state.layout = layout;
    state.active_sub = active_sub;
    state.hover_main = hover_main;
    state.hover_sub = hover_sub;
    let img = render_menu(&state).expect("render menu");
    compose(&img, light, 48)
}

/// 渲染所有预览图；返回是否全部成功。
pub fn run(dir: &Path) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        eprintln!("无法创建预览目录 {}", dir.display());
        return false;
    }
    let mut ok = true;
    for light in [false, true] {
        let app = sample_app(light);
        let theme = if light { "light" } else { "dark" };
        ok &= save(
            dir,
            &format!("menu_{theme}.png"),
            &menu_preview(&app, light, None, Some(2), None),
        );
        ok &= save(
            dir,
            &format!("menu_{theme}_dpi.png"),
            &menu_preview(&app, light, Some(0), Some(4), Some(1)),
        );

        let k = 1.25f32;
        let hw = (520.0 * k).round() as i32;
        let hh = (660.0 * k).round() as i32;
        let mut hist_app = sample_app(light);
        hist_app.hist.k = k;
        if let Some(img) = hist_app.history_render(hw, hh) {
            let rounded = round_corners(&img, 8.0 * k);
            let composed = compose(&rounded, light, 44);
            ok &= save(dir, &format!("history_{theme}.png"), &composed);
        } else {
            eprintln!("历史窗口渲染失败（{theme}）");
            ok = false;
        }
        let mut hover_app = sample_app(light);
        hover_app.hist.k = k;
        hover_app.hist.hover_row = Some(1);
        if let Some(img) = hover_app.history_render(hw, hh) {
            let rounded = round_corners(&img, 8.0 * k);
            let composed = compose(&rounded, light, 44);
            ok &= save(dir, &format!("history_{theme}_hover.png"), &composed);
        }
        if !light {
            let mut scroll_app = sample_app(light);
            scroll_app.hist.k = k;
            scroll_app.hist.scroll = 300.0;
            if let Some(img) = scroll_app.history_render(hw, hh) {
                let rounded = round_corners(&img, 8.0 * k);
                let composed = compose(&rounded, light, 44);
                ok &= save(dir, "history_dark_scrolled.png", &composed);
            }
        }
        let mut empty_app = sample_app(light);
        empty_app.hist.k = k;
        empty_app.history.clear();
        empty_app.last_drop = None;
        if let Some(img) = empty_app.history_render(hw, hh) {
            let rounded = round_corners(&img, 8.0 * k);
            let composed = compose(&rounded, light, 44);
            ok &= save(dir, &format!("history_{theme}_empty.png"), &composed);
        }
    }
    ok
}

/// 开发用：截取屏幕上一块区域（物理像素），保存为 PNG。仅 `png-tools` 构建可用。
pub fn capture_rect(x: i32, y: i32, w: i32, h: i32, out: &Path) -> bool {
    let Some(buf) = crate::win_util::capture_rect(x, y, w, h) else {
        return false;
    };
    let img = RgbaImage {
        width: w.max(1) as u32,
        height: h.max(1) as u32,
        data: buf,
    };
    gfx::save_png(&img, out).is_ok()
}
