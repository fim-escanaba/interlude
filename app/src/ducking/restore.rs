//! Undoing a break that never finished: planning what to do with the rows a
//! crash left in `duck_state`, given the audio sessions running now. Pure.

use super::ramp;
use super::store::{Row, RowMode};

/// A running audio session, as the plan sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveSession {
    pub process_name: String,
    pub pid: u32,
    pub volume: f32,
}

/// What to do about one leftover duck row.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Set session `session` (an index into the live sessions) back to `volume`.
    SetVolume { session: usize, volume: f32 },
    /// The session is already at its original volume.
    AlreadyRestored { session: usize },
    /// Someone moved the volume off our ramp since: leave it.
    UserChanged { session: usize, volume: f32 },
    /// No session of that app is running.
    NotRunning,
    /// The row can't be used (no original volume recorded).
    Invalid,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    pub row_id: i64,
    pub process_name: String,
    pub step: Step,
}

/// One step per duck row (pause rows are skipped). Each row takes one session:
/// one with the same pid if there is one, otherwise any of the same process
/// name, preferring one whose volume we could have left there. A session is
/// never taken twice. Our volume is anything from the original down to the
/// duck target, since the app may have died mid-ramp; anything else is the
/// user's.
pub fn plan(rows: &[Row], sessions: &[LiveSession]) -> Vec<Planned> {
    let mut taken = vec![false; sessions.len()];
    rows.iter()
        .filter(|row| row.mode == RowMode::Duck)
        .map(|row| {
            let step = match row.original_volume {
                None => Step::Invalid,
                Some(original) => {
                    let set = row.set_volume.unwrap_or(original);
                    let free = |i: &usize| !taken[*i] && sessions[*i].process_name.eq_ignore_ascii_case(&row.process_name);
                    let by_name: Vec<usize> = (0..sessions.len()).filter(free).collect();
                    let by_pid: Vec<usize> = by_name.iter().copied().filter(|&i| Some(sessions[i].pid) == row.pid).collect();
                    let candidates = if by_pid.is_empty() { by_name } else { by_pid };
                    let ours = |i: &&usize| ramp::on_ramp(sessions[**i].volume, original, set);
                    match candidates.iter().find(ours).or(candidates.first()).copied() {
                        None => Step::NotRunning,
                        Some(session) => {
                            taken[session] = true;
                            let volume = sessions[session].volume;
                            if !ramp::user_changed(volume, original) {
                                Step::AlreadyRestored { session }
                            } else if ramp::on_ramp(volume, original, set) {
                                Step::SetVolume { session, volume: original }
                            } else {
                                Step::UserChanged { session, volume }
                            }
                        }
                    }
                }
            };
            Planned { row_id: row.id, process_name: row.process_name.clone(), step }
        })
        .collect()
}

/// A media session running now, as the resume plan sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveMedia {
    pub app_id: String,
    pub paused: bool,
}

