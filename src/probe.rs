//! `tinybat --probe`: finds out how a Logitech wireless headset reports its battery.
//!
//! It only ever *reads*: it lists the Logitech HID interfaces, asks the HID++ interfaces
//! standard read-only questions (which features exist, what is the battery state), then
//! listens passively while the person turns the headset off and on. Everything goes into
//! `tinybat-probe.txt` next to the exe. No serial numbers, no file paths, nothing personal.

use crate::hidpp::{self, Reply};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK};

const LOGITECH: u16 = 0x046D;
/// Usage pages that carry HID++. Only these get queries sent to them.
const HIDPP_PAGES: [u16; 2] = [0xFF43, 0xFF00];
const VENDOR_PAGE_MIN: u16 = 0xFF00;
const LISTEN_SECS: u64 = 15;
const MAX_PASSIVE_LINES: usize = 300;

const FEATURES: [(u16, &str); 7] = [
    (0x0001, "feature set"),
    (0x0003, "device firmware info"),
    (0x0005, "device name and type"),
    (0x1000, "battery level status"),
    (0x1001, "battery voltage"),
    (0x1004, "unified battery"),
    (0x1F20, "ADC measurement"),
];

macro_rules! say {
    ($log:expr, $($arg:tt)*) => {
        let _ = writeln!($log, $($arg)*);
    };
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn message(text: &str) {
    let (text, title) = (wide(text), wide("tinybat probe"));
    unsafe {
        MessageBoxW(
            null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

pub fn run() {
    run_inner();
}

/// Menu entry: run the probe next to the tray, on its own thread.
pub fn run_in_app() {
    static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if RUNNING.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    std::thread::spawn(|| {
        run_inner();
        RUNNING.store(false, std::sync::atomic::Ordering::Relaxed);
    });
}

/// Every HID interface of every vendor. Names and IDs only: no serial numbers or paths.
fn all_interfaces(api: &HidApi, log: &mut String) {
    let mut n = 0;
    say!(log, "\n== All HID interfaces (names and IDs only) ==");
    for i in api.device_list() {
        // plain keyboards/mice/consumer-control pages are not interesting
        if i.usage_page() == 0x0001 || (i.usage_page() == 0x000C && i.vendor_id() != 0x35D8) {
            continue;
        }
        n += 1;
        say!(
            log,
            "{:04x}:{:04x} if{} page {:04x} usage {:04x}  {} / {}",
            i.vendor_id(),
            i.product_id(),
            i.interface_number(),
            i.usage_page(),
            i.usage(),
            i.manufacturer_string().unwrap_or("?"),
            i.product_string().unwrap_or("?")
        );
    }
    say!(log, "({n} interfaces)");
}

/// What tinybat's own readers see right now.
fn readers(log: &mut String) {
    say!(log, "\n== What tinybat reads now ==");
    let devs = crate::battery::scan_all();
    if devs.is_empty() {
        say!(log, "(no devices)");
    }
    for d in devs {
        match d.reading {
            Some(r) => {
                say!(log, "{} [{}] {:?}: {r}", d.name, d.id, d.kind);
            }
            None => {
                say!(log, "{} [{}] {:?}: no reading", d.name, d.id, d.kind);
            }
        }
    }
}

fn run_inner() {
    message(
        "tinybat device probe\n\n\
         Make sure your wireless devices are ON and their dongles are plugged in.\n\n\
         This only reads from your devices and writes a text file (tinybat-probe.txt) \
         with device names, IDs and battery readings. Bluetooth device names can \
         contain your name, so look through the file before you send it.\n\n\
         Click OK to start. It takes about 30 seconds.",
    );

    let mut log = String::new();
    say!(log, "tinybat {} probe", env!("CARGO_PKG_VERSION"));

    // Creating the context already lists every HID device (once).
    let api = match HidApi::new() {
        Ok(a) => a,
        Err(e) => {
            say!(log, "could not start HID: {e}");
            return finish(&log);
        }
    };
    let infos: Vec<&DeviceInfo> = api
        .device_list()
        .filter(|i| i.vendor_id() == LOGITECH)
        .collect();

    readers(&mut log);
    all_interfaces(&api, &mut log);

    say!(log, "\n== Logitech HID interfaces ({}) ==", infos.len());
    for i in &infos {
        say!(
            log,
            "{:04x}:{:04x} if{} page {:04x} usage {:04x} rel {:04x}  {} / {}",
            i.vendor_id(),
            i.product_id(),
            i.interface_number(),
            i.usage_page(),
            i.usage(),
            i.release_number(),
            i.manufacturer_string().unwrap_or("?"),
            i.product_string().unwrap_or("?")
        );
    }

    say!(log, "\n== HID++ read-only queries ==");
    for i in infos
        .iter()
        .filter(|i| HIDPP_PAGES.contains(&i.usage_page()))
    {
        say!(
            log,
            "\n-- {:04x}:{:04x} if{} page {:04x} usage {:04x}",
            i.vendor_id(),
            i.product_id(),
            i.interface_number(),
            i.usage_page(),
            i.usage()
        );
        match i.open_device(&api) {
            Ok(dev) => hidpp_probe(&dev, &mut log),
            Err(e) => {
                say!(log, "  could not open: {e}");
            }
        }
    }

    message(
        "Step 2 of 2\n\n\
         If you have a wireless headset: click OK, then within 15 seconds turn the headset OFF and back ON \
         (or unplug and replug its USB charging cable).\n\n\
         tinybat will be listening for what it reports. (No headset? Just click OK.)",
    );
    say!(
        log,
        "\n== Passive listening ({LISTEN_SECS} s, headset toggled by the user) =="
    );
    listen(&api, &infos, &mut log);

    finish(&log);
}

fn finish(log: &str) {
    let path = save(log);
    // open Explorer with the file selected so it is easy to find and send
    let _ = std::process::Command::new("explorer")
        .arg(format!("/select,{}", path.display()))
        .spawn();
    message(&format!(
        "Done. Please send this file back:\n\n{}",
        path.display()
    ));
}

fn save(log: &str) -> PathBuf {
    let name = "tinybat-probe.txt";
    let beside_exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(name)));
    if let Some(p) = beside_exe {
        if std::fs::write(&p, log).is_ok() {
            return p;
        }
    }
    let p = std::env::temp_dir().join(name);
    let _ = std::fs::write(&p, log);
    p
}

// ---- HID++ queries ----

enum Outcome {
    Reply(Reply),
    Silent,
    WriteFailed,
}

enum Lookup {
    Found(hidpp::Feature),
    Missing,
    Error(u8),
    Silent,
    WriteFailed,
}

/// Send one request and wait up to 250 ms for the matching reply. Logs everything seen.
fn transact(
    dev: &HidDevice,
    req: &[u8],
    device: u8,
    feature_index: u8,
    function: u8,
    log: &mut String,
) -> Outcome {
    say!(log, "    tx {}", hidpp::hex(req));
    if let Err(e) = dev.write(req) {
        say!(log, "    write failed: {e}");
        return Outcome::WriteFailed;
    }
    let deadline = Instant::now() + Duration::from_millis(250);
    let mut buf = [0u8; 64];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Outcome::Silent;
        }
        match dev.read_timeout(&mut buf, left.as_millis().max(1) as i32) {
            Ok(n) if n > 0 => {
                say!(log, "    rx {}", hidpp::hex(&buf[..n]));
                if let Some(r) = hidpp::parse_reply(&buf[..n], device, feature_index, function) {
                    return Outcome::Reply(r);
                }
            }
            _ => return Outcome::Silent,
        }
    }
}

