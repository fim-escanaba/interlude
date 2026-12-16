//! Events the backend sends to the frontend (`listen(name, ...)` in
//! `web/src/lib/ipc.ts`). Each payload type names its event, so the name and
//! the shape can't drift apart.

use serde::Serialize;
use tauri::{AppHandle, Emitter, Runtime};

pub trait Event: Serialize + Clone {
    const NAME: &'static str;
}

/// Sends an event to every window. A failure is logged, not returned: nothing
/// the caller could do about it, and a missed event is corrected by the next.
pub fn emit<R: Runtime, E: Event>(app: &AppHandle<R>, payload: &E) {
    if let Err(err) = app.emit(E::NAME, payload.clone()) {
        tracing::warn!(event = E::NAME, %err, "couldn't emit event");
    }
}

/// `hello`: sent when a page finishes loading, so the frontend can tell the
/// backend is up and which build it's talking to.
#[derive(Debug, Clone, Serialize)]
pub struct Hello {
    pub name: &'static str,
    pub version: &'static str,
}

impl Hello {
    pub fn new() -> Self {
        Self {
            name: "Interlude",
            version: env!("CARGO_PKG_VERSION"),
        }
    }
}

impl Default for Hello {
    fn default() -> Self {
        Self::new()
    }
}

impl Event for Hello {
    const NAME: &'static str = "hello";
}

/// `status`: the live state the Now Playing page shows. `get_status` returns the
/// same snapshot; this event is sent whenever it changes. Later phases add the
/// player, schedule, ducking and mixer state.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// When this run of the app started (RFC 3339).
    pub started_at: chrono::DateTime<chrono::Utc>,
}

impl Event for Status {
    const NAME: &'static str = "status";
}
