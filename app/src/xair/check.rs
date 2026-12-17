//! The ducking check: is the mixer set up so the mics duck the PC feed?
//!
//! The setup: each mic channel sends post-fader at 0 dB to the duck bus; the
//! PC channel's gate runs in DUCK mode keyed from that bus, so talking turns
//! the PC feed down. [`read`] gets the values, [`evaluate`] (pure) turns them
//! into a checklist.

use serde::Serialize;

use super::addr::{self, GATE_ATTACK, GATE_HOLD, GATE_RANGE, GATE_RELEASE, GATE_THR, GateMode, Tap, aux_src, keysrc, level};
use super::conn::Mixer;
use super::models::Model;
use super::settings::MixerSettings;

/// Thresholds and range may be this far from expected, in dB.
pub const TOLERANCE_DB: f32 = 3.0;
/// The lowest mic send level that counts as "at 0 dB".
pub const MIN_MIC_SEND_DB: f32 = -1.0;

/// What the check read; `None` where the mixer didn't answer. Floats are the
/// mixer's raw 0..1 values.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Reading {
    pub gate_on: Option<i32>,
    pub mode: Option<i32>,
    pub keysrc: Option<i32>,
    pub thr: Option<f32>,
    pub range: Option<f32>,
    pub attack: Option<f32>,
    pub hold: Option<f32>,
    pub release: Option<f32>,
    pub mics: Vec<MicSend>,
    /// The PC channel's send to the duck bus.
    pub pc_send: Option<f32>,
    /// What each physical aux out carries, by output number.
    pub aux_outs: Vec<(u8, Option<i32>)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MicSend {
    pub channel: u8,
    pub level: Option<f32>,
    pub tap: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Ok,
    Warn,
    Fail,
    Info,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub label: String,
    pub level: Level,
    pub actual: String,
    pub expected: Option<String>,
    /// Why it matters, when it isn't ok.
    pub note: Option<String>,
}

fn item(label: impl Into<String>, level: Level, actual: impl Into<String>, expected: Option<String>) -> Item {
    Item { label: label.into(), level, actual: actual.into(), expected, note: None }
}

const NO_ANSWER: &str = "no answer";

fn ch(n: u8) -> String {
    format!("Ch {n:02}")
}

pub fn db(v: Option<f32>) -> String {
    match v.map(|v| (v * 10.0).round() / 10.0) {
        None => "−∞".into(),
        Some(v) if v < 0.0 => format!("−{:.1} dB", -v),
        Some(v) if v > 0.0 => format!("+{v:.1} dB"),
        Some(_) => "0.0 dB".into(),
    }
}

pub fn ms(v: f32) -> String {
    if v >= 1000.0 { format!("{:.2} s", v / 1000.0) } else if v >= 10.0 { format!("{v:.0} ms") } else { format!("{v:.2} ms") }
}

