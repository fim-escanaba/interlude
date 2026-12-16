//! How times are stored: UTC, fixed width, so they sort and compare as text.
//! The same format as the `strftime('%Y-%m-%dT%H:%M:%fZ', 'now')` defaults.

use chrono::{DateTime, SecondsFormat, Utc};

pub fn to_db(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub fn from_db(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text).ok().map(|t| t.with_timezone(&Utc))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_at_fixed_width() {
        let t = DateTime::parse_from_rfc3339("2026-03-08T07:05:09.5Z").unwrap().with_timezone(&Utc);
        assert_eq!(to_db(t), "2026-03-08T07:05:09.500Z");
        assert_eq!(from_db(&to_db(t)), Some(t));
    }
}
