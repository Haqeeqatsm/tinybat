//! The bar: a strip inside the taskbar, just left of the tray area, that shows every shown
//! device as `picture  87%` with the device name under the number.
//!
//! Windows has no API for wide tray icons, so the bar is a child window of the taskbar
//! itself (not a floating overlay): it lives on the taskbar, is clipped to it, and moves
//! and hides with it. Click it to open the popup, right-click for the menu.
//!
//! Themes: Dark = dark strip, white name, black outline. Light = light strip, black name,
//! white outline. The outline keeps the colored numbers readable.

use super::popup::paint_buffered;
use super::sys::{dpi, wide};
use crate::battery::Device;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "TinyBatBar";
static BAR: AtomicUsize = AtomicUsize::new(0);
static STARTED: AtomicU64 = AtomicU64::new(0);
static OVERFLOW: AtomicBool = AtomicBool::new(false);
/// What the bar draws, copied from the UI thread's list.
static ITEMS: Mutex<Vec<Device>> = Mutex::new(Vec::new());
type PicKey = (u8, Option<u8>, bool, bool, usize);
static PICS: Mutex<Vec<(PicKey, Vec<u32>)>> = Mutex::new(Vec::new());

pub unsafe fn register(inst: HINSTANCE) {
    let class = wide(CLASS);
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: inst,
        hIcon: null_mut(),
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: class.as_ptr(),
        hIconSm: null_mut(),
    };
    RegisterClassExW(&wc);
}

// ---- theme ----

struct Theme {
    light: bool,
    bg: u32,
    name: u32,
    outline: u32,
}

const fn bgr(r: u32, g: u32, b: u32) -> u32 {
    r | g << 8 | b << 16
}

fn theme() -> Theme {
    if crate::settings::bar_light() {
        Theme { light: true, bg: bgr(243, 243, 243), name: bgr(0, 0, 0), outline: bgr(255, 255, 255) }
    } else {
        Theme { light: false, bg: bgr(32, 32, 32), name: bgr(255, 255, 255), outline: bgr(0, 0, 0) }
    }
}

/// 0xAARRGGBB ink -> COLORREF
fn colorref(argb: u32) -> u32 {
    bgr((argb >> 16) & 0xFF, (argb >> 8) & 0xFF, argb & 0xFF)
}

// ---- layout ----

struct Metrics {
    h: i32,
    pic: i32,
    pct_font: i32,
    name_font: i32,
    gap: i32,
    cell_gap: i32,
    margin: i32,
    name_cap: i32,
}

fn metrics(h: i32, d: i32) -> Metrics {
    let p = |v: i32| v * d / 96;
    Metrics {
        h,
        pic: (h * 66 / 100).max(p(20)),
        pct_font: (h * 42 / 100).max(p(13)),
        name_font: (h * 25 / 100).max(p(10)),
        gap: p(8),
        cell_gap: p(18),
        margin: p(10),
        name_cap: p(110),
    }
}

unsafe fn make_font(height: i32, weight: i32) -> HFONT {
    let face = wide("Segoe UI");
    CreateFontW(-height, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr())
}

unsafe fn text_width(hdc: HDC, font: HFONT, text: &str) -> i32 {
    let old = SelectObject(hdc, font);
    let w = wide(text);
    let mut size: SIZE = zeroed();
    GetTextExtentPoint32W(hdc, w.as_ptr(), (w.len() - 1) as i32, &mut size);
    SelectObject(hdc, old);
    size.cx
}

fn label(dev: &Device) -> String {
    match dev.reading {
        Some(r) => format!("{}%", r.percent),
        None => "--".into(),
    }
}

/// Width of one cell: picture, gap, and the wider of number and (capped) name.
unsafe fn cell_widths(hdc: HDC, devs: &[Device], m: &Metrics, pct: HFONT, name: HFONT) -> Vec<(i32, i32)> {
    devs.iter()
        .map(|dev| {
            let text = text_width(hdc, pct, &label(dev)).max(text_width(hdc, name, &dev.name).min(m.name_cap));
            (m.pic + m.gap + text, text)
        })
        .collect()
}

unsafe fn bar_size(devs: &[Device], h: i32) -> (i32, i32) {
    let d = dpi();
    let m = metrics(h, d);
    let screen = GetDC(null_mut());
    let (pct, name) = (make_font(m.pct_font, 700), make_font(m.name_font, 400));
    let cells = cell_widths(screen, devs, &m, pct, name);
    DeleteObject(pct);
    DeleteObject(name);
    ReleaseDC(null_mut(), screen);
    let total: i32 = cells.iter().map(|c| c.0).sum::<i32>() + (cells.len().saturating_sub(1) as i32) * m.cell_gap;
    (total + 2 * m.margin, h)
}

