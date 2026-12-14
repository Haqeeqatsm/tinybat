//! Bluetooth devices that report a battery level to Windows (many headphones, mice and
//! keyboards, including Keychron and Moondrop when connected over Bluetooth). Windows
//! stores the level as a device property, so no pairing or protocol work is needed.

use crate::battery::Kind;

/// Guess the device type from its name. Bluetooth names are all we have here.
pub fn kind_from_name(name: &str) -> Kind {
    let n = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if has(&["iphone", "galaxy s", "galaxy z", "pixel ", "phone"]) {
        Kind::Phone
    } else if has(&["ipad", "tablet", "galaxy tab"]) {
        Kind::Tablet
    } else if has(&[
        "keyboard", "keychron", "k2", "k3", "k6", "k8", "k10", "q1", "q3", "v1 ", "lemokey",
    ]) {
        Kind::Keyboard
    } else if has(&["mouse", "mx master", "mx anywhere", "trackpad", "m720", "m590", "m350"]) {
        Kind::Mouse
    } else if has(&[
        "headset", "headphone", "earbud", "buds", "airpods", "wh-1000", "wf-1000", "moondrop",
        "hyperx", "turtle", "cloud", "arctis", "razer", "g522", "g733", "g435",
    ]) {
        Kind::Headset
    } else {
        Kind::Other
    }
}

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::battery::{Device, Reading};
    use std::mem::{size_of, zeroed};
    use std::ptr::null;
    use windows_sys::core::GUID;
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
    use windows_sys::Win32::Foundation::DEVPROPKEY;

    const BATTERY: DEVPROPKEY = DEVPROPKEY {
        fmtid: GUID::from_u128(0x104EA319_6EE2_4701_BD47_8DDBF425BBE5),
        pid: 2,
    };
    const NAME: DEVPROPKEY = DEVPROPKEY {
        fmtid: GUID::from_u128(0xB725F130_47EF_101A_A5F1_02608C9EEBAC),
        pid: 10,
    };

    unsafe fn prop(set: HDEVINFO, info: &SP_DEVINFO_DATA, key: &DEVPROPKEY, buf: &mut [u8]) -> Option<usize> {
        let mut ty = 0u32;
        let mut need = 0u32;
        let ok = SetupDiGetDevicePropertyW(
            set,
            info,
            key,
            &mut ty,
            buf.as_mut_ptr(),
            buf.len() as u32,
            &mut need,
            0,
        );
        (ok != 0).then_some(need as usize)
    }

    pub fn scan() -> Vec<Device> {
        let mut out: Vec<Device> = Vec::new();
        for enumerator in ["BTHENUM", "BTHLE", "BTHLEDEVICE"] {
            unsafe {
                let e: Vec<u16> = enumerator.encode_utf16().chain([0]).collect();
                let set = SetupDiGetClassDevsW(null(), e.as_ptr(), std::ptr::null_mut(), DIGCF_ALLCLASSES | DIGCF_PRESENT);
                if set as isize == -1 || set as isize == 0 {
                    continue;
                }
                let mut i = 0;
                loop {
                    let mut info: SP_DEVINFO_DATA = zeroed();
                    info.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
                    if SetupDiEnumDeviceInfo(set, i, &mut info) == 0 {
                        break;
                    }
                    i += 1;
                    let mut level = [0u8; 1];
                    if prop(set, &info, &BATTERY, &mut level).is_none() || level[0] > 100 {
                        continue;
                    }
                    let mut raw = [0u8; 256];
                    let Some(n) = prop(set, &info, &NAME, &mut raw) else {
                        continue;
                    };
                    let units: Vec<u16> = raw[..n.min(raw.len())]
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .take_while(|&u| u != 0)
                        .collect();
                    let name = String::from_utf16_lossy(&units).trim().to_string();
                    if name.is_empty() {
                        continue;
                    }
                    let id = format!("bt:{}", name.to_lowercase());
                    if out.iter().any(|d| d.id == id) {
                        continue;
                    }
                    out.push(Device {
                        id,
                        kind: kind_from_name(&name),
                        name,
                        reading: Some(Reading {
                            percent: level[0],
                            charging: false,
                            millivolts: None,
                        }),
                        stale: false,
                    });
                }
                SetupDiDestroyDeviceInfoList(set);
            }
        }
        out
    }
}

#[cfg(windows)]
pub use sys::scan;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_from_names() {
        assert_eq!(kind_from_name("Keychron K2 Pro"), Kind::Keyboard);
        assert_eq!(kind_from_name("Moondrop Edge"), Kind::Headset);
        assert_eq!(kind_from_name("MX Master 3S"), Kind::Mouse);
        assert_eq!(kind_from_name("iPhone"), Kind::Phone);
        assert_eq!(kind_from_name("Galaxy Tab S9"), Kind::Tablet);
        assert_eq!(kind_from_name("Mystery gadget"), Kind::Other);
    }
}