fn lookup(dev: &HidDevice, report: u8, index: u8, feature: u16, log: &mut String) -> Lookup {
    let req = hidpp::root_get_feature(report, index, feature);
    match transact(dev, &req, index, 0, 0, log) {
        Outcome::WriteFailed => Lookup::WriteFailed,
        Outcome::Silent => Lookup::Silent,
        Outcome::Reply(Reply::Error(code)) => Lookup::Error(code),
        Outcome::Reply(Reply::Ok(p)) => match hidpp::feature_from_params(&p) {
            Some(f) => Lookup::Found(f),
            None => Lookup::Missing,
        },
    }
}

fn read_battery_feature(
    dev: &HidDevice,
    report: u8,
    index: u8,
    feature_id: u16,
    feature_index: u8,
    log: &mut String,
) {
    let function = hidpp::battery_getter(feature_id);
    let req = hidpp::request(report, index, feature_index, function, &[]);
    match transact(dev, &req, index, feature_index, function, log) {
        Outcome::Reply(Reply::Ok(p)) => {
            say!(
                log,
                "    battery params: {}",
                hidpp::hex(&p[..p.len().min(8)])
            );
            if let Some(text) = hidpp::decode_battery(feature_id, &p) {
                say!(log, "    >>> {text}");
            }
        }
        Outcome::Reply(Reply::Error(code)) => {
            say!(log, "    battery query returned error {code:#04x}");
        }
        _ => {
            say!(log, "    battery query got no answer");
        }
    }
}

