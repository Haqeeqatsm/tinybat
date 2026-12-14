//! Logitech G522 LIGHTSPEED headset battery, read passively: tinybat only listens, it
//! never sends anything to the headset.
//!
//! The dongle's vendor interface (usage page 0xFFA0) pushes 64-byte frames. The layout
//! below comes from a capture of a real G522, and matches the Linux driver for the
//! PRO X 2 headset (same channel; that one uses report ID 0x51 and has no 0x23 byte):
//!
//!   power frame    50 23 05 00 03 00 00 <on>         on = 1 once the headset is switched on
//!   battery frame  50 23 0b 00 03 10 00 06 00 05 <x> <y> <z> <w> ...
//!
//! Not fully verified: in the capture the headset was at 30% and the bytes were y = 29,
//! z = 30, so z is taken as the percentage (`PERCENT_AT`). The charging byte (`w`) is
//! taken from the PRO X 2 driver, where 0x02 means charging.

use crate::battery::Reading;

pub const VENDOR_ID: u16 = 0x046D;
pub const USAGE_PAGE: u16 = 0xFFA0;
const REPORT_ID: u8 = 0x50;
const PERCENT_AT: usize = 12;
const CHARGING_AT: usize = 13;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Frame {
    Power(bool),
    Battery(Reading),
}

/// Decode one frame from the vendor interface. Everything else the headset says
/// (acknowledgements, EQ preset names, firmware info, ...) returns `None`.
pub fn parse_frame(f: &[u8]) -> Option<Frame> {
    if f.len() <= CHARGING_AT || f[0] != REPORT_ID || f[1] != 0x23 {
        return None;
    }
    match f[2] {
        0x05 if f[3] == 0 && f[4] == 0x03 && f[5] == 0 && f[6] == 0 && f[7] <= 1 => {
            Some(Frame::Power(f[7] == 1))
        }
        0x0b if f[3] == 0
            && f[4] == 0x03
            && f[5] == 0x10
            && f[7] == 0x06
            && f[9] == 0x05
            && f[PERCENT_AT] <= 100 =>
        {
            Some(Frame::Battery(Reading {
                percent: f[PERCENT_AT],
                charging: f[CHARGING_AT] == 0x02,
                millivolts: None,
            }))
        }
        _ => None,
    }
}

/// "G522 LIGHTSPEED - Wireless Mode" -> "G522 LIGHTSPEED"
fn clean_name(raw: Option<&str>) -> String {
    let base = raw.unwrap_or("").split(" - ").next().unwrap_or("").trim();
    if base.is_empty() {
        "G522 headset".to_string()
    } else {
        base.to_string()
    }
}

#[cfg(windows)]
mod hid {
    use super::*;
    use crate::battery::{Device, Kind};
    use hidapi::{DeviceInfo, HidApi, HidDevice};
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use std::sync::{Mutex, MutexGuard, OnceLock};

    #[derive(Clone, Copy, PartialEq, Eq)]
    struct State {
        on: Option<bool>,
        reading: Option<Reading>,
    }
    const EMPTY: State = State {
        on: None,
        reading: None,
    };

    static STATE: Mutex<State> = Mutex::new(EMPTY);
    static LISTENING: AtomicBool = AtomicBool::new(false);
    static STOP: AtomicBool = AtomicBool::new(false);
    static ON_CHANGE: OnceLock<fn()> = OnceLock::new();

    /// Called (from the listener thread) whenever the headset reports something new,
    /// so the tray can update right away instead of at the next minute.
    pub fn set_on_change(f: fn()) {
        let _ = ON_CHANGE.set(f);
    }

    fn state() -> MutexGuard<'static, State> {
        STATE.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn apply(frame: Frame) {
        let changed = {
            let mut st = state();
            let before = *st;
            match frame {
                Frame::Power(on) => st.on = Some(on),
                Frame::Battery(r) => st.reading = Some(r),
            }
            *st != before
        };
        if changed {
            if let Some(notify) = ON_CHANGE.get() {
                notify();
            }
        }
    }

    /// Blocks in `read_timeout`, so it costs no CPU while the headset is quiet.
    fn listen(dev: HidDevice) {
        let mut buf = [0u8; 64];
        while !STOP.load(Relaxed) {
            match dev.read_timeout(&mut buf, 5000) {
                Ok(0) => {}
                Ok(n) => {
                    if let Some(frame) = parse_frame(&buf[..n]) {
                        apply(frame);
                    }
                }
                Err(_) => break, // dongle unplugged
            }
        }
        *state() = EMPTY;
        LISTENING.store(false, Relaxed);
    }

    fn is_g522(i: &DeviceInfo) -> bool {
        i.vendor_id() == VENDOR_ID
            && i.usage_page() == USAGE_PAGE
            && i.product_string().is_some_and(|s| s.contains("G522"))
    }

    /// Called once a minute with the shared device list. Starts the listener the first
    /// time the dongle is seen, then just reports what the listener has heard.
    pub fn scan(api: &HidApi) -> Vec<Device> {
        let Some(info) = api.device_list().find(|i| is_g522(i)) else {
            if LISTENING.load(Relaxed) {
                STOP.store(true, Relaxed);
            }
            return Vec::new();
        };

        if !LISTENING.swap(true, Relaxed) {
            STOP.store(false, Relaxed);
            let started = info.open_device(api).ok().and_then(|dev| {
                std::thread::Builder::new()
                    .stack_size(128 * 1024)
                    .spawn(move || listen(dev))
                    .ok()
            });
            if started.is_none() {
                LISTENING.store(false, Relaxed);
            }
        }

        let st = *state();
        vec![Device {
            id: format!(
                "logitech:{:04x}:{:04x}",
                info.vendor_id(),
                info.product_id()
            ),
            name: clean_name(info.product_string()),
            kind: Kind::Headset,
            reading: st.reading,
            // switched off: what we show is the last value it reported
            stale: st.on == Some(false),
        }]
    }
}

