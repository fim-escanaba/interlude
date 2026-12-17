//! The connection manager against the fake X Air, in real time with short timings.

use std::time::Duration;

use tokio::sync::watch;

use super::addr;
use super::conn::{ConnState, Mixer, MixerStatus, Timing};
use super::fake::FakeXair;
use super::osc::{Msg, OscType};
use super::settings::MixerSettings;

fn fast() -> Timing {
    Timing {
        reply: Duration::from_millis(100),
        request: Duration::from_millis(300),
        misses: 3,
        xremote: Duration::from_millis(300),
        poll: Duration::from_millis(150),
        first_backoff: Duration::from_millis(50),
        max_backoff: Duration::from_millis(200),
    }
}

async fn fake_xr12() -> FakeXair {
    let fake = FakeXair::start("XR12").await;
    fake.set("/ch/05/config/name", OscType::String("PC".into()));
    fake.set("/ch/05/mix/fader", OscType::Float(0.75));
    fake.set("/ch/05/mix/on", OscType::Int(1));
    fake
}

fn start(settings: MixerSettings) -> Mixer {
    let (mixer, task) = Mixer::new(settings, fast());
    tokio::spawn(task);
    mixer
}

fn enabled(host: String) -> MixerSettings {
    MixerSettings { enabled: true, host, ..Default::default() }
}

async fn wait_for(status: &mut watch::Receiver<MixerStatus>, what: &str, ok: impl Fn(&MixerStatus) -> bool) -> MixerStatus {
    let waited = match tokio::time::timeout(Duration::from_secs(5), status.wait_for(|s| ok(s))).await {
        Ok(Ok(s)) => Some(s.clone()),
        _ => None,
    };
    waited.unwrap_or_else(|| panic!("never got {what}; last {:?}", *status.borrow()))
}

fn pc_ready(s: &MixerStatus) -> bool {
    s.state == ConnState::Connected && s.pc_channel.as_ref().is_some_and(|c| c.name.is_some() && c.muted.is_some())
}

#[tokio::test]
async fn disabled_sends_nothing() {
    let fake = fake_xr12().await;
    let mixer = start(MixerSettings { host: fake.host(), ..Default::default() });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(mixer.status().borrow().state, ConnState::Disabled);
    assert_eq!(fake.xinfo_count(), 0);
    assert!(mixer.get("/ch/05/mix/fader").await.is_err());
}

#[tokio::test]
async fn connects_and_reads_the_pc_channel() {
    let fake = fake_xr12().await;
    let mixer = start(enabled(fake.host()));
    let mut status = mixer.status();
    let s = wait_for(&mut status, "connected with the PC channel", pc_ready).await;
    assert_eq!(s.model.as_deref(), Some("XR12"));
    assert_eq!(s.name.as_deref(), Some("XR12-0A-1B-2C"));
    assert_eq!(s.firmware.as_deref(), Some("1.18"));
    assert_eq!(s.warning, None);
    let pc = s.pc_channel.unwrap();
    assert_eq!((pc.number, pc.name.as_deref(), pc.muted), (5, Some("PC"), Some(false)));
    assert!(pc.fader_db.unwrap().abs() < 0.05);

    let read = mixer.get("/ch/05/config/name").await.unwrap();
    assert_eq!(read.string(0), Some("PC"));
    assert!(mixer.get("/nope").await.is_err(), "unanswered requests time out");
}

#[tokio::test]
async fn writes_reach_the_mixer_and_the_cache() {
    let fake = fake_xr12().await;
    let mixer = start(enabled(fake.host()));
    let mut status = mixer.status();
    wait_for(&mut status, "connected", pc_ready).await;
    mixer.set(Msg::new(addr::ch_on(5), vec![OscType::Int(0)])).await.unwrap();
    wait_for(&mut status, "muted", |s| s.pc_channel.as_ref().is_some_and(|c| c.muted == Some(true))).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(fake.get("/ch/05/mix/on"), Some(OscType::Int(0)));
}

