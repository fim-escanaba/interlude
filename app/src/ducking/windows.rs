//! Windows' per-app audio sessions (Core Audio), the same levels the Volume
//! Mixer shows, and media controls (`GlobalSystemMediaTransportControls`), what
//! the media keys and the volume flyout use. Everything here lives on the
//! ducking thread, which joins the COM multithreaded apartment once and keeps
//! every interface it gets. Blocking on WinRT async calls is fine there.

use std::path::Path;

use anyhow::Context;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as MediaControls,
    GlobalSystemMediaTransportControlsSessionManager as MediaManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, S_OK};
use windows::Win32::Media::Audio::{
    AudioSessionStateExpired, DEVICE_STATE_ACTIVE, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
    ISimpleAudioVolume, MMDeviceEnumerator, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, STGM_READ};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{Interface, PWSTR};

use super::system::{AudioSession, AudioSystem, MediaSession, Playback, SessionInfo};

pub struct WindowsAudio {
    enumerator: IMMDeviceEnumerator,
    /// Asked for on first use, and again after a failure.
    media: Option<MediaManager>,
}

impl WindowsAudio {
    /// Joins COM on this thread and opens the device enumerator.
    pub fn new() -> anyhow::Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().context("CoInitializeEx")?;
            let enumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).context("MMDeviceEnumerator")?;
            Ok(Self { enumerator, media: None })
        }
    }
}

pub struct WindowsSession {
    info: SessionInfo,
    volume: ISimpleAudioVolume,
}

impl AudioSession for WindowsSession {
    fn info(&self) -> &SessionInfo {
        &self.info
    }

    fn volume(&self) -> anyhow::Result<f32> {
        Ok(unsafe { self.volume.GetMasterVolume()? })
    }

    fn set_volume(&self, volume: f32) -> anyhow::Result<()> {
        unsafe { self.volume.SetMasterVolume(volume.clamp(0.0, 1.0), std::ptr::null())? };
        Ok(())
    }
}

pub struct WindowsMedia {
    app_id: String,
    controls: MediaControls,
}

impl MediaSession for WindowsMedia {
    fn app_id(&self) -> &str {
        &self.app_id
    }

    fn playback(&self) -> anyhow::Result<Playback> {
        let status = self.controls.GetPlaybackInfo()?.PlaybackStatus()?;
        Ok(match status {
            Status::Playing => Playback::Playing,
            Status::Paused => Playback::Paused,
            _ => Playback::Other,
        })
    }

    fn track(&self) -> Option<String> {
        let props = self.controls.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
        Some(format!("{} – {}", props.Artist().ok()?, props.Title().ok()?))
    }

    fn pause(&self) -> anyhow::Result<()> {
        anyhow::ensure!(self.controls.TryPauseAsync()?.join()?, "{} refused to pause", self.app_id);
        Ok(())
    }

    fn play(&self) -> anyhow::Result<()> {
        anyhow::ensure!(self.controls.TryPlayAsync()?.join()?, "{} refused to play", self.app_id);
        Ok(())
    }
}

impl WindowsAudio {
    fn media_manager(&mut self) -> anyhow::Result<MediaManager> {
        if let Some(manager) = &self.media {
            return Ok(manager.clone());
        }
        let manager = MediaManager::RequestAsync()?.join()?;
        self.media = Some(manager.clone());
        Ok(manager)
    }
}

impl AudioSystem for WindowsAudio {
    type Session = WindowsSession;
    type Media = WindowsMedia;

    fn media_sessions(&mut self) -> anyhow::Result<Vec<WindowsMedia>> {
        let manager = self.media_manager();
        let sessions = manager.and_then(|m| Ok(m.GetSessions()?)).inspect_err(|_| self.media = None)?;
        let mut found = Vec::new();
        for i in 0..sessions.Size()? {
            let Ok(controls) = sessions.GetAt(i) else { continue };
            let Ok(app_id) = controls.SourceAppUserModelId() else { continue };
            found.push(WindowsMedia { app_id: app_id.to_string(), controls });
        }
        Ok(found)
    }

