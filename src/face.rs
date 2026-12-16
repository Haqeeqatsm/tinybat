//! The tray icon: ONE static face per device. Rounded outline, the device glyph (a bolt
//! beside it while charging), the short device name and the battery number, big.
//!
//!   outline, glyph, name, number   white on a dark taskbar, near-black on a light one
//!   everything                     red below 20% (not while charging), same red as the bar
//!
//! Drawn at the real tray size with 4x4 supersampling, so edges stay smooth instead of being
//! blurred by Windows scaling. Pure Rust, no OS calls: tested everywhere. The font is Inter
//! (SIL OFL), subset to printable ASCII (about 10 KB per weight) and embedded.
//!
//! Small tray sizes (100% to 150% display scaling) cannot fit a readable name, so below
//! `MIN_NAME_SIZE` the name row is left out and the glyph and number get the room instead.
//! The full name is always in the tooltip.

use crate::battery::Kind;
use crate::icon::ink;
use fontdue::{Font, FontSettings};
use std::sync::OnceLock;

/// Tray icons smaller than this (in pixels) leave the name out: it would be a smudge.
pub const MIN_NAME_SIZE: usize = 32;

const SAMPLES: usize = 4;

static BOLD: &[u8] = include_bytes!("../assets/Inter-Bold-sub.otf");
static SEMI: &[u8] = include_bytes!("../assets/Inter-SemiBold-sub.otf");

fn font(bold: bool) -> &'static Font {
    static B: OnceLock<Font> = OnceLock::new();
    static S: OnceLock<Font> = OnceLock::new();
    let (cell, data) = if bold { (&B, BOLD) } else { (&S, SEMI) };
    cell.get_or_init(|| Font::from_bytes(data, FontSettings::default()).expect("embedded font"))
}

// ---- shapes ----

enum Shape {
    /// Rounded rectangle, filled or (with `stroke`) just its outline of that width.
    RRect { x: f32, y: f32, w: f32, h: f32, r: f32, stroke: Option<f32> },
    /// Line with round ends.
    Seg { a: (f32, f32), b: (f32, f32), w: f32 },
    /// Upper half of a ring (the headband).
    HalfRing { cx: f32, cy: f32, r: f32, w: f32 },
    Disc { cx: f32, cy: f32, r: f32 },
    Poly(Vec<(f32, f32)>),
}

