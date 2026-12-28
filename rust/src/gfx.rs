//! 2D 绘制：图标（鼠标/电池/数字/圆环）、中文文字、圆角矩形、模糊等。
//! 图形用 tiny-skia；文字借系统 GDI ClearType 渲染成子像素蒙版再混合（不把几十 MB 的字体读进进程）。

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::OnceLock;

use tiny_skia::{
    BlendMode, FillRule, LineCap, LineJoin, Mask, Paint, Path, PathBuilder, Pixmap, Rect, Stroke,
    Transform,
};
use windows_sys::Win32::Foundation::SIZE;
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject,
    GetTextExtentPoint32W, GetTextMetricsW, SelectObject, SetBkColor, SetBkMode, SetTextColor,
    TextOutW, CLEARTYPE_QUALITY, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS, FF_DONTCARE, HDC, HFONT, OPAQUE,
    OUT_DEFAULT_PRECIS, TEXTMETRICW,
};

use crate::util;

pub const DIM_ALPHA: u8 = 90;
const MOUSE_ASPECT: f32 = 0.68;
const PI: f32 = std::f32::consts::PI;

#[derive(Clone)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    /// 预乘 alpha 的 RGBA 像素。
    pub data: Vec<u8>,
}

impl RgbaImage {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            data: vec![0; (width as usize) * (height as usize) * 4],
        }
    }

    pub fn from_pixmap(pm: &Pixmap) -> Self {
        Self {
            width: pm.width(),
            height: pm.height(),
            data: pm.data().to_vec(),
        }
    }

    /// HICON 需要非预乘的 BGRA。
    pub fn to_straight_bgra(&self) -> Vec<u8> {
        let mut out = vec![0u8; self.data.len()];
        for (dst, src) in out.chunks_exact_mut(4).zip(self.data.chunks_exact(4)) {
            let a = src[3];
            if a == 0 {
                continue;
            }
            dst[0] = ((src[2] as u32 * 255 / a as u32).min(255)) as u8;
            dst[1] = ((src[1] as u32 * 255 / a as u32).min(255)) as u8;
            dst[2] = ((src[0] as u32 * 255 / a as u32).min(255)) as u8;
            dst[3] = a;
        }
        out
    }

    /// Layered Window 的 32bpp DIB 像素：BGRA，预乘 alpha。
    pub fn to_premul_bgra(&self) -> Vec<u8> {
        let mut out = vec![0u8; self.data.len()];
        for (dst, src) in out.chunks_exact_mut(4).zip(self.data.chunks_exact(4)) {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = src[3];
        }
        out
    }
}

#[derive(Clone, Copy)]
pub struct Rgb(pub u8, pub u8, pub u8);

pub fn rgb(hex: u32) -> Rgb {
    Rgb(
        ((hex >> 16) & 0xFF) as u8,
        ((hex >> 8) & 0xFF) as u8,
        (hex & 0xFF) as u8,
    )
}

fn paint(color: [u8; 4], blend: BlendMode) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(color[0], color[1], color[2], color[3]);
    p.anti_alias = true;
    p.blend_mode = blend;
    p
}

pub fn rrect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = r.max(0.0).min(w / 2.0).min(h / 2.0);
    if r <= 0.01 {
        let mut pb = PathBuilder::new();
        pb.push_rect(Rect::from_xywh(x, y, w, h)?);
        return pb.finish();
    }
    let k = 0.552_284_75 * r;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

