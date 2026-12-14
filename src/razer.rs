//! Razer wireless mice, using the 90-byte feature report that Razer's own driver and the
//! OpenRazer project document: class 0x07, command 0x80 = battery (0..255), 0x84 = charging.
//!
//! UNTESTED on real hardware. Razer headsets are not supported yet.

pub const VENDOR: u16 = 0x1532;

/// Wireless mice, their dongles and their wired-charging modes.
pub const MICE: &[u16] = &[
    0x0025, 0x0045, 0x005A, 0x006F, 0x0070, 0x0072, 0x0073, 0x007A, 0x007B, 0x007C, 0x007D,
    0x0080, 0x0086, 0x008F, 0x0090, 0x009E, 0x009F, 0x00A5, 0x00A6, 0x00A7, 0x00A8, 0x00AA,
    0x00AB, 0x00AF, 0x00B0, 0x00B3, 0x00B6, 0x00B7, 0x00BE, 0x00BF, 0x00C0, 0x00C1, 0x00C2,
    0x00C3, 0x00C4, 0x00C5, 0x00C7, 0x00C8, 0x00CC, 0x00CD, 0x00D0, 0x00D1, 0x00D6, 0x00D7,
    0x00DA, 0x00DB, 0x00DE, 0x00DF, 0x00E5, 0x00E6,
];

/// Different models want different transaction ids; the right one is the one that answers.
pub const TRANSACTIONS: [u8; 3] = [0x1F, 0x3F, 0xFF];

/// Feature report including the leading report id (0): 1 + 90 bytes.
pub fn build(transaction: u8, class: u8, command: u8) -> [u8; 91] {
    let mut r = [0u8; 91];
    // r[0] = report id, r[1] = status
    r[2] = transaction;
    r[6] = 0x02; // data size
    r[7] = class;
    r[8] = command;
    let mut crc = 0u8;
    for b in &r[3..89] {
        crc ^= b;
    }
    // CRC covers report bytes 2..88, which are r[3..89] (r[0] is the report id)
    r[89] = crc;
    r
}

/// Status 0x02 = success. Returns the second argument byte.
pub fn argument(resp: &[u8], class: u8, command: u8) -> Option<u8> {
    if resp.len() < 11 || resp[1] != 0x02 || resp[7] != class || resp[8] != command {
        return None;
    }
    Some(resp[10])
}

pub fn percent(raw: u8) -> u8 {
    ((raw as u32 * 100 + 127) / 255) as u8
}

#[cfg(windows)]
mod hid {
    use super::*;
    use crate::battery::{Device, Kind, Reading};
    use hidapi::{HidApi, HidDevice};
    use std::time::Duration;

    fn query(dev: &HidDevice, tx: u8, command: u8) -> Option<u8> {
        dev.send_feature_report(&build(tx, 0x07, command)).ok()?;
        std::thread::sleep(Duration::from_millis(40));
        let mut buf = [0u8; 91];
        let n = dev.get_feature_report(&mut buf).ok()?;
        argument(&buf[..n], 0x07, command)
    }

    fn read(dev: &HidDevice) -> Option<Reading> {
        for tx in TRANSACTIONS {
            if let Some(raw) = query(dev, tx, 0x80) {
                let charging = query(dev, tx, 0x84).is_some_and(|c| c == 1);
                return Some(Reading {
                    percent: percent(raw),
                    charging,
                    millivolts: None,
                });
            }
        }
        None
    }

    pub fn scan(api: &HidApi) -> Vec<Device> {
        let mut out: Vec<Device> = Vec::new();
        for info in api.device_list() {
            if info.vendor_id() != VENDOR || !MICE.contains(&info.product_id()) {
                continue;
            }
            let id = format!("razer:{:04x}", info.product_id());
            if out.iter().any(|d| d.id == id && d.reading.is_some()) {
                continue;
            }
            let reading = info.open_device(api).ok().and_then(|d| read(&d));
            match out.iter_mut().find(|d| d.id == id) {
                Some(d) => d.reading = reading,
                None => out.push(Device {
                    id,
                    name: info
                        .product_string()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Razer mouse")
                        .to_string(),
                    kind: Kind::Mouse,
                    reading,
                    stale: false,
                }),
            }
        }
        // an interface that never answered (a keyboard-emulation one) is not a device
        out.retain(|d| d.reading.is_some());
        out
    }
}

#[cfg(windows)]
pub use hid::scan;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_layout() {
        let r = build(0x1F, 0x07, 0x80);
        assert_eq!((r[2], r[6], r[7], r[8]), (0x1F, 2, 7, 0x80));
        // xor of report bytes 2..88 (the transaction id is byte 1, not included)
        assert_eq!(r[89], 0x02 ^ 0x07 ^ 0x80);
        assert_eq!(r.len(), 91);
    }

    #[test]
    fn response_and_percent() {
        let mut resp = [0u8; 91];
        resp[1] = 2;
        resp[7] = 7;
        resp[8] = 0x80;
        resp[10] = 255;
        assert_eq!(argument(&resp, 7, 0x80), Some(255));
        assert_eq!(percent(255), 100);
        assert_eq!(percent(0), 0);
        assert_eq!(percent(128), 50);
        resp[1] = 3; // busy / failed
        assert_eq!(argument(&resp, 7, 0x80), None);
    }
}
