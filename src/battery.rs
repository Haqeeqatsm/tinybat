//! Device model shared by every provider (Pulsar, and later Bluetooth, headsets, ...)
//! and by the UI. Nothing in here touches the OS, so it is unit-tested everywhere.

use std::fmt;

/// What the device is. Only affects the glyph the popup draws.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)] // most kinds are unused until their providers exist
pub enum Kind {
    Mouse,
    Keyboard,
    Headset,
    Phone,
    Tablet,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Reading {
    pub percent: u8,
    pub charging: bool,
    pub millivolts: Option<u16>,
}

impl fmt::Display for Reading {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}%", self.percent)?;
        if let Some(mv) = self.millivolts {
            write!(f, "  {mv} mV")?;
        }
        if self.charging {
            write!(f, "  charging")?;
        }
        Ok(())
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Device {
    /// Stable per device, used to carry a last-known reading across polls.
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub reading: Option<Reading>,
    /// `reading` is the last good value, not a fresh one (device asleep or silent).
    pub stale: bool,
}

/// Combine a fresh scan with the previous state. A device that was found but did not
/// answer keeps its last good reading, marked stale. Devices that are no longer found
/// (dongle unplugged) disappear.
pub fn merge(prev: &[Device], mut found: Vec<Device>) -> Vec<Device> {
    for d in &mut found {
        if d.reading.is_none() {
            if let Some(old) = prev.iter().find(|p| p.id == d.id) {
                if old.reading.is_some() {
                    d.reading = old.reading;
                    d.stale = true;
                }
            }
        }
    }
    found
}

/// The device that needs charging first. The tray icon shows this one.
pub fn lowest(devs: &[Device]) -> Option<&Device> {
    devs.iter()
        .filter(|d| d.reading.is_some())
        .min_by_key(|d| d.reading.map(|r| r.percent))
}

/// Ask every provider what it can see. Add new providers here.
pub fn scan_all() -> Vec<Device> {
    #[allow(unused_mut)]
    let mut all = Vec::new();
    #[cfg(windows)]
    {
        // Creating the context lists the HID devices once; the readers share that list.
        if let Ok(api) = hidapi::HidApi::new() {
            all.extend(crate::pulsar::scan(&api));
            all.extend(crate::g522::scan(&api));
            all.extend(crate::logitech::scan(&api));
            all.extend(crate::razer::scan(&api));
            all.extend(crate::headsets::scan(&api));
        }
        all.extend(crate::btbatt::scan());
    }
    crate::names::apply(&mut all);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(id: &str, pct: Option<u8>) -> Device {
        Device {
            id: id.into(),
            name: id.into(),
            kind: Kind::Mouse,
            reading: pct.map(|percent| Reading {
                percent,
                charging: false,
                millivolts: None,
            }),
            stale: false,
        }
    }

    #[test]
    fn silent_device_keeps_last_reading_as_stale() {
        let prev = vec![dev("a", Some(70))];
        let out = merge(&prev, vec![dev("a", None)]);
        assert_eq!(out[0].reading.unwrap().percent, 70);
        assert!(out[0].stale);
    }

    #[test]
    fn fresh_reading_replaces_old_and_is_not_stale() {
        let prev = vec![dev("a", Some(70))];
        let out = merge(&prev, vec![dev("a", Some(65))]);
        assert_eq!(out[0].reading.unwrap().percent, 65);
        assert!(!out[0].stale);
    }

    #[test]
    fn unplugged_device_disappears_and_new_silent_device_has_no_reading() {
        let prev = vec![dev("a", Some(70))];
        let out = merge(&prev, vec![dev("b", None)]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, "b");
        assert!(out[0].reading.is_none() && !out[0].stale);
    }

    #[test]
    fn lowest_ignores_devices_without_a_reading() {
        let devs = vec![dev("a", Some(80)), dev("b", None), dev("c", Some(30))];
        assert_eq!(lowest(&devs).unwrap().id, "c");
        assert!(lowest(&[dev("x", None)]).is_none());
        assert!(lowest(&[]).is_none());
    }

    #[test]
    fn reading_display() {
        let r = Reading {
            percent: 82,
            charging: true,
            millivolts: Some(4026),
        };
        assert_eq!(r.to_string(), "82%  4026 mV  charging");
    }
}