fn sd_rrect(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let qx = (px - cx).abs() - (w / 2.0 - r);
    let qy = (py - cy).abs() - (h / 2.0 - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

fn sd_seg(px: f32, py: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 { 0.0 } else { (((px - a.0) * dx + (py - a.1) * dy) / len2).clamp(0.0, 1.0) };
    (px - (a.0 + t * dx)).hypot(py - (a.1 + t * dy))
}

impl Shape {
    fn contains(&self, px: f32, py: f32) -> bool {
        match self {
            Shape::RRect { x, y, w, h, r, stroke } => {
                let d = sd_rrect(px, py, *x, *y, *w, *h, *r);
                match stroke {
                    None => d <= 0.0,
                    Some(sw) => d.abs() <= sw / 2.0,
                }
            }
            Shape::Seg { a, b, w } => sd_seg(px, py, *a, *b) <= w / 2.0,
            Shape::HalfRing { cx, cy, r, w } => {
                py <= *cy && ((px - cx).hypot(py - cy) - r).abs() <= w / 2.0
            }
            Shape::Disc { cx, cy, r } => (px - cx).hypot(py - cy) <= *r,
            Shape::Poly(pts) => {
                let mut inside = false;
                let mut j = pts.len() - 1;
                for i in 0..pts.len() {
                    let ((xi, yi), (xj, yj)) = (pts[i], pts[j]);
                    if (yi > py) != (yj > py) && px < (xj - xi) * (py - yi) / (yj - yi) + xi {
                        inside = !inside;
                    }
                    j = i;
                }
                inside
            }
        }
    }
}

/// Device glyph in a `g` x `g` box at (x, y), as shapes. `sw` is the line weight in pixels.
fn glyph(kind: Kind, x: f32, y: f32, g: f32, sw: f32) -> Vec<Shape> {
    let rr = |u: f32, v: f32, w: f32, h: f32, r: f32, stroke: Option<f32>| Shape::RRect {
        x: x + u * g,
        y: y + v * g,
        w: w * g,
        h: h * g,
        r: r * g,
        stroke,
    };
    let seg = |a: (f32, f32), b: (f32, f32)| Shape::Seg {
        a: (x + a.0 * g, y + a.1 * g),
        b: (x + b.0 * g, y + b.1 * g),
        w: sw,
    };
    match kind {
        Kind::Mouse => vec![
            rr(0.22, 0.04, 0.56, 0.92, 0.28, Some(sw)),
            seg((0.5, 0.04), (0.5, 0.40)),
            seg((0.22, 0.40), (0.78, 0.40)),
        ],
        Kind::Headset => vec![
            Shape::HalfRing { cx: x + 0.5 * g, cy: y + 0.52 * g, r: 0.40 * g, w: sw },
            rr(0.0, 0.52, 0.22, 0.42, 0.08, None),
            rr(0.78, 0.52, 0.22, 0.42, 0.08, None),
        ],
        Kind::Keyboard => {
            let mut v = vec![rr(0.03, 0.20, 0.94, 0.60, 0.12, Some(sw))];
            for j in 0..4 {
                v.push(rr(0.20 + j as f32 * 0.17, 0.35, 0.09, 0.07, 0.02, None));
            }
            for j in 0..3 {
                v.push(rr(0.28 + j as f32 * 0.17, 0.49, 0.09, 0.07, 0.02, None));
            }
            v.push(seg((0.30, 0.67), (0.70, 0.67)));
            v
        }
        Kind::Phone => vec![
            rr(0.24, 0.02, 0.52, 0.96, 0.13, Some(sw)),
            seg((0.42, 0.83), (0.58, 0.83)),
        ],
        Kind::Tablet => vec![
            rr(0.04, 0.16, 0.92, 0.68, 0.10, Some(sw)),
            Shape::Disc { cx: x + 0.86 * g, cy: y + 0.50 * g, r: (0.045 * g).max(0.5) },
        ],
        Kind::Other => vec![
            rr(0.04, 0.24, 0.80, 0.52, 0.12, Some(sw)),
            rr(0.88, 0.40, 0.10, 0.20, 0.04, None),
        ],
    }
}

fn bolt(x: f32, y: f32, w: f32, h: f32) -> Shape {
    const PTS: [(f32, f32); 6] = [(0.60, 0.0), (0.10, 0.58), (0.45, 0.58), (0.34, 1.0), (0.90, 0.38), (0.54, 0.38)];
    Shape::Poly(PTS.iter().map(|&(u, v)| (x + u * w, y + v * h)).collect())
}

/// Union of all shapes into `cov` (0.0 to 1.0 coverage), supersampled.
fn raster(shapes: &[Shape], size: usize, cov: &mut [f32]) {
    let n = (SAMPLES * SAMPLES) as f32;
    for py in 0..size {
        for px in 0..size {
            let mut hits = 0u32;
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let x = px as f32 + (sx as f32 + 0.5) / SAMPLES as f32;
                    let y = py as f32 + (sy as f32 + 0.5) / SAMPLES as f32;
                    if shapes.iter().any(|s| s.contains(x, y)) {
                        hits += 1;
                    }
                }
            }
            let i = py * size + px;
            cov[i] = cov[i].max(hits as f32 / n);
        }
    }
}

// ---- text ----

fn ascii(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_graphic() || *c == ' ').collect()
}

fn text_width(f: &Font, s: &str, px: f32) -> f32 {
    s.chars().map(|c| f.metrics(c, px).advance_width).sum()
}

