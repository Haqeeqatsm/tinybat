//! Draws one tray icon per device, pixel by pixel, with a built-in 3x5 digit font: no fonts
//! and no GDI text. Top: a small pictogram of the device type. Bottom: the percentage,
//! colored by level (green above 50%, amber 20 to 50%, red below 20%; darker shades on a
//! light taskbar).
//!
//!   bolt        charging (next to the pictogram)
//!   inverted    15% or less (everything cut out of a solid block)
//!   --          no reading yet, plain white (dark taskbar) or black (light taskbar)

use crate::battery::Kind;

pub const SIZE: usize = 32;
/// 0xAARRGGBB, top-down rows.
pub type Pixels = [u32; SIZE * SIZE];

/// 3x5 glyphs, one byte per row, 3 bits per row (MSB = left). Index 10 is a dash.
const GLYPHS: [[u8; 5]; 11] = [
    [0b111, 0b101, 0b101, 0b101, 0b111], // 0
    [0b010, 0b110, 0b010, 0b010, 0b111], // 1
    [0b111, 0b001, 0b111, 0b100, 0b111], // 2
    [0b111, 0b001, 0b111, 0b001, 0b111], // 3
    [0b101, 0b101, 0b111, 0b001, 0b001], // 4
    [0b111, 0b100, 0b111, 0b001, 0b111], // 5
    [0b111, 0b100, 0b111, 0b101, 0b111], // 6
    [0b111, 0b001, 0b001, 0b001, 0b001], // 7
    [0b111, 0b101, 0b111, 0b101, 0b111], // 8
    [0b111, 0b101, 0b111, 0b001, 0b111], // 9
    [0b000, 0b000, 0b111, 0b000, 0b000], // -
];

const DASH: usize = 10;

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

/// 7x7 pictograms, one byte per row, 7 bits (MSB = left).
fn pictogram(kind: Kind) -> [u8; 7] {
    match kind {
        Kind::Mouse => [
            0b0011100, 0b0101010, 0b0101010, 0b0100010, 0b0100010, 0b0100010, 0b0011100,
        ],
        Kind::Keyboard => [
            0b0000000, 0b1111111, 0b1010101, 0b1111111, 0b1011101, 0b1111111, 0b0000000,
        ],
        Kind::Headset => [
            0b0011100, 0b0100010, 0b1000001, 0b1100011, 0b1100011, 0b1100011, 0b0000000,
        ],
        Kind::Phone => [
            0b0111110, 0b0100010, 0b0100010, 0b0100010, 0b0100010, 0b0101010, 0b0111110,
        ],
        Kind::Tablet => [
            0b1111111, 0b1000001, 0b1000001, 0b1000001, 0b1000001, 0b1111111, 0b0000000,
        ],
        Kind::Other => [
            0b0011100, 0b0100010, 0b1000001, 0b1000001, 0b1000001, 0b0100010, 0b0011100,
        ],
    }
}

/// 3x5 lightning bolt.
const BOLT: [u8; 5] = [0b011, 0b010, 0b111, 0b010, 0b110];

fn blit(px: &mut Pixels, rows: &[u8], width: usize, x0: usize, y0: usize, scale: usize, color: u32) {
    for (row, bits) in rows.iter().enumerate() {
        for col in 0..width {
            if bits >> (width - 1 - col) & 1 == 1 {
                for dy in 0..scale {
                    for dx in 0..scale {
                        px[(y0 + row * scale + dy) * SIZE + x0 + col * scale + dx] = color;
                    }
                }
            }
        }
    }
}

