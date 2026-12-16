//! Level colors shared by the tray icon (face.rs), the bar and the picture gauge
//! (gauge.rs): green above 50%, amber 20 to 50%, red below 20%, with darker shades on a
//! light taskbar. No reading yet is plain white (dark taskbar) or black (light taskbar).

const GREEN: [u32; 2] = [0xFF2E_CC71, 0xFF00_8C46]; // [dark taskbar, light taskbar]
const AMBER: [u32; 2] = [0xFFFF_AA1E, 0xFFBE_6E00];
const RED: [u32; 2] = [0xFFFF_5046, 0xFFC8_1E1E];
const PLAIN: [u32; 2] = [0xFFFF_FFFF, 0xFF00_0000];

/// Ink color (0xAARRGGBB) for a battery level on the given taskbar theme.
pub fn ink(percent: Option<u8>, light_taskbar: bool) -> u32 {
    let palette = match percent {
        None => PLAIN,
        Some(p) if p > 50 => GREEN,
        Some(p) if p >= 20 => AMBER,
        Some(_) => RED,
    };
    palette[light_taskbar as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: u32 = 0xFFFF_FFFF;
    const BLACK: u32 = 0xFF00_0000;

    #[test]
    fn color_follows_the_battery_level() {
        for light in [false, true] {
            let i = light as usize;
            assert_eq!(ink(Some(100), light), GREEN[i]);
            assert_eq!(ink(Some(51), light), GREEN[i]);
            assert_eq!(ink(Some(50), light), AMBER[i]);
            assert_eq!(ink(Some(20), light), AMBER[i]);
            assert_eq!(ink(Some(19), light), RED[i]);
            assert_eq!(ink(Some(0), light), RED[i]);
        }
        assert_eq!(ink(None, false), WHITE);
        assert_eq!(ink(None, true), BLACK);
        assert_ne!(ink(Some(80), false), ink(Some(80), true));
    }
}