/// The checklist for `reading` against `settings`.
pub fn evaluate(settings: &MixerSettings, reading: &Reading) -> Vec<Item> {
    let pc = ch(settings.pc_channel);
    let bus = settings.duck_bus;
    let e = &settings.expected;
    let mut items = Vec::new();

    items.push(match reading.gate_on {
        None => item(format!("{pc} gate on"), Level::Fail, NO_ANSWER, Some("on".into())),
        Some(1) => item(format!("{pc} gate on"), Level::Ok, "on", None),
        Some(_) => item(format!("{pc} gate on"), Level::Fail, "off", Some("on".into())),
    });
    items.push(match reading.mode {
        Some(m) if m == GateMode::Duck as i32 => item(format!("{pc} gate mode"), Level::Ok, "DUCK", None),
        Some(m) => item(format!("{pc} gate mode"), Level::Fail, GateMode::label(m), Some("DUCK".into())),
        None => item(format!("{pc} gate mode"), Level::Fail, NO_ANSWER, Some("DUCK".into())),
    });
    let want_key = keysrc::label(keysrc::bus(bus));
    items.push(match reading.keysrc {
        Some(k) if k == keysrc::bus(bus) => item(format!("{pc} gate key source"), Level::Ok, want_key, None),
        Some(k) => item(format!("{pc} gate key source"), Level::Fail, keysrc::label(k), Some(want_key)),
        None => item(format!("{pc} gate key source"), Level::Fail, NO_ANSWER, Some(want_key)),
    });

    let near = |label: String, actual: Option<f32>, want: f32| match actual {
        None => item(label, Level::Warn, NO_ANSWER, Some(db(Some(want)))),
        Some(v) => {
            let level = if (v - want).abs() <= TOLERANCE_DB { Level::Ok } else { Level::Warn };
            item(label, level, db(Some(v)), Some(format!("{} ±{TOLERANCE_DB:.0} dB", db(Some(want)))))
        }
    };
    items.push(near(format!("{pc} gate threshold"), reading.thr.map(|f| GATE_THR.to_value(f)), e.threshold_db));
    // The mixer shows range as a positive cut (3..60); settings say −12.
    items.push(near(format!("{pc} gate range"), reading.range.map(|f| -GATE_RANGE.to_value(f)), e.range_db));

    let times = match (reading.attack, reading.hold, reading.release) {
        (Some(a), Some(h), Some(r)) => format!(
            "attack {}, hold {}, release {}",
            ms(GATE_ATTACK.to_value(a)),
            ms(GATE_HOLD.to_value(h)),
            ms(GATE_RELEASE.to_value(r))
        ),
        _ => NO_ANSWER.into(),
    };
    items.push(item(
        format!("{pc} gate times"),
        Level::Info,
        times,
        Some(format!("attack {}, hold {}, release {}", ms(e.attack_ms), ms(e.hold_ms), ms(e.release_ms))),
    ));

    for mic in &reading.mics {
        let label = format!("{} send to Bus {bus}", ch(mic.channel));
        let want = Some(format!("{} or more, POST", db(Some(0.0))));
        let send_db = mic.level.and_then(level::to_db);
        let mut it = match (mic.level, send_db) {
            (None, _) => item(&label, Level::Fail, NO_ANSWER, want),
            (Some(_), None) => {
                let mut it = item(&label, Level::Fail, "−∞ (not sent)", want);
                it.note = Some("This mic won't duck the PC feed.".into());
                it
            }
            (Some(_), Some(d)) if d < MIN_MIC_SEND_DB => {
                let mut it = item(&label, Level::Warn, db(Some(d)), want);
                it.note = Some("Quieter sends duck less readily.".into());
                it
            }
            (Some(_), Some(d)) => item(&label, Level::Ok, db(Some(d)), None),
        };
        match mic.tap {
            Some(t) if t == Tap::Post as i32 => it.actual = format!("{}, POST", it.actual),
            Some(t) => {
                it.actual = format!("{}, {}", it.actual, Tap::label(t));
                if it.level == Level::Ok {
                    it.level = Level::Warn;
                    it.expected = Some(format!("{} or more, POST", db(Some(0.0))));
                }
                it.note.get_or_insert_with(|| {
                    "Not post-fader: the mic ducks the PC feed even with its fader down or muted.".into()
                });
            }
            None => it.actual = format!("{}, tap: {NO_ANSWER}", it.actual),
        }
        items.push(it);
    }

    let label = format!("{pc} doesn't send to Bus {bus}");
    items.push(match reading.pc_send {
        None => item(label, Level::Warn, NO_ANSWER, Some("−∞".into())),
        Some(f) => match level::to_db(f) {
            None => item(label, Level::Ok, "−∞", None),
            Some(d) => {
                let mut it = item(label, Level::Fail, db(Some(d)), Some("−∞".into()));
                it.note = Some("The PC feed would trigger its own duck.".into());
                it
            }
        },
    });

    let carrying: Vec<u8> = reading.aux_outs.iter().filter(|(_, src)| *src == Some(aux_src::bus(bus))).map(|(o, _)| *o).collect();
    let unread = reading.aux_outs.iter().all(|(_, src)| src.is_none());
    let label = format!("Bus {bus} isn't on an aux out");
    items.push(if reading.aux_outs.is_empty() || unread {
        item(label, Level::Info, "couldn't read the output routing", None)
    } else if carrying.is_empty() {
        let actual = reading
            .aux_outs
            .iter()
            .map(|(o, src)| format!("Aux {o}: {}", src.map(aux_src::label).unwrap_or_else(|| "?".into())))
            .collect::<Vec<_>>()
            .join(", ");
        item(label, Level::Ok, actual, None)
    } else {
        let outs = carrying.iter().map(|o| format!("Aux {o}")).collect::<Vec<_>>().join(", ");
        let mut it = item(label, Level::Warn, format!("{outs} carries Bus {bus}"), Some("not routed".into()));
        it.note = Some("The mic duck mix would be heard on that output.".into());
        it
    });
    items
}