pub fn fill_rrect(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, color: [u8; 4]) {
    if let Some(path) = rrect_path(x, y, w, h, r) {
        pm.fill_path(
            &path,
            &paint(color, BlendMode::SourceOver),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

pub fn stroke_rrect(
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    width: f32,
    color: [u8; 4],
) {
    if let Some(path) = rrect_path(x, y, w, h, r) {
        stroke_path(pm, &path, color, width, LineCap::Butt, LineJoin::Miter);
    }
}

pub fn stroke_path(
    pm: &mut Pixmap,
    path: &Path,
    color: [u8; 4],
    width: f32,
    cap: LineCap,
    join: LineJoin,
) {
    let stroke = Stroke {
        width,
        line_cap: cap,
        line_join: join,
        ..Default::default()
    };
    pm.stroke_path(
        path,
        &paint(color, BlendMode::SourceOver),
        &stroke,
        Transform::identity(),
        None,
    );
}

pub fn fill_circle(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, color: [u8; 4]) {
    if let Some(path) = circle_path(cx, cy, r) {
        pm.fill_path(
            &path,
            &paint(color, BlendMode::SourceOver),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

pub fn circle_path(cx: f32, cy: f32, r: f32) -> Option<Path> {
    let mut pb = PathBuilder::new();
    pb.push_circle(cx, cy, r);
    pb.finish()
}

pub fn polygon_path(points: &[(f32, f32)]) -> Option<Path> {
    if points.len() < 3 {
        return None;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(points[0].0, points[0].1);
    for &(x, y) in &points[1..] {
        pb.line_to(x, y);
    }
    pb.close();
    pb.finish()
}

pub fn fill_polygon(pm: &mut Pixmap, points: &[(f32, f32)], color: [u8; 4]) {
    if let Some(path) = polygon_path(points) {
        pm.fill_path(
            &path,
            &paint(color, BlendMode::SourceOver),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

pub fn clear_rrect(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32) {
    if let Some(path) = rrect_path(x, y, w, h, r) {
        pm.fill_path(
            &path,
            &paint([0, 0, 0, 0], BlendMode::Clear),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

/// 闪电七边形（与 Python `_bolt_poly` 相同坐标）。
pub fn bolt_points(cx: f32, cy: f32, h: f32) -> Vec<(f32, f32)> {
    let pts = [
        (13.0, 2.0),
        (3.0, 14.0),
        (11.0, 14.0),
        (9.0, 22.0),
        (21.0, 10.0),
        (13.0, 10.0),
    ];
    let w = h * 18.0 / 20.0;
    pts.iter()
        .map(|&(px, py)| (cx - w / 2.0 + px / 24.0 * w, cy - h / 2.0 + py / 24.0 * h))
        .collect()
}

// ------------------------------------------------------------------ 字体

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Font {
    pub family: &'static str,
    pub weight: i32,
}

pub struct Fonts {
    pub yahei: Font,
    pub yahei_bold: Font,
    pub segoe: Font,
    pub seguisb: Font,
    pub segmdl: Option<Font>,
}

static FONTS: OnceLock<Option<Fonts>> = OnceLock::new();

fn win_fonts_dir() -> std::path::PathBuf {
    let windir = std::env::var_os("WINDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"));
    windir.join("Fonts")
}

fn has_font_file(file: &str) -> bool {
    win_fonts_dir().join(file).exists()
}

/// 只记录字体族/字重；真正的字体由系统 GDI 按需使用，不把大字体文件读进进程。
pub fn fonts() -> Option<&'static Fonts> {
    FONTS
        .get_or_init(|| {
            let cjk = if has_font_file("msyh.ttc") {
                "Microsoft YaHei UI"
            } else if has_font_file("simhei.ttf") {
                "SimHei"
            } else if has_font_file("simsun.ttc") {
                "SimSun"
            } else {
                "Microsoft YaHei UI"
            };
            let segmdl = if has_font_file("SegoeIcons.ttf") {
                Some(Font {
                    family: "Segoe Fluent Icons",
                    weight: 400,
                })
            } else if has_font_file("segmdl2.ttf") {
                Some(Font {
                    family: "Segoe MDL2 Assets",
                    weight: 400,
                })
            } else {
                None
            };
            let some = Some(Fonts {
                yahei: Font {
                    family: cjk,
                    weight: 400,
                },
                yahei_bold: Font {
                    family: cjk,
                    weight: 700,
                },
                segoe: Font {
                    family: "Segoe UI",
                    weight: 400,
                },
                seguisb: Font {
                    family: "Segoe UI",
                    weight: 600,
                },
                segmdl,
            });
            some
        })
        .as_ref()
}

thread_local! {
    static HFONT_CACHE: RefCell<HashMap<(Font, i32), HFONT>> = RefCell::new(HashMap::new());
}

fn get_hfont(font: &Font, px: f32) -> HFONT {
    let height = (px.round() as i32).clamp(1, 4096);
    HFONT_CACHE.with(|cache| {
        let mut map = cache.borrow_mut();
        if let Some(&h) = map.get(&(*font, height)) {
            return h;
        }
        let face = util::wide(font.family);
        let h = unsafe {
            CreateFontW(
                -height,
                0,
                0,
                0,
                font.weight,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                // ClearType 子像素抗锯齿：小字号下比灰度抗锯齿锐利得多，也是 Windows 原生界面的渲染方式。
                CLEARTYPE_QUALITY as u32,
                DEFAULT_PITCH as u32 | FF_DONTCARE as u32,
                face.as_ptr(),
            )
        };
        map.insert((*font, height), h);
        h
    })
}

fn measure_text_hdc(hdc: HDC, text: &str) -> f32 {
    let u: Vec<u16> = text.encode_utf16().collect();
    let mut size = SIZE { cx: 0, cy: 0 };
    unsafe {
        GetTextExtentPoint32W(hdc, u.as_ptr(), u.len() as i32, &mut size);
    }
    size.cx as f32
}

pub fn measure_text(font: &Font, text: &str, px: f32) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    unsafe {
        let hdc = CreateCompatibleDC(0);
        if hdc == 0 {
            return 0.0;
        }
        let hfont = get_hfont(font, px);
        let old = SelectObject(hdc, hfont);
        let w = measure_text_hdc(hdc, text);
        SelectObject(hdc, old);
        DeleteDC(hdc);
        w
    }
}

pub fn line_metrics(font: &Font, px: f32) -> (f32, f32, f32) {
    unsafe {
        let hdc = CreateCompatibleDC(0);
        if hdc == 0 {
            return (px * 0.8, -px * 0.2, px);
        }
        let hfont = get_hfont(font, px);
        let old = SelectObject(hdc, hfont);
        let mut tm: TEXTMETRICW = std::mem::zeroed();
        let ok = GetTextMetricsW(hdc, &mut tm);
        SelectObject(hdc, old);
        DeleteDC(hdc);
        if ok != 0 {
            (
                tm.tmAscent as f32,
                -(tm.tmDescent as f32),
                tm.tmHeight as f32,
            )
        } else {
            (px * 0.8, -px * 0.2, px)
        }
    }
}

struct TextMask {
    width: i32,
    height: i32,
    pad: i32,
    baseline_y: i32,
    advance: f32,
    coverage: Vec<u8>,
    /// ClearType 子像素覆盖率（R、G、B 三个通道各一份），每像素 3 字节。
    subpixel: Vec<u8>,
    ink: (f32, f32, f32, f32),
}

fn render_text_mask(font: &Font, text: &str, px: f32) -> Option<TextMask> {
    if text.is_empty() {
        return None;
    }
    unsafe {
        let hdc = CreateCompatibleDC(0);
        if hdc == 0 {
            return None;
        }
        let hfont = get_hfont(font, px);
        let oldfont = SelectObject(hdc, hfont);
        let advance = measure_text_hdc(hdc, text);
        let mut tm: TEXTMETRICW = std::mem::zeroed();
        GetTextMetricsW(hdc, &mut tm);
        let pad = 3i32;
        let width = (advance.ceil() as i32 + pad * 2).max(1);
        let height = (tm.tmHeight + pad * 2).max(1);
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = width;
        bmi.bmiHeader.biHeight = -height;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;
        let mut bits: *mut c_void = std::ptr::null_mut();
        let dib = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, 0, 0);
        if dib == 0 || bits.is_null() {
            SelectObject(hdc, oldfont);
            DeleteDC(hdc);
            return None;
        }
        let oldbmp = SelectObject(hdc, dib);
        SetBkMode(hdc, OPAQUE as i32);
        SetBkColor(hdc, 0);
        SetTextColor(hdc, 0x00FF_FFFF);
        let u: Vec<u16> = text.encode_utf16().collect();
        TextOutW(hdc, pad, pad, u.as_ptr(), u.len() as i32);
        let total = (width as usize) * (height as usize) * 4;
        let src = std::slice::from_raw_parts(bits as *const u8, total);
        let mut coverage = vec![0u8; (width as usize) * (height as usize)];
        let mut subpixel = vec![0u8; (width as usize) * (height as usize) * 3];
        let mut min_x = width;
        let mut min_y = height;
        let mut max_x = -1i32;
        let mut max_y = -1i32;
        for y in 0..height as usize {
            for x in 0..width as usize {
                let i = (y * width as usize + x) * 4;
                // 32bpp DIB 的字节顺序是 B、G、R、A；ClearType 把三个子像素的覆盖率
                // 分别写进 R/G/B 通道。按 R、G、B 顺序存下来，供逐通道混合使用。
                let (b, g, r) = (src[i], src[i + 1], src[i + 2]);
                let cov = r.max(g).max(b);
                let p = y * width as usize + x;
                coverage[p] = cov;
                subpixel[p * 3] = r;
                subpixel[p * 3 + 1] = g;
                subpixel[p * 3 + 2] = b;
                if cov > 0 {
                    min_x = min_x.min(x as i32);
                    min_y = min_y.min(y as i32);
                    max_x = max_x.max(x as i32);
                    max_y = max_y.max(y as i32);
                }
            }
        }
        SelectObject(hdc, oldbmp);
        SelectObject(hdc, oldfont);
        DeleteObject(dib);
        DeleteDC(hdc);
        let baseline_y = pad + tm.tmAscent;
        let ink = if max_x >= 0 {
            (
                min_x as f32 - pad as f32,
                min_y as f32 - baseline_y as f32,
                (max_x + 1) as f32 - pad as f32,
                (max_y + 1) as f32 - baseline_y as f32,
            )
        } else {
            (0.0, 0.0, advance, 0.0)
        };
        Some(TextMask {
            width,
            height,
            pad,
            baseline_y,
            advance,
            coverage,
            subpixel,
            ink,
        })
    }
}

/// 返回相对于起笔点与基线的像素包围盒 (min_x, top, max_x, bottom)（y 向下）。
pub fn text_bounds(font: &Font, text: &str, px: f32) -> (f32, f32, f32, f32) {
    match render_text_mask(font, text, px) {
        Some(m) => m.ink,
        None => (0.0, 0.0, 0.0, 0.0),
    }
}

/// 按 ClearType 子像素覆盖率混合文字：R/G/B 三个子像素各自按自己的覆盖率覆盖到目标像素上。
/// 目标像素是预乘 alpha 的 RGBA；alpha 取三个子像素覆盖率的平均值，保证半透明窗口上也不露底色。
#[inline]
pub fn blend_subpixel(data: &mut [u8], idx: usize, color: [u8; 4], cov: [u8; 3]) {
    if cov[0] == 0 && cov[1] == 0 && cov[2] == 0 {
        return;
    }
    let ca = color[3] as f32 / 255.0;
    if ca == 0.0 {
        return;
    }
    let mut sum = 0u32;
    for c in 0..3 {
        let covc = cov[c] as f32 / 255.0;
        sum += cov[c] as u32;
        if cov[c] == 0 {
            continue;
        }
        let sa = ca * covc;
        let inv = 1.0 - sa;
        let d = data[idx + c] as f32;
        data[idx + c] = (color[c] as f32 * sa + d * inv).round().clamp(0.0, 255.0) as u8;
    }
    let avg = (sum as f32 / 3.0) / 255.0;
    let sa = ca * avg;
    let da = data[idx + 3] as f32;
    data[idx + 3] = (sa * 255.0 + da * (1.0 - sa)).round().clamp(0.0, 255.0) as u8;
}

/// 在基线上绘制一段文字；返回绘制后的笔位置。
pub fn draw_text(
    pm: &mut Pixmap,
    font: &Font,
    text: &str,
    x: f32,
    baseline: f32,
    px: f32,
    color: [u8; 4],
) -> f32 {
    if text.is_empty() {
        return x;
    }
    let Some(mask) = render_text_mask(font, text, px) else {
        return x + measure_text(font, text, px);
    };
    let pw = pm.width() as i32;
    let ph = pm.height() as i32;
    let stride = pm.width() as usize;
    let dx = x.round() as i32 - mask.pad;
    let dy = baseline.round() as i32 - mask.baseline_y;
    let data = pm.data_mut();
    for my in 0..mask.height {
        let ty = dy + my;
        if ty < 0 || ty >= ph {
            continue;
        }
        for mx in 0..mask.width {
            let tx = dx + mx;
            if tx < 0 || tx >= pw {
                continue;
            }
            let p = (my as usize) * (mask.width as usize) + mx as usize;
            if mask.coverage[p] == 0 {
                continue;
            }
            let cov = [
                mask.subpixel[p * 3],
                mask.subpixel[p * 3 + 1],
                mask.subpixel[p * 3 + 2],
            ];
            let idx = ((ty as usize) * stride + tx as usize) * 4;
            blend_subpixel(data, idx, color, cov);
        }
    }
    x + mask.advance
}

/// 以 bbox 顶部为 y 的文字绘制（近似 Tk anchor="nw" 的视觉位置）。
pub fn draw_text_top(
    pm: &mut Pixmap,
    font: &Font,
    text: &str,
    x: f32,
    top: f32,
    px: f32,
    color: [u8; 4],
) -> f32 {
    let ascent = line_metrics(font, px).0;
    let baseline = top + ascent;
    draw_text(pm, font, text, x, baseline, px, color)
}

/// 把文字的视觉包围盒中心放到 (cx, cy)，对应 Tk `anchor="center"`。
pub fn draw_text_center(
    pm: &mut Pixmap,
    font: &Font,
    text: &str,
    cx: f32,
    cy: f32,
    px: f32,
    color: [u8; 4],
) {
    let (min_x, top, max_x, bottom) = text_bounds(font, text, px);
    let pen_x = cx - (min_x + max_x) / 2.0;
    let baseline = cy - (top + bottom) / 2.0;
    draw_text(pm, font, text, pen_x, baseline, px, color);
}

/// 单行文字超宽时截断，并以省略号结尾。
pub fn ellipsize(font: &Font, text: &str, px: f32, max_w: f32) -> String {
    if max_w <= 0.0 {
        return String::new();
    }
    if measure_text(font, text, px) <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut end = chars.len();
    while end > 0 {
        end -= 1;
        let mut s: String = chars[..end].iter().collect();
        s.push('…');
        if measure_text(font, &s, px) <= max_w {
            return s;
        }
    }
    String::new()
}

/// 一条圆头线段。
pub fn draw_line(pm: &mut Pixmap, x1: f32, y1: f32, x2: f32, y2: f32, color: [u8; 4], width: f32) {
    let mut pb = PathBuilder::new();
    pb.move_to(x1, y1);
    pb.line_to(x2, y2);
    if let Some(path) = pb.finish() {
        stroke_path(pm, &path, color, width, LineCap::Round, LineJoin::Round);
    }
}

/// 把预乘 RGBA 图像混合到画布上。
pub fn draw_image(pm: &mut Pixmap, img: &RgbaImage, dx: i32, dy: i32, opacity: f32) {
    let w = pm.width() as i32;
    let h = pm.height() as i32;
    let data = pm.data_mut();
    let sw = img.width as i32;
    let sh = img.height as i32;
    let op = opacity.clamp(0.0, 1.0);
    for y in 0..sh {
        let ty = dy + y;
        if ty < 0 || ty >= h {
            continue;
        }
        for x in 0..sw {
            let tx = dx + x;
            if tx < 0 || tx >= w {
                continue;
            }
            let si = ((y * sw + x) as usize) * 4;
            let sa = img.data[si + 3] as f32 / 255.0 * op;
            if sa <= 0.0 {
                continue;
            }
            let di = ((ty * w + tx) as usize) * 4;
            let inv = 1.0 - sa;
            for c in 0..3 {
                data[di + c] = ((img.data[si + c] as f32 * op) + data[di + c] as f32 * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
            data[di + 3] = ((img.data[si + 3] as f32 * op) + data[di + 3] as f32 * inv)
                .round()
                .clamp(0.0, 255.0) as u8;
        }
    }
}

// ------------------------------------------------------------------ 降采样 / alpha 锐化

/// 面积平均降采样（源、目标都是预乘 alpha RGBA）。
pub fn downsample_area(src: &[u8], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<u8> {
    let mut out = vec![0u8; dw * dh * 4];
    if dw == 0 || dh == 0 || sw == 0 || sh == 0 {
        return out;
    }
    let rx = sw as f32 / dw as f32;
    let ry = sh as f32 / dh as f32;
    for dy in 0..dh {
        let sy0 = dy as f32 * ry;
        let sy1 = (dy + 1) as f32 * ry;
        let y_start = sy0.floor() as usize;
        let y_end = (sy1.ceil() as usize).min(sh);
        for dx in 0..dw {
            let sx0 = dx as f32 * rx;
            let sx1 = (dx + 1) as f32 * rx;
            let x_start = sx0.floor() as usize;
            let x_end = (sx1.ceil() as usize).min(sw);
            let mut acc = [0f32; 4];
            let mut wsum = 0f32;
            for y in y_start..y_end {
                let wy = (sy1.min((y + 1) as f32) - sy0.max(y as f32)).max(0.0);
                if wy <= 0.0 {
                    continue;
                }
                for x in x_start..x_end {
                    let wx = (sx1.min((x + 1) as f32) - sx0.max(x as f32)).max(0.0);
                    if wx <= 0.0 {
                        continue;
                    }
                    let wgt = wx * wy;
                    wsum += wgt;
                    let i = (y * sw + x) * 4;
                    for c in 0..4 {
                        acc[c] += src[i + c] as f32 * wgt;
                    }
                }
            }
            let o = (dy * dw + dx) * 4;
            if wsum > 0.0 {
                for c in 0..4 {
                    out[o + c] = (acc[c] / wsum).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    out
}

/// 对应 Python `_sharpen_alpha`：把 alpha 中间灰阶压窄到约 1px，只用于实心图标。
pub fn sharpen_alpha(data: &mut [u8], low: f32, high: f32) {
    let span = (high - low).max(1e-6);
    for p in data.chunks_exact_mut(4) {
        let old = p[3];
        if old == 0 {
            continue;
        }
        let t = old as f32 / 255.0;
        let ns = if t <= low {
            0.0
        } else if t >= high {
            255.0
        } else {
            255.0 * (t - low) / span
        };
        let new_a = ns.round().clamp(0.0, 255.0) as u8;
        if new_a == 0 {
            p[0] = 0;
            p[1] = 0;
            p[2] = 0;
            p[3] = 0;
        } else if new_a != old {
            let ratio = new_a as f32 / old as f32;
            for c in 0..3 {
                p[c] = ((p[c] as f32 * ratio).round()).clamp(0.0, 255.0) as u8;
            }
            p[3] = new_a;
        }
    }
}

fn resize_premul(data: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    if sw == dw && sh == dh {
        data.to_vec()
    } else {
        downsample_area(data, sw as usize, sh as usize, dw as usize, dh as usize)
    }
}

// ------------------------------------------------------------------ 托盘图标

fn level_color(percent: Option<u8>, low: u32, light_taskbar: bool) -> [u8; 4] {
    if percent.is_none() {
        return [0x8C, 0x8C, 0x8C, 255];
    }
    if percent.unwrap_or(0) as u32 <= low {
        if light_taskbar {
            [0xD3, 0x2F, 0x2F, 255]
        } else {
            [0xFF, 0x52, 0x52, 255]
        }
    } else if light_taskbar {
        [0x1B, 0x1B, 0x1B, 255]
    } else {
        [0xFF, 0xFF, 0xFF, 255]
    }
}

fn with_alpha(c: [u8; 4], a: u8) -> [u8; 4] {
    [c[0], c[1], c[2], a]
}

/// 鼠标俯视轮廓（比例与坐标公式照搬 Python 版）。
pub fn wedge(cx: f32, y0: f32, y1: f32, body_w: f32) -> Vec<(f32, f32)> {
    let top_ratio = 0.86f32;
    let top_flat = 0.72f32;
    let bot_flat = 0.95f32;
    let rx_t = body_w * top_ratio / 2.0;
    let ry_t = rx_t * top_flat;
    let rx_b = body_w / 2.0 * 0.98;
    let ry_b = rx_b * bot_flat;
    let yt = y0 + ry_t;
    let yb = y1 - ry_b;
    let mut pts = Vec::with_capacity(130);
    for i in 0..41 {
        let a = PI + PI * i as f32 / 40.0;
        pts.push((cx + rx_t * a.cos(), yt + ry_t * a.sin()));
    }
    for i in 1..22 {
        let t = i as f32 / 22.0;
        pts.push((cx + rx_t + (rx_b - rx_t) * t, yt + (yb - yt) * t));
    }
    for i in 0..41 {
        let a = PI * i as f32 / 40.0;
        pts.push((cx + rx_b * a.cos(), yb + ry_b * a.sin()));
    }
    for i in 1..22 {
        let t = i as f32 / 22.0;
        pts.push((cx - rx_b + (rx_b - rx_t) * t, yb + (yt - yb) * t));
    }
    pts
}

/// 画一个鼠标俯视图；percent 为 None 时只有淡轮廓。
#[allow(non_snake_case)]
pub fn mouse_art(
    width: u32,
    height: u32,
    color: [u8; 4],
    percent: Option<u8>,
    ss: u32,
) -> RgbaImage {
    let ss = ss.max(1);
    let W = (width * ss).max(2);
    let H = (height * ss).max(2);
    let mut pm = Pixmap::new(W, H).unwrap();
    let cx = W as f32 / 2.0;
    let h = H as f32 * 0.99;
    let w = (W as f32 * 0.99).min(h * MOUSE_ASPECT);
    let y0 = (H as f32 - h) / 2.0;
    let y1 = y0 + h;
    let poly = wedge(cx, y0, y1, w);
    let Some(poly_path) = polygon_path(&poly) else {
        return RgbaImage::new(width, height);
    };
    // 淡色底
    let ghost_a = if percent.is_some() { DIM_ALPHA } else { 60 };
    let ghost = with_alpha(color, ghost_a);
    pm.fill_path(
        &poly_path,
        &paint(ghost, BlendMode::SourceOver),
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    // 液面：多边形内部、水平线以下
    if let Some(pct) = percent {
        if pct > 0 {
            let level = y1 - h * (pct.min(100) as f32) / 100.0;
            if let Some(rect) = rrect_path(0.0, level, W as f32, y1 - level, 0.0) {
                let mut mask = Mask::new(W, H).unwrap();
                mask.fill_path(&poly_path, FillRule::Winding, true, Transform::identity());
                pm.fill_path(
                    &rect,
                    &paint(color, BlendMode::SourceOver),
                    FillRule::Winding,
                    Transform::identity(),
                    Some(&mask),
                );
            }
        }
    }
    // 滚轮 + 左右键分缝：抠成透明
    let gap_w = w * 0.145;
    clear_rrect(
        &mut pm,
        cx - gap_w / 2.0,
        y0 + h * 0.095,
        gap_w,
        h * (0.42 - 0.095),
        gap_w / 2.0,
    );
    let data = resize_premul(pm.data(), W, H, width, height);
    RgbaImage {
        width,
        height,
        data,
    }
}

fn draw_battery_shape(
    pm: &mut Pixmap,
    box_: (f32, f32, f32, f32),
    color: [u8; 4],
    percent: Option<u8>,
    radius: f32,
    width: f32,
) {
    let (x0, y0, x1, y1) = box_;
    let nub_w = ((y1 - y0) * 0.20).max(2.0).floor();
    let nub_h = (y1 - y0) * 0.42;
    let ny = (y0 + y1) / 2.0 - nub_h / 2.0;
    let body = (x0, y0, x1 - nub_w, y1);
    let bw = body.2 - body.0;
    let bh = body.3 - body.1;
    stroke_rrect(pm, body.0, body.1, bw, bh, radius, width, color);
    fill_rrect(
        pm,
        body.2 + 1.0,
        ny,
        nub_w,
        nub_h,
        (radius / 2.0).max(1.0),
        color,
    );
    if let Some(pct) = percent {
        let pad = width + ((y1 - y0) * 0.06).max(1.0).floor();
        let ix0 = body.0 + pad;
        let iy0 = body.1 + pad;
        let ix1 = body.2 - pad;
        let iy1 = body.3 - pad;
        let span = ix1 - ix0;
        if pct > 0 && span > 0.0 {
            let fill_w = (span * pct.min(100) as f32 / 100.0).max(2.0);
            fill_rrect(
                pm,
                ix0,
                iy0,
                fill_w,
                iy1 - iy0,
                (radius / 2.0).max(1.0),
                color,
            );
        }
    }
}

fn arc_path(cx: f32, cy: f32, radius: f32, start_deg: f32, sweep_deg: f32) -> Option<Path> {
    let steps = ((sweep_deg.abs() / 3.0).ceil() as usize).max(8);
    let mut pb = PathBuilder::new();
    for i in 0..=steps {
        let a = (start_deg + sweep_deg * i as f32 / steps as f32).to_radians();
        let x = cx + radius * a.cos();
        let y = cy + radius * a.sin();
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    pb.finish()
}

fn ring_art(
    size: u32,
    color: [u8; 4],
    percent: Option<u8>,
    scale: u32,
    charging: bool,
) -> RgbaImage {
    let s = size * scale.max(1);
    let mut pm = Pixmap::new(s, s).unwrap();
    let pad = s as f32 * 0.06;
    let w = (s as f32 * 0.16).max(2.0).floor();
    let bbox = (pad, pad, s as f32 - 2.0 * pad, s as f32 - 2.0 * pad);
    let cx = s as f32 / 2.0;
    let cy = cx;
    let radius = (s as f32 - 2.0 * pad) / 2.0;
    let ghost_a = if percent.is_some() { DIM_ALPHA } else { 60 };
    let mut pb = PathBuilder::new();
    pb.push_oval(Rect::from_xywh(bbox.0, bbox.1, bbox.2, bbox.3).unwrap());
    if let Some(path) = pb.finish() {
        stroke_path(
            &mut pm,
            &path,
            with_alpha(color, ghost_a),
            w,
            LineCap::Butt,
            LineJoin::Miter,
        );
    }
    if let Some(pct) = percent {
        if pct > 0 {
            let sweep = 360.0 * pct.min(100) as f32 / 100.0;
            if let Some(path) = arc_path(cx, cy, radius, -90.0, sweep) {
                stroke_path(&mut pm, &path, color, w, LineCap::Round, LineJoin::Round);
            }
        }
    }
    if charging && percent.is_some() {
        let inner_d = 2.0 * (radius - w / 2.0);
        let pts = bolt_points(cx, cy, inner_d * 0.66);
        fill_polygon(&mut pm, &pts, color);
    }
    let mut data = resize_premul(pm.data(), s, s, size, size);
    sharpen_alpha(&mut data, 0.12, 0.75);
    RgbaImage {
        width: size,
        height: size,
        data,
    }
}

fn number_art(size: u32, color: [u8; 4], percent: Option<u8>, scale: u32) -> RgbaImage {
    let s = size * scale.max(1);
    let mut pm = Pixmap::new(s, s).unwrap();
    let text = match percent {
        None => "--".to_string(),
        Some(p) => p.to_string(),
    };
    if let Some(f) = fonts() {
        let max_w = s as f32 * 0.96;
        let max_h = s as f32 * 0.74;
        let mut chosen = 5.0f32;
        let mut sz = max_h as i32;
        while sz > 5 {
            let px = sz as f32;
            let (min_x, top, max_x, bottom) = text_bounds(&f.seguisb, &text, px);
            let w = max_x - min_x;
            let h = bottom - top;
            if w <= max_w && h <= max_h {
                chosen = px;
                break;
            }
            sz -= 1;
        }
        let px = chosen;
        let (min_x, top, max_x, bottom) = text_bounds(&f.seguisb, &text, px);
        let pen_x = s as f32 / 2.0 - (min_x + max_x) / 2.0;
        let baseline = s as f32 / 2.0 - (top + bottom) / 2.0;
        draw_text(&mut pm, &f.seguisb, &text, pen_x, baseline, px, color);
    }
    let mut data = resize_premul(pm.data(), s, s, size, size);
    sharpen_alpha(&mut data, 0.32, 0.68);
    RgbaImage {
        width: size,
        height: size,
        data,
    }
}

/// 与 Python `tray_icon.render()` 对应的四种图标样式。
pub fn render_icon(
    percent: Option<u8>,
    style: &str,
    light_taskbar: bool,
    low: u32,
    size: u32,
    charging: bool,
) -> RgbaImage {
    let size = size.max(8);
    let color = level_color(percent, low, light_taskbar);
    let scale = 4u32;
    match style {
        "battery" => {
            let s = size * scale;
            let mut pm = Pixmap::new(s, s).unwrap();
            draw_battery_shape(
                &mut pm,
                (
                    s as f32 * 0.03,
                    s as f32 * 0.26,
                    s as f32 - s as f32 * 0.03,
                    s as f32 * 0.74,
                ),
                color,
                percent,
                (s as f32 * 0.09).floor(),
                (s as f32 * 0.0625).max(2.0).floor(),
            );
            let mut data = resize_premul(pm.data(), s, s, size, size);
            sharpen_alpha(&mut data, 0.32, 0.68);
            RgbaImage {
                width: size,
                height: size,
                data,
            }
        }
        "number" => number_art(size, color, percent, scale),
        "ring" => ring_art(size, color, percent, scale, charging),
        _ => mouse_art(size, size, color, percent, scale),
    }
}

/// 面板里 30×41 的鼠标插画（调用方给的是物理像素尺寸）。
pub fn mouse_photo(width: u32, height: u32, color: [u8; 4], percent: Option<u8>) -> RgbaImage {
    mouse_art(width, height, color, percent, 6)
}

/// 充电角标：实心圆 + 闪电，4 倍超采样。
pub fn bolt_badge(size: u32, bg: [u8; 4], bolt: [u8; 4]) -> RgbaImage {
    let ss = 4u32;
    let s = size * ss;
    let mut pm = Pixmap::new(s, s).unwrap();
    let r = s as f32 / 2.0 - ss as f32 / 2.0;
    fill_circle(&mut pm, s as f32 / 2.0, s as f32 / 2.0, r, bg);
    let pts = bolt_points(s as f32 / 2.0, s as f32 / 2.0, s as f32 * 0.52);
    fill_polygon(&mut pm, &pts, bolt);
    let data = resize_premul(pm.data(), s, s, size, size);
    RgbaImage {
        width: size,
        height: size,
        data,
    }
}

/// 高斯模糊的快速近似：三次盒式模糊（水平/垂直各一次为一轮）。
pub fn blur_rgba(data: &mut [u8], w: usize, h: usize, radius: f32) {
    if w == 0 || h == 0 || radius <= 0.0 {
        return;
    }
    let r = radius.floor() as usize;
    if r < 1 {
        return;
    }
    let mut tmp = vec![0u8; data.len()];
    // 三次盒式模糊使结果接近高斯。
    for _ in 0..3 {
        box_blur_h(data, &mut tmp, w, h, r);
        box_blur_v(&tmp, data, w, h, r);
    }
}

#[cfg(feature = "png-tools")]
pub fn save_png(img: &RgbaImage, path: &std::path::Path) -> std::io::Result<()> {
    let mut straight = vec![0u8; img.data.len()];
    for (dst, src) in straight.chunks_exact_mut(4).zip(img.data.chunks_exact(4)) {
        let a = src[3];
        if a == 0 {
            continue;
        }
        dst[0] = ((src[0] as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
        dst[1] = ((src[1] as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
        dst[2] = ((src[2] as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
        dst[3] = a;
    }
    let file = std::fs::File::create(path)?;
    let w = std::io::BufWriter::new(file);
    let mut encoder = png::Encoder::new(w, img.width, img.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    writer
        .write_image_data(&straight)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    Ok(())
}

fn box_blur_h(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let div = (2 * r + 1) as u32;
    for y in 0..h {
        let row = y * w;
        let mut sums = [0u32; 4];
        // 初始窗口 [-r, r]：负坐标按边缘像素重复
        for _ in 0..r {
            for c in 0..4 {
                sums[c] += src[row * 4 + c] as u32;
            }
        }
        for x in 0..=r.min(w - 1) {
            for c in 0..4 {
                sums[c] += src[(row + x) * 4 + c] as u32;
            }
        }
        for x in 0..w {
            for c in 0..4 {
                dst[(row + x) * 4 + c] = (sums[c] / div) as u8;
            }
            let out_x = x.saturating_sub(r);
            let in_x = (x + r + 1).min(w - 1);
            for c in 0..4 {
                sums[c] += src[(row + in_x) * 4 + c] as u32;
                sums[c] -= src[(row + out_x) * 4 + c] as u32;
            }
        }
    }
}

fn box_blur_v(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let div = (2 * r + 1) as u32;
    for x in 0..w {
        let mut sums = [0u32; 4];
        for _ in 0..r {
            for c in 0..4 {
                sums[c] += src[x * 4 + c] as u32;
            }
        }
        for y in 0..=r.min(h - 1) {
            for c in 0..4 {
                sums[c] += src[(y * w + x) * 4 + c] as u32;
            }
        }
        for y in 0..h {
            for c in 0..4 {
                dst[(y * w + x) * 4 + c] = (sums[c] / div) as u8;
            }
            let out_y = y.saturating_sub(r);
            let in_y = (y + r + 1).min(h - 1);
            for c in 0..4 {
                sums[c] += src[(in_y * w + x) * 4 + c] as u32;
                sums[c] -= src[(out_y * w + x) * 4 + c] as u32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_render_sizes_and_alpha() {
        for style in ["mouse", "battery", "number", "ring"] {
            let img = render_icon(Some(73), style, false, 20, 20, false);
            assert_eq!((img.width, img.height), (20, 20));
            assert!(
                img.data.iter().any(|&b| b > 0),
                "style {style} produced empty icon"
            );
        }
    }

    #[test]
    fn unknown_percent_renders_grey() {
        let img = render_icon(None, "ring", false, 20, 16, false);
        assert_eq!(img.data.len(), 16 * 16 * 4);
    }

    #[test]
    fn downsample_preserves_premultiplied_bounds() {
        let mut data = vec![0u8; 8 * 8 * 4];
        for p in data.chunks_exact_mut(4) {
            p[0] = 200;
            p[1] = 100;
            p[2] = 50;
            p[3] = 200;
        }
        let out = downsample_area(&data, 8, 8, 4, 4);
        assert_eq!(out[..4], [200, 100, 50, 200]);
    }

    #[test]
    fn subpixel_blend_applies_each_channel_coverage() {
        // 白色不透明底上叠黑色文字，只有 R 子像素被覆盖。
        let mut data = vec![255u8, 255, 255, 255];
        blend_subpixel(&mut data, 0, [0, 0, 0, 255], [255, 0, 0]);
        assert_eq!(data, vec![0, 255, 255, 255]);

        // 全通道覆盖 = 纯文字色。
        let mut data = vec![255u8, 255, 255, 255];
        blend_subpixel(&mut data, 0, [0x60, 0xCD, 0xFF, 255], [255, 255, 255]);
        assert_eq!(data, vec![0x60, 0xCD, 0xFF, 255]);
    }

    #[test]
    fn subpixel_blend_respects_premultiplied_translucent_dest() {
        let mut data = vec![100u8, 100, 100, 200];
        blend_subpixel(&mut data, 0, [255, 255, 255, 255], [128, 128, 128]);
        assert_eq!(data, vec![178, 178, 178, 228]);

        // 覆盖率为 0 时不动目标像素。
        let mut data = vec![100u8, 100, 100, 200];
        blend_subpixel(&mut data, 0, [255, 255, 255, 255], [0, 0, 0]);
        assert_eq!(data, vec![100, 100, 100, 200]);
    }
}
