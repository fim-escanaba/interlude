//! The connection manager: one task owns the UDP socket to the mixer.
//!
//! `disabled → connecting → connected → (lost) → connecting → unreachable …`
//! Connecting sends `/xinfo` up to [`Timing::misses`] times, waiting
//! [`Timing::reply`] each; no answer makes it unreachable, retried with backoff
//! up to [`Timing::max_backoff`]. Connected, it renews `/xremote` (pushes of
//! changes made elsewhere) and polls `/xinfo` plus the PC channel's name, fader
//! and mute; a missed `/xinfo` starts connecting again. Requests wait for the
//! reply with the same address. Nothing here touches audio: a dead mixer only
//! changes its status.

use std::future::Future;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Serialize;
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{Instant, interval_at, sleep_until};

use super::addr::{self, level};
use super::models::{self, Model};
use super::osc::{self, Msg, OscType};
use super::settings::MixerSettings;

/// Timeouts and intervals; tests shorten them.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// How long to wait for an `/xinfo` reply.
    pub reply: Duration,
    /// How long a request waits for its reply.
    pub request: Duration,
    /// `/xinfo` misses in a row that make the mixer unreachable.
    pub misses: u32,
    pub xremote: Duration,
    pub poll: Duration,
    pub first_backoff: Duration,
    pub max_backoff: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            reply: Duration::from_secs(2),
            request: Duration::from_secs(1),
            misses: 3,
            xremote: Duration::from_secs(8),
            poll: Duration::from_secs(5),
            first_backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(30),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnState {
    #[default]
    Disabled,
    Connecting,
    Connected,
    Unreachable,
}

/// The PC channel as the mixer last reported it.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelStatus {
    pub number: u8,
    pub name: Option<String>,
    /// Fader position, 0..1.
    pub fader: Option<f32>,
    /// Fader in dB; `None` with a `fader` of 0 is −∞.
    pub fader_db: Option<f32>,
    pub muted: Option<bool>,
}

/// Part of the status snapshot.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MixerStatus {
    pub state: ConnState,
    pub model: Option<String>,
    pub name: Option<String>,
    pub firmware: Option<String>,
    /// Unreachable since.
    pub since: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    /// An unknown model, or a channel the model doesn't have.
    pub warning: Option<String>,
    pub pc_channel: Option<ChannelStatus>,
}

enum Cmd {
    Settings(MixerSettings),
    Get { addr: String, reply: oneshot::Sender<Result<Msg, String>> },
    Set { msg: Msg, reply: oneshot::Sender<Result<(), String>> },
}

