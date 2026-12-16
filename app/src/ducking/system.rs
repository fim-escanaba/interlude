//! The thin layer over Windows' per-app audio sessions and media controls, so
//! the ducking logic runs against a fake in tests. Implementations live on the ducking thread and
//! never leave it (COM interfaces can't cross threads), so nothing here is `Send`.

/// Who an audio session belongs to and where it plays.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionInfo {
    /// The process image name, such as `Spotify.exe`.
    pub process_name: String,
    pub pid: u32,
    /// The output device's friendly name.
    pub device: String,
}

pub trait AudioSession {
    fn info(&self) -> &SessionInfo;
    /// The session volume, 0.0–1.0.
    fn volume(&self) -> anyhow::Result<f32>;
    fn set_volume(&self, volume: f32) -> anyhow::Result<()>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Playback {
    Playing,
    Paused,
    /// Stopped, changing, closed or unknown.
    Other,
}

/// An app's media controls (Windows' System Media Transport Controls).
pub trait MediaSession {
    /// The app's id, such as `Spotify.exe`.
    fn app_id(&self) -> &str;
    fn playback(&self) -> anyhow::Result<Playback>;
    /// What's playing ("artist – title"), to notice a track change.
    fn track(&self) -> Option<String>;
    fn pause(&self) -> anyhow::Result<()>;
    fn play(&self) -> anyhow::Result<()>;
}

pub trait AudioSystem: 'static {
    type Session: AudioSession;
    type Media: MediaSession;
    /// Every app's audio session on every active output device, found afresh
    /// each call (apps make new sessions when they restart or switch device).
    fn sessions(&mut self) -> anyhow::Result<Vec<Self::Session>>;
    /// Every app's media controls, found afresh each call. An error means
    /// media controls aren't available here.
    fn media_sessions(&mut self) -> anyhow::Result<Vec<Self::Media>>;
}

/// No audio sessions: ducking does nothing (non-Windows builds).
pub struct NoAudio;

pub struct NoSession(SessionInfo);

impl AudioSession for NoSession {
    fn info(&self) -> &SessionInfo {
        &self.0
    }

    fn volume(&self) -> anyhow::Result<f32> {
        Ok(1.0)
    }

    fn set_volume(&self, _volume: f32) -> anyhow::Result<()> {
        Ok(())
    }
}

pub struct NoMedia;

impl MediaSession for NoMedia {
    fn app_id(&self) -> &str {
        ""
    }

    fn playback(&self) -> anyhow::Result<Playback> {
        Ok(Playback::Other)
    }

    fn track(&self) -> Option<String> {
        None
    }

    fn pause(&self) -> anyhow::Result<()> {
        Ok(())
    }

    fn play(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

impl AudioSystem for NoAudio {
    type Session = NoSession;
    type Media = NoMedia;

    fn sessions(&mut self) -> anyhow::Result<Vec<NoSession>> {
        Ok(Vec::new())
    }

    fn media_sessions(&mut self) -> anyhow::Result<Vec<NoMedia>> {
        anyhow::bail!("media controls are Windows-only")
    }
}
