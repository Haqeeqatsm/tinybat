//! Decides when a low-battery notice should pop up. Pure and tested.
//!
//! A device alerts once when it drops to 20% and again at 10%. It is re-armed when it
//! climbs back above 25% or starts charging, so a hovering reading never spams.

use crate::battery::Device;

pub const LOW: u8 = 20;
pub const CRITICAL: u8 = 10;
const REARM: u8 = 25;

/// Highest threshold already announced for a device (0 = none).
#[derive(Default)]
pub struct Tracker {
    announced: Vec<(String, u8)>,
}

impl Tracker {
    pub const fn new() -> Self {
        Tracker { announced: Vec::new() }
    }

    /// Look at the shown devices and return the ones that should alert right now.
    pub fn check<'a>(&mut self, devs: &'a [Device]) -> Vec<&'a Device> {
        let mut out = Vec::new();
        for d in devs {
            let Some(r) = d.reading else { continue };
            if d.stale {
                continue;
            }
            let slot = match self.announced.iter().position(|(id, _)| *id == d.id) {
                Some(i) => i,
                None => {
                    self.announced.push((d.id.clone(), 0));
                    self.announced.len() - 1
                }
            };
            let level = &mut self.announced[slot].1;
            if r.charging || r.percent > REARM {
                *level = 0;
                continue;
            }
            let tier = if r.percent <= CRITICAL {
                CRITICAL
            } else if r.percent <= LOW {
                LOW
            } else {
                continue;
            };
            // announce when moving to a lower tier than the last one announced
            if *level == 0 || tier < *level {
                *level = tier;
                out.push(d);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battery::{Kind, Reading};

    fn dev(pct: u8, charging: bool) -> Device {
        Device {
            id: "d".into(),
            name: "d".into(),
            kind: Kind::Mouse,
            reading: Some(Reading { percent: pct, charging, millivolts: None }),
            stale: false,
        }
    }

    #[test]
    fn alerts_once_per_tier() {
        let mut t = Tracker::default();
        assert!(t.check(&[dev(50, false)]).is_empty());
        assert_eq!(t.check(&[dev(20, false)]).len(), 1);
        assert!(t.check(&[dev(19, false)]).is_empty()); // same tier
        assert_eq!(t.check(&[dev(10, false)]).len(), 1); // critical
        assert!(t.check(&[dev(9, false)]).is_empty());
    }

    #[test]
    fn rearms_after_charging_or_recovery() {
        let mut t = Tracker::default();
        assert_eq!(t.check(&[dev(15, false)]).len(), 1);
        assert!(t.check(&[dev(14, true)]).is_empty());
        assert_eq!(t.check(&[dev(14, false)]).len(), 1);
        assert!(t.check(&[dev(30, false)]).is_empty());
        assert_eq!(t.check(&[dev(18, false)]).len(), 1);
    }

    #[test]
    fn stale_and_missing_readings_are_ignored() {
        let mut t = Tracker::default();
        let mut d = dev(5, false);
        d.stale = true;
        assert!(t.check(&[d.clone()]).is_empty());
        d.reading = None;
        d.stale = false;
        assert!(t.check(&[d]).is_empty());
    }
}