    fn sessions(&mut self) -> anyhow::Result<Vec<WindowsSession>> {
        let mut found = Vec::new();
        unsafe {
            let devices = self.enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            for i in 0..devices.GetCount()? {
                // One device failing (unplugged mid-scan) shouldn't hide the rest.
                let device = match devices.Item(i) {
                    Ok(device) => device,
                    Err(_) => continue,
                };
                let name = device
                    .OpenPropertyStore(STGM_READ)
                    .and_then(|store| store.GetValue(&PKEY_Device_FriendlyName))
                    .map(|value| value.to_string())
                    .unwrap_or_default();
                let manager: IAudioSessionManager2 = match device.Activate(CLSCTX_ALL, None) {
                    Ok(manager) => manager,
                    Err(err) => {
                        tracing::debug!(device = name, %err, "no session manager");
                        continue;
                    }
                };
                let sessions = manager.GetSessionEnumerator()?;
                for j in 0..sessions.GetCount()? {
                    let Ok(control) = sessions.GetSession(j) else { continue };
                    let Ok(control2) = control.cast::<IAudioSessionControl2>() else { continue };
                    if control2.IsSystemSoundsSession() == S_OK
                        || control.GetState().is_ok_and(|s| s == AudioSessionStateExpired)
                    {
                        continue;
                    }
                    let Ok(pid) = control2.GetProcessId() else { continue };
                    let Some(process_name) = process_name(pid) else { continue };
                    let Ok(volume) = control.cast::<ISimpleAudioVolume>() else { continue };
                    found.push(WindowsSession {
                        info: SessionInfo { process_name, pid, device: name.clone() },
                        volume,
                    });
                }
            }
        }
        Ok(found)
    }
}

/// The image file name (`Spotify.exe`) of a running process.
fn process_name(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let result = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        result.ok()?;
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lists this machine's audio sessions. Run with `cargo test -- --ignored`.
    #[test]
    #[ignore = "needs Windows audio devices"]
    fn lists_sessions() {
        let mut audio = WindowsAudio::new().unwrap();
        for s in audio.sessions().unwrap() {
            println!("{:?} volume {:.3}", s.info(), s.volume().unwrap());
        }
    }

    /// Plays silence so this test process has an audio session, then turns
    /// that session down and back up. Nothing else is touched.
    #[test]
    #[ignore = "needs Windows audio devices"]
    fn ducks_and_restores_its_own_session() {
        use rodio::{DeviceSinkBuilder, Player, Source};

        let device = crate::audio::devices::default_output_device().expect("an output device");
        let sink = DeviceSinkBuilder::from_device(device).unwrap().open_sink_or_fallback().unwrap();
        let player = Player::connect_new(sink.mixer());
        player.append(rodio::source::SineWave::new(440.0).amplify(0.0));
        std::thread::sleep(std::time::Duration::from_millis(500));

        // On a thread of its own, like the app's: cpal set this one up for COM differently.
        std::thread::spawn(|| {
            let me = std::process::id();
            let mut audio = WindowsAudio::new().unwrap();
            let sessions: Vec<WindowsSession> = audio.sessions().unwrap().into_iter().filter(|s| s.info().pid == me).collect();
            assert!(!sessions.is_empty(), "this process has no audio session");
            let session = &sessions[0];
            let original = session.volume().unwrap();
            for v in crate::ducking::ramp::volumes(original, 0.0, -15.0, 200) {
                session.set_volume(v).unwrap();
                std::thread::sleep(crate::ducking::ramp::STEP);
            }
            let ducked = session.volume().unwrap();
            assert!((ducked - original * crate::ducking::ramp::db_to_linear(-15.0)).abs() < 1e-4);
            // Found afresh, the same session shows the new level.
            let again = audio.sessions().unwrap().into_iter().find(|s| s.info().pid == me).unwrap();
            assert!(!crate::ducking::ramp::user_changed(again.volume().unwrap(), ducked));
            session.set_volume(original).unwrap();
            assert_eq!(session.volume().unwrap(), original);
        })
        .join()
        .unwrap();
        drop(player);
    }

    /// Lists media sessions and what they're playing. Changes nothing.
    #[test]
    #[ignore = "needs Windows"]
    fn lists_media_sessions() {
        std::thread::spawn(|| {
            let mut audio = WindowsAudio::new().unwrap();
            for m in audio.media_sessions().unwrap() {
                println!("{} {:?} {:?}", m.app_id(), m.playback().unwrap(), m.track());
            }
        })
        .join()
        .unwrap();
    }
}
