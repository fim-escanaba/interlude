//! OSC messages on the wire, through `rosc`. X Air sends plain messages
//! (bundles are flattened anyway).

use rosc::{OscMessage, OscPacket};

pub use rosc::OscType;

#[derive(Debug, Clone, PartialEq)]
pub struct Msg {
    pub addr: String,
    pub args: Vec<OscType>,
}

impl Msg {
    /// A read: the address alone. The mixer answers with the address and value.
    pub fn get(addr: impl Into<String>) -> Self {
        Self { addr: addr.into(), args: Vec::new() }
    }

    pub fn new(addr: impl Into<String>, args: Vec<OscType>) -> Self {
        Self { addr: addr.into(), args }
    }

    pub fn float(&self) -> Option<f32> {
        match self.args.first()? {
            OscType::Float(f) => Some(*f),
            OscType::Double(d) => Some(*d as f32),
            OscType::Int(i) => Some(*i as f32),
            _ => None,
        }
    }

    pub fn int(&self) -> Option<i32> {
        match self.args.first()? {
            OscType::Int(i) => Some(*i),
            OscType::Float(f) => Some(f.round() as i32),
            _ => None,
        }
    }

    pub fn string(&self, i: usize) -> Option<&str> {
        match self.args.get(i)? {
            OscType::String(s) => Some(s),
            _ => None,
        }
    }
}

pub fn encode(msg: &Msg) -> Vec<u8> {
    let packet = OscPacket::Message(OscMessage { addr: msg.addr.clone(), args: msg.args.clone() });
    // Encoding only fails on addresses that aren't valid OSC; ours are fixed.
    rosc::encoder::encode(&packet).unwrap_or_default()
}

/// Every message in a datagram; nothing for one that doesn't parse.
pub fn decode(buf: &[u8]) -> Vec<Msg> {
    fn flatten(packet: OscPacket, out: &mut Vec<Msg>) {
        match packet {
            OscPacket::Message(m) => out.push(Msg { addr: m.addr, args: m.args }),
            OscPacket::Bundle(b) => b.content.into_iter().for_each(|p| flatten(p, out)),
        }
    }
    let mut out = Vec::new();
    match rosc::decoder::decode_udp(buf) {
        Ok((_, packet)) => flatten(packet, &mut out),
        Err(err) => tracing::debug!(?err, "not an OSC message"),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(msg: Msg) {
        let bytes = encode(&msg);
        assert_eq!(bytes.len() % 4, 0, "OSC pads to 4 bytes");
        assert_eq!(decode(&bytes), [msg]);
    }

    #[test]
    fn each_message_type_round_trips() {
        round_trip(Msg::get("/xinfo"));
        round_trip(Msg::get("/xremote"));
        round_trip(Msg::get("/ch/05/mix/fader"));
        round_trip(Msg::new("/ch/05/mix/fader", vec![OscType::Float(0.75)]));
        round_trip(Msg::new("/ch/05/mix/on", vec![OscType::Int(0)]));
        round_trip(Msg::new("/ch/05/config/name", vec![OscType::String("PC".into())]));
        round_trip(Msg::new(
            "/xinfo",
            ["192.168.1.1", "XR12-0A-1B-2C", "XR12", "1.18"].map(|s| OscType::String(s.into())).to_vec(),
        ));
    }

    #[test]
    fn matches_the_wire_format() {
        // "/ch/05/mix/on" (13 bytes + 3 pad), ",i" (+2 pad), 1 big-endian.
        let bytes = encode(&Msg::new("/ch/05/mix/on", vec![OscType::Int(1)]));
        assert_eq!(&bytes[..16], b"/ch/05/mix/on\0\0\0");
        assert_eq!(&bytes[16..20], b",i\0\0");
        assert_eq!(&bytes[20..], [0, 0, 0, 1]);
    }

    #[test]
    fn reads_values_and_ignores_garbage() {
        let m = Msg::new("/x", vec![OscType::Float(0.5)]);
        assert_eq!(m.float(), Some(0.5));
        assert_eq!(Msg::new("/x", vec![OscType::Int(4)]).int(), Some(4));
        assert_eq!(Msg::get("/x").float(), None);
        assert!(decode(b"not osc").is_empty());
    }
}
