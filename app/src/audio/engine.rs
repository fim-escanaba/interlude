//! The audio engine: one thread that owns the output device and plays ads.
//!
//! Commands go in through [`Engine`]; [`EngineState`] and [`OutputState`] come
//! out through `watch` channels. Each `play` returns a receiver that resolves
//! with how the ad ended.
//!
//! The output device: a named device, or the system default (whose stream
//! follows Windows' default device by itself). If the named device is missing
//! when opened, or disappears while open, the engine falls back to the default
//! and sets a warning. It tries the named device again every
//! [`RETRY_INTERVAL`] while idle, and whenever asked ([`Engine::check_device`],
//! at the start of each break).

use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use rodio::cpal::{self, Device};
use rodio::decoder::DecoderBuilder;
use rodio::source::SineWave;
use rodio::{DeviceSinkBuilder, MixerDeviceSink, Player, Source};
use serde::Serialize;
use tokio::sync::{oneshot, watch};

use crate::audio::devices;
use crate::audio::gain::{PEAK_CEILING_DB, db_to_linear};
use crate::audio::limiter;

pub const RETRY_INTERVAL: Duration = Duration::from_secs(10);
/// How often the engine checks progress while something is playing.
const TICK: Duration = Duration::from_millis(100);
const TEST_TONE_HZ: f32 = 1000.0;
const TEST_TONE_DBFS: f64 = -20.0;
const TEST_TONE_LENGTH: Duration = Duration::from_secs(1);

/// What to play.
#[derive(Debug, Clone)]
pub struct PlayRequest {
    pub ad_id: i64,
    pub path: PathBuf,
    /// The gain to play at (see `gain::playback_gain_db`); the limiter keeps
    /// peaks at the ceiling.
    pub gain_db: f64,
    /// The ad's measured length, for progress; decoders don't always know it.
    pub duration_ms: u64,
}

