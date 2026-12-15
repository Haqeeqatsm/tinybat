//! Auto-scroll for names that do not fit: wait, glide to the end, wait, start over.

const PAUSE_START_MS: u64 = 1000;
const PAUSE_END_MS: u64 = 1200;
const SPEED_PX_PER_S: u64 = 40;

/// How far (in pixels) to shift the text left, `elapsed_ms` after the window opened.
/// `overflow` is how many pixels wider the text is than the room for it.
pub fn offset(elapsed_ms: u64, overflow: i32) -> i32 {
    if overflow <= 0 {
        return 0;
    }
    let overflow = overflow as u64;
    let glide = overflow * 1000 / SPEED_PX_PER_S;
    let t = elapsed_ms % (PAUSE_START_MS + glide + PAUSE_END_MS);
    if t < PAUSE_START_MS {
        0
    } else if t < PAUSE_START_MS + glide {
        ((t - PAUSE_START_MS) * SPEED_PX_PER_S / 1000) as i32
    } else {
        overflow as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_means_no_scroll() {
        assert_eq!(offset(5000, 0), 0);
        assert_eq!(offset(5000, -10), 0);
    }

    #[test]
    fn waits_glides_waits_and_loops() {
        // 80 px of overflow = 2 s of gliding; cycle = 1 + 2 + 1.2 s
        assert_eq!(offset(0, 80), 0);
        assert_eq!(offset(999, 80), 0);
        assert_eq!(offset(2000, 80), 40);
        assert_eq!(offset(3500, 80), 80);
        assert_eq!(offset(4200, 80), 0); // started over
        for t in (0..20_000).step_by(37) {
            assert!((0..=80).contains(&offset(t, 80)));
        }
    }
}
