//! "Apply recommended ducking": the changes that set the mixer up as the
//! check expects ([`plan`], pure), and writing them ([`apply`]). Writing stays
//! off until [`addr::WRITES_CONFIRMED`] is set, after checking on a real mixer.
//! Physical output routing is never changed.

use serde::Serialize;

use super::addr::{self, GATE_ATTACK, GATE_HOLD, GATE_RANGE, GATE_RELEASE, GATE_THR, GateMode, Linf, Logf, Tap, keysrc, level};
use super::check::{self, DuckingCheck, MIN_MIC_SEND_DB, Reading, db, ms};
use super::conn::{self, Mixer};
use super::osc::{Msg, OscType};
use super::settings::MixerSettings;

/// One write, as the confirmation dialog shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub label: String,
    pub address: String,
    pub from: String,
    pub to: String,
    #[serde(skip)]
    pub value: OscType,
}

const UNREAD: &str = "(couldn't read)";

/// Floats the mixer stores in steps; closer than this is the same setting.
const SAME: f32 = 1e-4;

/// The writes that bring `reading` to the recommended setup for `settings`:
/// gate on, DUCK, keyed from the duck bus, the expected threshold, range and
/// times; each mic sending to the duck bus post-fader, at 0 dB if it's below
/// −1 dB; the PC channel not sending to it. Values already right are left out.
pub fn plan(settings: &MixerSettings, reading: &Reading) -> Vec<Change> {
    let pc = settings.pc_channel;
    let bus = settings.duck_bus;
    let e = &settings.expected;
    let mut changes = Vec::new();
    let mut int = |label: String, address: String, now: Option<i32>, want: i32, show: &dyn Fn(i32) -> String| {
        if now != Some(want) {
            changes.push(Change {
                label,
                address,
                from: now.map(show).unwrap_or_else(|| UNREAD.into()),
                to: show(want),
                value: OscType::Int(want),
            });
        }
    };
    let on_off = |v: i32| if v == 1 { "on".to_string() } else { "off".to_string() };
    int(format!("Ch {pc:02} gate"), addr::ch_gate(pc, "on"), reading.gate_on, 1, &on_off);
    int(format!("Ch {pc:02} gate mode"), addr::ch_gate(pc, "mode"), reading.mode, GateMode::Duck as i32, &GateMode::label);
    int(format!("Ch {pc:02} gate key source"), addr::ch_gate(pc, "keysrc"), reading.keysrc, keysrc::bus(bus), &keysrc::label);
    for mic in &reading.mics {
        let label = format!("Ch {:02} send tap to Bus {bus}", mic.channel);
        int(label, addr::ch_send_tap(mic.channel, bus), mic.tap, Tap::Post as i32, &Tap::label);
    }

    let mut float = |label: String, address: String, now: Option<f32>, want: f32, show: &dyn Fn(f32) -> String| {
        if now.is_none_or(|n| (n - want).abs() > SAME) {
            changes.push(Change {
                label,
                address,
                from: now.map(show).unwrap_or_else(|| UNREAD.into()),
                to: show(want),
                value: OscType::Float(want),
            });
        }
    };
    let linf_db = |map: Linf, sign: f32| move |f: f32| db(Some(sign * map.to_value(f)));
    let logf_ms = |map: Logf| move |f: f32| ms(map.to_value(f));
    let linf_ms = |map: Linf| move |f: f32| ms(map.to_value(f));
    let gate = |p| addr::ch_gate(pc, p);
    float(format!("Ch {pc:02} gate threshold"), gate("thr"), reading.thr, GATE_THR.from_value(e.threshold_db), &linf_db(GATE_THR, 1.0));
    float(format!("Ch {pc:02} gate range"), gate("range"), reading.range, GATE_RANGE.from_value(-e.range_db), &linf_db(GATE_RANGE, -1.0));
    float(format!("Ch {pc:02} gate attack"), gate("attack"), reading.attack, GATE_ATTACK.from_value(e.attack_ms), &linf_ms(GATE_ATTACK));
    float(format!("Ch {pc:02} gate hold"), gate("hold"), reading.hold, GATE_HOLD.from_value(e.hold_ms), &logf_ms(GATE_HOLD));
    float(format!("Ch {pc:02} gate release"), gate("release"), reading.release, GATE_RELEASE.from_value(e.release_ms), &logf_ms(GATE_RELEASE));

    let show_level = |f: f32| db(level::to_db(f));
    for mic in &reading.mics {
        let quiet = mic.level.is_none_or(|f| level::to_db(f).is_none_or(|d| d < MIN_MIC_SEND_DB));
        if quiet {
            let label = format!("Ch {:02} send to Bus {bus}", mic.channel);
            float(label, addr::ch_send_level(mic.channel, bus), mic.level, level::from_db(Some(0.0)), &show_level);
        }
    }
    float(format!("Ch {pc:02} send to Bus {bus}"), addr::ch_send_level(pc, bus), reading.pc_send, 0.0, &show_level);
    changes
}

