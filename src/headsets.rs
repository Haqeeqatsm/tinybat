//! Wireless headsets that answer a simple "ask once, read once" battery request:
//! HyperX Cloud Alpha Wireless, HyperX Cloud II Wireless, Moondrop GM01 Pro.
//!
//! UNTESTED on real hardware. The request layouts come from the protocol facts documented
//! by the HeadsetControl project (credit in the README); the code here is written from
//! scratch. If a headset does not show up, run "Run device probe" and send the file.

use crate::battery::Reading;

/// How to ask one headset model for its battery.
pub struct Spec {
    pub name: &'static str,
    pub vendor: u16,
    pub products: &'static [u16],
    /// 0 = any usage page
    pub usage_page: u16,
    pub request: fn() -> Vec<u8>,
    pub parse: fn(&[u8]) -> Option<Reading>,
}

pub const SPECS: &[Spec] = &[
    Spec {
        name: "HyperX Cloud Alpha Wireless",
        vendor: 0x03F0,
        products: &[0x098D],
        usage_page: 0,
        request: || {
            let mut p = vec![0u8; 31];
            p[..3].copy_from_slice(&[0x21, 0xBB, 0x0B]);
            p
        },
        parse: parse_alpha,
    },
    Spec {
        name: "HyperX Cloud II Wireless",
        vendor: 0x03F0,
        products: &[0x0696, 0x018B],
        usage_page: 0xFF90,
        request: || {
            let mut p = vec![0u8; 52];
            p[..4].copy_from_slice(&[0x06, 0xFF, 0xBB, 0x02]);
            p
        },
        parse: parse_cloud2,
    },
    Spec {
        name: "Moondrop GM01 Pro",
        vendor: 0x35D8,
        products: &[0x0133],
        usage_page: 0x000C,
        request: || {
            let mut p = vec![0u8; 64];
            p[..4].copy_from_slice(&[0x4B, 0x80, 0x27, 0x00]);
            p
        },
        parse: parse_moondrop,
    },
];

fn level(percent: u8) -> Option<Reading> {
    (percent <= 100).then_some(Reading {
        percent,
        charging: false,
        millivolts: None,
    })
}

/// Reply: `[.., .., .., percent, ..]`
pub fn parse_alpha(r: &[u8]) -> Option<Reading> {
    level(*r.get(3)?)
}

/// Reply echoes `06 FF BB 02`; voltage at 5..7 (big endian), percent at 7.
pub fn parse_cloud2(r: &[u8]) -> Option<Reading> {
    if r.len() < 8 || r[..4] != [0x06, 0xFF, 0xBB, 0x02] {
        return None;
    }
    let mut rd = level(r[7])?;
    rd.millivolts = Some(u16::from_be_bytes([r[5], r[6]]));
    Some(rd)
}

/// Reply starts with report id 0x4B; percent at byte 9.
pub fn parse_moondrop(r: &[u8]) -> Option<Reading> {
    if r.len() < 10 || r[0] != 0x4B || r[2] != 0x27 {
        return None;
    }
    level(r[9])
}

#[cfg(windows)]
mod hid {
    use super::*;
    use crate::battery::{Device, Kind};
    use hidapi::HidApi;

    pub fn scan(api: &HidApi) -> Vec<Device> {
        let mut out: Vec<Device> = Vec::new();
        for spec in SPECS {
            for info in api.device_list() {
                if info.vendor_id() != spec.vendor
                    || !spec.products.contains(&info.product_id())
                    || (spec.usage_page != 0 && info.usage_page() != spec.usage_page)
                {
                    continue;
                }
                let id = format!("hs:{:04x}:{:04x}", info.vendor_id(), info.product_id());
                if out.iter().any(|d| d.id == id && d.reading.is_some()) {
                    continue;
                }
                let reading = info.open_device(api).ok().and_then(|d| ask(&d, spec));
                match out.iter_mut().find(|d| d.id == id) {
                    Some(d) => d.reading = reading,
                    None => out.push(Device {
                        id,
                        name: spec.name.to_string(),
                        kind: Kind::Headset,
                        reading,
                        stale: false,
                    }),
                }
            }
        }
        out
    }

    fn ask(dev: &hidapi::HidDevice, spec: &Spec) -> Option<Reading> {
        dev.write(&(spec.request)()).ok()?;
        let mut buf = [0u8; 64];
        for _ in 0..4 {
            let n = dev.read_timeout(&mut buf, 400).ok()?;
            if n == 0 {
                return None;
            }
            if let Some(r) = (spec.parse)(&buf[..n]) {
                return Some(r);
            }
        }
        None
    }
}

#[cfg(windows)]
pub use hid::scan;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha_percent() {
        assert_eq!(parse_alpha(&[0x21, 0xBB, 0x0B, 64]).unwrap().percent, 64);
        assert!(parse_alpha(&[0x21, 0xBB, 0x0B, 200]).is_none());
        assert!(parse_alpha(&[1, 2]).is_none());
    }

    #[test]
    fn cloud2_percent_and_voltage() {
        let mut r = [0u8; 20];
        r[..4].copy_from_slice(&[0x06, 0xFF, 0xBB, 0x02]);
        r[5] = 0x0F;
        r[6] = 0xA0;
        r[7] = 80;
        let rd = parse_cloud2(&r).unwrap();
        assert_eq!((rd.percent, rd.millivolts), (80, Some(4000)));
        r[3] = 9;
        assert!(parse_cloud2(&r).is_none());
    }

    #[test]
    fn moondrop_percent() {
        let mut r = [0u8; 64];
        r[0] = 0x4B;
        r[2] = 0x27;
        r[9] = 55;
        assert_eq!(parse_moondrop(&r).unwrap().percent, 55);
        r[9] = 101;
        assert!(parse_moondrop(&r).is_none());
    }
}