#[cfg(windows)]
pub use hid::{scan, set_on_change};

#[cfg(test)]
mod tests {
    use super::*;

    /// A 64-byte frame, zero padded like the real ones.
    fn frame(bytes: &[u8]) -> Vec<u8> {
        let mut v = bytes.to_vec();
        v.resize(64, 0);
        v
    }

    // The frames below are copied from a real G522 capture.

    #[test]
    fn power_frames_follow_the_headset_switch() {
        let off = frame(&[0x50, 0x23, 0x05, 0x00, 0x03, 0x00, 0x00, 0x00]);
        let on = frame(&[0x50, 0x23, 0x05, 0x00, 0x03, 0x00, 0x00, 0x01]);
        assert_eq!(parse_frame(&off), Some(Frame::Power(false)));
        assert_eq!(parse_frame(&on), Some(Frame::Power(true)));
    }

    #[test]
    fn battery_frame_from_the_capture_reads_30_percent() {
        let f = frame(&[
            0x50, 0x23, 0x0b, 0x00, 0x03, 0x10, 0x00, 0x06, 0x00, 0x05, 0x0f, 0x1d, 0x1e,
        ]);
        let Some(Frame::Battery(r)) = parse_frame(&f) else {
            panic!("not recognised as a battery frame");
        };
        assert_eq!(r.percent, 30);
        assert!(!r.charging);
        assert_eq!(r.millivolts, None);
        // the same frame a moment later, with 0x0e in the byte before the levels
        let g = frame(&[
            0x50, 0x23, 0x0b, 0x00, 0x03, 0x10, 0x00, 0x06, 0x00, 0x05, 0x0e, 0x1d, 0x1e,
        ]);
        assert!(matches!(parse_frame(&g), Some(Frame::Battery(r)) if r.percent == 30));
    }

    #[test]
    fn charging_byte_is_read() {
        let f = frame(&[
            0x50, 0x23, 0x0b, 0x00, 0x03, 0x10, 0x00, 0x06, 0x00, 0x05, 0x0f, 0x1d, 0x1e, 0x02,
        ]);
        assert!(matches!(parse_frame(&f), Some(Frame::Battery(r)) if r.charging));
    }

    #[test]
    fn everything_else_the_headset_says_is_ignored() {
        let others: [&[u8]; 8] = [
            // acknowledgements, sent several times a second
            &[0x50, 0x23, 0x03, 0x00, 0x03, 0x1e, 0x00],
            &[0x50, 0x23, 0x03, 0x00, 0x03, 0x1f, 0x00],
            // the other 11-byte frame (different tag)
            &[
                0x50, 0x23, 0x0b, 0x00, 0x03, 0x10, 0x00, 0x06, 0x00, 0x0d, 0x2e, 0xe8, 0x09, 0x0a,
            ],
            // EQ preset name ("General & Music by GadgetryTech")
            &[
                0x50, 0x23, 0x28, 0x00, 0x03, 0x10, 0x00, 0x23, 0x00, 0x0f, 0x6e, 0x1f, 0x47, 0x65,
            ],
            // model name ("G522")
            &[
                0x50, 0x23, 0x0d, 0x00, 0x03, 0x10, 0x00, 0x08, 0x00, 0x16, 0x7e, 0x04, 0x47, 0x35,
            ],
            // other settings frames
            &[
                0x50, 0x23, 0x0a, 0x00, 0x03, 0x10, 0x00, 0x05, 0x00, 0x1b, 0x0e, 0xf4, 0x0f, 0x00,
            ],
            &[0x50, 0x23, 0x04, 0x00, 0x05, 0x10, 0x01, 0x00],
            &[
                0x50, 0x23, 0x08, 0x00, 0x03, 0x0f, 0x03, 0xe8, 0x00, 0x01, 0x01, 0x00,
            ],
        ];
        for o in others {
            assert_eq!(parse_frame(&frame(o)), None, "{o:02x?}");
        }
    }

    #[test]
    fn rejects_wrong_reports_nonsense_and_short_frames() {
        let good = [
            0x50, 0x23, 0x0b, 0x00, 0x03, 0x10, 0x00, 0x06, 0x00, 0x05, 0x0f, 0x1d, 0x1e,
        ];
        let mut other_id = frame(&good);
        other_id[0] = 0x51;
        assert_eq!(parse_frame(&other_id), None);
        let mut other_dev = frame(&good);
        other_dev[1] = 0x24;
        assert_eq!(parse_frame(&other_dev), None);
        let mut over = frame(&good);
        over[PERCENT_AT] = 101;
        assert_eq!(parse_frame(&over), None);
        let mut bad_power = frame(&[0x50, 0x23, 0x05, 0x00, 0x03, 0x00, 0x00, 0x07]);
        assert_eq!(parse_frame(&bad_power), None);
        bad_power[7] = 1;
        assert!(parse_frame(&bad_power).is_some());
        assert_eq!(parse_frame(&good[..10]), None);
        assert_eq!(parse_frame(&[]), None);
    }

    #[test]
    fn product_name_is_shortened() {
        assert_eq!(
            clean_name(Some("G522 LIGHTSPEED - Wireless Mode")),
            "G522 LIGHTSPEED"
        );
        assert_eq!(clean_name(Some("  G522 LIGHTSPEED ")), "G522 LIGHTSPEED");
        assert_eq!(clean_name(Some("")), "G522 headset");
        assert_eq!(clean_name(None), "G522 headset");
    }
}