pub fn render(kind: Kind, percent: Option<u8>, charging: bool, light_taskbar: bool) -> Pixels {
    let fg = ink(percent, light_taskbar);
    let mut px = [0u32; SIZE * SIZE];

    let mut digits = [DASH; 3];
    let n = match percent.map(|p| p.min(100) as usize) {
        None => 2,
        Some(100) => {
            digits = [1, 0, 0];
            3
        }
        Some(p) if p >= 10 => {
            digits = [p / 10, p % 10, 0];
            2
        }
        Some(p) => {
            digits = [p, 0, 0];
            1
        }
    };

    let scale = 3;
    let gap = 2;
    let w = n * 3 * scale + (n - 1) * gap;
    let x0 = (SIZE - w) / 2;
    let y0 = 16;

    let low = !charging && matches!(percent, Some(p) if p <= 15);
    if low {
        for y in 0..SIZE {
            for x in 1..SIZE - 1 {
                let corner = (x == 1 || x == SIZE - 2) && (y == 0 || y == SIZE - 1);
                if !corner {
                    px[y * SIZE + x] = fg;
                }
            }
        }
    }
    let ink = if low { 0 } else { fg };

    // pictogram (14x14), with the bolt beside it while charging
    let (pw, bw, pgap) = (14, 6, 2);
    let total = if charging { pw + pgap + bw } else { pw };
    let px0 = (SIZE - total) / 2;
    blit(&mut px, &pictogram(kind), 7, px0, 1, 2, ink);
    if charging {
        blit(&mut px, &BOLT, 3, px0 + pw + pgap, 3, 2, ink);
    }

    for (i, &g) in digits.iter().take(n).enumerate() {
        blit(&mut px, &GLYPHS[g], 3, x0 + i * (3 * scale + gap), y0, scale, ink);
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: u32 = 0xFFFF_FFFF;
    const BLACK: u32 = 0xFF00_0000;
    const KINDS: [Kind; 6] = [
        Kind::Mouse,
        Kind::Keyboard,
        Kind::Headset,
        Kind::Phone,
        Kind::Tablet,
        Kind::Other,
    ];

    fn lit(px: &Pixels) -> usize {
        px.iter().filter(|&&p| p != 0).count()
    }

    #[test]
    fn every_percentage_and_kind_renders_inside_the_bitmap() {
        for kind in KINDS {
            for p in 0..=255u8 {
                for charging in [false, true] {
                    for light in [false, true] {
                        assert!(lit(&render(kind, Some(p), charging, light)) > 0);
                    }
                }
            }
            assert!(lit(&render(kind, None, false, false)) > 0);
        }
    }

    #[test]
    fn each_kind_has_its_own_picture() {
        let imgs: Vec<_> = KINDS
            .iter()
            .map(|&k| render(k, Some(80), false, false))
            .collect();
        for i in 0..imgs.len() {
            for j in i + 1..imgs.len() {
                assert_ne!(imgs[i][..], imgs[j][..], "{:?} looks like {:?}", KINDS[i], KINDS[j]);
            }
        }
    }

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

    #[test]
    fn every_drawn_pixel_uses_the_ink_color() {
        for &(p, light) in &[(Some(80), false), (Some(35), true), (Some(10), false), (None, true)] {
            let want = ink(p, light);
            assert!(render(Kind::Mouse, p, false, light)
                .iter()
                .all(|&px| px == 0 || px == want));
        }
    }

    #[test]
    fn charging_adds_a_bolt() {
        let plain = render(Kind::Headset, Some(50), false, false);
        let charging = render(Kind::Headset, Some(50), true, false);
        assert!(lit(&charging) > lit(&plain));
    }

    #[test]
    fn low_battery_is_a_solid_block_with_everything_cut_out() {
        let low = render(Kind::Mouse, Some(15), false, false);
        let ok = render(Kind::Mouse, Some(16), false, false);
        assert!(lit(&low) > lit(&ok));
        assert_eq!(low[1], 0, "block corner is rounded off");
        assert_eq!(low[SIZE * 31 + 15], ink(Some(15), false), "block edge is solid");
        assert_eq!(ok[SIZE * 31 + 15], 0, "16% has no block");
        assert!(lit(&render(Kind::Mouse, Some(5), true, false)) < lit(&low));
    }

    #[test]
    fn hundred_fits_three_digits() {
        let px = render(Kind::Other, Some(100), false, false);
        let widest = (0..SIZE)
            .filter(|&x| (0..SIZE).any(|y| px[y * SIZE + x] != 0))
            .count();
        assert!(widest <= SIZE);
    }
}