/// The handle commands use.
#[derive(Clone)]
pub struct Mixer {
    tx: mpsc::UnboundedSender<Cmd>,
    status: watch::Receiver<MixerStatus>,
    settings: Arc<Mutex<MixerSettings>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Mixer {
    /// The handle and the task to spawn.
    pub fn new(settings: MixerSettings, timing: Timing) -> (Self, impl Future<Output = ()> + Send + 'static) {
        let (tx, rx) = mpsc::unbounded_channel();
        let (status_tx, status) = watch::channel(MixerStatus::default());
        let task = Task { rx, status: status_tx, timing, settings: settings.clone() };
        let mixer = Self { tx, status, settings: Arc::new(Mutex::new(settings)) };
        (mixer, task.run())
    }

    pub fn settings(&self) -> MixerSettings {
        lock(&self.settings).clone()
    }

    /// Applies new settings: off stops all traffic, a new host reconnects.
    pub fn set_settings(&self, settings: MixerSettings) {
        *lock(&self.settings) = settings.clone();
        let _ = self.tx.send(Cmd::Settings(settings));
    }

    pub fn status(&self) -> watch::Receiver<MixerStatus> {
        self.status.clone()
    }

    /// The connected model, or the largest X Air when unknown.
    pub fn model(&self) -> Model {
        self.status.borrow().model.as_deref().and_then(models::find).unwrap_or(models::UNKNOWN)
    }

    /// Reads one parameter.
    pub async fn get(&self, addr: impl Into<String>) -> Result<Msg, String> {
        let (reply, rx) = oneshot::channel();
        self.tx.send(Cmd::Get { addr: addr.into(), reply }).map_err(|_| "The mixer connection stopped.")?;
        rx.await.unwrap_or_else(|_| Err("The mixer disconnected.".into()))
    }

    /// Moves the PC channel's fader (`Some(None)` is −∞; at or below −90 dB is
    /// too) and/or mutes it.
    pub async fn set_pc_channel(&self, fader_db: Option<Option<f32>>, muted: Option<bool>) -> Result<(), String> {
        if self.status.borrow().state != ConnState::Connected {
            return Err(NOT_CONNECTED.into());
        }
        let ch = lock(&self.settings).pc_channel;
        if let Some(db) = fader_db {
            let db = db.filter(|&db| db > -90.0);
            self.set(Msg::new(addr::ch_fader(ch), float(level::from_db(db)))).await?;
        }
        if let Some(muted) = muted {
            self.set(Msg::new(addr::ch_on(ch), int(if muted { 0 } else { 1 }))).await?;
        }
        Ok(())
    }

    /// Writes one parameter (logged).
    pub async fn set(&self, msg: Msg) -> Result<(), String> {
        let (reply, rx) = oneshot::channel();
        self.tx.send(Cmd::Set { msg, reply }).map_err(|_| "The mixer connection stopped.")?;
        rx.await.unwrap_or_else(|_| Err("The mixer disconnected.".into()))
    }
}

/// Why a phase ended.
enum Exit {
    Settings(MixerSettings),
    Closed,
}

struct Pending {
    addr: String,
    deadline: Instant,
    reply: oneshot::Sender<Result<Msg, String>>,
}

struct Task {
    rx: mpsc::UnboundedReceiver<Cmd>,
    status: watch::Sender<MixerStatus>,
    timing: Timing,
    settings: MixerSettings,
}

const NOT_CONNECTED: &str = "The mixer isn't connected.";

impl Task {
    async fn run(mut self) {
        loop {
            let exit = if self.settings.enabled { self.session().await } else { self.idle().await };
            match exit {
                Exit::Settings(settings) => self.settings = settings,
                Exit::Closed => return,
            }
        }
    }

    /// Off: no socket, no traffic.
    async fn idle(&mut self) -> Exit {
        self.status.send_replace(MixerStatus::default());
        loop {
            match self.rx.recv().await {
                None => return Exit::Closed,
                Some(Cmd::Settings(settings)) => return Exit::Settings(settings),
                Some(other) => refuse(other, "The mixer is turned off in Interlude."),
            }
        }
    }

    async fn session(&mut self) -> Exit {
        let mut backoff = self.timing.first_backoff;
        self.status.send_replace(MixerStatus { state: ConnState::Connecting, ..Default::default() });
        loop {
            let error = match self.connect().await {
                Err(exit) => return exit,
                Ok(Ok((sock, info))) => {
                    backoff = self.timing.first_backoff;
                    match self.connected(&sock, &info).await {
                        Err(exit) => return exit,
                        // Lost: try again straight away (connecting).
                        Ok(lost) => {
                            tracing::warn!(error = lost, "mixer stopped answering");
                            self.status.send_modify(|s| {
                                s.state = ConnState::Connecting;
                                s.last_error = Some(lost);
                            });
                            continue;
                        }
                    }
                }
                Ok(Err(error)) => error,
            };
            self.status.send_modify(|s| {
                if s.state != ConnState::Unreachable {
                    tracing::warn!(%error, "mixer unreachable");
                    s.since = Some(Utc::now());
                }
                s.state = ConnState::Unreachable;
                s.last_error = Some(error);
                s.pc_channel = None;
            });
            if let Err(exit) = self.wait(backoff).await {
                return exit;
            }
            backoff = (backoff * 2).min(self.timing.max_backoff);
        }
    }

    /// Waits, refusing requests, unless the settings change.
    async fn wait(&mut self, time: Duration) -> Result<(), Exit> {
        let deadline = Instant::now() + time;
        loop {
            tokio::select! {
                _ = sleep_until(deadline) => return Ok(()),
                cmd = self.rx.recv() => self.not_connected(cmd)?,
            }
        }
    }

    fn not_connected(&mut self, cmd: Option<Cmd>) -> Result<(), Exit> {
        match cmd {
            None => Err(Exit::Closed),
            Some(Cmd::Settings(settings)) => Err(Exit::Settings(settings)),
            Some(other) => {
                refuse(other, NOT_CONNECTED);
                Ok(())
            }
        }
    }

