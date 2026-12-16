#![cfg_attr(windows, windows_subsystem = "windows")]
#![cfg_attr(not(windows), allow(dead_code))]

mod alerts;
mod battery;
mod btbatt;
mod g522;
mod headsets;
mod hidpp;
mod logitech;
mod face;
mod gauge;
mod icon;
mod install;
mod marquee;
mod names;
#[cfg(windows)]
mod probe;
mod pulsar;
mod razer;
mod settings;
#[cfg(windows)]
mod ui;

#[cfg(windows)]
fn main() {
    match std::env::args().nth(1).as_deref() {
        None | Some("--tray") => ui::run(),
        Some("--once") => cli(false),
        Some("--watch") => cli(true),
        Some("--probe") => probe::run(),
        _ => {
            use std::io::Write;
            let _ = writeln!(
                console(),
                "usage: tinybat [--tray | --once | --watch | --probe]"
            );
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("tinybat only runs on Windows.");
}

/// The exe is a GUI-subsystem program (no console window for the tray), so the
/// command-line modes attach to the parent terminal by hand.
#[cfg(windows)]
fn console() -> Box<dyn std::io::Write> {
    use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    match std::fs::OpenOptions::new().write(true).open("CONOUT$") {
        Ok(f) => Box::new(f),
        Err(_) => Box::new(std::io::sink()),
    }
}

/// `--once` prints the readings and exits, `--watch` repeats every minute.
#[cfg(windows)]
fn cli(watch: bool) {
    use std::io::Write;
    let mut out = console();
    let mut devices = Vec::new();
    loop {
        let mut found = battery::scan_all();
        // The headset is read by listening, so give it a few seconds to speak.
        if found.iter().any(|d| d.reading.is_none()) {
            std::thread::sleep(std::time::Duration::from_secs(5));
            found = battery::scan_all();
        }
        devices = battery::merge(&devices, found);
        if devices.is_empty() {
            let _ = writeln!(out, "no supported devices found");
        }
        for d in &devices {
            let _ = match d.reading {
                Some(r) if d.stale => writeln!(out, "{} [{}]: {r}  (last seen)", d.name, d.id),
                Some(r) => writeln!(out, "{} [{}]: {r}", d.name, d.id),
                None => writeln!(
                    out,
                    "{} [{}]: no reading (asleep, or the vendor software is holding it?)",
                    d.name, d.id
                ),
            };
        }
        if !watch {
            return;
        }
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}