// ---- placement ----

/// Where the bar goes inside the taskbar window: (taskbar, x, y, height) in the
/// taskbar's own client coordinates, just left of the tray area. None when the taskbar is
/// not a horizontal strip we can sit in (then the per-device tray icons are used instead).
unsafe fn dock(w: i32) -> Option<(HWND, i32, i32, i32)> {
    let d = dpi();
    let taskbar = FindWindowW(wide("Shell_TrayWnd").as_ptr(), null());
    let mut tb: RECT = zeroed();
    if taskbar.is_null() || GetWindowRect(taskbar, &mut tb) == 0 {
        return None;
    }
    let (tw, th) = (tb.right - tb.left, tb.bottom - tb.top);
    if tw < th {
        return None; // taskbar on the left or right edge
    }
    let notify = FindWindowExW(taskbar, null_mut(), wide("TrayNotifyWnd").as_ptr(), null());
    let mut tray: RECT = zeroed();
    let edge = if !notify.is_null() && GetWindowRect(notify, &mut tray) != 0 && tray.left > tb.left {
        tray.left
    } else {
        tb.right - 220 * d / 96
    };
    let h = th.clamp(32 * d / 96, 56 * d / 96);
    let x = (edge - w - 6 * d / 96).max(tb.left) - tb.left;
    Some((taskbar, x, (th - h) / 2, h))
}

fn current() -> HWND {
    let hwnd = BAR.load(Relaxed) as HWND;
    if !hwnd.is_null() && unsafe { IsWindow(hwnd) } == 0 {
        BAR.store(0, Relaxed); // Explorer restarted and took the bar with it
        return null_mut();
    }
    hwnd
}

/// Show or move the bar (a child window of the taskbar, so it is part of the taskbar: no
/// floating, no extra space) to match `devs`. Returns false when it cannot be shown.
pub fn update(devs: &[Device]) -> bool {
    unsafe {
        if devs.is_empty() {
            hide();
            return false;
        }
        *ITEMS.lock().unwrap_or_else(|e| e.into_inner()) = devs.to_vec();
        let Some((_, _, _, h)) = dock(0) else {
            hide();
            return false;
        };
        let (w, h) = bar_size(devs, h);
        let Some((taskbar, x, y, _)) = dock(w) else {
            hide();
            return false;
        };

        let existing = current();
        if existing.is_null() {
            let class = wide(CLASS);
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                null(),
                WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
                x,
                y,
                w,
                h,
                taskbar,
                null_mut(),
                windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null()),
                null(),
            );
            if hwnd.is_null() {
                return false;
            }
            BAR.store(hwnd as usize, Relaxed);
            STARTED.store(GetTickCount64(), Relaxed);
            SetTimer(hwnd, 1, 60, None); // name scrolling
            SetTimer(hwnd, 2, 2000, None); // keep docked if the taskbar moves things around
            SetWindowPos(hwnd, HWND_TOP, x, y, w, h, SWP_SHOWWINDOW);
        } else {
            SetWindowPos(existing, HWND_TOP, x, y, w, h, SWP_SHOWWINDOW);
            InvalidateRect(existing, null(), 0);
        }
        true
    }
}

pub fn hide() {
    unsafe {
        let hwnd = BAR.swap(0, Relaxed) as HWND;
        if !hwnd.is_null() && IsWindow(hwnd) != 0 {
            DestroyWindow(hwnd);
        }
    }
}