/// What to do about one leftover pause row.
#[derive(Debug, Clone, PartialEq)]
pub enum Resume {
    /// Press play on media session `session` (an index into the live ones).
    Play { session: usize },
    /// It's running but not paused (someone pressed play, or it stopped).
    NotPaused,
    NotRunning,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlannedResume {
    pub row_id: i64,
    pub app_id: String,
    pub resume: Resume,
}

/// One step per pause row (duck rows are skipped): play the matching media
/// session (by app id, ignoring case) if it's still paused. Each session is
/// taken once.
pub fn plan_resume(rows: &[Row], media: &[LiveMedia]) -> Vec<PlannedResume> {
    let mut taken = vec![false; media.len()];
    rows.iter()
        .filter(|row| row.mode == RowMode::Pause)
        .map(|row| {
            let app_id = row.smtc_app_id.clone().unwrap_or_else(|| row.process_name.clone());
            let matching: Vec<usize> =
                (0..media.len()).filter(|&i| !taken[i] && media[i].app_id.eq_ignore_ascii_case(&app_id)).collect();
            let resume = match matching.iter().find(|&&i| media[i].paused).or(matching.first()).copied() {
                None => Resume::NotRunning,
                Some(i) => {
                    taken[i] = true;
                    if media[i].paused { Resume::Play { session: i } } else { Resume::NotPaused }
                }
            };
            PlannedResume { row_id: row.id, app_id, resume }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: i64, name: &str, pid: Option<u32>, original: f32, set: f32) -> Row {
        Row {
            id,
            mode: RowMode::Duck,
            process_name: name.into(),
            pid,
            smtc_app_id: None,
            original_volume: Some(original),
            set_volume: Some(set),
        }
    }

    fn live(name: &str, pid: u32, volume: f32) -> LiveSession {
        LiveSession { process_name: name.into(), pid, volume }
    }

    fn steps(rows: &[Row], sessions: &[LiveSession]) -> Vec<Step> {
        plan(rows, sessions).into_iter().map(|p| p.step).collect()
    }

    #[test]
    fn restores_the_session_with_the_same_pid() {
        let sessions = [live("Spotify.exe", 1, 0.9), live("Spotify.exe", 42, 0.16)];
        assert_eq!(
            steps(&[row(1, "Spotify.exe", Some(42), 0.9, 0.16)], &sessions),
            [Step::SetVolume { session: 1, volume: 0.9 }]
        );
    }

    #[test]
    fn falls_back_to_the_name_when_the_pid_is_gone_or_absent() {
        let sessions = [live("chrome.exe", 42, 0.16), live("SPOTIFY.EXE", 99, 0.16)];
        assert_eq!(
            steps(&[row(1, "Spotify.exe", Some(42), 0.9, 0.16)], &sessions),
            [Step::SetVolume { session: 1, volume: 0.9 }],
            "a reused pid of another app doesn't count"
        );
        assert_eq!(
            steps(&[row(1, "Spotify.exe", None, 0.9, 0.16)], &sessions),
            [Step::SetVolume { session: 1, volume: 0.9 }]
        );
    }

    #[test]
    fn mid_ramp_volumes_are_restored() {
        let sessions = [live("Spotify.exe", 42, 0.5)];
        assert_eq!(
            steps(&[row(1, "Spotify.exe", Some(42), 0.9, 0.16)], &sessions),
            [Step::SetVolume { session: 0, volume: 0.9 }]
        );
    }

    #[test]
    fn leaves_volumes_the_user_changed() {
        let raised = [live("Spotify.exe", 42, 1.0)];
        assert_eq!(
            steps(&[row(1, "Spotify.exe", Some(42), 0.9, 0.16)], &raised),
            [Step::UserChanged { session: 0, volume: 1.0 }]
        );
        let lowered = [live("Spotify.exe", 42, 0.05)];
        assert_eq!(
            steps(&[row(1, "Spotify.exe", Some(42), 0.9, 0.16)], &lowered),
            [Step::UserChanged { session: 0, volume: 0.05 }]
        );
    }

    #[test]
    fn notices_already_restored_and_missing_apps() {
        let sessions = [live("Spotify.exe", 42, 0.9)];
        assert_eq!(
            steps(
                &[row(1, "Spotify.exe", Some(42), 0.9, 0.16), row(2, "vlc.exe", Some(7), 1.0, 0.18)],
                &sessions
            ),
            [Step::AlreadyRestored { session: 0 }, Step::NotRunning]
        );
    }

    #[test]
    fn each_session_is_taken_once() {
        // Spotify had sessions on two devices; both rows share its pid.
        let sessions = [live("Spotify.exe", 42, 0.9), live("Spotify.exe", 42, 0.09)];
        assert_eq!(
            steps(
                &[row(1, "Spotify.exe", Some(42), 0.5, 0.09), row(2, "Spotify.exe", Some(42), 1.0, 0.18)],
                &sessions
            ),
            [Step::SetVolume { session: 1, volume: 0.5 }, Step::SetVolume { session: 0, volume: 1.0 }]
        );
    }

    #[test]
    fn skips_pause_rows_and_flags_bad_rows() {
        let mut pause = row(1, "Spotify.exe", None, 0.0, 0.0);
        pause.mode = RowMode::Pause;
        let mut bad = row(2, "Spotify.exe", None, 0.0, 0.0);
        bad.original_volume = None;
        assert_eq!(steps(&[pause, bad], &[]), [Step::Invalid]);
    }

    fn pause_row(id: i64, app_id: &str) -> Row {
        Row {
            id,
            mode: RowMode::Pause,
            process_name: app_id.into(),
            pid: None,
            smtc_app_id: Some(app_id.into()),
            original_volume: None,
            set_volume: None,
        }
    }

    fn media(app_id: &str, paused: bool) -> LiveMedia {
        LiveMedia { app_id: app_id.into(), paused }
    }

    fn resumes(rows: &[Row], live: &[LiveMedia]) -> Vec<Resume> {
        plan_resume(rows, live).into_iter().map(|p| p.resume).collect()
    }

    #[test]
    fn resumes_paused_sessions_of_the_same_app() {
        let live = [media("chrome", true), media("spotify.exe", true)];
        assert_eq!(resumes(&[pause_row(1, "Spotify.exe")], &live), [Resume::Play { session: 1 }]);
    }

    #[test]
    fn leaves_playing_and_missing_apps() {
        let live = [media("Spotify.exe", false)];
        assert_eq!(
            resumes(&[pause_row(1, "Spotify.exe"), pause_row(2, "vlc.exe")], &live),
            [Resume::NotPaused, Resume::NotRunning]
        );
    }

    #[test]
    fn resume_skips_duck_rows() {
        let live = [media("Spotify.exe", true)];
        assert!(resumes(&[row(1, "Spotify.exe", Some(1), 0.9, 0.16)], &live).is_empty());
    }
}
