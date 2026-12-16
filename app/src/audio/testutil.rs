//! Test helpers: writing small WAV files.

use std::io::Write;
use std::path::Path;

/// Writes 16-bit PCM WAV from interleaved samples in −1.0..=1.0.
pub fn write_wav(path: &Path, sample_rate: u32, channels: u16, samples: &[f32]) {
    let data_len = (samples.len() * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + data_len as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
    bytes.extend_from_slice(&channels.to_le_bytes());
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    bytes.extend_from_slice(&(sample_rate * channels as u32 * 2).to_le_bytes());
    bytes.extend_from_slice(&(channels * 2).to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        bytes.extend_from_slice(&((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).to_le_bytes());
    }
    std::fs::File::create(path).unwrap().write_all(&bytes).unwrap();
}


/// A sine wave at `amplitude` (linear), the same on every channel.
pub fn sine(sample_rate: u32, channels: u16, hz: f32, amplitude: f32, seconds: f32) -> Vec<f32> {
    let frames = (sample_rate as f32 * seconds) as usize;
    (0..frames)
        .flat_map(|i| {
            let v = amplitude * (2.0 * std::f32::consts::PI * hz * i as f32 / sample_rate as f32).sin();
            std::iter::repeat_n(v, channels as usize)
        })
        .collect()
}
