//! Turning other apps down (or pausing them) during a break, and back up after.
//!
//! The scheduler calls [`Ducker::duck`] as a break starts, waits
//! [`Ducker::ramp`] plus 250 ms, plays the ads, then calls
//! [`Ducker::restore`], also when a break is stopped. [`Ducking`] does it for
//! real: it ramps the Windows session volume of the target apps (the Volume
//! Mixer's per-app level) on a thread of its own (`worker`), and records what
//! it changed in `duck_state` first, so a crash is undone at the next start.
//! The ramp math, the respect-user-changes rule and the crash restore plan are
//! pure functions (`ramp`, `restore`); Windows sits behind `system`.

pub mod ramp;
pub mod restore;
mod service;
pub use service::install_panic_hook;
pub mod settings;
pub mod store;
pub mod system;
#[cfg(windows)]
pub mod windows;
mod worker;

use std::future::Future;
use std::time::Duration;

use serde::Serialize;

pub use service::{Ducking, SessionView};
pub use settings::{DuckMode, DuckingSettings};

pub trait Ducker: Send + Sync + 'static {
    /// Starts turning the target apps down. May return before the ramp ends.
    fn duck(&self) -> impl Future<Output = ()> + Send;
    /// Brings the target apps back. Must be safe to call when nothing is ducked.
    fn restore(&self) -> impl Future<Output = ()> + Send;
    /// How long the duck ramp takes.
    fn ramp(&self) -> Duration;
}

/// Ducks nothing.
pub struct NoopDucker;

impl Ducker for NoopDucker {
    async fn duck(&self) {}

    async fn restore(&self) {}

    fn ramp(&self) -> Duration {
        Duration::ZERO
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DuckState {
    #[default]
    Idle,
    Ducking,
    Ducked,
    Restoring,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AffectedKind {
    Duck,
    Pause,
}

/// An app a break turned down or paused.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Affected {
    /// Process name (`Spotify.exe`) or media app id.
    pub name: String,
    pub kind: AffectedKind,
    /// How far it's turned down, for ducks.
    pub db: Option<f32>,
}

/// Part of the status snapshot.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuckingStatus {
    pub mode: DuckMode,
    pub state: DuckState,
    pub affected: Vec<Affected>,
}

/// The real audio system: Windows' audio sessions, or none elsewhere.
#[cfg(windows)]
pub fn system() -> anyhow::Result<windows::WindowsAudio> {
    windows::WindowsAudio::new()
}

#[cfg(not(windows))]
pub fn system() -> anyhow::Result<system::NoAudio> {
    Ok(system::NoAudio)
}