fn hidpp_probe(dev: &HidDevice, log: &mut String) {
    for &report in &[hidpp::LONG, hidpp::SHORT] {
        let mut write_failed = false;
        for &index in &[0xFFu8, 0x01, 0x00] {
            say!(log, "  report {report:#04x}, device index {index:#04x}");
            for (n, &(id, name)) in FEATURES.iter().enumerate() {
                let result = lookup(dev, report, index, id, log);
                if n == 0 {
                    match result {
                        Lookup::WriteFailed => {
                            say!(log, "  this interface does not accept that report size");
                            write_failed = true;
                            break;
                        }
                        Lookup::Silent => {
                            say!(log, "  no answer");
                            break;
                        }
                        _ => {}
                    }
                }
                match result {
                    Lookup::Found(f) => {
                        say!(
                            log,
                            "  feature {id:#06x} {name}: index {}, type {:#04x}, version {}",
                            f.index,
                            f.kind,
                            f.version
                        );
                        if matches!(id, 0x1000 | 0x1001 | 0x1004 | 0x1F20) {
                            read_battery_feature(dev, report, index, id, f.index, log);
                        }
                    }
                    Lookup::Missing => {
                        say!(log, "  feature {id:#06x} {name}: not supported");
                    }
                    Lookup::Error(code) => {
                        say!(log, "  feature {id:#06x} {name}: error {code:#04x}");
                    }
                    Lookup::Silent => {
                        say!(log, "  feature {id:#06x} {name}: no answer");
                    }
                    Lookup::WriteFailed => {}
                }
            }
            if write_failed {
                break;
            }
        }
    }
}

// ---- passive listening ----

fn listen(api: &HidApi, infos: &[&DeviceInfo], log: &mut String) {
    let mut devs: Vec<(String, HidDevice)> = Vec::new();
    for i in infos.iter().filter(|i| i.usage_page() >= VENDOR_PAGE_MIN) {
        let label = format!(
            "{:04x}:{:04x} if{} page {:04x} usage {:04x}",
            i.vendor_id(),
            i.product_id(),
            i.interface_number(),
            i.usage_page(),
            i.usage()
        );
        match i.open_device(api) {
            Ok(d) => devs.push((label, d)),
            Err(e) => {
                say!(log, "  could not open {label}: {e}");
            }
        }
    }
    if devs.is_empty() {
        say!(log, "  nothing to listen to");
        return;
    }
    let start = Instant::now();
    let end = start + Duration::from_secs(LISTEN_SECS);
    let mut lines = 0;
    let mut buf = [0u8; 64];
    while Instant::now() < end && lines < MAX_PASSIVE_LINES {
        for (label, d) in &devs {
            if let Ok(n) = d.read_timeout(&mut buf, 20) {
                if n > 0 {
                    say!(
                        log,
                        "  +{:.1}s {label}: {}",
                        start.elapsed().as_secs_f32(),
                        hidpp::hex(&buf[..n])
                    );
                    lines += 1;
                }
            }
        }
    }
    say!(log, "  ({lines} reports heard)");
}
