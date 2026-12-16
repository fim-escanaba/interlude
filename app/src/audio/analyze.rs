//! Measures an audio file: length, integrated loudness (EBU R128) and true
//! peak. Decodes with the same decoder that plays ads (rodio's, which is
//! Symphonia), so a file that measures will also play.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use ebur128::{EbuR128, Mode};
use rodio::Source;
use rodio::decoder::DecoderBuilder;

use crate::audio::gain::linear_to_db;

/// File types the ad library takes.
pub const EXTENSIONS: &[&str] = &["mp3", "wav", "flac", "ogg"];

#[derive(Debug, Clone, PartialEq)]
pub struct Analysis {
    pub duration_ms: u64,
    pub loudness_lufs: f64,
    pub true_peak_dbtp: f64,
}

/// Frames handed to the meter at a time.
const CHUNK_FRAMES: usize = 4096;

/// Decodes the whole file and measures it. Slow for long files: call it from
/// a blocking thread. The error is a message for the user.
pub fn analyze(path: &Path) -> Result<Analysis, String> {
    let file = File::open(path).map_err(|e| format!("Couldn't open the file: {e}"))?;
    let byte_len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let mut builder = DecoderBuilder::new()
        .with_data(BufReader::new(file))
        .with_byte_len(byte_len)
        .with_seekable(true);
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        builder = builder.with_hint(ext);
    }
    let decoder = builder.build().map_err(|_| "Not a supported audio file.".to_string())?;

    let channels = decoder.channels().get() as u32;
    let rate = decoder.sample_rate().get();
    let mut meter = EbuR128::new(channels, rate, Mode::I | Mode::TRUE_PEAK)
        .map_err(|e| format!("Couldn't measure the file: {e}"))?;

    let chunk = CHUNK_FRAMES * channels as usize;
    let mut buffer = Vec::with_capacity(chunk);
    let mut samples: u64 = 0;
    for sample in decoder {
        buffer.push(sample);
        if buffer.len() == chunk {
            meter.add_frames_f32(&buffer).map_err(|e| format!("Couldn't measure the file: {e}"))?;
            samples += buffer.len() as u64;
            buffer.clear();
        }
    }
    // Drop a trailing partial frame, which a truncated file can leave.
    buffer.truncate(buffer.len() - buffer.len() % channels as usize);
    if !buffer.is_empty() {
        meter.add_frames_f32(&buffer).map_err(|e| format!("Couldn't measure the file: {e}"))?;
        samples += buffer.len() as u64;
    }

    let frames = samples / channels as u64;
    if frames == 0 {
        return Err("The file has no audio in it.".into());
    }
    let loudness_lufs = meter.loudness_global().map_err(|e| format!("Couldn't measure the file: {e}"))?;
    if !loudness_lufs.is_finite() {
        return Err("The file is silent.".into());
    }
    let mut peak = 0.0f64;
    for channel in 0..channels {
        peak = peak.max(meter.true_peak(channel).map_err(|e| format!("Couldn't measure the file: {e}"))?);
    }

    Ok(Analysis {
        duration_ms: frames * 1000 / rate as u64,
        loudness_lufs,
        true_peak_dbtp: linear_to_db(peak),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::testutil::{sine, write_wav};

    #[test]
    fn measures_a_sine_wave() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("tone.wav");
        // A 1 kHz sine at half scale (−6 dBFS peak), 3 s, stereo. Per BS.1770,
        // a full-scale 1 kHz sine on one channel reads −3.01 LUFS; at half
        // scale on both channels that's −3.01 − 6.02 + 3.01 ≈ −6.0 LUFS.
        write_wav(&path, 48_000, 2, &sine(48_000, 2, 1000.0, 0.5, 3.0));
        let a = analyze(&path).unwrap();
        assert_eq!(a.duration_ms, 3000);
        assert!((a.loudness_lufs - -6.0).abs() < 0.5, "loudness {}", a.loudness_lufs);
        assert!((a.true_peak_dbtp - -6.02).abs() < 0.3, "peak {}", a.true_peak_dbtp);
    }

    #[test]
    fn rejects_silence_and_non_audio() {
        let tmp = tempfile::tempdir().unwrap();
        let silent = tmp.path().join("silent.wav");
        write_wav(&silent, 44_100, 1, &vec![0.0; 44_100]);
        assert_eq!(analyze(&silent).unwrap_err(), "The file is silent.");

        let text = tmp.path().join("notes.mp3");
        std::fs::write(&text, "not audio").unwrap();
        assert!(analyze(&text).is_err());
    }
}
