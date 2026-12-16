//! Tray icon, right-click menu and the polling timer. All of this runs on one UI thread;
//! the only other thread is a short-lived worker that talks to the devices.

mod bar;
mod popup;
mod sys;
mod toast;

pub(crate) use sys::{
    autostart_command, autostart_enabled, reg_get, reg_set, set_autostart_path,
    taskbar_is_light,
};

use crate::battery::{self, Device, Kind};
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
const ID_STYLE_PICTURE: usize = 10;
const ID_STYLE_NUMBER: usize = 11;
const ID_STYLE_FLIP: usize = 12;
const ID_MODE_BAR: usize = 20;
const ID_MODE_ICONS: usize = 21;
const ID_THEME_DARK: usize = 22;
const ID_THEME_LIGHT: usize = 23;
const ID_ABOUT: usize = 14;
const ID_DEV_BASE: usize = 100;
/// Batteries drain slowly, so once a minute is plenty.
const POLL_MS: u32 = 60_000;

static DEVICES: Mutex<Vec<Device>> = Mutex::new(Vec::new());
static MAIN: AtomicUsize = AtomicUsize::new(0);
static BUSY: AtomicBool = AtomicBool::new(false);
static WANT: AtomicBool = AtomicBool::new(false);
/// Flip style: false = picture face, true = number face.
static PHASE: AtomicBool = AtomicBool::new(false);
const FLIP_MS: u32 = 3000;
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static ALERTS: Mutex<crate::alerts::Tracker> = Mutex::new(crate::alerts::Tracker::new());
/// What the tray currently shows, so an unchanged reading costs nothing.
/// One tray icon per shown device (ids 1..=MAX_ICONS), with what it currently displays.
struct Slot {
    kind: Kind,
    pct: Option<u8>,
    charging: bool,
    light: bool,
    number: bool,
    size: usize,
    tip: String,
    icon: usize,
}
static SLOTS: Mutex<Vec<Slot>> = Mutex::new(Vec::new());
const MAX_ICONS: usize = 8;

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
        bar::register(inst);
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
        SetTimer(hwnd, 2, FLIP_MS, None);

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
            if wp == 2 {
                if crate::settings::style() == crate::settings::Style::Flip {
                    PHASE.fetch_xor(true, Relaxed);
                    apply_icon(false);
                }
                return 0;
            }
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
        WM_DISPLAYCHANGE => {
            apply_icon(false);
            0
        }
        WM_SETTINGCHANGE => {
            apply_icon(false); // light/dark taskbar may have changed
            0
        }
        WM_CLOSE => {
            // an updated copy asks the old one to leave
            remove_all_icons();
            bar::hide();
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

unsafe fn notify(id: u32, op: u32, icon: HICON, tip: &str) -> bool {
    let mut n: NOTIFYICONDATAW = zeroed();
    n.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    n.hWnd = main_hwnd();
    n.uID = id;
    n.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    n.uCallbackMessage = WM_TRAY;
    n.hIcon = icon;
    for (slot, unit) in n.szTip.iter_mut().take(127).zip(tip.encode_utf16()) {
        *slot = unit;
    }
    Shell_NotifyIconW(op, &n) != 0
}

fn tooltip(d: &Device) -> String {
    match d.reading {
        Some(r) => format!(
            "{}  {}%{}{}",
            d.name,
            r.percent,
            if r.charging { " (charging)" } else { "" },
            if d.stale { " (last seen)" } else { "" }
        ),
        None => format!("{}  --", d.name),
    }
}

/// Turn the rendered pixels into an HICON.
unsafe fn make_icon(px: &[u32], size: usize) -> HICON {
    let mut bmi: BITMAPINFO = zeroed();
    bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = size as i32;
    bmi.bmiHeader.biHeight = -(size as i32); // top-down
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;

    let mut bits: *mut core::ffi::c_void = null_mut();
    let color = CreateDIBSection(null_mut(), &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if color.is_null() || bits.is_null() {
        return null_mut();
    }
    core::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u32, px.len());

    let mask = CreateBitmap(size as i32, size as i32, 1, 1, null());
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

/// Show one icon per shown device (device type + percentage). Only icons whose content
/// changed are touched. `force` re-adds everything (Explorer restarted).
unsafe fn apply_icon(force: bool) {
    use crate::settings::Style;
    let mut devs = visible();
    devs.sort_by(|a, b| a.id.cmp(&b.id));
    devs.truncate(MAX_ICONS);
    let light = sys::taskbar_is_light();
    let number = match crate::settings::style() {
        Style::Picture => false,
        Style::Number => true,
        Style::Flip => PHASE.load(Relaxed),
    };
    let size = (GetSystemMetrics(SM_CXSMICON).clamp(16, 64)) as usize;

    // Bar mode: the bar (inside the taskbar) shows every device and one small tray icon (the
    // lowest battery) stays as the app's anchor. If the bar cannot be placed (for example
    // a vertical taskbar) or is switched off, every device gets its own tray icon.
    let in_bar = if crate::settings::bar_mode() {
        bar::update(&devs)
    } else {
        bar::hide();
        false
    };
    let tray_devs: Vec<&Device> = if in_bar {
        battery::lowest(&devs).or(devs.first()).into_iter().collect()
    } else {
        devs.iter().collect()
    };
    let mut want: Vec<(Kind, Option<u8>, bool, String)> = tray_devs
        .iter()
        .map(|d| {
            let r = d.reading;
            let tip = if in_bar {
                devs.iter().map(tooltip).collect::<Vec<_>>().join("\n")
            } else {
                tooltip(d)
            };
            (d.kind, r.map(|r| r.percent), r.is_some_and(|r| r.charging), tip)
        })
        .collect();
    if want.is_empty() {
        want.push((Kind::Other, None, false, "tinybat: no devices shown".into()));
    }

    let mut slots = lock(&SLOTS);
    if force {
        slots.clear(); // Explorer lost them all: add again from scratch
    }
    for (i, (kind, pct, charging, tip)) in want.iter().enumerate() {
        let id = i as u32 + 1;
        let exists = i < slots.len();
        if exists {
            let s = &slots[i];
            if s.kind == *kind && s.pct == *pct && s.charging == *charging && s.light == light
                && s.number == number && s.size == size && s.tip == *tip {
                continue;
            }
        }
        let icon = if number {
            make_icon(&icon::render(*pct, *charging, light), icon::SIZE)
        } else {
            make_icon(&crate::gauge::render(*kind, *pct, *charging, light, size), size)
        };
        if icon.is_null() {
            continue;
        }
        let ok = if exists {
            notify(id, NIM_MODIFY, icon, tip) || notify(id, NIM_ADD, icon, tip)
        } else {
            notify(id, NIM_ADD, icon, tip)
        };
        if !ok {
            DestroyIcon(icon);
            continue;
        }
        let slot = Slot { kind: *kind, pct: *pct, charging: *charging, light, number, size, tip: tip.clone(), icon: icon as usize };
        if exists {
            let old = std::mem::replace(&mut slots[i], slot);
            DestroyIcon(old.icon as HICON);
        } else {
            slots.push(slot);
        }
    }
    // devices that were hidden or unplugged: remove their icons
    while slots.len() > want.len() {
        if let Some(old) = slots.pop() {
            notify(slots.len() as u32 + 1, NIM_DELETE, null_mut(), "");
            DestroyIcon(old.icon as HICON);
        }
    }
}

/// Remove every tray icon (on exit).
unsafe fn remove_all_icons() {
    let mut slots = lock(&SLOTS);
    while let Some(old) = slots.pop() {
        notify(slots.len() as u32 + 1, NIM_DELETE, null_mut(), "");
        DestroyIcon(old.icon as HICON);
    }
}

// ---- right-click menu ----

unsafe fn show_menu(hwnd: HWND) {
    let menu = CreatePopupMenu();
    let on = sys::autostart_enabled();
    let alerts = crate::settings::alerts_on();
    let style = crate::settings::style();
    let check = |c: bool| if c { MF_CHECKED } else { 0 };
    AppendMenuW(menu, MF_STRING, ID_REFRESH, wide("Refresh").as_ptr());

    // Devices: the main place to show or hide a device
    let mut all = devices();
    all.sort_by_key(|d| d.name.to_lowercase());
    let devmenu = CreatePopupMenu();
    if all.is_empty() {
        AppendMenuW(devmenu, MF_STRING | MF_GRAYED, 0, wide("No devices found").as_ptr());
    }
    for (i, d) in all.iter().enumerate() {
        let shown = !crate::settings::is_hidden(&d.id);
        let text = match d.reading {
            Some(r) => format!("{}  {}%", d.name, r.percent),
            None => d.name.clone(),
        };
        AppendMenuW(devmenu, MF_STRING | check(shown), ID_DEV_BASE + i, wide(&text).as_ptr());
    }
    AppendMenuW(menu, MF_POPUP, devmenu as usize, wide("Devices").as_ptr());

    let display = CreatePopupMenu();
    use crate::settings::Style;
    let (bar_mode, bar_light) = (crate::settings::bar_mode(), crate::settings::bar_light());
    AppendMenuW(display, MF_STRING | check(bar_mode), ID_MODE_BAR, wide("Bar in the taskbar").as_ptr());
    AppendMenuW(display, MF_STRING | check(!bar_mode), ID_MODE_ICONS, wide("Tray icons").as_ptr());
    AppendMenuW(display, MF_SEPARATOR, 0, null());
    AppendMenuW(display, MF_STRING | check(!bar_light), ID_THEME_DARK, wide("Bar theme: Dark").as_ptr());
    AppendMenuW(display, MF_STRING | check(bar_light), ID_THEME_LIGHT, wide("Bar theme: Light").as_ptr());
    AppendMenuW(display, MF_SEPARATOR, 0, null());
    AppendMenuW(display, MF_STRING | check(style == Style::Flip), ID_STYLE_FLIP, wide("Tray icons: picture and number").as_ptr());
    AppendMenuW(display, MF_STRING | check(style == Style::Picture), ID_STYLE_PICTURE, wide("Tray icons: picture only").as_ptr());
    AppendMenuW(display, MF_STRING | check(style == Style::Number), ID_STYLE_NUMBER, wide("Tray icons: number only").as_ptr());
    AppendMenuW(menu, MF_POPUP, display as usize, wide("Display").as_ptr());

    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING | check(on), ID_AUTOSTART, wide("Start with Windows").as_ptr());
    AppendMenuW(menu, MF_STRING | check(alerts), ID_ALERTS, wide("Low battery alerts").as_ptr());
    AppendMenuW(menu, MF_STRING, ID_PROBE, wide("Run device probe...").as_ptr());
    AppendMenuW(menu, MF_STRING, ID_ABOUT, wide("About tinybat").as_ptr());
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
    DestroyMenu(menu); // also destroys the submenus

    let cmd = cmd as usize;
    if cmd >= ID_DEV_BASE {
        if let Some(d) = all.get(cmd - ID_DEV_BASE) {
            crate::settings::toggle_hidden(&d.id);
            apply_icon(false);
            popup::refresh();
        }
        return;
    }
    match cmd {
        ID_REFRESH => refresh(),
        ID_AUTOSTART => sys::set_autostart(!on),
        ID_ALERTS => crate::settings::set_alerts(!alerts),
        ID_STYLE_PICTURE | ID_STYLE_NUMBER | ID_STYLE_FLIP => {
            use crate::settings::Style;
            crate::settings::set_style(match cmd {
                ID_STYLE_PICTURE => Style::Picture,
                ID_STYLE_NUMBER => Style::Number,
                _ => Style::Flip,
            });
            apply_icon(false);
        }
        ID_MODE_BAR | ID_MODE_ICONS => {
            crate::settings::set_bar_mode(cmd == ID_MODE_BAR);
            apply_icon(false);
        }
        ID_THEME_DARK | ID_THEME_LIGHT => {
            crate::settings::set_bar_light(cmd == ID_THEME_LIGHT);
            apply_icon(false);
        }
        ID_ABOUT => about(hwnd),
        ID_PROBE => crate::probe::run_in_app(),
        ID_QUIT => {
            remove_all_icons();
            DestroyWindow(hwnd);
        }
        _ => {}
    }
}

/// Version and support info.
unsafe fn about(hwnd: HWND) {
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let text = format!(
        "tinybat {}\n\
         A tiny battery indicator for wireless devices.\n\n\
         Devices found right now: {}\n\n\
         Supported\n\
         - Pulsar wireless mice (tested)\n\
         - Logitech G522 LIGHTSPEED headset (tested)\n\
         - Logitech mice and keyboards via HID++ (untested)\n\
         - Razer wireless mice (untested)\n\
         - HyperX Cloud Alpha Wireless / Cloud II Wireless, Moondrop GM01 Pro (untested)\n\
         - Any Bluetooth device that reports a battery to Windows\n\n\
         Installed at: {}\n\
         Settings: HKCU\\Software\\tinybat   Names: tinybat.ini next to the exe\n\n\
         MIT license. github.com/Haqeeqatsm/tinybat",
        env!("CARGO_PKG_VERSION"),
        devices().len(),
        exe
    );
    MessageBoxW(
        hwnd,
        wide(&text).as_ptr(),
        wide("About tinybat").as_ptr(),
        MB_OK | MB_ICONINFORMATION,
    );
}
