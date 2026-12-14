//! Tray icon, right-click menu and the polling timer. All of this runs on one UI thread;
//! the only other thread is a short-lived worker that talks to the devices.

mod popup;
mod sys;
mod toast;

pub(crate) use sys::{autostart_command, autostart_enabled, reg_get, reg_set, set_autostart_path};

use crate::battery::{self, Device};
use crate::icon;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};
use sys::wide;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_SYSTEM_AWARE,
};
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_READING: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
const ID_REFRESH: usize = 1;
const ID_AUTOSTART: usize = 2;
const ID_QUIT: usize = 3;
const ID_ALERTS: usize = 4;
const ID_PROBE: usize = 5;
/// Batteries drain slowly, so once a minute is plenty.
const POLL_MS: u32 = 60_000;

static DEVICES: Mutex<Vec<Device>> = Mutex::new(Vec::new());
static MAIN: AtomicUsize = AtomicUsize::new(0);
static BUSY: AtomicBool = AtomicBool::new(false);
static WANT: AtomicBool = AtomicBool::new(false);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static ICON: AtomicUsize = AtomicUsize::new(0);
static ALERTS: Mutex<crate::alerts::Tracker> = Mutex::new(crate::alerts::Tracker::new());
static ADDED: AtomicBool = AtomicBool::new(false);
/// What the tray currently shows, so an unchanged reading costs nothing.
type Shown = (Option<u8>, bool, bool, String);
static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn main_hwnd() -> HWND {
    MAIN.load(Relaxed) as HWND
}

pub(crate) fn devices() -> Vec<Device> {
    lock(&DEVICES).clone()
}

/// Read the devices on a worker thread, then tell the UI thread to redraw. A request that
/// arrives while a scan is running is not lost: the worker scans again before it stops.
pub(crate) fn refresh() {
    WANT.store(true, Relaxed);
    if BUSY.swap(true, Relaxed) {
        return;
    }
    std::thread::spawn(|| loop {
        while WANT.swap(false, Relaxed) {
            let found = battery::scan_all();
            {
                let mut all = lock(&DEVICES);
                let merged = battery::merge(&all, found);
                *all = merged;
            }
            unsafe { PostMessageW(main_hwnd(), WM_READING, 0, 0) };
        }
        BUSY.store(false, Relaxed);
        // a request may have slipped in just before BUSY was cleared
        if !WANT.load(Relaxed) || BUSY.swap(true, Relaxed) {
            break;
        }
    });
}