/// Largest size up to `max_px` whose text fits `max_w` (may be smaller than any floor).
fn fit_px(f: &Font, s: &str, max_px: f32, max_w: f32) -> f32 {
    let w = text_width(f, s, max_px);
    if w <= max_w { max_px } else { max_px * max_w / w }
}

fn ellipsize(f: &Font, s: &str, px: f32, max_w: f32) -> String {
    if text_width(f, s, px) <= max_w + 0.75 {
        return s.to_string();
    }
    let mut cut = s.to_string();
    while !cut.is_empty() && text_width(f, &format!("{cut}.."), px) > max_w {
        cut.pop();
    }
    format!("{cut}..")
}

/// Blend glyph coverage into `cov`, baseline at `baseline`, left edge at `x`.
fn draw_text(cov: &mut [f32], size: usize, f: &Font, s: &str, px: f32, x: f32, baseline: f32) {
    let mut pen = x;
    for ch in s.chars() {
        let (m, bmp) = f.rasterize(ch, px);
        let gx = (pen + m.xmin as f32).round() as i32;
        let gy = (baseline - m.ymin as f32 - m.height as f32).round() as i32;
        for row in 0..m.height {
            for col in 0..m.width {
                let (tx, ty) = (gx + col as i32, gy + row as i32);
                if tx < 0 || ty < 0 || tx >= size as i32 || ty >= size as i32 {
                    continue;
                }
                let i = ty as usize * size + tx as usize;
                cov[i] = cov[i].max(bmp[row * m.width + col] as f32 / 255.0);
            }
        }
        pen += m.advance_width;
    }
}

// ---- names ----

/// Words that say nothing about *which* device it is. Dropped to make the name fit.
const FILLER: &[&str] = &[
    "pulsar", "logitech", "logi", "razer", "hyperx", "turtle", "beach", "moondrop", "keychron",
    "wireless", "gaming", "mouse", "keyboard", "headset", "headphones", "dongle", "receiver",
    "lightspeed", "8k", "4k", "bluetooth", "usb", "device", "series", "the",
];

