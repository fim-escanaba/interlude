use serde::{Deserialize, Serialize};

use super::models::Model;
use crate::storage::settings::Setting;

/// What the ducking check expects on the PC channel's gate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Expected {
    pub threshold_db: f32,
    /// How far the gate cuts, as a negative dB (the mixer shows 3..60).
    pub range_db: f32,
    pub attack_ms: f32,
    pub hold_ms: f32,
    pub release_ms: f32,
}

impl Default for Expected {
    fn default() -> Self {
        Self { threshold_db: -40.0, range_db: -18.0, attack_ms: 1.0, hold_ms: 500.0, release_ms: 1000.0 }
    }
}

/// The Mixer page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MixerSettings {
    /// Off: no network traffic at all.
    pub enabled: bool,
    /// IP address or hostname; `host:port` for a mixer on another port (tests).
    pub host: String,
    pub pc_channel: u8,
    pub mic_channels: Vec<u8>,
    pub duck_bus: u8,
    pub expected: Expected,
}

impl Default for MixerSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            host: String::new(),
            pc_channel: 5,
            mic_channels: vec![1, 2],
            duck_bus: 6,
            expected: Expected::default(),
        }
    }
}

impl Setting for MixerSettings {
    const KEY: &'static str = "mixer";
}

impl MixerSettings {
    /// Checks a value from the frontend against `model` (the connected one, or
    /// the largest X Air); the message is shown as is.
    pub fn validate(&self, model: Model) -> Result<(), String> {
        if self.enabled && self.host.trim().is_empty() {
            return Err("Enter the mixer's IP address, or pick it with Discover.".into());
        }
        let ch_ok = |ch: u8| (1..=model.channels).contains(&ch);
        if !ch_ok(self.pc_channel) {
            return Err(format!("The PC channel must be 1 to {}.", model.channels));
        }
        if self.mic_channels.iter().any(|&c| !ch_ok(c)) {
            return Err(format!("Mic channels must be 1 to {}.", model.channels));
        }
        if self.mic_channels.contains(&self.pc_channel) {
            return Err("The PC channel can't also be a mic channel.".into());
        }
        if !(1..=model.buses).contains(&self.duck_bus) {
            return Err(format!("The duck bus must be 1 to {}.", model.buses));
        }
        let e = &self.expected;
        if !(-80.0..=0.0).contains(&e.threshold_db) {
            return Err("The expected threshold must be −80 to 0 dB.".into());
        }
        if !(-60.0..=-3.0).contains(&e.range_db) {
            return Err("The expected range must be −60 to −3 dB.".into());
        }
        if !(0.0..=120.0).contains(&e.attack_ms)
            || !(0.02..=2000.0).contains(&e.hold_ms)
            || !(5.0..=4000.0).contains(&e.release_ms)
        {
            return Err("Expected times must be within attack 0–120 ms, hold 0.02–2000 ms, release 5–4000 ms.".into());
        }
        Ok(())
    }

    /// The host and port to reach the mixer at.
    pub fn target(&self) -> (String, u16) {
        let host = self.host.trim();
        match host.rsplit_once(':') {
            Some((h, port)) if !h.contains(':') => match port.parse() {
                Ok(port) => (h.to_string(), port),
                Err(_) => (host.to_string(), super::addr::PORT),
            },
            _ => (host.to_string(), super::addr::PORT),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xair::models::{self, UNKNOWN};

    #[test]
    fn defaults_are_valid() {
        assert!(MixerSettings::default().validate(UNKNOWN).is_ok());
    }

    #[test]
    fn checks_numbers_against_the_model() {
        let xr12 = models::find("XR12").unwrap();
        let s = MixerSettings { pc_channel: 14, ..Default::default() };
        assert!(s.validate(UNKNOWN).is_ok());
        assert!(s.validate(xr12).is_err());
        let s = MixerSettings { duck_bus: 7, ..Default::default() };
        assert!(s.validate(UNKNOWN).is_err());
        let s = MixerSettings { mic_channels: vec![5], ..Default::default() };
        assert!(s.validate(UNKNOWN).is_err());
        let s = MixerSettings { enabled: true, ..Default::default() };
        assert!(s.validate(UNKNOWN).is_err(), "needs a host");
    }

    #[test]
    fn parses_host_and_port() {
        let at = |host: &str| MixerSettings { host: host.into(), ..Default::default() }.target();
        assert_eq!(at("192.168.1.20"), ("192.168.1.20".into(), 10024));
        assert_eq!(at(" 127.0.0.1:50123 "), ("127.0.0.1".into(), 50123));
        assert_eq!(at("mixer.local"), ("mixer.local".into(), 10024));
    }
}
