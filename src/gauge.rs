//! Tray icon as a picture: a big, recognizable silhouette of the device that fills up
//! from the bottom like a battery gauge (the empty part is a faint ghost). The fill color
//! shows the level. Drawn at the real tray size with 4x4 supersampling, so edges are
//! smooth instead of blurred by Windows scaling.

use crate::battery::Kind;
use crate::icon::ink;

const GHOST: f32 = 0.28; // opacity of the unfilled part
const SAMPLES: usize = 4;

fn rrect(x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> bool {
    if x < x0 || x > x1 || y < y0 || y > y1 {
        return false;
    }
    let cx = x.clamp(x0 + r, x1 - r);
    let cy = y.clamp(y0 + r, y1 - r);
    (x - cx).powi(2) + (y - cy).powi(2) <= r * r
}

fn within(v: f32, a: f32, b: f32) -> bool {
    v >= a && v <= b
}

/// Vertical extent of each silhouette, so 50% fills half of the *shape*.
fn extent(kind: Kind) -> (f32, f32) {
    match kind {
        Kind::Mouse => (0.06, 0.94),
        Kind::Keyboard => (0.25, 0.75),
        Kind::Headset => (0.12, 0.84),
        Kind::Phone => (0.04, 0.96),
        Kind::Tablet => (0.18, 0.82),
        Kind::Other => (0.08, 0.92),
    }
}

/// Is the unit-square point part of the silhouette?
pub fn inside(kind: Kind, x: f32, y: f32) -> bool {
    match kind {
        Kind::Mouse => {
            rrect(x, y, 0.28, 0.06, 0.72, 0.94, 0.22)
                && !(within(x, 0.47, 0.53) && y < 0.40) // split between the buttons
                && !within(y, 0.38, 0.43) // line under the buttons
        }
        Kind::Keyboard => {
            if !rrect(x, y, 0.04, 0.25, 0.96, 0.75, 0.07) {
                return false;
            }
            let key_row = |y0: f32, y1: f32| {
                within(y, y0, y1)
                    && (0..5).any(|i| {
                        let x0 = 0.12 + 0.17 * i as f32;
                        within(x, x0, x0 + 0.11)
                    })
            };
            !(key_row(0.33, 0.42) || key_row(0.46, 0.55) || (within(y, 0.60, 0.68) && within(x, 0.25, 0.75)))
        }
        Kind::Headset => {
            let d = ((x - 0.5).powi(2) + (y - 0.52).powi(2)).sqrt();
            (within(d, 0.30, 0.40) && y < 0.54)
                || rrect(x, y, 0.06, 0.48, 0.26, 0.84, 0.08)
                || rrect(x, y, 0.74, 0.48, 0.94, 0.84, 0.08)
        }
        Kind::Phone => {
            rrect(x, y, 0.28, 0.04, 0.72, 0.96, 0.10)
                && !(within(x, 0.42, 0.58) && within(y, 0.09, 0.12))
                && ((x - 0.5).powi(2) + (y - 0.88).powi(2)).sqrt() > 0.04
        }
        Kind::Tablet => {
            rrect(x, y, 0.08, 0.18, 0.92, 0.82, 0.08)
                && ((x - 0.855).powi(2) + (y - 0.5).powi(2)).sqrt() > 0.035
        }
        Kind::Other => ((x - 0.5).powi(2) + (y - 0.5).powi(2)).sqrt() <= 0.42,
    }
}

const BOLT: [(f32, f32); 7] = [
    (0.78, 0.42),
    (0.56, 0.70),
    (0.70, 0.70),
    (0.60, 0.98),
    (0.92, 0.62),
    (0.76, 0.62),
    (0.88, 0.42),
];

/// Even-odd point-in-polygon, with the polygon scaled about its center by `grow`.
fn in_bolt(x: f32, y: f32, grow: f32) -> bool {
    let (cx, cy) = (0.74, 0.70);
    let pts: Vec<(f32, f32)> = BOLT
        .iter()
        .map(|&(px, py)| (cx + (px - cx) * grow, cy + (py - cy) * grow))
        .collect();
    let mut inside = false;
    let mut j = pts.len() - 1;
    for i in 0..pts.len() {
        let (xi, yi) = pts[i];
        let (xj, yj) = pts[j];
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn argb(color: u32, alpha: f32) -> u32 {
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    (a << 24) | (color & 0x00FF_FFFF)
}

/// `size` x `size` pixels, 0xAARRGGBB (straight alpha), top-down rows.
pub fn render(kind: Kind, percent: Option<u8>, charging: bool, light: bool, size: usize) -> Vec<u32> {
    let color = ink(percent, light);
    let plain = ink(None, light);
    let (top, bottom) = extent(kind);
    // fill line: everything below it is "full"
    let line = percent.map(|p| bottom - (bottom - top) * p.min(100) as f32 / 100.0);
    let n = (SAMPLES * SAMPLES) as f32;
    let mut out = vec![0u32; size * size];

    for py in 0..size {
        for px in 0..size {
            let (mut full, mut ghost, mut halo, mut bolt) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let x = (px as f32 + (sx as f32 + 0.5) / SAMPLES as f32) / size as f32;
                    let y = (py as f32 + (sy as f32 + 0.5) / SAMPLES as f32) / size as f32;
                    if charging {
                        if in_bolt(x, y, 1.0) {
                            bolt += 1.0;
                            continue;
                        }
                        if in_bolt(x, y, 1.45) {
                            halo += 1.0;
                            continue;
                        }
                    }
                    if inside(kind, x, y) {
                        match line {
                            Some(l) if y >= l => full += 1.0,
                            _ => ghost += 1.0,
                        }
                    }
                }
            }
            let _ = halo; // cut out: contributes nothing, which separates the bolt
            let a_fill = full / n;
            let a_ghost = ghost / n * if percent.is_some() { GHOST } else { 0.6 };
            let a_bolt = bolt / n;
            let body = a_fill + a_ghost;
            out[py * size + px] = if a_bolt > 0.0 && a_bolt >= body {
                argb(plain, a_bolt)
            } else if a_bolt > 0.0 {
                argb(plain, a_bolt.max(body))
            } else {
                // percent None draws the ghost in the plain color
                argb(if percent.is_some() { color } else { plain }, body)
            };
        }
    }
    out
}

/// Same picture with a solid outline of `outline` (0xRRGGBB) `radius` pixels wide around
/// it, so it stays readable on any background.
pub fn render_outlined(
    kind: Kind,
    percent: Option<u8>,
    charging: bool,
    light: bool,
    size: usize,
    outline: u32,
    radius: usize,
) -> Vec<u32> {
    let body = render(kind, percent, charging, light, size);
    let alpha = |i: usize| (body[i] >> 24) as f32 / 255.0;
    let r = radius as i32;
    let mut out = vec![0u32; size * size];
    for y in 0..size as i32 {
        for x in 0..size as i32 {
            // strongest nearby body pixel within the radius
            let mut near = 0.0f32;
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx * dx + dy * dy > r * r + 1 {
                        continue;
                    }
                    let (nx, ny) = (x + dx, y + dy);
                    if nx >= 0 && ny >= 0 && (nx as usize) < size && (ny as usize) < size {
                        near = near.max(alpha(ny as usize * size + nx as usize));
                    }
                }
            }
            let i = y as usize * size + x as usize;
            let a = alpha(i);
            let o = near * (1.0 - a);
            let total = a + o;
            if total <= 0.0 {
                continue;
            }
            let ch = |shift: u32| {
                let b = ((body[i] >> shift) & 0xFF) as f32;
                let c = ((outline >> shift) & 0xFF) as f32;
                ((b * a + c * o) / total).round() as u32
            };
            out[i] = ((total.min(1.0) * 255.0).round() as u32) << 24 | ch(16) << 16 | ch(8) << 8 | ch(0);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [Kind; 6] = [
        Kind::Mouse,
        Kind::Keyboard,
        Kind::Headset,
        Kind::Phone,
        Kind::Tablet,
        Kind::Other,
    ];

    fn alpha_sum(px: &[u32]) -> u32 {
        px.iter().map(|p| p >> 24).sum()
    }

    #[test]
    fn every_kind_and_size_draws_inside_the_bitmap() {
        for kind in KINDS {
            for size in [16, 20, 24, 32, 48] {
                let px = render(kind, Some(60), false, false, size);
                assert_eq!(px.len(), size * size);
                assert!(alpha_sum(&px) > 0);
            }
        }
    }

    #[test]
    fn fuller_battery_means_more_ink() {
        for kind in KINDS {
            let mut last = 0;
            for p in [0u8, 25, 50, 75, 100] {
                let s = alpha_sum(&render(kind, Some(p), false, false, 32));
                assert!(s >= last, "{kind:?} at {p}% got fainter");
                last = s;
            }
            assert!(last > alpha_sum(&render(kind, Some(0), false, false, 32)));
        }
    }

    #[test]
    fn kinds_look_different() {
        let imgs: Vec<_> = KINDS.iter().map(|&k| render(k, Some(80), false, false, 32)).collect();
        for i in 0..imgs.len() {
            for j in i + 1..imgs.len() {
                assert_ne!(imgs[i], imgs[j], "{:?} vs {:?}", KINDS[i], KINDS[j]);
            }
        }
    }

    #[test]
    fn charging_changes_the_picture() {
        for kind in KINDS {
            assert_ne!(
                render(kind, Some(50), false, false, 32),
                render(kind, Some(50), true, false, 32)
            );
        }
    }

    #[test]
    fn color_follows_level_and_no_reading_is_plain() {
        let rgb = |px: &[u32]| px.iter().find(|p| *p >> 24 == 255).map(|p| p & 0xFFFFFF);
        let green = render(Kind::Phone, Some(90), false, false, 32);
        let red = render(Kind::Phone, Some(10), false, false, 32);
        assert_eq!(rgb(&green), Some(ink(Some(90), false) & 0xFFFFFF));
        assert_eq!(rgb(&red), Some(ink(Some(10), false) & 0xFFFFFF));
        let none = render(Kind::Phone, None, false, true, 32);
        assert!(none.iter().all(|p| p >> 24 == 0 || p & 0xFFFFFF == ink(None, true) & 0xFFFFFF));
    }

    #[test]
    fn outline_surrounds_the_picture() {
        let plain = render(Kind::Mouse, Some(80), false, false, 40);
        let outlined = render_outlined(Kind::Mouse, Some(80), false, false, 40, 0xFFFFFF, 2);
        assert!(alpha_sum(&outlined) > alpha_sum(&plain));
        // somewhere a pixel that was empty is now a white outline pixel
        assert!(plain.iter().zip(&outlined).any(|(p, o)| p >> 24 == 0 && o >> 24 > 128 && o & 0xFFFFFF == 0xFFFFFF));
        // pixels fully inside the picture keep the picture's color
        let i = plain.iter().position(|p| p >> 24 == 255).unwrap();
        assert_eq!(outlined[i], plain[i]);
    }
}
