//! Every X Air OSC address, enum value and float map Interlude uses, in one
//! place. Reads and writes are confirmed on an XR12 (reports `XR12W`,
//! firmware 1.22) against X Air Edit, 2026-12-16.
//!
//! Sources:
//! - **[CL]** the community X-Air/M-Air command list, derived from the "Sysex
//!   OSC Generator X-Air command list":
//!   <https://schwiftything.com/blogs/code-tips-tricks/x-air-m-air-osc-commands>.
//!   It gives the paths, types, enum lists and display ranges used below.
//! - **[PG]** Patrick-Gilles Maillot, "Unofficial X32/M32 OSC Remote Protocol":
//!   <https://x32ram.com/wp-content/uploads/download-files/X32-OSC.pdf>. It
//!   gives the float maps (`level`, `linf`, `logf`) and the `/xinfo` reply
//!   (`,ssss ip name model firmware`). The X Air line shares them; the ranges
//!   match [CL]'s display ranges.
//! - **[XR]** Behringer's "X AIR Remote Control Protocol" (UDP port 10024,
//!   `/xinfo`, `/xremote` lasting 10 s, replies to the sender's address). Not
//!   reachable when this was written; facts from it are as other clients use them.
//!
//! To confirm on hardware: open X Air Edit, set each value below to a known
//! setting, read it back with Interlude (`RUST_LOG=interlude_lib::xair=debug`
//! logs every message), and compare. Then set the flags at the bottom.

/// UDP port X Air mixers listen on. [XR]
pub const PORT: u16 = 10024;

/// Mixer info. Reply: `/xinfo ,ssss <ip> <name> <model> <firmware>`. [PG], [XR]
pub const XINFO: &str = "/xinfo";
/// Subscribes to changes made elsewhere (X Air Edit, the mixer's own app) for
/// about 10 s; renew every ~8 s. [XR]
pub const XREMOTE: &str = "/xremote";

/// `/ch/05/config/name`, `,s`. [CL]
pub fn ch_name(ch: u8) -> String {
    format!("/ch/{ch:02}/config/name")
}

/// `/bus/6/config/name`, `,s`. Bus numbers aren't zero-padded on X Air
/// (`/bus/1/mix/fader` in [CL]).
pub fn bus_name(bus: u8) -> String {
    format!("/bus/{bus}/config/name")
}

/// `/ch/05/mix/fader`, `,f` 0..1 on the [`level`] map (−∞..+10 dB). [CL]
pub fn ch_fader(ch: u8) -> String {
    format!("/ch/{ch:02}/mix/fader")
}

/// `/ch/05/mix/on`, `,i`, 1 = on (unmuted), 0 = muted. [CL]
pub fn ch_on(ch: u8) -> String {
    format!("/ch/{ch:02}/mix/on")
}

/// `/ch/05/gate/<param>`: `on` (,i), `mode` (,i [`GateMode`]), `thr`, `range`,
/// `attack`, `hold`, `release` (,f, maps below), `keysrc` (,i [`keysrc`]). [CL]
pub fn ch_gate(ch: u8, param: &str) -> String {
    format!("/ch/{ch:02}/gate/{param}")
}

/// `/ch/01/mix/06/level`: channel 1's send to bus 6, `,f` on the [`level`]
/// map. [CL]
pub fn ch_send_level(ch: u8, bus: u8) -> String {
    format!("/ch/{ch:02}/mix/{bus:02}/level")
}

/// `/ch/01/mix/06/tap`: where channel 1's send to bus 6 is taken from, `,i`
/// [`Tap`]. Per channel and bus on X Air. [CL]
pub fn ch_send_tap(ch: u8, bus: u8) -> String {
    format!("/ch/{ch:02}/mix/{bus:02}/tap")
}

/// `/routing/aux/01/src`: what physical Aux Out 1 carries, `,i` [`aux_src`]. [CL]
pub fn aux_out_src(out: u8) -> String {
    format!("/routing/aux/{out:02}/src")
}

/// `/ch/NN/gate/mode`: EXP2, EXP3, EXP4, GATE, DUCK = 0..4, the order X Air
/// Edit lists them. Confirmed on an XR12W ([CL] had GATE first).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateMode {
    Exp2 = 0,
    Exp3 = 1,
    Exp4 = 2,
    Gate = 3,
    Duck = 4,
}

impl GateMode {
    pub fn label(value: i32) -> String {
        match value {
            0 => "EXP2".into(),
            1 => "EXP3".into(),
            2 => "EXP4".into(),
            3 => "GATE".into(),
            4 => "DUCK".into(),
            other => format!("unknown ({other})"),
        }
    }
}

/// `/ch/NN/mix/BB/tap`: IN, PREEQ, POSTEQ, PRE, POST, GRP = 0..5. [CL]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tap {
    In = 0,
    PreEq = 1,
    PostEq = 2,
    Pre = 3,
    Post = 4,
    Grp = 5,
}