// ---- window ----

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint_buffered(hwnd, |hdc, rc| paint(hdc, rc));
            0
        }
        WM_ERASEBKGND => 1,
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_TIMER => {
            if wp == 2 {
                let devs = ITEMS.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if !devs.is_empty() {
                    update(&devs); // re-dock (cheap; the window already exists)
                }
            } else if OVERFLOW.load(Relaxed) {
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_LBUTTONUP => {
            super::popup::toggle();
            0
        }
        WM_RBUTTONUP => {
            super::show_menu(super::main_hwnd());
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Picture with outline, cached per (kind, level, charging, theme, size).
fn picture(dev: &Device, th: &Theme, size: usize) -> Vec<u32> {
    let r = dev.reading;
    let key: PicKey = (dev.kind as u8, r.map(|r| r.percent), r.is_some_and(|r| r.charging), th.light, size);
    let mut cache = PICS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, px)) = cache.iter().find(|(k, _)| *k == key) {
        return px.clone();
    }
    // GDI colors are BGR, the renderer wants 0xRRGGBB
    let outline = ((th.outline & 0xFF) << 16) | (th.outline & 0xFF00) | ((th.outline >> 16) & 0xFF);
    let px = crate::gauge::render_outlined(dev.kind, key.1, key.2, th.light, size, outline, (size / 18).max(1));
    if cache.len() > 24 {
        cache.clear();
    }
    cache.push((key, px.clone()));
    px
}

/// Draw a premultiplied-alpha copy of `px` at (x, y).
unsafe fn blit_alpha(hdc: HDC, px: &[u32], size: i32, x: i32, y: i32) {
    let mut bmi: BITMAPINFO = zeroed();
    bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = size;
    bmi.bmiHeader.biHeight = -size;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;
    let mut bits: *mut core::ffi::c_void = null_mut();
    let dib = CreateDIBSection(null_mut(), &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if dib.is_null() || bits.is_null() {
        return;
    }
    let dst = std::slice::from_raw_parts_mut(bits as *mut u32, px.len());
    for (d, &s) in dst.iter_mut().zip(px) {
        let a = s >> 24;
        let pm = |shift: u32| ((s >> shift) & 0xFF) * a / 255;
        *d = a << 24 | pm(16) << 16 | pm(8) << 8 | pm(0);
    }
    let mem = CreateCompatibleDC(hdc);
    let old = SelectObject(mem, dib);
    let blend = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 };
    AlphaBlend(hdc, x, y, size, size, mem, 0, 0, size, size, blend);
    SelectObject(mem, old);
    DeleteDC(mem);
    DeleteObject(dib);
}

/// Text with a 1-2 px outline: the outline color at eight offsets, then the fill on top.
unsafe fn outlined_text(hdc: HDC, text: &str, rect: RECT, fill: u32, outline: u32, o: i32, flags: u32) {
    let w = wide(text);
    SetTextColor(hdc, outline);
    for (dx, dy) in [(-o, 0), (o, 0), (0, -o), (0, o), (-o, -o), (o, -o), (-o, o), (o, o)] {
        let mut r = RECT { left: rect.left + dx, top: rect.top + dy, right: rect.right + dx, bottom: rect.bottom + dy };
        DrawTextW(hdc, w.as_ptr(), -1, &mut r, flags);
    }
    SetTextColor(hdc, fill);
    let mut r = rect;
    DrawTextW(hdc, w.as_ptr(), -1, &mut r, flags);
}

unsafe fn paint(hdc: HDC, rc: RECT) {
    OVERFLOW.store(false, Relaxed);
    let th = theme();
    let d = dpi();
    let h = rc.bottom - rc.top;
    let m = metrics(h, d);
    let devs = ITEMS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let scroll_ms = GetTickCount64().saturating_sub(STARTED.load(Relaxed));

    let brush = CreateSolidBrush(th.bg);
    FillRect(hdc, &rc, brush);
    DeleteObject(brush);
    SetBkMode(hdc, TRANSPARENT as i32);

    let (pct_font, name_font) = (make_font(m.pct_font, 700), make_font(m.name_font, 400));
    let cells = cell_widths(hdc, &devs, &m, pct_font, name_font);
    let o = (d / 96).max(1);
    let text_h = m.pct_font + m.name_font + d / 96;
    let top = (h - text_h) / 2;

    let mut x = m.margin;
    for (dev, &(cell_w, text_w)) in devs.iter().zip(&cells) {
        blit_alpha(hdc, &picture(dev, &th, m.pic as usize), m.pic, x, (h - m.pic) / 2);
        let tx = x + m.pic + m.gap;

        // number
        let pct_color = colorref(crate::icon::ink(dev.reading.map(|r| r.percent), th.light));
        SelectObject(hdc, pct_font);
        outlined_text(
            hdc,
            &label(dev),
            RECT { left: tx, top, right: tx + text_w + o * 2, bottom: top + m.pct_font + o },
            if dev.stale { colorref(crate::icon::ink(None, th.light)) } else { pct_color },
            th.outline,
            o,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_NOCLIP,
        );

        // name, scrolling when it does not fit
        SelectObject(hdc, name_font);
        let name_w = text_width(hdc, name_font, &dev.name);
        let ny = top + m.pct_font + d / 96;
        let area = RECT { left: tx, top: ny, right: tx + text_w, bottom: ny + m.name_font + o * 2 };
        let saved = SaveDC(hdc);
        IntersectClipRect(hdc, area.left - o, area.top - o, area.right + o, area.bottom + o);
        let mut shifted = area;
        if name_w > text_w {
            OVERFLOW.store(true, Relaxed);
            let shift = crate::marquee::offset(scroll_ms, name_w - text_w + d / 24);
            shifted.left -= shift;
            shifted.right = shifted.left + name_w + o * 4;
        }
        outlined_text(hdc, &dev.name, shifted, th.name, th.outline, o, DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_NOCLIP);
        RestoreDC(hdc, saved);

        x += cell_w + m.cell_gap;
    }
    DeleteObject(pct_font);
    DeleteObject(name_font);
}
