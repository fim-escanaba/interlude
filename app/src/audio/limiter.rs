//! A look-ahead peak limiter: applies an ad's gain, then keeps every sample
//! at or under a ceiling, so a quiet ad with sharp peaks can still be raised
//! to the loudness target.
//!
//! The audio is delayed by [`LOOKAHEAD`]. For each frame, the gain it needs
//! (ceiling ÷ its peak, at most 1) is held as a minimum across the look-ahead
//! window, released slowly, and averaged over the window. The gain therefore
//! starts falling a full window before a peak and has fully reached what the
//! peak needs when it plays: no overshoot, and no clicks from sudden changes.
//! The channels share one gain, so the stereo image doesn't shift.

use std::collections::VecDeque;
use std::time::Duration;

use rodio::source::SeekError;
use rodio::{ChannelCount, Sample, SampleRate, Source};

/// How far ahead the limiter looks, and so how long it takes to turn down.
pub const LOOKAHEAD: Duration = Duration::from_millis(5);
/// How long the gain takes to recover about two thirds of the way after a peak.
pub const RELEASE: Duration = Duration::from_millis(150);

/// `input` at `gain` (linear), limited to `ceiling` (linear sample peak).
pub fn limit<I: Source>(input: I, gain: f32, ceiling: f32) -> Limiter<I> {
    let channels = usize::from(input.channels().get());
    let rate = input.sample_rate().get() as f32;
    let window = ((LOOKAHEAD.as_secs_f32() * rate).round() as usize).max(1);
    Limiter {
        channels: input.channels(),
        sample_rate: input.sample_rate(),
        width: channels,
        input,
        gain,
        ceiling,
        window,
        release: 1.0 - (-1.0 / (RELEASE.as_secs_f32() * rate)).exp(),
        delayed: VecDeque::with_capacity((window + 1) * channels),
        needed: VecDeque::with_capacity(window + 1),
        hold: VecDeque::with_capacity(window + 1),
        envelope: 1.0,
        smoothed: VecDeque::with_capacity(window),
        sum: 0.0,
        frame: Vec::with_capacity(channels),
        index: 0,
        out: Vec::with_capacity(channels),
        out_pos: 0,
        input_done: false,
        flushed: 0,
    }
}

pub struct Limiter<I> {
    input: I,
    channels: ChannelCount,
    sample_rate: SampleRate,
    width: usize,
    gain: f32,
    ceiling: f32,
    /// Look-ahead length in frames.
    window: usize,
    /// Per-frame release coefficient.
    release: f32,
    /// Samples (already at `gain`) waiting to play, `window` frames behind.
    delayed: VecDeque<Sample>,
    /// Gain each frame in the window needs, oldest first.
    needed: VecDeque<f32>,
    /// Indices into the window in increasing `needed` order: a sliding minimum.
    hold: VecDeque<(u64, f32)>,
    /// The held minimum after release smoothing.
    envelope: f32,
    /// The last `window` envelope values, and their sum, for the average.
    smoothed: VecDeque<f32>,
    sum: f32,
    frame: Vec<Sample>,
    /// Frames taken in so far.
    index: u64,
    /// The current output frame and how much of it has been returned.
    out: Vec<Sample>,
    out_pos: usize,
    input_done: bool,
    /// Silent frames pushed after the input ended, to empty the delay.
    flushed: usize,
}

impl<I: Source> Limiter<I> {
    /// Takes one input frame (or silence once the input has ended) and
    /// produces one output frame into `out`. False when everything has played.
    fn step(&mut self) -> bool {
        self.frame.clear();
        if !self.input_done {
            for _ in 0..self.width {
                match self.input.next() {
                    Some(s) => self.frame.push(s * self.gain),
                    None => {
                        self.input_done = true;
                        break;
                    }
                }
            }
            // The input may end mid-frame: pad that frame with silence.
            if !self.frame.is_empty() {
                self.frame.resize(self.width, 0.0);
            }
        }
        if self.frame.is_empty() {
            // Flushing: silence in until the last real frame has come out.
            if self.flushed >= self.window || self.delayed.is_empty() {
                return false;
            }
            self.flushed += 1;
            self.frame.resize(self.width, 0.0);
        }

        // The gain this frame needs, kept as a sliding minimum over the window.
        let peak = self.frame.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let need = if peak > self.ceiling { self.ceiling / peak } else { 1.0 };
        let index = self.index;
        self.index += 1;
        while self.hold.back().is_some_and(|&(_, g)| g >= need) {
            self.hold.pop_back();
        }
        self.hold.push_back((index, need));
        while self.hold.front().is_some_and(|&(i, _)| i + (self.window as u64) < index) {
            self.hold.pop_front();
        }
        let held = self.hold.front().map_or(1.0, |&(_, g)| g);

        // Down at once, up slowly, then averaged over the window.
        self.envelope = if held < self.envelope { held } else { self.envelope + (held - self.envelope) * self.release };
        self.smoothed.push_back(self.envelope);
        self.sum += self.envelope;
        if self.smoothed.len() > self.window {
            self.sum -= self.smoothed.pop_front().unwrap_or(1.0);
        }
        let average = self.sum / self.smoothed.len() as f32;
        self.needed.push_back(need);

        self.delayed.extend(self.frame.iter().copied());
        self.out.clear();
        self.out_pos = 0;
        if self.needed.len() > self.window {
            self.needed.pop_front();
            // The average lags the held minimum, so it may sit a hair above
            // what this frame needs; never let a sample past the ceiling.
            for _ in 0..self.width {
                let s = self.delayed.pop_front().unwrap_or(0.0) * average;
                self.out.push(s.clamp(-self.ceiling, self.ceiling));
            }
        }
        true
    }

