//! Draws the tray icon pixel by pixel with a built-in 3x5 digit font: no fonts, no GDI
//! text, no colors. White digits on a dark taskbar, black on a light one.
//!
//!   digits      the battery percentage
//!   underline   charging
//!   inverted    15% or less (digits cut out of a solid block)
//!   --          no reading yet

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

pub fn render(percent: Option<u8>, charging: bool, light_taskbar: bool) -> Pixels {
    let fg: u32 = if light_taskbar {
        0xFF00_0000
    } else {
        0xFFFF_FFFF
    };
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

    let scale = if n == 3 { 3 } else { 4 }; // "100" needs the smaller size to fit
    let gap = 2;
    let w = n * 3 * scale + (n - 1) * gap;
    let h = 5 * scale;
    let x0 = (SIZE - w) / 2;
    let y0 = (27 - h) / 2; // rows 25..28 are kept for the charging underline

    let low = !charging && matches!(percent, Some(p) if p <= 15);
    if low {
        let (bx0, bx1, by0, by1) = (1, SIZE - 2, y0 - 2, y0 + h + 1);
        for y in by0..=by1 {
            for x in bx0..=bx1 {
                let corner = (x == bx0 || x == bx1) && (y == by0 || y == by1);
                if !corner {
                    px[y * SIZE + x] = fg;
                }
            }
        }
    }
    let ink = if low { 0 } else { fg };

    for (i, &g) in digits.iter().take(n).enumerate() {
        let gx = x0 + i * (3 * scale + gap);
        for (row, bits) in GLYPHS[g].iter().enumerate() {
            for col in 0..3 {
                if bits >> (2 - col) & 1 == 1 {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            px[(y0 + row * scale + dy) * SIZE + gx + col * scale + dx] = ink;
                        }
                    }
                }
            }
        }
    }

    if charging {
        for y in 25..28 {
            for x in x0..x0 + w {
                px[y * SIZE + x] = fg;
            }
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: u32 = 0xFFFF_FFFF;
    const BLACK: u32 = 0xFF00_0000;

    fn lit(px: &Pixels) -> usize {
        px.iter().filter(|&&p| p != 0).count()
    }

    #[test]
    fn every_percentage_renders_without_leaving_the_bitmap() {
        for p in 0..=255u8 {
            for charging in [false, true] {
                for light in [false, true] {
                    let px = render(Some(p), charging, light);
                    assert!(lit(&px) > 0, "percent {p} drew nothing");
                }
            }
        }
        assert!(lit(&render(None, false, false)) > 0);
    }

    #[test]
    fn theme_picks_the_ink_color() {
        assert!(render(Some(50), false, false)
            .iter()
            .all(|&p| p == 0 || p == WHITE));
        assert!(render(Some(50), false, true)
            .iter()
            .all(|&p| p == 0 || p == BLACK));
    }

    #[test]
    fn charging_adds_an_underline() {
        let plain = render(Some(50), false, false);
        let charging = render(Some(50), true, false);
        assert!(lit(&charging) > lit(&plain));
        assert_eq!(plain[26 * SIZE + 16], 0);
        assert_eq!(charging[26 * SIZE + 16], WHITE);
    }

    #[test]
    fn low_battery_is_a_solid_block_with_the_digits_cut_out() {
        let low = render(Some(15), false, false);
        let ok = render(Some(16), false, false);
        assert!(lit(&low) > lit(&ok));
        assert_eq!(low[SIZE + 1], 0, "block corner is rounded off");
        assert_eq!(low[SIZE + 2], WHITE, "block edge is solid");
        assert_eq!(
            low[4 * SIZE + 8],
            0,
            "top of the digit 1 is cut out of the block"
        );
        assert_eq!(ok[SIZE + 2], 0, "16% has no block");
        // charging at a low level shows the normal charging look, not the warning block
        assert!(lit(&render(Some(5), true, false)) < lit(&low));
    }

    #[test]
    fn hundred_fits_three_digits() {
        let px = render(Some(100), false, false);
        let widest = (0..SIZE)
            .filter(|&x| (0..SIZE).any(|y| px[y * SIZE + x] != 0))
            .count();
        assert!(widest <= SIZE);
    }
}
