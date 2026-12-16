//! Volume ramps and telling our changes from the user's. Pure functions.
//!
//! Session volumes are Windows' per-app scalar (0.0–1.0, what the Volume Mixer
//! shows). Ramps move linearly in dB relative to the app's own volume, which
//! sounds even, unlike a linear fade of the scalar.

use std::time::Duration;

/// Time between ramp steps.
pub const STEP: Duration = Duration::from_millis(20);

/// How far a session volume may drift from what we set and still be ours.
/// Windows stores the float we give it, so this only absorbs rounding.
pub const TOLERANCE: f32 = 0.002;

pub fn db_to_linear(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// Relative dB of `volume` against `original`. A silent original is 0 dB:
/// there's nothing to ramp.
pub fn relative_db(volume: f32, original: f32) -> f32 {
    if original <= 0.0 || volume <= 0.0 {
        return 0.0;
    }
    20.0 * (volume / original).log10()
}

/// The dB points of a ramp from `from_db` to `to_db` taking `ms`, one per
/// [`STEP`]: the first is exactly `from_db`, the last exactly `to_db`, and there
/// are `ceil(ms / STEP)` steps after the first (at least one).
pub fn steps_db(from_db: f32, to_db: f32, ms: u32) -> Vec<f32> {
    let step_ms = STEP.as_millis() as u32;
    let n = ms.div_ceil(step_ms).max(1);
    (0..=n)
        .map(|i| match i {
            0 => from_db,
            i if i == n => to_db,
            i => from_db + (to_db - from_db) * (i as f32 / n as f32),
        })
        .collect()
}

/// The session volumes to set, in order, to ramp an app whose own volume is
/// `original` from `from_db` to `to_db` relative to it. The starting point is
/// left out: the session is already there. Ending at 0 dB gives exactly
/// `original` back.
pub fn volumes(original: f32, from_db: f32, to_db: f32, ms: u32) -> Vec<f32> {
    steps_db(from_db, to_db, ms)
        .into_iter()
        .skip(1)
        .map(|db| if db == 0.0 { original } else { (original * db_to_linear(db)).clamp(0.0, 1.0) })
        .collect()
}

/// Whether someone else changed a session's volume since we last set it.
pub fn user_changed(current: f32, last_set: f32) -> bool {
    (current - last_set).abs() > TOLERANCE
}

/// Whether a volume lies on a ramp between `a` and `b` (either way round), so
/// we may have left it there. Used after a crash, when we don't know how far
/// the ramp got.
pub fn on_ramp(volume: f32, a: f32, b: f32) -> bool {
    volume >= a.min(b) - TOLERANCE && volume <= a.max(b) + TOLERANCE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_start_and_end_exactly() {
        let steps = steps_db(0.0, -15.0, 500);
        assert_eq!(steps.first(), Some(&0.0));
        assert_eq!(steps.last(), Some(&-15.0));
        let back = steps_db(-7.3, 0.0, 1000);
        assert_eq!(back.first(), Some(&-7.3));
        assert_eq!(back.last(), Some(&0.0));
    }

    #[test]
    fn step_count_comes_from_the_ramp_time() {
        assert_eq!(steps_db(0.0, -15.0, 500).len(), 25 + 1);
        assert_eq!(steps_db(0.0, -15.0, 1000).len(), 50 + 1);
        assert_eq!(steps_db(0.0, -15.0, 30).len(), 2 + 1, "a partial step rounds up");
        assert_eq!(steps_db(0.0, -15.0, 0).len(), 1 + 1, "no ramp still sets the end");
    }

    #[test]
    fn steps_are_monotonic_and_even_in_db() {
        let down = steps_db(0.0, -15.0, 500);
        assert!(down.windows(2).all(|w| w[1] < w[0]));
        let gaps: Vec<f32> = down.windows(2).map(|w| w[0] - w[1]).collect();
        assert!(gaps.iter().all(|g| (g - 0.6).abs() < 1e-4));
        let up = steps_db(-15.0, 0.0, 1000);
        assert!(up.windows(2).all(|w| w[1] > w[0]));
    }

    #[test]
    fn volumes_scale_the_apps_own_level() {
        let v = volumes(0.5, 0.0, -20.0, 40);
        assert_eq!(v.len(), 2);
        assert!((v[0] - 0.5 * db_to_linear(-10.0)).abs() < 1e-6);
        assert!((v[1] - 0.05).abs() < 1e-6);
        let back = volumes(0.5, -20.0, 0.0, 40);
        assert_eq!(back.last(), Some(&0.5), "restores exactly");
        assert!(volumes(0.0, 0.0, -15.0, 100).iter().all(|&v| v == 0.0));
    }

    #[test]
    fn relative_db_round_trips() {
        assert!((relative_db(0.05, 0.5) + 20.0).abs() < 1e-4);
        assert_eq!(relative_db(0.0, 0.5), 0.0);
        assert_eq!(relative_db(0.3, 0.0), 0.0);
    }

    #[test]
    fn detects_user_changes() {
        assert!(!user_changed(0.177_827_95, 0.177_828));
        assert!(user_changed(0.4, 0.177_828));
        assert!(user_changed(0.17, 0.177_828));
        assert!(on_ramp(0.3, 1.0, 0.18));
        assert!(on_ramp(0.18, 0.18, 1.0));
        assert!(!on_ramp(0.1, 1.0, 0.18));
        assert!(!on_ramp(0.02, 0.5, 0.09));
    }
}
