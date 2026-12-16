use serde::{Deserialize, Serialize};

use crate::storage::settings::Setting;

/// Settings on the Audio page's output section. Ducking has its own
/// ([`crate::ducking::DuckingSettings`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AudioSettings {
    /// The output device's friendly name; `None` is the system default.
    pub device: Option<String>,
    /// Added to every ad's gain, in dB.
    pub ad_trim_db: f64,
    /// The loudness every ad is normalized to, in LUFS.
    pub target_lufs: f64,
}

pub const AD_TRIM_RANGE: std::ops::RangeInclusive<f64> = -24.0..=12.0;
pub const TARGET_LUFS_RANGE: std::ops::RangeInclusive<f64> = -30.0..=-6.0;

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            device: None,
            ad_trim_db: 0.0,
            target_lufs: -16.0,
        }
    }
}

impl Setting for AudioSettings {
    const KEY: &'static str = "audio";
}

impl AudioSettings {
    /// Checks a value from the frontend; the message is shown as is.
    pub fn validate(&self) -> Result<(), String> {
        if !AD_TRIM_RANGE.contains(&self.ad_trim_db) {
            return Err(format!(
                "Ad trim must be between {} and {} dB.",
                AD_TRIM_RANGE.start(),
                AD_TRIM_RANGE.end()
            ));
        }
        if !TARGET_LUFS_RANGE.contains(&self.target_lufs) {
            return Err(format!(
                "Loudness target must be between {} and {} LUFS.",
                TARGET_LUFS_RANGE.start(),
                TARGET_LUFS_RANGE.end()
            ));
        }
        if self.device.as_deref().is_some_and(|d| d.trim().is_empty()) {
            return Err("Choose an output device.".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_limits_are_enforced() {
        assert!(AudioSettings::default().validate().is_ok());
        let loud = AudioSettings { ad_trim_db: 20.0, ..Default::default() };
        assert!(loud.validate().is_err());
        let quiet = AudioSettings { target_lufs: -40.0, ..Default::default() };
        assert!(quiet.validate().is_err());
        let blank = AudioSettings { device: Some(" ".into()), ..Default::default() };
        assert!(blank.validate().is_err());
    }
}
