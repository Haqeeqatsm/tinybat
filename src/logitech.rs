//! Logitech mice and keyboards (and HID++ headsets) behind a Lightspeed/Unifying receiver
//! or connected directly, using the standard HID++ 2.0 battery features.
//!
//! The G522 headset has its own reader in `g522.rs` and is skipped here.

#[cfg(windows)]
mod hid {
    use crate::battery::{Device, Kind, Reading};
    use crate::hidpp::{self, Reply};
    use hidapi::{HidApi, HidDevice};
    use std::time::{Duration, Instant};

    const VENDOR: u16 = 0x046D;
    const G522: u16 = 0x0B18;
    const PAGES: [u16; 2] = [0xFF00, 0xFF43];
    /// Receivers address paired devices 1..=6; a device connected directly uses 0xFF.
    const INDEXES: [u8; 7] = [1, 2, 3, 4, 5, 6, 0xFF];

    fn exchange(
        dev: &HidDevice,
        report: u8,
        idx: u8,
        feature: u8,
        function: u8,
        params: &[u8],
    ) -> Option<Reply> {
        let req = hidpp::request(report, idx, feature, function, params);
        dev.write(&req).ok()?;
        let end = Instant::now() + Duration::from_millis(250);
        let mut buf = [0u8; 32];
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            match dev.read_timeout(&mut buf, left.as_millis().max(1) as i32) {
                Ok(n) if n > 0 => {
                    if let Some(r) = hidpp::parse_reply(&buf[..n], idx, feature, function) {
                        return Some(r);
                    }
                }
                _ => return None,
            }
        }
    }

    fn feature_index(dev: &HidDevice, report: u8, idx: u8, id: u16) -> Option<u8> {
        let req = hidpp::root_get_feature(report, idx, id);
        dev.write(&req).ok()?;
        let end = Instant::now() + Duration::from_millis(250);
        let mut buf = [0u8; 32];
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            match dev.read_timeout(&mut buf, left.as_millis().max(1) as i32) {
                Ok(n) if n > 0 => match hidpp::parse_reply(&buf[..n], idx, 0, 0) {
                    Some(Reply::Ok(p)) => return hidpp::feature_from_params(&p).map(|f| f.index),
                    Some(Reply::Error(_)) => return None,
                    None => {}
                },
                _ => return None,
            }
        }
    }

    fn battery(dev: &HidDevice, report: u8, idx: u8) -> Option<Reading> {
        for id in [0x1004u16, 0x1000] {
            let Some(fi) = feature_index(dev, report, idx, id) else {
                continue;
            };
            if let Some(Reply::Ok(p)) =
                exchange(dev, report, idx, fi, hidpp::battery_getter(id), &[])
            {
                if let Some(r) = hidpp::battery_reading(id, &p) {
                    return Some(r);
                }
            }
        }
        None
    }

    /// Name (feature 0x0005) and type of the device, if it supports the feature.
    fn identity(dev: &HidDevice, report: u8, idx: u8) -> Option<(String, Kind)> {
        let fi = feature_index(dev, report, idx, 0x0005)?;
        let kind = match exchange(dev, report, idx, fi, 2, &[]) {
            Some(Reply::Ok(p)) if !p.is_empty() => hidpp::kind_from_type(p[0]),
            _ => Kind::Other,
        };
        let count = match exchange(dev, report, idx, fi, 0, &[]) {
            Some(Reply::Ok(p)) if !p.is_empty() => p[0] as usize,
            _ => 0,
        };
        let mut name = Vec::new();
        while name.len() < count.min(48) {
            match exchange(dev, report, idx, fi, 1, &[name.len() as u8]) {
                Some(Reply::Ok(p)) if !p.is_empty() => {
                    let take = (count - name.len()).min(p.len());
                    name.extend_from_slice(&p[..take]);
                }
                _ => break,
            }
        }
        let name = String::from_utf8_lossy(&name).trim().to_string();
        (!name.is_empty()).then_some((name, kind))
    }

    pub fn scan(api: &HidApi) -> Vec<Device> {
        let mut out: Vec<Device> = Vec::new();
        for info in api.device_list() {
            if info.vendor_id() != VENDOR
                || info.product_id() == G522
                || !PAGES.contains(&info.usage_page())
            {
                continue;
            }
            let Ok(dev) = info.open_device(api) else {
                continue;
            };
            // one working report size per interface; long reports are the usual one
            let mut report = hidpp::LONG;
            for &idx in &INDEXES {
                let mut rd = battery(&dev, report, idx);
                if rd.is_none() && idx == INDEXES[0] && report == hidpp::LONG {
                    // maybe this interface only takes short reports
                    if let Some(r) = battery(&dev, hidpp::SHORT, idx) {
                        report = hidpp::SHORT;
                        rd = Some(r);
                    }
                }
                let Some(rd) = rd else { continue };
                let (name, kind) = identity(&dev, report, idx).unwrap_or_else(|| {
                    (
                        info.product_string().unwrap_or("Logitech device").trim().to_string(),
                        Kind::Other,
                    )
                });
                let id = format!("logitech:{:04x}:{:04x}:{}", VENDOR, info.product_id(), name);
                if out.iter().any(|d| d.id == id) {
                    continue;
                }
                out.push(Device {
                    id,
                    name,
                    kind,
                    reading: Some(rd),
                    stale: false,
                });
            }
        }
        out
    }
}

#[cfg(windows)]
pub use hid::scan;