pub fn run() {
    if crate::install::upgrade_if_needed() {
        return;
    }
    unsafe {
        // Crisp text and glyphs on scaled displays (the popup scales itself by dpi).
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);

        let once = wide("Local\\tinybat-single-instance");
        CreateMutexW(null(), 0, once.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }

        TASKBAR_CREATED.store(
            RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            Relaxed,
        );

        let inst = GetModuleHandleW(null());
        let class = wide("TinyBatTray");
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: inst,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);
        popup::register(inst);
        toast::register(inst);
        crate::settings::load();

        // A normal (never shown) window, not a message-only one: message-only windows
        // do not receive the TaskbarCreated and theme-change broadcasts.
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            inst,
            null(),
        );
        if hwnd.is_null() {
            return;
        }
        MAIN.store(hwnd as usize, Relaxed);

        apply_icon(true);
        // the headset reader calls this when it hears something new
        crate::g522::set_on_change(refresh);
        refresh();
        SetTimer(hwnd, 1, POLL_MS, None);

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_READING => {
            apply_icon(false);
            popup::refresh();
            check_alerts();
            0
        }
        WM_TIMER => {
            refresh();
            0
        }
        WM_TRAY => {
            match (lp as u32) & 0xFFFF {
                WM_LBUTTONUP => popup::toggle(),
                WM_RBUTTONUP => show_menu(hwnd),
                _ => {}
            }
            0
        }
        WM_SETTINGCHANGE => {
            apply_icon(false); // light/dark taskbar may have changed
            0
        }
        WM_CLOSE => {
            // an updated copy asks the old one to leave
            notify(NIM_DELETE, null_mut(), "");
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        m if m != 0 && m == TASKBAR_CREATED.load(Relaxed) => {
            apply_icon(true); // Explorer restarted: put the icon back
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

// ---- tray icon ----

unsafe fn notify(op: u32, icon: HICON, tip: &str) -> bool {
    let mut n: NOTIFYICONDATAW = zeroed();
    n.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    n.hWnd = main_hwnd();
    n.uID = 1;
    n.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    n.uCallbackMessage = WM_TRAY;
    n.hIcon = icon;
    for (slot, unit) in n.szTip.iter_mut().take(127).zip(tip.encode_utf16()) {
        *slot = unit;
    }
    Shell_NotifyIconW(op, &n) != 0
}

fn tooltip(devs: &[Device]) -> String {
    if devs.is_empty() {
        return "tinybat: no devices shown".into();
    }
    devs.iter()
        .map(|d| match d.reading {
            Some(r) => format!(
                "{}  {}%{}{}",
                d.name,
                r.percent,
                if r.charging { " +" } else { "" },
                if d.stale { " (last seen)" } else { "" }
            ),
            None => format!("{}  --", d.name),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Turn the rendered pixels into an HICON.
unsafe fn make_icon(px: &icon::Pixels) -> HICON {
    let mut bmi: BITMAPINFO = zeroed();
    bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = icon::SIZE as i32;
    bmi.bmiHeader.biHeight = -(icon::SIZE as i32); // top-down
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;

    let mut bits: *mut core::ffi::c_void = null_mut();
    let color = CreateDIBSection(null_mut(), &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if color.is_null() || bits.is_null() {
        return null_mut();
    }
    core::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u32, px.len());

    let mask = CreateBitmap(icon::SIZE as i32, icon::SIZE as i32, 1, 1, null());
    let info = ICONINFO {
        fIcon: 1,
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask,
        hbmColor: color,
    };
    let icon = CreateIconIndirect(&info);
    DeleteObject(mask);
    DeleteObject(color);
    icon
}

/// Draw the lowest battery into the tray. Does nothing if what is shown would not change.
pub(crate) fn apply_icon_now() {
    unsafe { apply_icon(false) }
}

/// Devices the user has not hidden.
fn visible() -> Vec<Device> {
    let mut v = devices();
    v.retain(|d| !crate::settings::is_hidden(&d.id));
    v
}

fn check_alerts() {
    if !crate::settings::alerts_on() {
        return;
    }
    let devs = visible();
    let due: Vec<Device> = lock(&ALERTS).check(&devs).into_iter().cloned().collect();
    toast::show(due);
}

unsafe fn apply_icon(force: bool) {
    let devs = visible();
    let (pct, charging) = battery::lowest(&devs)
        .and_then(|d| d.reading)
        .map(|r| (Some(r.percent), r.charging))
        .unwrap_or((None, false));
    let light = sys::taskbar_is_light();
    let tip = tooltip(&devs);
    let key = (pct, charging, light, tip.clone());

    if !force && ADDED.load(Relaxed) && lock(&SHOWN).as_ref() == Some(&key) {
        return;
    }

    let new_icon = make_icon(&icon::render(pct, charging, light));
    if new_icon.is_null() {
        return;
    }
    let add = force || !ADDED.load(Relaxed);
    let ok = if add {
        notify(NIM_ADD, new_icon, &tip)
    } else {
        notify(NIM_MODIFY, new_icon, &tip) || notify(NIM_ADD, new_icon, &tip)
    };
    ADDED.store(ok, Relaxed);
    if ok {
        *lock(&SHOWN) = Some(key);
        let old = ICON.swap(new_icon as usize, Relaxed);
        if old != 0 {
            DestroyIcon(old as HICON);
        }
    } else {
        DestroyIcon(new_icon);
    }
}

// ---- right-click menu ----

unsafe fn show_menu(hwnd: HWND) {
    let menu = CreatePopupMenu();
    let on = sys::autostart_enabled();
    let alerts = crate::settings::alerts_on();
    AppendMenuW(menu, MF_STRING, ID_REFRESH, wide("Refresh").as_ptr());
    AppendMenuW(
        menu,
        MF_STRING | if on { MF_CHECKED } else { 0 },
        ID_AUTOSTART,
        wide("Start with Windows").as_ptr(),
    );
    AppendMenuW(
        menu,
        MF_STRING | if alerts { MF_CHECKED } else { 0 },
        ID_ALERTS,
        wide("Low battery alerts").as_ptr(),
    );
    AppendMenuW(menu, MF_STRING, ID_PROBE, wide("Run device probe...").as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, ID_QUIT, wide("Quit").as_ptr());

    let mut pt: POINT = zeroed();
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd); // otherwise the menu will not close when clicking elsewhere
    let cmd = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_NONOTIFY | TPM_BOTTOMALIGN | TPM_RIGHTALIGN,
        pt.x,
        pt.y,
        0,
        hwnd,
        null(),
    );
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);

    match cmd as usize {
        ID_REFRESH => refresh(),
        ID_AUTOSTART => sys::set_autostart(!on),
        ID_ALERTS => crate::settings::set_alerts(!alerts),
        ID_PROBE => crate::probe::run_in_app(),
        ID_QUIT => {
            notify(NIM_DELETE, null_mut(), "");
            DestroyWindow(hwnd);
        }
        _ => {}
    }
}