#[tokio::test]
async fn sets_the_pc_channel_fader_and_mute() {
    let fake = fake_xr12().await;
    let mixer = start(enabled(fake.host()));
    let mut status = mixer.status();
    wait_for(&mut status, "connected", pc_ready).await;

    mixer.set_pc_channel(Some(Some(-10.0)), Some(true)).await.unwrap();
    let near_half = |c: &super::conn::ChannelStatus| c.fader.is_some_and(|f| (f - 0.5).abs() < 0.001);
    let s = wait_for(&mut status, "the new fader", |s| s.pc_channel.as_ref().is_some_and(near_half)).await;
    let pc = s.pc_channel.unwrap();
    assert_eq!(pc.muted, Some(true));
    assert!((pc.fader_db.unwrap() + 10.0).abs() < 0.05);

    mixer.set_pc_channel(Some(Some(-120.0)), Some(false)).await.unwrap();
    mixer.set_pc_channel(Some(None), None).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(fake.get("/ch/05/mix/fader"), Some(OscType::Float(0.0)));
    assert_eq!(fake.get("/ch/05/mix/on"), Some(OscType::Int(1)));
    let writes: Vec<String> = fake.writes().into_iter().map(|m| m.addr).collect();
    assert_eq!(writes, ["/ch/05/mix/fader", "/ch/05/mix/on", "/ch/05/mix/fader", "/ch/05/mix/on", "/ch/05/mix/fader"]);
    let pc = mixer.status().borrow().pc_channel.clone().unwrap();
    assert_eq!((pc.fader, pc.fader_db), (Some(0.0), None));

    fake.set_silent(true);
    wait_for(&mut status, "unreachable", |s| s.state == ConnState::Unreachable).await;
    assert!(mixer.set_pc_channel(None, Some(true)).await.is_err());
}

#[tokio::test]
async fn pushes_from_other_clients_update_the_status() {
    let fake = fake_xr12().await;
    let mixer = start(enabled(fake.host()));
    let mut status = mixer.status();
    wait_for(&mut status, "connected", pc_ready).await;
    // X Air Edit moves the fader and renames the channel.
    fake.push("/ch/05/mix/fader", OscType::Float(0.5)).await;
    fake.push("/ch/05/config/name", OscType::String("Laptop".into())).await;
    let s = wait_for(&mut status, "the pushed values", |s| {
        s.pc_channel.as_ref().is_some_and(|c| c.name.as_deref() == Some("Laptop") && c.fader == Some(0.5))
    })
    .await;
    assert!((s.pc_channel.unwrap().fader_db.unwrap() + 10.0).abs() < 0.05);
}

#[tokio::test]
async fn goes_unreachable_and_reconnects() {
    let fake = fake_xr12().await;
    let mixer = start(enabled(fake.host()));
    let mut status = mixer.status();
    wait_for(&mut status, "connected", pc_ready).await;

    fake.set_silent(true); // cable pulled
    let s = wait_for(&mut status, "unreachable", |s| s.state == ConnState::Unreachable).await;
    assert!(s.since.is_some() && s.last_error.is_some());
    assert!(mixer.get("/ch/05/mix/fader").await.is_err());

    fake.set_silent(false);
    let s = wait_for(&mut status, "reconnected", pc_ready).await;
    assert_eq!(s.since, None);
}

#[tokio::test]
async fn nothing_there_is_unreachable() {
    // A port nobody answers on.
    let sock = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let host = sock.local_addr().unwrap().to_string();
    let mixer = start(enabled(host));
    let mut status = mixer.status();
    wait_for(&mut status, "unreachable", |s| s.state == ConnState::Unreachable).await;
}

#[tokio::test]
async fn settings_switch_mixers_and_turn_off() {
    let first = fake_xr12().await;
    let second = FakeXair::start("XR18").await;
    let mixer = start(enabled(first.host()));
    let mut status = mixer.status();
    wait_for(&mut status, "the XR12", |s| s.model.as_deref() == Some("XR12")).await;

    mixer.set_settings(enabled(second.host()));
    wait_for(&mut status, "the XR18", |s| s.model.as_deref() == Some("XR18")).await;

    mixer.set_settings(MixerSettings { host: second.host(), ..Default::default() });
    wait_for(&mut status, "disabled", |s| s.state == ConnState::Disabled).await;
    let count = second.xinfo_count();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(second.xinfo_count(), count, "off means no traffic");
}

#[tokio::test]
async fn warns_about_unknown_models_and_missing_channels() {
    let fake = FakeXair::start("XR99").await;
    let mixer = start(MixerSettings { pc_channel: 14, ..enabled(fake.host()) });
    let mut status = mixer.status();
    let s = wait_for(&mut status, "connected", |s| s.state == ConnState::Connected).await;
    assert!(s.warning.unwrap().contains("Unknown model"));

    let xr12 = fake_xr12().await;
    mixer.set_settings(MixerSettings { pc_channel: 14, ..enabled(xr12.host()) });
    let s = wait_for(&mut status, "the XR12", |s| s.model.as_deref() == Some("XR12")).await;
    assert!(s.warning.unwrap().contains("1 to 12"));
}

