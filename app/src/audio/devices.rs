//! Output devices, by friendly name ("Speakers (Realtek(R) Audio)").

use rodio::cpal::traits::{DeviceTrait, HostTrait};
use rodio::cpal::{self, Device};

/// The friendly name Windows shows for a device.
pub fn device_name(device: &Device) -> Option<String> {
    device.description().ok().map(|d| d.name().to_string())
}

/// Every output device, sorted by name, without duplicates.
pub fn output_device_names() -> Vec<String> {
    let mut names: Vec<String> = match cpal::default_host().output_devices() {
        Ok(devices) => devices.filter_map(|d| device_name(&d)).collect(),
        Err(err) => {
            tracing::warn!(%err, "couldn't list output devices");
            Vec::new()
        }
    };
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

/// The output device with this friendly name, if it's connected.
pub fn find_output_device(name: &str) -> Option<Device> {
    cpal::default_host()
        .output_devices()
        .ok()?
        .find(|d| device_name(d).as_deref() == Some(name))
}

pub fn default_output_device() -> Option<Device> {
    cpal::default_host().default_output_device()
}
