//! Minimal HID++ 2.0 helpers (Logitech's protocol): build requests, recognise replies and
//! decode the standard battery features. Pure functions, so they are tested everywhere.
//!
//! Reports are `[report id, device index, feature index, function<<4 | sw id, params...]`.
//! Report 0x10 is 7 bytes, report 0x11 is 20 bytes. Feature index 0 is the Root feature,
//! whose function 0 turns a 16-bit feature ID into the index this device uses for it.

pub const SHORT: u8 = 0x10;
pub const LONG: u8 = 0x11;
const SHORT_LEN: usize = 7;
const LONG_LEN: usize = 20;
/// Low nibble of byte 3. Lets us recognise replies to our own requests.
const SW_ID: u8 = 0x05;

pub fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn request(report: u8, device: u8, feature_index: u8, function: u8, params: &[u8]) -> Vec<u8> {
    let len = if report == SHORT { SHORT_LEN } else { LONG_LEN };
    let mut p = vec![0u8; len];
    p[0] = report;
    p[1] = device;
    p[2] = feature_index;
    p[3] = function << 4 | SW_ID;
    for (slot, &b) in p[4..].iter_mut().zip(params) {
        *slot = b;
    }
    p
}

/// Root.GetFeature: "which index do you use for this feature ID?"
pub fn root_get_feature(report: u8, device: u8, feature_id: u16) -> Vec<u8> {
    request(
        report,
        device,
        0,
        0,
        &[(feature_id >> 8) as u8, feature_id as u8],
    )
}

#[derive(Debug, PartialEq, Eq)]
pub enum Reply {
    /// The parameter bytes that follow the 4-byte header.
    Ok(Vec<u8>),
    /// HID++ error code (1.0 and 2.0 errors share this layout).
    Error(u8),
}

/// Is `buf` the answer to the request we sent to `device` / `feature_index` / `function`?
pub fn parse_reply(buf: &[u8], device: u8, feature_index: u8, function: u8) -> Option<Reply> {
    if buf.len() < SHORT_LEN || !(buf[0] == SHORT || buf[0] == LONG) || buf[1] != device {
        return None;
    }
    let tag = function << 4 | SW_ID;
    if (buf[2] == 0xFF || buf[2] == 0x8F) && buf[3] == feature_index && buf[4] == tag {
        return Some(Reply::Error(buf[5]));
    }
    if buf[2] == feature_index && buf[3] == tag {
        return Some(Reply::Ok(buf[4..].to_vec()));
    }
    None
}

#[derive(Debug, PartialEq, Eq)]
pub struct Feature {
    pub index: u8,
    pub kind: u8,
    pub version: u8,
}

/// Decode a Root.GetFeature reply. Index 0 means "not supported".
pub fn feature_from_params(p: &[u8]) -> Option<Feature> {
    if p.len() < 3 || p[0] == 0 {
        return None;
    }
    Some(Feature {
        index: p[0],
        kind: p[1],
        version: p[2],
    })
}

/// The read-only function that returns the battery state for each battery feature.
pub fn battery_getter(feature_id: u16) -> u8 {
    match feature_id {
        0x1004 => 1, // unified battery: GetStatus (function 0 is GetCapabilities)
        _ => 0,
    }
}

fn mv(p: &[u8]) -> u16 {
    (p[0] as u16) << 8 | p[1] as u16
}

/// Human-readable decoding of a battery reply, for the probe log.
pub fn decode_battery(feature_id: u16, p: &[u8]) -> Option<String> {
    match feature_id {
        0x1000 if p.len() >= 3 => {
            let status = [
                "discharging",
                "charging",
                "almost full",
                "full",
                "slow charge",
                "invalid battery",
                "thermal error",
                "charging error",
            ];
            Some(format!(
                "{}%, next level {}%, {}",
                p[0],
                p[1],
                status
                    .get(p[2] as usize)
                    .copied()
                    .unwrap_or("unknown status")
            ))
        }
        0x1004 if p.len() >= 3 => {
            let status = ["discharging", "charging", "slow charge", "full", "error"];
            Some(format!(
                "{}% (level mask {:#04x}), {}",
                p[0],
                p[1],
                status
                    .get(p[2] as usize)
                    .copied()
                    .unwrap_or("unknown status")
            ))
        }
        0x1001 if p.len() >= 3 => Some(format!("{} mV (flags {:#04x})", mv(p), p[2])),
        0x1F20 if p.len() >= 3 => Some(format!("ADC {} mV (flags {:#04x})", mv(p), p[2])),
        _ => None,
    }
}

/// Battery reply -> reading (features 0x1000 and 0x1004). Other battery features are
/// only logged by the probe.
pub fn battery_reading(feature_id: u16, p: &[u8]) -> Option<crate::battery::Reading> {
    if p.len() < 3 {
        return None;
    }
    let (percent, charging) = match feature_id {
        0x1000 => (p[0], matches!(p[2], 1 | 4)),
        0x1004 => {
            let pct = if p[0] > 0 {
                p[0]
            } else {
                // some devices only report a coarse level mask
                match p[1] {
                    m if m & 8 != 0 => 90,
                    m if m & 4 != 0 => 50,
                    m if m & 2 != 0 => 15,
                    m if m & 1 != 0 => 5,
                    _ => return None,
                }
            };
            (pct, matches!(p[2], 1 | 2))
        }
        _ => return None,
    };
    (percent <= 100).then_some(crate::battery::Reading {
        percent,
        charging,
        millivolts: None,
    })
}