impl Tap {
    pub fn label(value: i32) -> String {
        match value {
            0 => "IN".into(),
            1 => "PREEQ".into(),
            2 => "POSTEQ".into(),
            3 => "PRE".into(),
            4 => "POST".into(),
            5 => "GRP".into(),
            other => format!("unknown ({other})"),
        }
    }
}

/// `/ch/NN/gate/keysrc` values: SELF = 0, Ch01..Ch16 = 1..16, Bus1..Bus6 = 17..22. [CL]
pub mod keysrc {
    pub fn bus(bus: u8) -> i32 {
        16 + i32::from(bus)
    }

    pub fn label(value: i32) -> String {
        match value {
            0 => "SELF".into(),
            1..=16 => format!("Ch {value:02}"),
            17..=22 => format!("Bus {}", value - 16),
            other => format!("unknown ({other})"),
        }
    }
}

/// `/routing/aux/NN/src` values: Ch01-16 = 0..15, AuxL-R = 16..17,
/// Fx1L-Fx4R = 18..25, Bus1-6 = 26..31, Send1-4 = 32..35, L = 36, R = 37,
/// U1-18 = 38..55. [CL] (the bus indices are counted from that list order)
pub mod aux_src {
    pub fn bus(bus: u8) -> i32 {
        25 + i32::from(bus)
    }

    pub fn label(value: i32) -> String {
        match value {
            0..=15 => format!("Ch {:02}", value + 1),
            16 => "Aux L".into(),
            17 => "Aux R".into(),
            18..=25 => format!("FX {}{}", (value - 18) / 2 + 1, if value % 2 == 0 { "L" } else { "R" }),
            26..=31 => format!("Bus {}", value - 25),
            32..=35 => format!("FX Send {}", value - 31),
            36 => "Main L".into(),
            37 => "Main R".into(),
            38..=55 => format!("USB {}", value - 37),
            other => format!("unknown ({other})"),
        }
    }
}

/// Faders and send levels: the X32-family 4-segment `level` map, float 0..1 ↔
/// −∞..+10 dB, in 1024 steps. 0.0 is −∞ (`None`). [PG]
pub mod level {
    /// Positions a fader can take: 1024 steps.
    const STEPS: f32 = 1023.0;

    pub fn to_db(f: f32) -> Option<f32> {
        let f = f.clamp(0.0, 1.0);
        match f {
            f if f >= 0.5 => Some(f * 40.0 - 30.0),
            f if f >= 0.25 => Some(f * 80.0 - 50.0),
            f if f >= 0.0625 => Some(f * 160.0 - 70.0),
            f if f > 0.0 => Some(f * 480.0 - 90.0),
            _ => None,
        }
    }

    /// The nearest fader position to `db` (`None` is −∞), clamped to +10 dB.
    pub fn from_db(db: Option<f32>) -> f32 {
        let Some(db) = db else { return 0.0 };
        let f = match db.min(10.0) {
            db if db >= -10.0 => (db + 30.0) / 40.0,
            db if db >= -30.0 => (db + 50.0) / 80.0,
            db if db >= -60.0 => (db + 70.0) / 160.0,
            db if db > -90.0 => (db + 90.0) / 480.0,
            _ => 0.0,
        };
        (f * STEPS).round() / STEPS
    }
}

/// `linf`: linear between `min` and `max`. [PG]
#[derive(Debug, Clone, Copy)]
pub struct Linf {
    pub min: f32,
    pub max: f32,
    pub step: f32,
}

impl Linf {
    pub fn to_value(self, f: f32) -> f32 {
        let v = self.min + f.clamp(0.0, 1.0) * (self.max - self.min);
        (v / self.step).round() * self.step
    }

    pub fn from_value(self, v: f32) -> f32 {
        let v = (v.clamp(self.min, self.max) / self.step).round() * self.step;
        (v - self.min) / (self.max - self.min)
    }
}

/// `logf`: logarithmic between `min` and `max`, in `steps` positions. [PG]
#[derive(Debug, Clone, Copy)]
pub struct Logf {
    pub min: f32,
    pub max: f32,
    pub steps: u32,
}

impl Logf {
    pub fn to_value(self, f: f32) -> f32 {
        self.min * (f.clamp(0.0, 1.0) * (self.max / self.min).ln()).exp()
    }

    pub fn from_value(self, v: f32) -> f32 {
        let f = (v.clamp(self.min, self.max) / self.min).ln() / (self.max / self.min).ln();
        let n = (self.steps - 1) as f32;
        (f * n).round() / n
    }
}

