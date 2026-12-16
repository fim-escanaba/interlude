use serde::{Deserialize, Serialize};

use crate::storage::settings::Setting;

/// What happens to the target apps during a break.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DuckMode {
    /// Turn their Windows session volume down.
    #[default]
    Duck,
    /// Pause them through Windows media controls.
    Pause,
    /// Leave them alone.
    Off,
}

/// The Audio page's ducking section.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DuckingSettings {
    pub mode: DuckMode,
    /// Process image names (`Spotify.exe`), matched case-insensitively.
    pub targets: Vec<String>,
    /// How far to turn them down, relative to their own volume, in dB.
    pub duck_db: f32,
    pub ramp_down_ms: u32,
    pub ramp_up_ms: u32,
}

pub const DUCK_DB_RANGE: std::ops::RangeInclusive<f32> = -40.0..=-3.0;
/// The longest ramp. Restores on shutdown skip the ramp, so this only bounds a break.
pub const MAX_RAMP_MS: u32 = 5000;

impl Default for DuckingSettings {
    fn default() -> Self {
        Self {
            mode: DuckMode::Duck,
            targets: vec!["Spotify.exe".into()],
            duck_db: -15.0,
            ramp_down_ms: 500,
            ramp_up_ms: 1000,
        }
    }
}

impl Setting for DuckingSettings {
    const KEY: &'static str = "ducking";
}

impl DuckingSettings {
    /// Checks a value from the frontend; the message is shown as is.
    pub fn validate(&self) -> Result<(), String> {
        if !DUCK_DB_RANGE.contains(&self.duck_db) {
            return Err(format!(
                "Duck depth must be between {} and {} dB.",
                DUCK_DB_RANGE.start(),
                DUCK_DB_RANGE.end()
            ));
        }
        if self.ramp_down_ms > MAX_RAMP_MS || self.ramp_up_ms > MAX_RAMP_MS {
            return Err(format!("Ramp times must be at most {MAX_RAMP_MS} ms."));
        }
        if self.targets.iter().any(|t| t.trim().is_empty()) {
            return Err("App names can't be blank.".into());
        }
        Ok(())
    }

    /// Trims the target names and drops duplicates (ignoring case).
    pub fn normalized(mut self) -> Self {
        let mut seen: Vec<String> = Vec::new();
        self.targets.retain_mut(|t| {
            *t = t.trim().to_string();
            let key = t.to_lowercase();
            if seen.contains(&key) {
                false
            } else {
                seen.push(key);
                true
            }
        });
        self
    }

    pub fn is_target(&self, process_name: &str) -> bool {
        self.targets.iter().any(|t| t.eq_ignore_ascii_case(process_name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_limits_are_enforced() {
        assert!(DuckingSettings::default().validate().is_ok());
        let deep = DuckingSettings { duck_db: -60.0, ..Default::default() };
        assert!(deep.validate().is_err());
        let slow = DuckingSettings { ramp_up_ms: 60_000, ..Default::default() };
        assert!(slow.validate().is_err());
        let blank = DuckingSettings { targets: vec![" ".into()], ..Default::default() };
        assert!(blank.validate().is_err());
    }

    #[test]
    fn targets_match_ignoring_case_and_are_deduplicated() {
        let s = DuckingSettings {
            targets: vec![" Spotify.exe".into(), "spotify.EXE".into(), "vlc.exe".into()],
            ..Default::default()
        }
        .normalized();
        assert_eq!(s.targets, ["Spotify.exe", "vlc.exe"]);
        assert!(s.is_target("SPOTIFY.exe"));
        assert!(!s.is_target("chrome.exe"));
    }
}
