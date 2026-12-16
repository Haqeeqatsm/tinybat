//! The popup: a small black window that exists only while it is open. Click the tray
//! icon to show it; it closes as soon as it loses focus (or on Esc), and everything it
//! allocated goes with it.

use super::sys::{dpi, wide};
use crate::battery::{Device, Kind};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "TinyBatPopup";
static POPUP: AtomicUsize = AtomicUsize::new(0);
static INSTANCE: AtomicUsize = AtomicUsize::new(0);
static CLOSED_AT: AtomicU64 = AtomicU64::new(0);
static OPENED_AT: AtomicU64 = AtomicU64::new(0);
/// Set by drawing when some name is too long, so the timer knows to keep repainting.
pub(super) static OVERFLOW: AtomicBool = AtomicBool::new(false);

const fn rgb(r: u32, g: u32, b: u32) -> u32 {
    r | g << 8 | b << 16
}
pub(super) const WHITE: u32 = rgb(255, 255, 255);
pub(super) const DIM: u32 = rgb(128, 128, 128);
const TRACK: u32 = rgb(50, 50, 50);
pub(super) const BORDER: u32 = rgb(64, 64, 64);

pub unsafe fn register(inst: HINSTANCE) {
    INSTANCE.store(inst as usize, Relaxed);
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

/// Window position and size (in pixels) for `n` devices, anchored to the bottom-right
/// corner of the work area, just above the taskbar.
unsafe fn placement(n: usize) -> (i32, i32, i32, i32) {
    let d = dpi();
    let w = 260 * d / 96;
    let h = (if n == 0 { 72 } else { 40 + 48 * n as i32 }) * d / 96;
    let mut area: RECT = zeroed();
    SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut area as *mut RECT as *mut _, 0);
    let margin = 12 * d / 96;
    (area.right - w - margin, area.bottom - h - margin, w, h)
}

pub fn toggle() {
    unsafe {
        let open_now = POPUP.load(Relaxed) as HWND;
        if !open_now.is_null() {
            DestroyWindow(open_now);
            return;
        }
        // Clicking the tray icon while the popup is open first steals focus, which closes
        // the popup, and then delivers the click. Ignore that click or it would reopen.
        if GetTickCount64().saturating_sub(CLOSED_AT.load(Relaxed)) < 300 {
            return;
        }
        open();
    }
}

unsafe fn open() {
    super::refresh();
    let (x, y, w, h) = placement(super::visible().len());
    let class = wide(CLASS);
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        class.as_ptr(),
        null(),
        WS_POPUP,
        x,
        y,
        w,
        h,
        null_mut(),
        null_mut(),
        INSTANCE.load(Relaxed) as HINSTANCE,
        null(),
    );
    if hwnd.is_null() {
        return;
    }
    POPUP.store(hwnd as usize, Relaxed);
    OPENED_AT.store(GetTickCount64(), Relaxed);
    SetTimer(hwnd, 1, 60, None);
    ShowWindow(hwnd, SW_SHOW);
    SetForegroundWindow(hwnd);
}