/// Feature 0x0005 device type -> kind.
pub fn kind_from_type(t: u8) -> crate::battery::Kind {
    use crate::battery::Kind;
    match t {
        0 | 5 => Kind::Keyboard, // keyboard, numpad
        3 | 4 | 6 | 7 => Kind::Mouse, // mouse, trackpad, trackball, presenter-ish
        8 | 9 => Kind::Headset,   // headset, headphone? (8 = headset)
        _ => Kind::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_root_requests() {
        let long = root_get_feature(LONG, 0xFF, 0x1004);
        assert_eq!(long.len(), 20);
        assert_eq!(&long[..6], &[0x11, 0xFF, 0x00, 0x05, 0x10, 0x04]);
        assert!(long[6..].iter().all(|&b| b == 0));
        let short = root_get_feature(SHORT, 0x01, 0x0001);
        assert_eq!(short, vec![0x10, 0x01, 0x00, 0x05, 0x00, 0x01, 0x00]);
    }

    #[test]
    fn function_goes_in_the_high_nibble() {
        assert_eq!(request(LONG, 1, 7, 1, &[])[3], 0x15);
    }

    #[test]
    fn recognises_a_feature_reply() {
        let mut r = [0u8; 20];
        r[..7].copy_from_slice(&[0x11, 0xFF, 0x00, 0x05, 0x08, 0x00, 0x02]);
        let reply = parse_reply(&r, 0xFF, 0, 0).unwrap();
        let Reply::Ok(p) = reply else {
            panic!("expected Ok")
        };
        assert_eq!(
            feature_from_params(&p),
            Some(Feature {
                index: 8,
                kind: 0,
                version: 2
            })
        );
    }

    #[test]
    fn not_supported_feature_has_index_zero() {
        assert_eq!(feature_from_params(&[0, 0, 0]), None);
        assert_eq!(feature_from_params(&[1]), None);
    }

    #[test]
    fn recognises_errors_and_ignores_other_traffic() {
        let err = [0x11, 0x01, 0xFF, 0x00, 0x05, 0x02, 0x00, 0, 0, 0];
        assert_eq!(parse_reply(&err, 0x01, 0, 0), Some(Reply::Error(2)));
        let err10 = [0x10, 0x01, 0x8F, 0x00, 0x05, 0x01, 0x00];
        assert_eq!(parse_reply(&err10, 0x01, 0, 0), Some(Reply::Error(1)));
        // wrong device index, wrong sw id, wrong feature, too short
        assert_eq!(parse_reply(&err, 0x02, 0, 0), None);
        let other = [0x11, 0x01, 0x00, 0x0A, 0x08, 0x00, 0x00];
        assert_eq!(parse_reply(&other, 0x01, 0, 0), None);
        let notification = [0x11, 0x01, 0x04, 0x00, 0x50, 0x00, 0x00];
        assert_eq!(parse_reply(&notification, 0x01, 0, 0), None);
        assert_eq!(parse_reply(&[0x11, 0x01], 0x01, 0, 0), None);
        assert_eq!(
            parse_reply(&[0x02, 0x01, 0x00, 0x05, 0, 0, 0], 0x01, 0, 0),
            None
        );
    }

    #[test]
    fn decodes_battery_features() {
        assert_eq!(
            decode_battery(0x1000, &[80, 50, 1]).unwrap(),
            "80%, next level 50%, charging"
        );
        assert_eq!(
            decode_battery(0x1004, &[64, 0x0F, 0]).unwrap(),
            "64% (level mask 0x0f), discharging"
        );
        assert_eq!(
            decode_battery(0x1001, &[0x0F, 0xBA, 0x00]).unwrap(),
            "4026 mV (flags 0x00)"
        );
        assert_eq!(
            decode_battery(0x1F20, &[0x0F, 0xA0, 0x01]).unwrap(),
            "ADC 4000 mV (flags 0x01)"
        );
        assert!(decode_battery(0x1000, &[80]).is_none());
        assert!(decode_battery(0x9999, &[1, 2, 3]).is_none());
        assert!(decode_battery(0x1004, &[10, 1, 9])
            .unwrap()
            .ends_with("unknown status"));
    }

    #[test]
    fn unified_battery_reads_status_with_function_one() {
        assert_eq!(battery_getter(0x1004), 1);
        assert_eq!(battery_getter(0x1000), 0);
    }

    #[test]
    fn hex_formatting() {
        assert_eq!(hex(&[0x11, 0x0a, 0xff]), "11 0a ff");
        assert_eq!(hex(&[]), "");
    }

    #[test]
    fn battery_readings() {
        let r = battery_reading(0x1000, &[80, 50, 0]).unwrap();
        assert_eq!((r.percent, r.charging), (80, false));
        assert!(battery_reading(0x1000, &[80, 50, 1]).unwrap().charging);
        assert_eq!(battery_reading(0x1004, &[0, 4, 0]).unwrap().percent, 50);
        assert!(battery_reading(0x1004, &[0, 0, 0]).is_none());
        assert!(battery_reading(0x1004, &[130, 0, 0]).is_none());
        assert!(battery_reading(0x2000, &[1, 2, 3]).is_none());
    }
}