    /// Opens a socket and asks `/xinfo` until it answers or misses too often.
    async fn connect(&mut self) -> Result<Result<(UdpSocket, Msg), String>, Exit> {
        let (host, port) = self.settings.target();
        let addr = match resolve(&host, port).await {
            Ok(addr) => addr,
            Err(error) => return Ok(Err(error)),
        };
        let sock = match open(addr).await {
            Ok(sock) => sock,
            Err(err) => return Ok(Err(format!("Couldn't open a network socket: {err}"))),
        };
        let mut buf = vec![0u8; 65536];
        for _ in 0..self.timing.misses {
            send(&sock, &Msg::get(addr::XINFO)).await;
            let deadline = Instant::now() + self.timing.reply;
            loop {
                tokio::select! {
                    _ = sleep_until(deadline) => break,
                    cmd = self.rx.recv() => self.not_connected(cmd)?,
                    got = sock.recv(&mut buf) => {
                        if let Ok(n) = got
                            && let Some(info) = osc::decode(&buf[..n]).into_iter().find(|m| m.addr == addr::XINFO)
                        {
                            return Ok(Ok((sock, info)));
                        }
                    }
                }
            }
        }
        Ok(Err(format!("No answer from {host}:{port}.")))
    }

    /// Connected until the mixer stops answering (returns why) or the settings change.
    async fn connected(&mut self, sock: &UdpSocket, info: &Msg) -> Result<String, Exit> {
        self.on_info(info);
        tracing::info!(model = ?self.status.borrow().model, name = ?self.status.borrow().name, "mixer connected");
        send(sock, &Msg::get(addr::XREMOTE)).await;
        self.read_pc_channel(sock).await;

        let now = Instant::now();
        let mut xremote = interval_at(now + self.timing.xremote, self.timing.xremote);
        let mut poll = interval_at(now + self.timing.poll, self.timing.poll);
        let sweep_every = (self.timing.request / 4).min(Duration::from_millis(100));
        let mut sweep = interval_at(now + sweep_every, sweep_every);
        let mut pending: Vec<Pending> = Vec::new();
        let mut xinfo_due: Option<Instant> = None;
        let mut buf = vec![0u8; 65536];
        loop {
            tokio::select! {
                got = sock.recv(&mut buf) => match got {
                    Ok(n) => {
                        for msg in osc::decode(&buf[..n]) {
                            tracing::trace!(?msg, "from mixer");
                            if msg.addr == addr::XINFO {
                                xinfo_due = None;
                                self.on_info(&msg);
                            }
                            if let Some(i) = pending.iter().position(|p| p.addr == msg.addr) {
                                let _ = pending.swap_remove(i).reply.send(Ok(msg.clone()));
                            }
                            self.on_value(&msg);
                        }
                    }
                    // Windows reports an ICMP "port unreachable" as a recv error.
                    Err(err) => tracing::debug!(%err, "mixer socket"),
                },
                cmd = self.rx.recv() => match cmd {
                    None => return Err(Exit::Closed),
                    Some(Cmd::Settings(settings)) => {
                        let same_mixer = settings.enabled && settings.target() == self.settings.target();
                        if !same_mixer {
                            return Err(Exit::Settings(settings));
                        }
                        self.settings = settings;
                        self.on_info(info);
                        self.read_pc_channel(sock).await;
                    }
                    Some(Cmd::Get { addr, reply }) => {
                        send(sock, &Msg::get(addr.clone())).await;
                        pending.push(Pending { addr, deadline: Instant::now() + self.timing.request, reply });
                    }
                    Some(Cmd::Set { msg, reply }) => {
                        tracing::info!(addr = msg.addr, args = ?msg.args, "mixer write");
                        send(sock, &msg).await;
                        // The mixer doesn't echo our own writes back to us.
                        self.on_value(&msg);
                        let _ = reply.send(Ok(()));
                    }
                },
                _ = xremote.tick() => send(sock, &Msg::get(addr::XREMOTE)).await,
                _ = poll.tick() => {
                    send(sock, &Msg::get(addr::XINFO)).await;
                    xinfo_due.get_or_insert(Instant::now() + self.timing.reply);
                    self.read_pc_channel(sock).await;
                }
                _ = sweep.tick() => {
                    let now = Instant::now();
                    let mut i = 0;
                    while i < pending.len() {
                        if pending[i].deadline > now {
                            i += 1;
                            continue;
                        }
                        let p = pending.swap_remove(i);
                        let _ = p.reply.send(Err(format!("The mixer didn't answer {}.", p.addr)));
                    }
                    if xinfo_due.is_some_and(|due| due <= now) {
                        return Ok("No answer to /xinfo.".into());
                    }
                }
            }
        }
    }