/// How a play ended.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayEnd {
    Completed,
    Stopped,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum EngineState {
    Idle,
    Playing {
        ad_id: i64,
        started_at: DateTime<Utc>,
        duration_ms: u64,
        position_ms: u64,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputState {
    /// The device chosen in settings; `None` is the system default.
    pub selected: Option<String>,
    /// The device actually playing, by name; `None` when there's no device at all.
    pub active: Option<String>,
    /// Shown on Now Playing and Audio while the chosen device isn't in use.
    pub warning: Option<String>,
}

type Reply<T> = oneshot::Sender<T>;

enum Command {
    Play(PlayRequest, Reply<Result<oneshot::Receiver<PlayEnd>, String>>),
    Stop,
    SetDevice(Option<String>),
    CheckDevice(Reply<()>),
    TestTone(Reply<Result<(), String>>),
    StreamError { generation: u64, kind: cpal::ErrorKind, message: String },
    Shutdown,
}

/// A handle to the engine thread. Cheap to clone.
#[derive(Clone)]
pub struct Engine {
    tx: mpsc::Sender<Command>,
    state: watch::Receiver<EngineState>,
    output: watch::Receiver<OutputState>,
}

impl Engine {
    /// Starts the engine thread and opens the output device.
    pub fn start(device: Option<String>) -> Self {
        let (tx, rx) = mpsc::channel();
        let (state_tx, state) = watch::channel(EngineState::Idle);
        let (output_tx, output) = watch::channel(OutputState::default());
        let worker_tx = tx.clone();
        std::thread::Builder::new()
            .name("audio-engine".into())
            .spawn(move || Worker::new(worker_tx, device, state_tx, output_tx).run(rx))
            .expect("couldn't start the audio engine thread");
        Self { tx, state, output }
    }

    /// Starts playing. Fails at once if the file can't be opened or something
    /// is already playing; otherwise the receiver says how the play ended.
    pub async fn play(&self, request: PlayRequest) -> Result<oneshot::Receiver<PlayEnd>, String> {
        let (reply, response) = oneshot::channel();
        self.send(Command::Play(request, reply));
        response.await.unwrap_or_else(|_| Err(STOPPED.into()))
    }

    /// Stops the ad (and test tone) playing, if any.
    pub fn stop(&self) {
        self.send(Command::Stop);
    }

    /// Switches to another device (`None`: system default). Waits for the ad
    /// playing, if any, to end first.
    pub fn set_device(&self, device: Option<String>) {
        self.send(Command::SetDevice(device));
    }

    /// Tries the chosen device again now if the engine has fallen back.
    pub async fn check_device(&self) {
        let (reply, done) = oneshot::channel();
        self.send(Command::CheckDevice(reply));
        let _ = done.await;
    }

    /// Plays a 1 s, 1 kHz tone at −20 dBFS on the output device.
    pub async fn test_tone(&self) -> Result<(), String> {
        let (reply, response) = oneshot::channel();
        self.send(Command::TestTone(reply));
        response.await.unwrap_or_else(|_| Err(STOPPED.into()))
    }

    pub fn state(&self) -> watch::Receiver<EngineState> {
        self.state.clone()
    }

    pub fn output(&self) -> watch::Receiver<OutputState> {
        self.output.clone()
    }

    /// Stops playback and ends the engine thread.
    pub fn shutdown(&self) {
        self.send(Command::Shutdown);
    }

    fn send(&self, command: Command) {
        // Only fails once the thread has ended, when there's nothing left to do.
        let _ = self.tx.send(command);
    }
}

const STOPPED: &str = "The audio engine has stopped.";

struct Playing {
    ad_id: i64,
    player: Player,
    started_at: DateTime<Utc>,
    duration_ms: u64,
    position_ms: u64,
    done: Reply<PlayEnd>,
}

struct Worker {
    tx: mpsc::Sender<Command>,
    selected: Option<String>,
    sink: Option<MixerDeviceSink>,
    /// Bumped each time a sink opens, so errors from an old sink are ignored.
    generation: u64,
    /// The device changed while an ad played; reopen once it ends.
    reopen_when_idle: bool,
    playing: Option<Playing>,
    tone: Option<Player>,
    last_attempt: Instant,
    state_tx: watch::Sender<EngineState>,
    output_tx: watch::Sender<OutputState>,
}

impl Worker {
    fn new(
        tx: mpsc::Sender<Command>,
        selected: Option<String>,
        state_tx: watch::Sender<EngineState>,
        output_tx: watch::Sender<OutputState>,
    ) -> Self {
        Self {
            tx,
            selected,
            sink: None,
            generation: 0,
            reopen_when_idle: false,
            playing: None,
            tone: None,
            last_attempt: Instant::now(),
            state_tx,
            output_tx,
        }
    }

    fn run(mut self, rx: mpsc::Receiver<Command>) {
        self.open_output();
        loop {
            let wait = if self.playing.is_some() || self.tone.is_some() {
                TICK
            } else {
                RETRY_INTERVAL.saturating_sub(self.last_attempt.elapsed())
            };
            match rx.recv_timeout(wait) {
                Ok(Command::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Ok(command) => self.handle(command),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            self.tick();
        }
        self.end_playing(PlayEnd::Stopped);
        tracing::info!("audio engine stopped");
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Play(request, reply) => {
                let _ = reply.send(self.play(request));
            }
            Command::Stop => {
                self.end_playing(PlayEnd::Stopped);
                self.tone = None;
            }
            Command::SetDevice(device) => {
                if device != self.selected {
                    tracing::info!(device = device.as_deref().unwrap_or("system default"), "output device changed");
                    self.selected = device;
                    self.reopen_when_idle = true;
                }
            }
            Command::CheckDevice(reply) => {
                if self.idle() && self.needs_retry() {
                    self.open_output();
                }
                let _ = reply.send(());
            }
            Command::TestTone(reply) => {
                let _ = reply.send(self.test_tone());
            }
            Command::StreamError { generation, kind, message } => {
                self.stream_error(generation, kind, message);
            }
            Command::Shutdown => {}
        }
    }

    fn idle(&self) -> bool {
        self.playing.is_none() && self.tone.is_none()
    }

    /// Whether the open device isn't the chosen one (or there's none at all).
    fn needs_retry(&self) -> bool {
        self.sink.is_none() || (self.selected.is_some() && self.output_tx.borrow().warning.is_some())
    }

    fn tick(&mut self) {
        if let Some(playing) = &mut self.playing {
            if playing.player.empty() {
                self.end_playing(PlayEnd::Completed);
            } else {
                let position_ms = playing.player.get_pos().as_millis() as u64;
                if position_ms != playing.position_ms {
                    playing.position_ms = position_ms;
                    self.publish_state();
                }
            }
        }
        if self.tone.as_ref().is_some_and(Player::empty) {
            self.tone = None;
        }
        if self.idle() {
            if self.reopen_when_idle {
                self.reopen_when_idle = false;
                self.open_output();
            } else if self.last_attempt.elapsed() >= RETRY_INTERVAL {
                if self.needs_retry() {
                    self.open_output();
                }
                self.last_attempt = Instant::now();
            }
        }
    }

    fn play(&mut self, request: PlayRequest) -> Result<oneshot::Receiver<PlayEnd>, String> {
        if self.playing.is_some() {
            return Err("An ad is already playing.".into());
        }
        self.tone = None;
        if self.sink.is_none() {
            self.open_output();
        }
        let sink = self.sink.as_ref().ok_or("No audio output device is available.")?;

        let file = File::open(&request.path).map_err(|e| format!("Couldn't open the ad's file: {e}"))?;
        let byte_len = file.metadata().map(|m| m.len()).unwrap_or(0);
        let mut builder = DecoderBuilder::new()
            .with_data(BufReader::new(file))
            .with_byte_len(byte_len)
            .with_seekable(true);
        if let Some(ext) = request.path.extension().and_then(|e| e.to_str()) {
            builder = builder.with_hint(ext);
        }
        let decoder = builder.build().map_err(|e| format!("Couldn't decode the ad's file: {e}"))?;
        let duration_ms = match request.duration_ms {
            0 => decoder.total_duration().map_or(0, |d| d.as_millis() as u64),
            ms => ms,
        };

        let player = Player::connect_new(sink.mixer());
        // Gain first, then the limiter, so raising a quiet ad never clips it.
        player.append(limiter::limit(
            decoder,
            db_to_linear(request.gain_db) as f32,
            db_to_linear(PEAK_CEILING_DB) as f32,
        ));

        let (done, ended) = oneshot::channel();
        tracing::info!(ad_id = request.ad_id, gain_db = format!("{:.1}", request.gain_db), "playing");
        self.playing = Some(Playing {
            ad_id: request.ad_id,
            player,
            started_at: Utc::now(),
            duration_ms,
            position_ms: 0,
            done,
        });
        self.publish_state();
        Ok(ended)
    }

    fn end_playing(&mut self, end: PlayEnd) {
        if let Some(playing) = self.playing.take() {
            playing.player.stop();
            tracing::info!(ad_id = playing.ad_id, ?end, "play ended");
            let _ = playing.done.send(end);
            self.publish_state();
        }
    }

    fn test_tone(&mut self) -> Result<(), String> {
        if self.playing.is_some() {
            return Err("An ad is playing. Try the test tone when it's finished.".into());
        }
        if self.sink.is_none() {
            self.open_output();
        }
        let sink = self.sink.as_ref().ok_or("No audio output device is available.")?;
        let player = Player::connect_new(sink.mixer());
        player.append(
            SineWave::new(TEST_TONE_HZ)
                .take_duration(TEST_TONE_LENGTH)
                .amplify(db_to_linear(TEST_TONE_DBFS) as f32),
        );
        self.tone = Some(player);
        Ok(())
    }

    fn stream_error(&mut self, generation: u64, kind: cpal::ErrorKind, message: String) {
        if generation != self.generation {
            return;
        }
        match kind {
            // The default device's stream rerouted itself; nothing to do.
            cpal::ErrorKind::DeviceChanged => {
                let name = devices::default_output_device().and_then(|d| devices::device_name(&d));
                tracing::info!(device = name.as_deref().unwrap_or("unknown"), "output followed the system default device");
                if self.selected.is_none() {
                    self.output_tx.send_modify(|o| o.active = name);
                }
            }
            // Informational; audio still plays.
            cpal::ErrorKind::RealtimeDenied => tracing::debug!(%message, "audio stream notice"),
            _ => {
                tracing::warn!(?kind, %message, "output device lost");
                self.end_playing(PlayEnd::Failed("The output device stopped working.".into()));
                self.tone = None;
                self.sink = None;
                self.open_output();
            }
        }
    }

    /// Opens the chosen device, or the system default if it's missing.
    fn open_output(&mut self) {
        self.last_attempt = Instant::now();
        let previous = self.output_tx.borrow().clone();

        let (sink, warning) = match self.selected.clone() {
            Some(name) => match devices::find_output_device(&name).and_then(|d| self.open(d, &name)) {
                Some(sink) => (Some(sink), None),
                None => {
                    let fallback = self.open_default();
                    let warning = match &fallback {
                        Some((_, default)) => format!(
                            "\u{201c}{name}\u{201d} isn't available. Ads play on the system default ({default}) until it's back."
                        ),
                        None => format!("\u{201c}{name}\u{201d} isn't available, and there's no other output device."),
                    };
                    (fallback, Some(warning))
                }
            },
            None => match self.open_default() {
                Some(sink) => (Some(sink), None),
                None => (None, Some("No audio output device is available.".into())),
            },
        };

        let active = sink.as_ref().map(|(_, name)| name.clone());
        self.sink = sink.map(|(sink, _)| sink);
        if previous.active != active || previous.warning != warning || previous.selected != self.selected {
            match &warning {
                Some(w) => tracing::warn!(device = active.as_deref().unwrap_or("none"), "{w}"),
                None => tracing::info!(device = active.as_deref().unwrap_or("none"), "output device open"),
            }
        }
        self.output_tx.send_if_modified(|output| {
            let next = OutputState { selected: self.selected.clone(), active, warning };
            let changed = *output != next;
            *output = next;
            changed
        });
    }

    fn open_default(&mut self) -> Option<(MixerDeviceSink, String)> {
        let device = devices::default_output_device()?;
        let name = devices::device_name(&device).unwrap_or_else(|| "system default".into());
        self.open(device, &name)
    }

    fn open(&mut self, device: Device, name: &str) -> Option<(MixerDeviceSink, String)> {
        self.generation += 1;
        let generation = self.generation;
        let tx = self.tx.clone();
        let on_error = move |err: cpal::Error| {
            let _ = tx.send(Command::StreamError {
                generation,
                kind: err.kind(),
                message: err.to_string(),
            });
        };
        let opened = DeviceSinkBuilder::from_device(device)
            .map(|b| b.with_error_callback(on_error))
            .and_then(|b| b.open_sink_or_fallback());
        match opened {
            Ok(mut sink) => {
                sink.log_on_drop(false);
                Some((sink, name.to_string()))
            }
            Err(err) => {
                tracing::warn!(device = name, %err, "couldn't open output device");
                None
            }
        }
    }

    fn publish_state(&self) {
        let state = match &self.playing {
            None => EngineState::Idle,
            Some(p) => EngineState::Playing {
                ad_id: p.ad_id,
                started_at: p.started_at,
                duration_ms: p.duration_ms,
                position_ms: p.position_ms,
            },
        };
        self.state_tx.send_if_modified(|current| {
            let changed = *current != state;
            *current = state;
            changed
        });
    }
}

/// These open a real output device, so they're skipped by default (CI has no
/// sound card). Run them with `cargo test -- --ignored`. They make no sound.
#[cfg(test)]
mod device_tests {
    use super::*;
    use crate::audio::testutil::write_wav;

    async fn wait_for_output(engine: &Engine) -> OutputState {
        let mut output = engine.output();
        tokio::time::timeout(Duration::from_secs(5), output.wait_for(|o| o.active.is_some() || o.warning.is_some()))
            .await
            .expect("engine never opened a device")
            .unwrap()
            .clone()
    }

    #[tokio::test]
    #[ignore = "needs an audio output device"]
    async fn plays_a_file_to_the_end() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("silence.wav");
        write_wav(&path, 44_100, 2, &vec![0.0; 44_100 * 2]); // 1 s of silence

        let engine = Engine::start(None);
        let output = wait_for_output(&engine).await;
        assert!(output.warning.is_none(), "{output:?}");

        let ended = engine
            .play(PlayRequest { ad_id: 7, path, gain_db: 0.0, duration_ms: 0 })
            .await
            .unwrap();
        match &*engine.state().borrow() {
            EngineState::Playing { ad_id, duration_ms, .. } => {
                assert_eq!(*ad_id, 7);
                assert_eq!(*duration_ms, 1000);
            }
            other => panic!("not playing: {other:?}"),
        }
        let end = tokio::time::timeout(Duration::from_secs(5), ended).await.unwrap().unwrap();
        assert_eq!(end, PlayEnd::Completed);
        assert_eq!(*engine.state().borrow(), EngineState::Idle);
        engine.shutdown();
    }

    #[tokio::test]
    #[ignore = "needs an audio output device"]
    async fn stop_ends_the_play() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("silence.wav");
        write_wav(&path, 44_100, 1, &vec![0.0; 44_100 * 5]);

        let engine = Engine::start(None);
        wait_for_output(&engine).await;
        let ended = engine.play(PlayRequest { ad_id: 1, path, gain_db: 0.0, duration_ms: 0 }).await.unwrap();
        let busy = engine
            .play(PlayRequest { ad_id: 2, path: "x.wav".into(), gain_db: 0.0, duration_ms: 0 })
            .await;
        assert!(busy.is_err());
        engine.stop();
        assert_eq!(ended.await.unwrap(), PlayEnd::Stopped);
        engine.shutdown();
    }

    #[tokio::test]
    #[ignore = "needs an audio output device"]
    async fn a_missing_device_falls_back_with_a_warning() {
        let engine = Engine::start(Some("No Such Device 1234".into()));
        let output = wait_for_output(&engine).await;
        assert_eq!(output.selected.as_deref(), Some("No Such Device 1234"));
        assert!(output.active.is_some(), "should fall back to the default");
        assert!(output.warning.unwrap().contains("No Such Device 1234"));
        engine.shutdown();
    }

    #[test]
    #[ignore = "needs an audio output device"]
    fn lists_devices() {
        let names = devices::output_device_names();
        println!("{names:#?}");
        assert!(!names.is_empty());
    }
}
