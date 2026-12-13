//! Pulsar 2.4 GHz dongle battery reader.
//!
//! The protocol is community reverse engineering, not an official spec:
//!   vendor interface, usage page 0xFF02, report ID 8
//!   command packet = [0x08, cmd, 0 ... 0, checksum]
//!   checksum       = (0x55 - sum(all previous bytes)) & 0xFF
//!   cmd 3 = host control, cmd 4 = battery
//!   reply          = [0]=report ID, [6]=percent, [7]=charging, [8..10]=millivolts (big endian)

use crate::battery::Reading;

pub const VENDOR_ID: u16 = 0x3710;
pub const USAGE_PAGE: u16 = 0xFF02;
const REPORT_ID: u8 = 0x08;
const CMD_HOST: u8 = 3;
const CMD_BATTERY: u8 = 4;
/// Total packet sizes to try, report ID included. Which one works depends on the device.
const PACKET_LENGTHS: [usize; 3] = [16, 17, 9];

fn checksum(bytes: &[u8]) -> u8 {
    let sum: u32 = bytes.iter().map(|&b| b as u32).sum();
    (0x55u32.wrapping_sub(sum) & 0xFF) as u8
}

fn make_packet(cmd: u8, total: usize) -> Vec<u8> {
    let mut p = vec![0u8; total];
    p[0] = REPORT_ID;
    p[1] = cmd;
    p[total - 1] = checksum(&p[..total - 1]);
    p
}

/// Decode and sanity-check a reply to the battery command.
fn parse_reply(r: &[u8]) -> Option<Reading> {
    if r.len() < 10 || r[0] != REPORT_ID {
        return None;
    }
    let mv = (r[8] as u16) << 8 | r[9] as u16;
    if r[6] > 100 || !(3000..=4500).contains(&mv) {
        return None;
    }
    Some(Reading {
        percent: r[6],
        charging: r[7] == 1,
        millivolts: Some(mv),
    })
}

/// Fallback: feature report `08 81 01 ...`, percent in byte 6, nothing else.
fn parse_feature(r: &[u8]) -> Option<Reading> {
    if r.len() < 7 || r[0] != REPORT_ID || r[6] > 100 {
        return None;
    }
    Some(Reading {
        percent: r[6],
        charging: false,
        millivolts: None,
    })
}

#[cfg(windows)]
mod hid {
    use super::*;
    use hidapi::{HidApi, HidDevice};
    use std::time::{Duration, Instant};

    /// Read and throw away anything the device has queued.
    fn drain(dev: &HidDevice, ms: i32) {
        let mut buf = [0u8; 64];
        for _ in 0..8 {
            if !matches!(dev.read_timeout(&mut buf, ms), Ok(n) if n > 0) {
                break;
            }
        }
    }

    pub fn read_battery(dev: &HidDevice) -> Option<Reading> {
        for &len in &PACKET_LENGTHS {
            let _ = dev.write(&make_packet(CMD_HOST, len));
            drain(dev, 50);
            if dev.write(&make_packet(CMD_BATTERY, len)).is_err() {
                continue; // wrong size for this device, try the next
            }
            let deadline = Instant::now() + Duration::from_millis(300);
            let mut buf = [0u8; 64];
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                match dev.read_timeout(&mut buf, left.as_millis().max(1) as i32) {
                    Ok(n) if n > 0 => {
                        if let Some(r) = parse_reply(&buf[..n]) {
                            return Some(r);
                        }
                    }
                    _ => break,
                }
            }
        }
        let mut buf = [0u8; 17];
        buf[0] = REPORT_ID;
        match dev.get_feature_report(&mut buf) {
            Ok(n) => parse_feature(&buf[..n]),
            Err(_) => None,
        }
    }

    pub fn scan() -> Vec<crate::battery::Device> {
        use crate::battery::{Device, Kind};
        let mut api = match HidApi::new_without_enumerate() {
            Ok(a) => a,
            Err(_) => return Vec::new(),
        };
        // Only enumerate this vendor: cheaper than listing every HID device on the PC.
        if api.add_devices(VENDOR_ID, 0).is_err() {
            return Vec::new();
        }
        let mut out: Vec<Device> = Vec::new();
        for info in api.device_list() {
            if info.vendor_id() != VENDOR_ID || info.usage_page() != USAGE_PAGE {
                continue;
            }
            let id = format!("pulsar:{:04x}:{:04x}", info.vendor_id(), info.product_id());
            let existing = out.iter().position(|d| d.id == id);
            if matches!(existing, Some(i) if out[i].reading.is_some()) {
                continue; // another interface of the same dongle already answered
            }
            let reading = info.open_device(&api).ok().and_then(|d| read_battery(&d));
            match existing {
                Some(i) => out[i].reading = reading,
                None => {
                    let name = info
                        .product_string()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Pulsar mouse")
                        .to_string();
                    out.push(Device {
                        id,
                        name,
                        kind: Kind::Mouse,
                        reading,
                        stale: false,
                    });
                }
            }
        }
        out
    }
}

#[cfg(windows)]
pub use hid::scan;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packet_checksum_makes_the_sum_0x55() {
        for &n in &PACKET_LENGTHS {
            for cmd in [CMD_HOST, CMD_BATTERY] {
                let p = make_packet(cmd, n);
                assert_eq!(p.len(), n);
                assert_eq!((p[0], p[1]), (REPORT_ID, cmd));
                let sum: u32 = p.iter().map(|&b| b as u32).sum();
                assert_eq!(sum & 0xFF, 0x55, "len {n} cmd {cmd}");
            }
        }
    }

    #[test]
    fn parses_a_good_reply() {
        let mut r = [0u8; 64];
        r[0] = 8;
        r[1] = 4;
        r[6] = 82;
        r[7] = 1;
        r[8] = (4026 >> 8) as u8;
        r[9] = (4026 & 0xFF) as u8;
        let got = parse_reply(&r).unwrap();
        assert_eq!(got.percent, 82);
        assert!(got.charging);
        assert_eq!(got.millivolts, Some(4026));
    }

    #[test]
    fn rejects_nonsense_replies() {
        let mut r = [0u8; 64];
        r[0] = 8;
        r[6] = 200; // percent over 100
        r[8] = 0x0F;
        r[9] = 0xBA;
        assert!(parse_reply(&r).is_none());
        r[6] = 50;
        r[8] = 0;
        r[9] = 0; // 0 mV
        assert!(parse_reply(&r).is_none());
        assert!(parse_reply(&[1, 2, 3]).is_none());
        r[0] = 9; // wrong report ID
        r[8] = 0x0F;
        r[9] = 0xBA;
        assert!(parse_reply(&r).is_none());
    }

    #[test]
    fn parses_the_feature_report_fallback() {
        let mut r = [0u8; 17];
        r[0] = 8;
        r[6] = 77;
        let got = parse_feature(&r).unwrap();
        assert_eq!(got.percent, 77);
        assert!(!got.charging && got.millivolts.is_none());
        assert!(parse_feature(&[8, 0, 0]).is_none());
    }
}
