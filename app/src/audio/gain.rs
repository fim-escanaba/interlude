//! Decibel helpers and the gain an ad plays at.

/// The highest sample peak an ad may reach after gain, in dBFS: the limiter's
/// ceiling (see `audio::limiter`).
pub const PEAK_CEILING_DB: f64 = -1.0;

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

/// The gain an ad plays at: its own `gain_db` plus the global ad trim. The
/// limiter keeps the result's peaks at [`PEAK_CEILING_DB`].
pub fn playback_gain_db(gain_db: f64, ad_trim_db: f64) -> f64 {
    gain_db + ad_trim_db
}

/// Roughly how far the limiter turns an ad's loudest peak down at `gain_db`:
/// how far its true peak would go over [`PEAK_CEILING_DB`], or 0.
pub fn limiting_db(gain_db: f64, true_peak_dbtp: f64) -> f64 {
    let over = true_peak_dbtp + gain_db - PEAK_CEILING_DB;
    if over.is_finite() { over.max(0.0) } else { 0.0 }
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
    fn playback_gain_is_gain_plus_trim() {
        assert!(close(playback_gain_db(4.0, -2.0), 2.0));
        assert!(close(playback_gain_db(6.9, 3.0), 9.9));
    }

    #[test]
    fn limiting_is_how_far_the_peak_goes_over_the_ceiling() {
        // A −22.9 LUFS ad peaking at −4.4 dBTP, raised 6.9 dB: 3.5 dB over −1.
        assert!(close(limiting_db(6.9, -4.4), 3.5));
        assert!(close(limiting_db(2.0, -10.0), 0.0));
        assert!(close(limiting_db(-6.0, -0.5), 0.0));
        assert!(close(limiting_db(3.0, f64::NEG_INFINITY), 0.0));
    }
}