/// The check's answer.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuckingCheck {
    pub items: Vec<Item>,
    /// Whether the read mappings have been confirmed on a real mixer.
    pub reads_confirmed: bool,
    /// Whether Apply may run (the write mappings are confirmed).
    pub apply_available: bool,
}

/// Reads the mixer and evaluates the setup. Needs a connection.
pub async fn run(mixer: &Mixer) -> Result<DuckingCheck, String> {
    if mixer.status().borrow().state != super::ConnState::Connected {
        return Err("The mixer isn't connected.".into());
    }
    let settings = mixer.settings();
    let reading = read(mixer, &settings, mixer.model()).await;
    Ok(DuckingCheck {
        items: evaluate(&settings, &reading),
        reads_confirmed: addr::READS_CONFIRMED,
        apply_available: addr::WRITES_CONFIRMED,
    })
}

/// Reads everything the check needs, all at once. Unanswered values are `None`.
pub async fn read(mixer: &Mixer, settings: &MixerSettings, model: Model) -> Reading {
    let pc = settings.pc_channel;
    let bus = settings.duck_bus;
    let get = |addr: String| {
        let mixer = mixer.clone();
        tokio::spawn(async move { mixer.get(addr).await.ok() })
    };
    let gate: Vec<_> = ["on", "mode", "keysrc", "thr", "range", "attack", "hold", "release"]
        .into_iter()
        .map(|p| get(addr::ch_gate(pc, p)))
        .collect();
    let mics: Vec<_> = settings
        .mic_channels
        .iter()
        .map(|&m| (m, get(addr::ch_send_level(m, bus)), get(addr::ch_send_tap(m, bus))))
        .collect();
    let pc_send = get(addr::ch_send_level(pc, bus));
    let aux: Vec<_> = (1..=model.aux_outs).map(|o| (o, get(addr::aux_out_src(o)))).collect();

    let mut g = Vec::new();
    for h in gate {
        g.push(h.await.ok().flatten());
    }
    let int = |i: usize| g[i].as_ref().and_then(|m| m.int());
    let float = |i: usize| g[i].as_ref().and_then(|m| m.float());
    let mut reading = Reading {
        gate_on: int(0),
        mode: int(1),
        keysrc: int(2),
        thr: float(3),
        range: float(4),
        attack: float(5),
        hold: float(6),
        release: float(7),
        pc_send: pc_send.await.ok().flatten().and_then(|m| m.float()),
        ..Default::default()
    };
    for (channel, level, tap) in mics {
        reading.mics.push(MicSend {
            channel,
            level: level.await.ok().flatten().and_then(|m| m.float()),
            tap: tap.await.ok().flatten().and_then(|m| m.int()),
        });
    }
    for (out, src) in aux {
        reading.aux_outs.push((out, src.await.ok().flatten().and_then(|m| m.int())));
    }
    reading
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The first deployment, set up right: what the mixer should read.
    pub fn all_ok() -> Reading {
        Reading {
            gate_on: Some(1),
            mode: Some(GateMode::Duck as i32),
            keysrc: Some(keysrc::bus(6)),
            thr: Some(GATE_THR.from_value(-40.0)),
            range: Some(GATE_RANGE.from_value(12.0)),
            attack: Some(GATE_ATTACK.from_value(1.0)),
            hold: Some(GATE_HOLD.from_value(500.0)),
            release: Some(GATE_RELEASE.from_value(1000.0)),
            mics: [1, 2]
                .map(|channel| MicSend { channel, level: Some(level::from_db(Some(0.0))), tap: Some(Tap::Post as i32) })
                .to_vec(),
            pc_send: Some(0.0),
            aux_outs: vec![(1, Some(aux_src::bus(1))), (2, Some(36))],
        }
    }

    fn levels(reading: &Reading) -> Vec<Level> {
        evaluate(&MixerSettings::default(), reading).into_iter().map(|i| i.level).collect()
    }

    fn find(reading: &Reading, label: &str) -> Item {
        evaluate(&MixerSettings::default(), reading).into_iter().find(|i| i.label.contains(label)).unwrap()
    }

    #[test]
    fn all_ok_passes() {
        let items = evaluate(&MixerSettings::default(), &all_ok());
        for i in &items {
            assert!(matches!(i.level, Level::Ok | Level::Info), "{i:?}");
        }
        assert_eq!(items.len(), 10);
        assert_eq!(find(&all_ok(), "gate times").actual, "attack 1.00 ms, hold 502 ms, release 983 ms", "101 log steps");
        assert_eq!(find(&all_ok(), "Ch 01 send").actual, "0.0 dB, POST");
    }

    #[test]
    fn wrong_mode_fails() {
        let reading = Reading { mode: Some(GateMode::Gate as i32), ..all_ok() };
        let it = find(&reading, "gate mode");
        assert_eq!((it.level, it.actual.as_str()), (Level::Fail, "GATE"));
    }

    #[test]
    fn wrong_keysrc_fails() {
        let reading = Reading { keysrc: Some(0), ..all_ok() };
        let it = find(&reading, "key source");
        assert_eq!((it.level, it.actual.as_str(), it.expected.as_deref()), (Level::Fail, "SELF", Some("Bus 6")));
    }

    #[test]
    fn pc_self_send_fails() {
        let reading = Reading { pc_send: Some(level::from_db(Some(-10.0))), ..all_ok() };
        let it = find(&reading, "doesn't send");
        assert_eq!(it.level, Level::Fail);
        assert!(it.note.unwrap().contains("its own duck"));
    }

    #[test]
    fn pre_fader_mic_tap_warns() {
        let mut reading = all_ok();
        reading.mics[1].tap = Some(Tap::Pre as i32);
        let it = find(&reading, "Ch 02 send");
        assert_eq!((it.level, it.actual.as_str()), (Level::Warn, "0.0 dB, PRE"));
        assert!(it.note.unwrap().contains("fader down"));
    }

    #[test]
    fn low_or_missing_mic_sends() {
        let mut reading = all_ok();
        reading.mics[0].level = Some(level::from_db(Some(-6.0)));
        reading.mics[1].level = Some(0.0);
        assert_eq!(find(&reading, "Ch 01 send").level, Level::Warn);
        assert_eq!(find(&reading, "Ch 02 send").level, Level::Fail);
    }

    #[test]
    fn threshold_and_range_tolerance() {
        let reading = Reading { thr: Some(GATE_THR.from_value(-42.5)), range: Some(GATE_RANGE.from_value(25.0)), ..all_ok() };
        assert_eq!(find(&reading, "threshold").level, Level::Ok);
        assert_eq!(find(&reading, "range").level, Level::Warn);
        assert_eq!(find(&reading, "range").actual, "−25.0 dB");
    }

    #[test]
    fn bus_on_an_aux_out_warns_and_unreadable_is_info() {
        let reading = Reading { aux_outs: vec![(1, Some(aux_src::bus(6))), (2, Some(36))], ..all_ok() };
        let it = find(&reading, "aux out");
        assert_eq!((it.level, it.actual.as_str()), (Level::Warn, "Aux 1 carries Bus 6"));
        let reading = Reading { aux_outs: vec![(1, None), (2, None)], ..all_ok() };
        assert_eq!(find(&reading, "aux out").level, Level::Info);
    }

    #[test]
    fn silent_mixer_fails_safe() {
        let reading = Reading { mics: vec![MicSend { channel: 1, level: None, tap: None }], ..Default::default() };
        let l = levels(&reading);
        assert!(l.contains(&Level::Fail));
        assert!(!l.contains(&Level::Ok));
    }
}