/// New readings arrived while the popup is open: resize if the device count changed, repaint.
pub fn refresh() {
    unsafe {
        let hwnd = POPUP.load(Relaxed) as HWND;
        if hwnd.is_null() {
            return;
        }
        let (x, y, w, h) = placement(super::visible().len());
        SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
        InvalidateRect(hwnd, null(), 0);
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_TIMER => {
            if OVERFLOW.load(Relaxed) {
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_ACTIVATE => {
            if (wp & 0xFFFF) as u32 == WA_INACTIVE {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_LBUTTONUP => {
            // the small x at the right of a row hides that device (re-enable it from the
            // right-click menu > Devices)
            let x = (lp & 0xFFFF) as i16 as i32;
            let y = ((lp >> 16) & 0xFFFF) as i16 as i32;
            let d = dpi();
            let mut rc: RECT = zeroed();
            GetClientRect(hwnd, &mut rc);
            if x >= rc.right - 36 * d / 96 && y >= 12 * d / 96 {
                let row = ((y - 12 * d / 96) / (48 * d / 96)) as usize;
                if let Some(dev) = super::visible().get(row) {
                    crate::settings::toggle_hidden(&dev.id);
                    super::apply_icon_now();
                    refresh();
                }
            }
            0
        }
        WM_KEYDOWN => {
            if wp == 0x1B {
                DestroyWindow(hwnd); // Esc
            }
            0
        }
        WM_DESTROY => {
            POPUP.store(0, Relaxed);
            CLOSED_AT.store(GetTickCount64(), Relaxed);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

// ---- drawing ----

pub(super) unsafe fn fill(hdc: HDC, r: &RECT, color: u32) {
    let brush = CreateSolidBrush(color);
    FillRect(hdc, r, brush);
    DeleteObject(brush);
}

/// Draw into an off-screen bitmap and copy it over, so animated text does not flicker.
pub(super) unsafe fn paint_buffered(hwnd: HWND, draw: impl FnOnce(HDC, RECT)) {
    let mut ps: PAINTSTRUCT = zeroed();
    let screen = BeginPaint(hwnd, &mut ps);
    let mut rc: RECT = zeroed();
    GetClientRect(hwnd, &mut rc);
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    let mem = CreateCompatibleDC(screen);
    let bmp = CreateCompatibleBitmap(screen, w, h);
    let old = SelectObject(mem, bmp);
    draw(mem, rc);
    BitBlt(screen, 0, 0, w, h, mem, 0, 0, SRCCOPY);
    SelectObject(mem, old);
    DeleteObject(bmp);
    DeleteDC(mem);
    EndPaint(hwnd, &ps);
}

unsafe fn paint(hwnd: HWND) {
    paint_buffered(hwnd, |hdc, rc| paint_into(hdc, rc));
}

unsafe fn paint_into(hdc: HDC, rc: RECT) {
    OVERFLOW.store(false, Relaxed);
    let scroll_ms = GetTickCount64().saturating_sub(OPENED_AT.load(Relaxed));
    let d = dpi();
    let p = |v: i32| v * d / 96;
    let devs = super::visible();
    let all_hidden = devs.is_empty() && !super::devices().is_empty();

    fill(hdc, &rc, 0);
    let border = CreateSolidBrush(BORDER);
    FrameRect(hdc, &rc, border);
    DeleteObject(border);

    let face = wide("Segoe UI");
    let font = |weight: i32| {
        CreateFontW(
            -p(15),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            face.as_ptr(),
        )
    };
    let regular = font(400);
    let bold = font(700);
    let old_font = SelectObject(hdc, regular);
    SetBkMode(hdc, TRANSPARENT as i32);

    if devs.is_empty() {
        SetTextColor(hdc, DIM);
        let mut r = rc;
        let text = wide(if all_hidden {
            "All devices hidden. Right-click > Devices"
        } else {
            "No devices found"
        });
        DrawTextW(
            hdc,
            text.as_ptr(),
            -1,
            &mut r,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
    }

    for (i, dev) in devs.iter().enumerate() {
        let top = p(12) + i as i32 * p(48);
        let right = rc.right - p(36);
        draw_glyph(hdc, dev.kind, p(16), top + p(12), d);
        draw_row(hdc, dev, false, top, right, d, scroll_ms, regular, bold);
        draw_hide_x(hdc, rc.right - p(28), top + p(8), d);
    }

    if !devs.is_empty() {
        SetTextColor(hdc, DIM);
        let small = CreateFontW(-p(11), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
        SelectObject(hdc, small);
        let mut r = RECT {
            left: p(16),
            top: p(12) + devs.len() as i32 * p(48),
            right: rc.right - p(16),
            bottom: rc.bottom,
        };
        let hint = wide("x hides a device. Right-click > Devices to restore");
        DrawTextW(hdc, hint.as_ptr(), -1, &mut r, DT_LEFT | DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(hdc, regular);
        DeleteObject(small);
    }
    SelectObject(hdc, old_font);
    DeleteObject(regular);
    DeleteObject(bold);
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn draw_row(
    hdc: HDC,
    dev: &Device,
    hidden: bool,
    top: i32,
    right: i32,
    d: i32,
    scroll_ms: u64,
    regular: HFONT,
    bold: HFONT,
) {
    let p = |v: i32| v * d / 96;
    let text_x = p(52);

    // name
    SelectObject(hdc, regular);
    SetTextColor(hdc, if hidden { DIM } else { WHITE });
    let name = wide(&dev.name);
    let mut r = RECT {
        left: text_x,
        top: top + p(4),
        right: right - p(64),
        bottom: top + p(28),
    };
    let avail = r.right - r.left;
    let mut size: SIZE = zeroed();
    GetTextExtentPoint32W(hdc, name.as_ptr(), (name.len() - 1) as i32, &mut size);
    if size.cx <= avail {
        DrawTextW(hdc, name.as_ptr(), -1, &mut r, DT_LEFT | DT_SINGLELINE | DT_NOPREFIX);
    } else {
        // too long: glide the full name across (see marquee.rs)
        OVERFLOW.store(true, Relaxed);
        let shift = crate::marquee::offset(scroll_ms, size.cx - avail + p(4));
        let saved = SaveDC(hdc);
        IntersectClipRect(hdc, r.left, r.top, r.right, r.bottom);
        r.left -= shift;
        r.right = r.left + size.cx + p(8);
        DrawTextW(hdc, name.as_ptr(), -1, &mut r, DT_LEFT | DT_SINGLELINE | DT_NOPREFIX);
        RestoreDC(hdc, saved);
    }

    // percentage, right aligned
    SelectObject(hdc, bold);
    let dim = dev.stale || hidden;
    let color = if dim || dev.reading.is_none() {
        DIM
    } else {
        WHITE
    };
    SetTextColor(hdc, color);
    let label = match dev.reading {
        Some(r) => format!("{}%", r.percent),
        None => "--".to_string(),
    };
    let wl = wide(&label);
    let mut r = RECT {
        left: right - p(60),
        top: top + p(4),
        right,
        bottom: top + p(28),
    };
    DrawTextW(
        hdc,
        wl.as_ptr(),
        -1,
        &mut r,
        DT_RIGHT | DT_SINGLELINE | DT_NOPREFIX,
    );

    // charging bolt to the left of the percentage
    if matches!(dev.reading, Some(r) if r.charging) {
        let mut size: SIZE = zeroed();
        GetTextExtentPoint32W(hdc, wl.as_ptr(), (wl.len() - 1) as i32, &mut size);
        let bx = right - size.cx - p(16);
        let by = top + p(8);
        let pts = [(5, 0), (0, 7), (3, 7), (2, 13), (8, 5), (5, 5)].map(|(x, y)| POINT {
            x: bx + p(x),
            y: by + p(y),
        });
        let old_pen = SelectObject(hdc, GetStockObject(WHITE_PEN));
        let old_brush = SelectObject(hdc, GetStockObject(WHITE_BRUSH));
        Polygon(hdc, pts.as_ptr(), pts.len() as i32);
        SelectObject(hdc, old_pen);
        SelectObject(hdc, old_brush);
    }

    // battery bar
    let bar = RECT {
        left: text_x,
        top: top + p(32),
        right,
        bottom: top + p(35),
    };
    fill(hdc, &bar, TRACK);
    if let Some(r) = dev.reading {
        let width = (bar.right - bar.left) * r.percent as i32 / 100;
        let filled = RECT {
            right: bar.left + width,
            ..bar
        };
        fill(hdc, &filled, if dim { DIM } else { WHITE });
    }
}

/// The small x that hides a device (12x12 at 96 dpi).
unsafe fn draw_hide_x(hdc: HDC, x: i32, y: i32, d: i32) {
    let p = |v: i32| v * d / 96;
    let pen = CreatePen(PS_SOLID, (d / 72).max(1), DIM);
    let old = SelectObject(hdc, pen);
    MoveToEx(hdc, x + p(2), y + p(2), null_mut());
    LineTo(hdc, x + p(12), y + p(12));
    MoveToEx(hdc, x + p(12), y + p(2), null_mut());
    LineTo(hdc, x + p(2), y + p(12));
    SelectObject(hdc, old);
    DeleteObject(pen);
}

/// 24x24 (at 96 dpi) outline icons, drawn with a handful of GDI calls.
pub(super) unsafe fn draw_glyph(hdc: HDC, kind: Kind, x: i32, y: i32, d: i32) {
    let p = |v: i32| v * d / 96;
    let pen = CreatePen(PS_SOLID, (d / 72).max(1), WHITE);
    let old_pen = SelectObject(hdc, pen);
    let old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));
    let line = |x1: i32, y1: i32, x2: i32, y2: i32| {
        MoveToEx(hdc, x + p(x1), y + p(y1), null_mut());
        LineTo(hdc, x + p(x2), y + p(y2));
    };
    let boxed = |l: i32, t: i32, r: i32, b: i32, round: i32| {
        RoundRect(
            hdc,
            x + p(l),
            y + p(t),
            x + p(r),
            y + p(b),
            p(round),
            p(round),
        );
    };
    let dot = |cx: i32, cy: i32| {
        let r = RECT {
            left: x + p(cx),
            top: y + p(cy),
            right: x + p(cx) + p(2).max(2),
            bottom: y + p(cy) + p(2).max(2),
        };
        FillRect(hdc, &r, GetStockObject(WHITE_BRUSH) as HBRUSH);
    };

    match kind {
        Kind::Mouse => {
            boxed(6, 1, 18, 23, 12);
            line(12, 1, 12, 10);
            line(6, 10, 18, 10);
        }
        Kind::Keyboard => {
            boxed(1, 6, 23, 18, 3);
            for i in 0..4 {
                dot(5 + 4 * i, 9);
            }
            for i in 0..3 {
                dot(7 + 4 * i, 12);
            }
            line(7, 15, 17, 15);
        }
        Kind::Headset => {
            Arc(
                hdc,
                x + p(3),
                y + p(2),
                x + p(21),
                y + p(20),
                x + p(21),
                y + p(11),
                x + p(3),
                y + p(11),
            );
            boxed(1, 11, 7, 20, 2);
            boxed(17, 11, 23, 20, 2);
        }
        Kind::Phone => {
            boxed(7, 1, 17, 23, 3);
            line(10, 19, 14, 19);
        }
        Kind::Tablet => {
            boxed(3, 3, 21, 21, 3);
            dot(11, 17);
        }
        Kind::Other => {
            Ellipse(hdc, x + p(4), y + p(4), x + p(20), y + p(20));
            dot(11, 11);
        }
    }

    SelectObject(hdc, old_pen);
    SelectObject(hdc, old_brush);
    DeleteObject(pen);
}
