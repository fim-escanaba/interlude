//! The status snapshot (`status_get`) and the task that sends a `status`
//! event whenever it changes.

use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};

use crate::audio::engine::{EngineState, OutputState};
use crate::core::state::AppState;
use crate::ducking::DuckingStatus;
use crate::ipc::events::{self, Event};
use crate::scheduler::ScheduleStatus;
use crate::xair::MixerStatus;

/// Progress-only changes (the playing ad's position) are sent at most this often.
const PROGRESS_INTERVAL: Duration = Duration::from_secs(1);

/// The live state the Now Playing page shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// When this run of the app started.
    pub started_at: chrono::DateTime<chrono::Utc>,
    pub engine: EngineState,
    pub output: OutputState,
    pub schedule: ScheduleStatus,
    pub ducking: DuckingStatus,
    pub mixer: MixerStatus,
}

impl Event for Status {
    const NAME: &'static str = "status";
}

impl Status {
    pub fn current(state: &AppState) -> Self {
        Self {
            started_at: state.started_at,
            engine: state.engine.state().borrow().clone(),
            output: state.engine.output().borrow().clone(),
            schedule: state.scheduler.status().borrow().clone(),
            ducking: state.ducking.status().borrow().clone(),
            mixer: state.mixer.status().borrow().clone(),
        }
    }

    /// The snapshot with progress zeroed, to tell real changes from ticks.
    fn without_progress(&self) -> Self {
        let mut copy = self.clone();
        if let EngineState::Playing { position_ms, .. } = &mut copy.engine {
            *position_ms = 0;
        }
        copy
    }
}

/// Sends `status` on every change, and progress at most once a second.
pub fn spawn_hub<R: Runtime>(app: AppHandle<R>) {
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let mut engine = state.engine.state();
        let mut output = state.engine.output();
        let mut schedule = state.scheduler.status();
        let mut ducking = state.ducking.status();
        let mut mixer = state.mixer.status();
        let mut last: Option<(Status, Instant)> = None;
        loop {
            tokio::select! {
                changed = engine.changed() => if changed.is_err() { break },
                changed = output.changed() => if changed.is_err() { break },
                changed = schedule.changed() => if changed.is_err() { break },
                changed = ducking.changed() => if changed.is_err() { break },
                changed = mixer.changed() => if changed.is_err() { break },
            }
            let status = Status::current(&state);
            if let Some((sent, at)) = &last
                && sent.without_progress() == status.without_progress()
                && at.elapsed() < PROGRESS_INTERVAL
            {
                continue;
            }
            events::emit(&app, &status);
            last = Some((status, Instant::now()));
        }
    });
}