/// Loads a check fixture into the fake, as the mixer's own state.
fn load(fake: &FakeXair, reading: &super::check::Reading, pc: u8, bus: u8) {
    let f = |v: Option<f32>| OscType::Float(v.unwrap());
    let i = |v: Option<i32>| OscType::Int(v.unwrap());
    fake.set(&addr::ch_gate(pc, "on"), i(reading.gate_on));
    fake.set(&addr::ch_gate(pc, "mode"), i(reading.mode));
    fake.set(&addr::ch_gate(pc, "keysrc"), i(reading.keysrc));
    for (p, v) in [("thr", reading.thr), ("range", reading.range), ("attack", reading.attack), ("hold", reading.hold), ("release", reading.release)] {
        fake.set(&addr::ch_gate(pc, p), f(v));
    }
    for mic in &reading.mics {
        fake.set(&addr::ch_send_level(mic.channel, bus), f(mic.level));
        fake.set(&addr::ch_send_tap(mic.channel, bus), i(mic.tap));
    }
    fake.set(&addr::ch_send_level(pc, bus), f(reading.pc_send));
    for (out, src) in &reading.aux_outs {
        fake.set(&addr::aux_out_src(*out), i(*src));
    }
}

#[tokio::test]
async fn ducking_check_reads_the_mixer() {
    use super::check::{self, Level};

    let fake = fake_xr12().await;
    load(&fake, &check::tests::all_ok(), 5, 6);
    let mixer = start(enabled(fake.host()));
    let mut status = mixer.status();
    wait_for(&mut status, "connected", pc_ready).await;

    let result = check::run(&mixer).await.unwrap();
    assert!(!result.apply_available, "writes aren't confirmed on hardware yet");
    for item in &result.items {
        assert!(matches!(item.level, Level::Ok | Level::Info), "{item:?}");
    }

    fake.set(&addr::ch_gate(5, "mode"), OscType::Int(0));
    fake.set(&addr::ch_send_level(5, 6), OscType::Float(0.75));
    let result = check::run(&mixer).await.unwrap();
    let failed: Vec<&str> = result.items.iter().filter(|i| i.level == Level::Fail).map(|i| i.label.as_str()).collect();
    assert_eq!(failed, ["Ch 05 gate mode", "Ch 05 doesn't send to Bus 6"]);
}

#[tokio::test]
async fn ducking_plan_and_apply() {
    use super::apply;
    use super::check::{self, Level};

    let fake = fake_xr12().await;
    let mut broken = check::tests::all_ok();
    broken.mode = Some(0);
    broken.keysrc = Some(0);
    broken.mics[0].tap = Some(3);
    broken.pc_send = Some(0.6);
    load(&fake, &broken, 5, 6);
    let mixer = start(enabled(fake.host()));
    let mut status = mixer.status();
    wait_for(&mut status, "connected", pc_ready).await;

    let plan = apply::current_plan(&mixer).await.unwrap();
    assert_eq!(plan.len(), 4);
    assert!(apply::apply(&mixer, false).await.is_err(), "gated");
    assert!(fake.writes().is_empty());

    let applied = apply::apply(&mixer, true).await.unwrap();
    assert_eq!(applied.changes, plan);
    let written: Vec<String> = fake.writes().into_iter().map(|m| m.addr).collect();
    assert_eq!(written, ["/ch/05/gate/mode", "/ch/05/gate/keysrc", "/ch/01/mix/06/tap", "/ch/05/mix/06/level"]);
    for item in &applied.check.items {
        assert!(matches!(item.level, Level::Ok | Level::Info), "{item:?}");
    }
    assert!(apply::current_plan(&mixer).await.unwrap().is_empty());
}

#[tokio::test]
async fn discovery_finds_the_mixer() {
    let fake = fake_xr12().await;
    let found = super::discover_at(fake.addr, Duration::from_millis(300)).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].ip.as_str(), found[0].model.as_str()), ("127.0.0.1", "XR12"));
}

/// Reads a real mixer and prints the status, the ducking check and the plan
/// Apply would write, without writing anything. Run with the mixer's address:
/// `$env:INTERLUDE_XAIR_HOST="10.42.30.106"; cargo test real_mixer -- --ignored --nocapture`
#[tokio::test]
#[ignore = "needs a real X Air mixer at INTERLUDE_XAIR_HOST"]
async fn real_mixer_read_only() {
    let host = std::env::var("INTERLUDE_XAIR_HOST").expect("set INTERLUDE_XAIR_HOST");
    let (mixer, task) = Mixer::new(enabled(host), Timing::default());
    tokio::spawn(task);
    let status = wait_for(&mut mixer.status(), "the PC channel", pc_ready).await;
    println!("status: {status:#?}");
    for item in super::check::run(&mixer).await.unwrap().items {
        println!("{:?} {}: {} (expected {:?}) {}", item.level, item.label, item.actual, item.expected, item.note.unwrap_or_default());
    }
    for change in super::apply::current_plan(&mixer).await.unwrap() {
        println!("would write {}: {} -> {} ({})", change.label, change.from, change.to, change.address);
    }
}