/// Gate threshold, −80..0 dB in 0.5 dB steps. [PG] (range per [CL])
pub const GATE_THR: Linf = Linf { min: -80.0, max: 0.0, step: 0.5 };
/// Gate range, 3..60 dB in 1 dB steps; shown as a cut (−18 dB). [PG] (range per [CL])
pub const GATE_RANGE: Linf = Linf { min: 3.0, max: 60.0, step: 1.0 };
/// Gate attack, 0..120 ms in 1 ms steps. [PG] (range per [CL])
pub const GATE_ATTACK: Linf = Linf { min: 0.0, max: 120.0, step: 1.0 };
/// Gate hold, 0.02..2000 ms, 101 steps. [PG] (range per [CL])
pub const GATE_HOLD: Logf = Logf { min: 0.02, max: 2000.0, steps: 101 };
/// Gate release, 5..4000 ms, 101 steps. [PG] (range per [CL])
pub const GATE_RELEASE: Logf = Logf { min: 5.0, max: 4000.0, steps: 101 };

/// Set once reading every address and map above has been checked against a
/// real mixer (X Air Edit showing the same values). Confirmed on an XR12W,
/// firmware 1.22: `/xinfo`, channel and bus names (`/bus/6/...`, unpadded),
/// fader, mute, every gate parameter, send level and tap, aux out source.
pub const READS_CONFIRMED: bool = true;
/// Set once writing every parameter the ducking Apply changes (gate on, mode,
/// keysrc, thr, range, attack, hold, release; send level and tap) has been
/// checked on a real mixer. Apply stays off until then. Confirmed on an XR12W,
/// firmware 1.22: each written wrong, read back and seen in X Air Edit, then
/// put right by Apply (`real_mixer_writes_*` in `tests.rs`); the PC fader and
/// mute too.
pub const WRITES_CONFIRMED: bool = true;

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.05
    }

    #[test]
    fn level_edges() {
        assert_eq!(level::to_db(0.0), None);
        assert!(close(level::to_db(0.0625).unwrap(), -60.0));
        assert!(close(level::to_db(0.25).unwrap(), -30.0));
        assert!(close(level::to_db(0.5).unwrap(), -10.0));
        assert!(close(level::to_db(0.75).unwrap(), 0.0));
        assert!(close(level::to_db(1.0).unwrap(), 10.0));
        assert_eq!(level::from_db(None), 0.0);
        assert_eq!(level::from_db(Some(-200.0)), 0.0);
        assert_eq!(level::from_db(Some(20.0)), 1.0);
        assert!(close(level::from_db(Some(0.0)), 0.75));
    }

    #[test]
    fn level_round_trips() {
        for i in 1..=1023 {
            let f = i as f32 / 1023.0;
            let back = level::from_db(level::to_db(f));
            assert!((back - f).abs() < 1e-4, "{f} → {:?} → {back}", level::to_db(f));
        }
        for db in [-89.0, -60.0, -45.5, -30.0, -18.0, -10.0, -3.0, 0.0, 4.5, 10.0] {
            let got = level::to_db(level::from_db(Some(db))).unwrap();
            // 1024 steps: under 0.5 dB apart down to −60 dB.
            assert!((got - db).abs() < 0.5, "{db} → {got}");
        }
    }

    #[test]
    fn gate_maps() {
        assert_eq!(GATE_THR.from_value(-40.0), 0.5);
        assert_eq!(GATE_THR.to_value(0.5), -40.0);
        assert_eq!(GATE_THR.to_value(GATE_THR.from_value(-37.3)), -37.5);
        assert_eq!(GATE_RANGE.to_value(GATE_RANGE.from_value(18.0)), 18.0);
        assert_eq!(GATE_ATTACK.to_value(GATE_ATTACK.from_value(1.0)), 1.0);
        for (map, v) in [(GATE_HOLD, 500.0), (GATE_RELEASE, 1000.0)] {
            let back = map.to_value(map.from_value(v));
            // 101 log steps: within ~6 % of the asked value.
            assert!((back / v - 1.0).abs() < 0.06, "{v} → {back}");
        }
        assert!((GATE_HOLD.to_value(0.0) - 0.02).abs() < 1e-6);
        assert!((GATE_RELEASE.to_value(1.0) - 4000.0).abs() < 0.5);
    }

    #[test]
    fn enums() {
        assert_eq!(keysrc::bus(6), 22);
        assert_eq!(keysrc::label(22), "Bus 6");
        assert_eq!(keysrc::label(5), "Ch 05");
        assert_eq!(aux_src::bus(6), 31);
        assert_eq!(aux_src::label(31), "Bus 6");
        assert_eq!(aux_src::label(36), "Main L");
        assert_eq!(GateMode::label(GateMode::Duck as i32), "DUCK");
        assert_eq!(Tap::label(Tap::Post as i32), "POST");
        assert_eq!(ch_send_level(1, 6), "/ch/01/mix/06/level");
        assert_eq!(ch_gate(5, "keysrc"), "/ch/05/gate/keysrc");
    }
}