    async fn read_pc_channel(&self, sock: &UdpSocket) {
        let ch = self.settings.pc_channel;
        for addr in [addr::ch_name(ch), addr::ch_fader(ch), addr::ch_on(ch)] {
            send(sock, &Msg::get(addr)).await;
        }
    }

    /// An `/xinfo` reply: `ip, name, model, firmware`.
    fn on_info(&self, info: &Msg) {
        let model = info.string(2).map(str::to_string);
        let warning = self.warning(model.as_deref());
        let ch = self.settings.pc_channel;
        self.status.send_modify(|s| {
            s.state = ConnState::Connected;
            s.name = info.string(1).map(str::to_string);
            s.model = model;
            s.firmware = info.string(3).map(str::to_string);
            s.since = None;
            s.last_error = None;
            s.warning = warning;
            if s.pc_channel.as_ref().is_none_or(|c| c.number != ch) {
                s.pc_channel = Some(ChannelStatus { number: ch, ..Default::default() });
            }
        });
    }

    fn warning(&self, model: Option<&str>) -> Option<String> {
        let reported = model.unwrap_or("?");
        let (known, model) = match models::find(reported) {
            Some(m) => (true, m),
            None => (false, models::UNKNOWN),
        };
        let mut warnings = Vec::new();
        if !known {
            warnings.push(format!("Unknown model \"{reported}\"; treating it as a 16-channel X Air."));
        }
        if let Err(err) = self.settings.validate(model) {
            warnings.push(err);
        }
        (!warnings.is_empty()).then(|| warnings.join(" "))
    }

    /// Keeps the PC channel's cached values current, from replies and pushes.
    fn on_value(&self, msg: &Msg) {
        let ch = self.settings.pc_channel;
        let apply: Box<dyn Fn(&mut ChannelStatus)> = if msg.addr == addr::ch_name(ch) {
            let Some(name) = msg.string(0).map(str::to_string) else { return };
            Box::new(move |c| c.name = Some(name.clone()))
        } else if msg.addr == addr::ch_fader(ch) {
            let Some(f) = msg.float() else { return };
            Box::new(move |c| {
                c.fader = Some(f);
                c.fader_db = level::to_db(f);
            })
        } else if msg.addr == addr::ch_on(ch) {
            let Some(on) = msg.int() else { return };
            Box::new(move |c| c.muted = Some(on == 0))
        } else {
            return;
        };
        self.status.send_if_modified(|s| match &mut s.pc_channel {
            Some(c) if c.number == ch => {
                let before = c.clone();
                apply(c);
                *c != before
            }
            _ => false,
        });
    }
}

fn refuse(cmd: Cmd, why: &str) {
    match cmd {
        Cmd::Get { reply, .. } => drop(reply.send(Err(why.into()))),
        Cmd::Set { reply, .. } => drop(reply.send(Err(why.into()))),
        Cmd::Settings(_) => {}
    }
}

async fn resolve(host: &str, port: u16) -> Result<SocketAddr, String> {
    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host, port))
        .await
        .map_err(|err| format!("Couldn't find {host}: {err}"))?
        .collect();
    addrs.iter().find(|a| a.is_ipv4()).or(addrs.first()).copied().ok_or_else(|| format!("Couldn't find {host}."))
}

async fn open(addr: SocketAddr) -> std::io::Result<UdpSocket> {
    let local: SocketAddr = if addr.is_ipv4() { ([0, 0, 0, 0], 0).into() } else { ([0u16; 8], 0).into() };
    let sock = UdpSocket::bind(local).await?;
    sock.connect(addr).await?;
    Ok(sock)
}

async fn send(sock: &UdpSocket, msg: &Msg) {
    tracing::trace!(?msg, "to mixer");
    if let Err(err) = sock.send(&osc::encode(msg)).await {
        tracing::debug!(%err, addr = msg.addr, "couldn't send to the mixer");
    }
}

/// A float argument.
pub fn float(f: f32) -> Vec<OscType> {
    vec![OscType::Float(f)]
}

/// An int argument.
pub fn int(i: i32) -> Vec<OscType> {
    vec![OscType::Int(i)]
}
