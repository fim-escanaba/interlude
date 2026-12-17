//! What each X Air model has. Counts are from the product pages, not yet
//! checked against what `/xinfo` reports on each model.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Model {
    pub name: &'static str,
    /// Input channels addressable as `/ch/NN`.
    pub channels: u8,
    pub buses: u8,
    /// Physical aux outputs (`/routing/aux/NN`).
    pub aux_outs: u8,
}

pub const MODELS: &[Model] = &[
    Model { name: "XR12", channels: 12, buses: 6, aux_outs: 2 },
    Model { name: "MR12", channels: 12, buses: 6, aux_outs: 2 },
    Model { name: "XR16", channels: 16, buses: 6, aux_outs: 4 },
    Model { name: "XR18", channels: 16, buses: 6, aux_outs: 6 },
    Model { name: "X18", channels: 16, buses: 6, aux_outs: 6 },
    Model { name: "MR18", channels: 16, buses: 6, aux_outs: 6 },
];

/// The largest X Air: what an unknown model is checked against.
pub const UNKNOWN: Model = Model { name: "unknown", channels: 16, buses: 6, aux_outs: 6 };

/// The model `/xinfo` reported, ignoring case. A name with a suffix counts as
/// its base model: an XR12 reports `XR12W`.
pub fn find(reported: &str) -> Option<Model> {
    let reported = reported.trim().to_ascii_uppercase();
    MODELS
        .iter()
        .copied()
        .filter(|m| reported.starts_with(m.name))
        .max_by_key(|m| m.name.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_models_ignoring_case() {
        assert_eq!(find("xr12").map(|m| m.aux_outs), Some(2));
        assert_eq!(find(" MR18 ").map(|m| m.channels), Some(16));
        assert_eq!(find("X32"), None);
    }

    #[test]
    fn finds_models_with_a_suffix() {
        assert_eq!(find("XR12W").map(|m| m.name), Some("XR12"));
        assert_eq!(find("xr18w").map(|m| m.name), Some("XR18"));
        assert_eq!(find("X1"), None);
    }
}