/// The plan for the mixer as it is now. Needs a connection.
pub async fn current_plan(mixer: &Mixer) -> Result<Vec<Change>, String> {
    if mixer.status().borrow().state != conn::ConnState::Connected {
        return Err("The mixer isn't connected.".into());
    }
    let settings = mixer.settings();
    Ok(plan(&settings, &check::read(mixer, &settings, mixer.model()).await))
}

/// What Apply did.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Applied {
    pub changes: Vec<Change>,
    pub check: DuckingCheck,
}

/// Plans against the mixer as it is now, writes every change (each logged),
/// and runs the check again. Refused unless the write mappings are `confirmed`.
pub async fn apply(mixer: &Mixer, confirmed: bool) -> Result<Applied, String> {
    if !confirmed {
        return Err("Apply is off until the mixer settings it writes have been confirmed on a real mixer.".into());
    }
    let changes = current_plan(mixer).await?;
    tracing::info!(changes = changes.len(), "applying the recommended mixer ducking setup");
    for change in &changes {
        tracing::info!(change.label, change.address, change.from, change.to, "mixer ducking change");
        mixer.set(Msg::new(change.address.clone(), vec![change.value.clone()])).await?;
    }
    // Give the mixer a moment before reading back.
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let check = check::run(mixer).await?;
    Ok(Applied { changes, check })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xair::check::tests::all_ok;

    fn labels(changes: &[Change]) -> Vec<&str> {
        changes.iter().map(|c| c.label.as_str()).collect()
    }

    #[test]
    fn nothing_to_do_when_set_up() {
        assert!(plan(&MixerSettings::default(), &all_ok()).is_empty());
    }

    #[test]
    fn plans_each_wrong_value() {
        let mut reading = all_ok();
        reading.mode = Some(GateMode::Gate as i32);
        reading.keysrc = Some(0);
        reading.thr = Some(GATE_THR.from_value(-20.0));
        reading.mics[1].tap = Some(Tap::Pre as i32);
        reading.mics[1].level = Some(level::from_db(Some(-10.0)));
        reading.pc_send = Some(level::from_db(Some(-5.0)));
        let changes = plan(&MixerSettings::default(), &reading);
        assert_eq!(
            labels(&changes),
            [
                "Ch 05 gate mode",
                "Ch 05 gate key source",
                "Ch 02 send tap to Bus 6",
                "Ch 05 gate threshold",
                "Ch 02 send to Bus 6",
                "Ch 05 send to Bus 6"
            ]
        );
        let mode = &changes[0];
        assert_eq!((mode.address.as_str(), mode.from.as_str(), mode.to.as_str()), ("/ch/05/gate/mode", "GATE", "DUCK"));
        assert_eq!(mode.value, OscType::Int(4));
        assert_eq!((changes[1].from.as_str(), changes[1].to.as_str()), ("SELF", "Bus 6"));
        assert_eq!((changes[3].from.as_str(), changes[3].to.as_str()), ("−20.0 dB", "−40.0 dB"));
        assert_eq!(changes[3].value, OscType::Float(0.5));
        assert_eq!((changes[5].from.as_str(), changes[5].to.as_str()), ("−5.0 dB", "−∞"));
    }

    #[test]
    fn leaves_loud_enough_mic_sends_and_plans_unread_values() {
        let mut reading = all_ok();
        reading.mics[0].level = Some(level::from_db(Some(4.0)));
        reading.gate_on = None;
        let changes = plan(&MixerSettings::default(), &reading);
        assert_eq!(labels(&changes), ["Ch 05 gate"]);
        assert_eq!(changes[0].from, "(couldn't read)");
    }
}
