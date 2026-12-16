//! Turning other apps down (or pausing them) during a break, and back up after.
//!
//! The scheduler calls [`Ducker::duck`] as a break starts, waits
//! [`Ducker::ramp`] plus 250 ms, plays the ads, then calls
//! [`Ducker::restore`], also when a break is stopped. Handoff 03 implements it
//! with Windows' per-app audio sessions and media controls; until then
//! [`NoopDucker`] does nothing.

use std::future::Future;
use std::time::Duration;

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
