//! Low-battery notice: the same black card as the popup, shown bottom-right for a few
//! seconds without stealing focus. Click it to dismiss.

use super::popup::{draw_glyph, draw_row, fill, paint_buffered, BORDER};
use super::sys::{dpi, wide};
use crate::battery::Device;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use std::sync::Mutex;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "TinyBatToast";
const SHOW_MS: u32 = 8000;
static TOAST: AtomicUsize = AtomicUsize::new(0);
static SHOWN_AT: AtomicU64 = AtomicU64::new(0);
static ITEMS: Mutex<Vec<Device>> = Mutex::new(Vec::new());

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

/// Show (or update) the notice for these devices.
pub fn show(devs: Vec<Device>) {
    if devs.is_empty() {
        return;
    }
    let devs: Vec<Device> = devs.into_iter().take(3).collect();
    let n = devs.len() as i32;
    *ITEMS.lock().unwrap_or_else(|e| e.into_inner()) = devs;
    unsafe {
        let d = dpi();
        let (w, h) = (260 * d / 96, (24 + 48 * n) * d / 96);
        let mut area: RECT = zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut area as *mut RECT as *mut _, 0);
        let m = 12 * d / 96;
        let (x, y) = (area.right - w - m, area.bottom - h - m);

        let mut hwnd = TOAST.load(Relaxed) as HWND;
        if hwnd.is_null() {
            let class = wide(CLASS);
            hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                class.as_ptr(),
                null(),
                WS_POPUP,
                x,
                y,
                w,
                h,
                null_mut(),
                null_mut(),
                windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null()),
                null(),
            );
            if hwnd.is_null() {
                return;
            }
            TOAST.store(hwnd as usize, Relaxed);
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        } else {
            SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
            InvalidateRect(hwnd, null(), 0);
        }
        SHOWN_AT.store(GetTickCount64(), Relaxed);
        SetTimer(hwnd, 1, SHOW_MS, None);
        SetTimer(hwnd, 2, 60, None); // name scrolling
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_TIMER if wp == 2 => {
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_LBUTTONUP | WM_TIMER => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            TOAST.store(0, Relaxed);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn paint(hwnd: HWND) {
    paint_buffered(hwnd, |hdc, rc| paint_into(hdc, rc));
}

unsafe fn paint_into(hdc: HDC, rc: RECT) {
    let scroll_ms = GetTickCount64().saturating_sub(SHOWN_AT.load(Relaxed));
    let d = dpi();
    let p = |v: i32| v * d / 96;

    fill(hdc, &rc, 0);
    let border = CreateSolidBrush(BORDER);
    FrameRect(hdc, &rc, border);
    DeleteObject(border);

    let face = wide("Segoe UI");
    let font = |weight: i32| CreateFontW(-p(15), 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
    let (regular, bold) = (font(400), font(700));
    let old = SelectObject(hdc, regular);
    SetBkMode(hdc, TRANSPARENT as i32);

    let items = ITEMS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for (i, dev) in items.iter().enumerate() {
        let top = p(12) + i as i32 * p(48);
        draw_glyph(hdc, dev.kind, p(16), top + p(12), d);
        draw_row(hdc, dev, false, top, rc.right - p(16), d, scroll_ms, regular, bold);
    }
    SelectObject(hdc, old);
    DeleteObject(regular);
    DeleteObject(bold);
}