    fn reset(&mut self) {
        self.delayed.clear();
        self.needed.clear();
        self.hold.clear();
        self.smoothed.clear();
        self.sum = 0.0;
        self.envelope = 1.0;
        self.out.clear();
        self.out_pos = 0;
        self.input_done = false;
        self.flushed = 0;
    }
}

impl<I: Source> Iterator for Limiter<I> {
    type Item = Sample;

    fn next(&mut self) -> Option<Sample> {
        while self.out_pos >= self.out.len() {
            if !self.step() {
                return None;
            }
        }
        let s = self.out[self.out_pos];
        self.out_pos += 1;
        Some(s)
    }
}

impl<I: Source> Source for Limiter<I> {
    fn current_span_len(&self) -> Option<usize> {
        // The delay shifts the input's spans; channels and rate are fixed at
        // the start, which holds for the files the library takes.
        None
    }

    fn channels(&self) -> ChannelCount {
        self.channels
    }

    fn sample_rate(&self) -> SampleRate {
        self.sample_rate
    }

    fn total_duration(&self) -> Option<Duration> {
        self.input.total_duration()
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        self.input.try_seek(pos)?;
        self.reset();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::buffer::SamplesBuffer;

    const RATE: u32 = 48_000;

    fn stereo(samples: Vec<f32>) -> SamplesBuffer {
        SamplesBuffer::new(ChannelCount::new(2).unwrap(), SampleRate::new(RATE).unwrap(), samples)
    }

    /// A stereo sine at `amplitude`, `ms` long.
    fn sine(amplitude: f32, ms: usize) -> Vec<f32> {
        let frames = RATE as usize * ms / 1000;
        (0..frames)
            .flat_map(|i| {
                let s = amplitude * (i as f32 * 1000.0 * std::f32::consts::TAU / RATE as f32).sin();
                [s, s]
            })
            .collect()
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |m, s| m.max(s.abs()))
    }

    #[test]
    fn quiet_audio_only_gets_the_gain_and_keeps_its_length() {
        let input = sine(0.1, 100);
        let out: Vec<f32> = limit(stereo(input.clone()), 2.0, 0.89).collect();
        assert_eq!(out.len(), input.len());
        for (o, i) in out.iter().zip(&input) {
            assert!((o - i * 2.0).abs() < 1e-6, "{o} vs {}", i * 2.0);
        }
    }

    #[test]
    fn loud_audio_never_passes_the_ceiling() {
        // A quiet passage, a sudden loud burst, then quiet again, raised 12 dB.
        let mut input = sine(0.05, 50);
        input.extend(sine(0.9, 20));
        input.extend(sine(0.05, 1500));
        let ceiling = 0.891; // −1 dBFS
        let out: Vec<f32> = limit(stereo(input.clone()), 4.0, ceiling).collect();
        assert_eq!(out.len(), input.len());
        assert!(peak(&out) <= ceiling + 1e-6, "peak {}", peak(&out));
        // The burst is held right at the ceiling, not squashed far below it.
        assert!(peak(&out) > ceiling * 0.95, "peak {}", peak(&out));
        // Well after the burst (the release has run), the quiet part is back at the full gain.
        let tail = &out[out.len() - 2 * 4800..];
        assert!((peak(tail) - 0.2).abs() < 0.01, "tail peak {}", peak(tail));
    }

    #[test]
    fn turns_down_before_a_peak_instead_of_clipping_it() {
        // One sharp spike in silence: the limiter turns it down smoothly, so the
        // spike comes out at the ceiling, not clipped flat.
        let mut input = vec![0.0; 2 * 4800];
        input[2 * 2400] = 1.0;
        input[2 * 2400 + 1] = 1.0;
        let out: Vec<f32> = limit(stereo(input), 1.0, 0.5).collect();
        assert!((peak(&out) - 0.5).abs() < 1e-3, "peak {}", peak(&out));
    }

    #[test]
    fn keeps_a_partial_last_frame() {
        let input = vec![0.1, 0.1, 0.1];
        let out: Vec<f32> = limit(stereo(input), 1.0, 0.89).collect();
        assert_eq!(out, vec![0.1, 0.1, 0.1, 0.0]);
    }
}
