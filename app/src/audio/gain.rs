//! Decibel helpers and the gain an ad plays at.

/// The highest true peak an ad may reach after gain, in dBTP.
pub const PEAK_CEILING_DBTP: f64 = -1.0;

/// The most loudness normalization may raise or lower an ad, in dB.
pub const MAX_NORMALIZE_DB: f64 = 12.0;

pub fn db_to_linear(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// Linear amplitude to dB. Zero (silence) is negative infinity.
pub fn linear_to_db(linear: f64) -> f64 {
    20.0 * linear.log10()
}

/// The loudness-normalizing gain for an ad: what brings it to the target,
/// limited to ±[`MAX_NORMALIZE_DB`]. Silence (no measurable loudness) gets 0 dB.
pub fn normalize_gain_db(target_lufs: f64, loudness_lufs: f64) -> f64 {
    if !loudness_lufs.is_finite() {
        return 0.0;
    }
    (target_lufs - loudness_lufs).clamp(-MAX_NORMALIZE_DB, MAX_NORMALIZE_DB)
}

/// The gain an ad actually plays at: its own `gain_db` plus the global ad trim,
/// lowered if needed so its stored true peak stays at or under
/// [`PEAK_CEILING_DBTP`]. A silent ad (peak of −∞) isn't limited.
pub fn playback_gain_db(gain_db: f64, ad_trim_db: f64, true_peak_dbtp: f64) -> f64 {
    let wanted = gain_db + ad_trim_db;
    let headroom = PEAK_CEILING_DBTP - true_peak_dbtp;
    if headroom.is_nan() { wanted } else { wanted.min(headroom) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn db_conversions_round_trip() {
        assert!(close(db_to_linear(0.0), 1.0));
        assert!(close(db_to_linear(-20.0), 0.1));
        assert!(close(db_to_linear(20.0), 10.0));
        assert!(close(linear_to_db(0.5), -6.020_599_913_279_624));
        for db in [-60.0, -6.0, 0.0, 3.5, 12.0] {
            assert!(close(linear_to_db(db_to_linear(db)), db));
        }
        assert_eq!(linear_to_db(0.0), f64::NEG_INFINITY);
    }

    #[test]
    fn normalize_gain_reaches_the_target_within_limits() {
        assert!(close(normalize_gain_db(-16.0, -20.0), 4.0));
        assert!(close(normalize_gain_db(-16.0, -10.0), -6.0));
        assert!(close(normalize_gain_db(-16.0, -40.0), 12.0));
        assert!(close(normalize_gain_db(-16.0, 5.0), -12.0));
        assert!(close(normalize_gain_db(-16.0, f64::NEG_INFINITY), 0.0));
    }

    #[test]
    fn playback_gain_is_limited_by_the_true_peak() {
        // Plenty of headroom: gain plus trim.
        assert!(close(playback_gain_db(4.0, -2.0, -10.0), 2.0));
        // Peak at -3 dBTP leaves 2 dB before the -1 ceiling.
        assert!(close(playback_gain_db(4.0, 0.0, -3.0), 2.0));
        // A peak already over the ceiling turns it down.
        assert!(close(playback_gain_db(0.0, 0.0, 0.5), -1.5));
        // Cutting is never limited.
        assert!(close(playback_gain_db(-6.0, 0.0, -0.5), -6.0));
        // Silence has no peak to protect.
        assert!(close(playback_gain_db(3.0, 1.0, f64::NEG_INFINITY), 4.0));
    }
}