/// Candidate short names for the icon, longest first: "MX Master 3S" gives
/// ["MX Master 3S", "MX Master", "MX"]; "Pulsar X2 CrazyLight" gives ["X2 CrazyLight", "X2"].
pub fn name_candidates(name: &str) -> Vec<String> {
    let clean = ascii(name);
    let all: Vec<&str> = clean.split_whitespace().collect();
    let mut kept: Vec<&str> = all.iter().copied().filter(|w| !FILLER.contains(&w.to_lowercase().as_str())).collect();
    if kept.is_empty() {
        kept = all.iter().copied().take(1).collect(); // "Pulsar 8K Dongle" -> "Pulsar"
    }
    let mut out: Vec<String> = Vec::new();
    for n in (1..=kept.len().min(3)).rev() {
        let c = kept[..n].join(" ");
        if !out.contains(&c) {
            out.push(c);
        }
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

/// The name text and size that go on the icon: the longest candidate that fits without
/// shrinking much, else the shortest one cut off with "..".
fn pick_name(f: &Font, name: &str, max_px: f32, max_w: f32) -> (String, f32) {
    let cands = name_candidates(name);
    for c in &cands {
        let px = fit_px(f, c, max_px, max_w);
        if px >= max_px * 0.8 {
            return (c.clone(), px);
        }
    }
    let px = max_px * 0.8;
    let last = cands.last().cloned().unwrap_or_default();
    (ellipsize(f, &last, px, max_w), px)
}

// ---- the face ----

/// `size` x `size` pixels, 0xAARRGGBB (straight alpha), top-down rows.
pub fn render(kind: Kind, name: &str, percent: Option<u8>, charging: bool, light: bool, size: usize) -> Vec<u32> {
    let size = size.max(8);
    let s = size as f32;
    let low = !charging && matches!(percent, Some(p) if p < 20);
    let color = if low { ink(percent, light) } else { ink(None, light) };
    let with_name = size >= MIN_NAME_SIZE;

    let mut shapes: Vec<Shape> = Vec::new();

    // outline: thick enough to survive 16 px
    let sw = (s * 0.075).max(1.4);
    let inset = sw / 2.0 + s * 0.02;
    shapes.push(Shape::RRect {
        x: inset,
        y: inset,
        w: s - 2.0 * inset,
        h: s - 2.0 * inset,
        r: s * 0.24,
        stroke: Some(sw),
    });
    let inner_w = s - 2.0 * (inset + sw / 2.0 + s * 0.06);

    // glyph row (with the bolt beside it while charging)
    let (g, row_y) = if with_name { (s * 0.20, s * 0.135) } else { (s * 0.32, s * 0.13) };
    let line = (g * 0.13).max(1.0);
    let bolt_w = g * 0.62;
    let gap = g * 0.25;
    let row_w = if charging { g + gap + bolt_w } else { g };
    let row_x = (s - row_w) / 2.0;
    shapes.extend(glyph(kind, row_x, row_y, g, line));
    if charging {
        shapes.push(bolt(row_x + g + gap, row_y, bolt_w, g));
    }

    let mut cov = vec![0.0f32; size * size];
    raster(&shapes, size, &mut cov);

    // name row
    if with_name {
        let sf = font(false);
        let (text, px) = pick_name(sf, &ascii(name), s * 0.165, inner_w);
        let cap = sf.metrics('H', px).height as f32;
        let w = text_width(sf, &text, px);
        draw_text(&mut cov, size, sf, &text, px, (s - w) / 2.0, row_y + g + s * 0.05 + cap);
    }

    // number: the hero. Digits only, the % sign costs too much width.
    let bf = font(true);
    let text = match percent {
        Some(p) => p.min(100).to_string(),
        None => "--".to_string(),
    };
    let (max_px, baseline) = if with_name { (s * 0.40, s * 0.866) } else { (s * 0.46, s * 0.88) };
    let px = fit_px(bf, &text, max_px, inner_w);
    let w = text_width(bf, &text, px);
    draw_text(&mut cov, size, bf, &text, px, (s - w) / 2.0, baseline);

    cov.iter()
        .map(|&c| (((c.clamp(0.0, 1.0) * 255.0).round() as u32) << 24) | (color & 0x00FF_FFFF))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [Kind; 6] = [Kind::Mouse, Kind::Keyboard, Kind::Headset, Kind::Phone, Kind::Tablet, Kind::Other];
    const WHITE: u32 = 0x00FF_FFFF;
    const BLACK: u32 = 0x0000_0000;

    fn alpha_sum(px: &[u32]) -> u32 {
        px.iter().map(|p| p >> 24).sum()
    }

    fn colors(px: &[u32]) -> Vec<u32> {
        let mut v: Vec<u32> = px.iter().filter(|p| *p >> 24 != 0).map(|p| p & 0x00FF_FFFF).collect();
        v.dedup();
        v
    }

    #[test]
    fn every_kind_size_and_state_draws_inside_the_bitmap() {
        for kind in KINDS {
            for size in [16, 20, 24, 32, 40, 48, 64] {
                for (pct, charging) in [(Some(0), false), (Some(7), true), (Some(55), false), (Some(100), true), (Some(255), false), (None, false)] {
                    for light in [false, true] {
                        let px = render(kind, "Pulsar X2 CrazyLight", pct, charging, light, size);
                        assert_eq!(px.len(), size * size);
                        assert!(alpha_sum(&px) > 0, "{kind:?} {size} {pct:?} drew nothing");
                    }
                }
            }
        }
    }

    #[test]
    fn outline_and_text_follow_the_taskbar_theme() {
        for kind in KINDS {
            assert_eq!(colors(&render(kind, "X2", Some(80), false, false, 32)), vec![WHITE]);
            assert_eq!(colors(&render(kind, "X2", Some(80), false, true, 32)), vec![BLACK]);
        }
    }

    #[test]
    fn red_below_twenty_percent_unless_charging() {
        for light in [false, true] {
            let red = ink(Some(5), light) & 0x00FF_FFFF;
            assert_eq!(colors(&render(Kind::Mouse, "X2", Some(19), false, light, 32)), vec![red]);
            assert_ne!(colors(&render(Kind::Mouse, "X2", Some(20), false, light, 32)), vec![red]);
            assert_ne!(colors(&render(Kind::Mouse, "X2", Some(5), true, light, 32)), vec![red]);
        }
        assert_ne!(ink(Some(5), false), ink(Some(5), true));
    }

    #[test]
    fn charging_adds_a_bolt() {
        for kind in KINDS {
            for size in [20, 32] {
                let on = alpha_sum(&render(kind, "X2", Some(50), true, false, size));
                let off = alpha_sum(&render(kind, "X2", Some(50), false, false, size));
                assert!(on > off, "{kind:?} {size}");
            }
        }
    }

    #[test]
    fn every_kind_looks_different() {
        let imgs: Vec<_> = KINDS.iter().map(|&k| render(k, "X2", Some(80), false, false, 32)).collect();
        for i in 0..imgs.len() {
            for j in i + 1..imgs.len() {
                assert_ne!(imgs[i], imgs[j], "{:?} vs {:?}", KINDS[i], KINDS[j]);
            }
        }
    }

    #[test]
    fn the_name_shows_only_when_there_is_room_for_it() {
        let a = |size, name| render(Kind::Headset, name, Some(64), false, false, size);
        assert_ne!(a(32, "G522"), a(32, "Other"));
        assert_ne!(a(48, "G522"), a(48, "Other"));
        assert_eq!(a(24, "G522"), a(24, "Other"));
        assert_eq!(a(16, "G522"), a(16, "Other"));
    }

    #[test]
    fn different_percentages_look_different() {
        let a = render(Kind::Mouse, "X2", Some(87), false, false, 32);
        let b = render(Kind::Mouse, "X2", Some(88), false, false, 32);
        let none = render(Kind::Mouse, "X2", None, false, false, 32);
        assert_ne!(a, b);
        assert_ne!(a, none);
    }

    #[test]
    fn three_digits_stay_between_the_outline_walls() {
        // the outer columns hold only the outline, so they must look the same whatever the digits are
        let wide = render(Kind::Mouse, "X2", Some(100), false, false, 32);
        let none = render(Kind::Mouse, "X2", None, false, false, 32);
        for y in 0..32 {
            for x in (0..4).chain(28..32) {
                assert_eq!(wide[y * 32 + x], none[y * 32 + x], "digits touched the wall at ({x},{y})");
            }
        }
        assert_ne!(wide, none);
    }

    #[test]
    fn short_names() {
        assert_eq!(name_candidates("Pulsar X2 CrazyLight"), vec!["X2 CrazyLight", "X2"]);
        assert_eq!(name_candidates("Pulsar 8K Dongle"), vec!["Pulsar"]);
        assert_eq!(name_candidates("Logitech G522 LIGHTSPEED Wireless Gaming Headset"), vec!["G522"]);
        assert_eq!(name_candidates("MX Master 3S"), vec!["MX Master 3S", "MX Master", "MX"]);
        assert_eq!(name_candidates("HyperX Cloud Alpha Wireless"), vec!["Cloud Alpha", "Cloud"]);
        assert_eq!(name_candidates("Razer mouse"), vec!["Razer"]);
        assert_eq!(name_candidates(""), vec![""]);
        assert_eq!(name_candidates("Galaxy S24\u{2122}"), vec!["Galaxy S24", "Galaxy"]);
    }

    #[test]
    fn long_or_odd_names_never_break_the_icon() {
        for name in ["", "   ", "A very very very long device name indeed", "\u{30c7}\u{30d0}\u{30a4}\u{30b9}", "WWWWWWWWWWWW"] {
            let px = render(Kind::Other, name, Some(42), false, true, 32);
            assert!(alpha_sum(&px) > 0);
        }
    }
}
