use chrono::{NaiveTime, Weekday};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::storage::settings::Setting;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ScheduleSettings {
    /// Whether the timer plays breaks. Manual breaks work either way.
    pub enabled: bool,
    /// Minutes from the end of one break to the start of the next.
    pub interval_minutes: u32,
    pub ads_per_break: u8,
    /// Silence between the ads of a break.
    pub gap_ms: u32,
    pub active_hours: ActiveHours,
}

pub const INTERVAL_RANGE: std::ops::RangeInclusive<u32> = 1..=240;
pub const ADS_PER_BREAK_RANGE: std::ops::RangeInclusive<u8> = 1..=5;
pub const MAX_GAP_MS: u32 = 30_000;

impl Default for ScheduleSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_minutes: 15,
            ads_per_break: 1,
            gap_ms: 1500,
            active_hours: ActiveHours::default(),
        }
    }
}

impl Setting for ScheduleSettings {
    const KEY: &'static str = "schedule";
}

impl ScheduleSettings {
    /// Checks a value from the frontend; the message is shown as is.
    pub fn validate(&self) -> Result<(), String> {
        if !INTERVAL_RANGE.contains(&self.interval_minutes) {
            return Err(format!(
                "The interval must be between {} and {} minutes.",
                INTERVAL_RANGE.start(),
                INTERVAL_RANGE.end()
            ));
        }
        if !ADS_PER_BREAK_RANGE.contains(&self.ads_per_break) {
            return Err(format!(
                "A break can have {} to {} ads.",
                ADS_PER_BREAK_RANGE.start(),
                ADS_PER_BREAK_RANGE.end()
            ));
        }
        if self.gap_ms > MAX_GAP_MS {
            return Err(format!("The gap can be at most {} seconds.", MAX_GAP_MS / 1000));
        }
        for day in WEEK {
            for range in self.active_hours.day(day) {
                if range.start == range.end {
                    return Err(format!(
                        "{}: a time range can't start and end at the same time ({}).",
                        day_name(day),
                        range.start.format("%H:%M")
                    ));
                }
            }
        }
        Ok(())
    }
}

pub const WEEK: [Weekday; 7] =
    [Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri, Weekday::Sat, Weekday::Sun];

pub fn day_name(day: Weekday) -> &'static str {
    match day {
        Weekday::Mon => "Monday",
        Weekday::Tue => "Tuesday",
        Weekday::Wed => "Wednesday",
        Weekday::Thu => "Thursday",
        Weekday::Fri => "Friday",
        Weekday::Sat => "Saturday",
        Weekday::Sun => "Sunday",
    }
}

/// When the timer may play breaks, by weekday, in local time. A day with no
/// ranges is active all day. A range whose end is at or before its start runs
/// past midnight into the next day.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ActiveHours {
    pub mon: Vec<TimeRange>,
    pub tue: Vec<TimeRange>,
    pub wed: Vec<TimeRange>,
    pub thu: Vec<TimeRange>,
    pub fri: Vec<TimeRange>,
    pub sat: Vec<TimeRange>,
    pub sun: Vec<TimeRange>,
}

impl ActiveHours {
    pub fn day(&self, day: Weekday) -> &[TimeRange] {
        match day {
            Weekday::Mon => &self.mon,
            Weekday::Tue => &self.tue,
            Weekday::Wed => &self.wed,
            Weekday::Thu => &self.thu,
            Weekday::Fri => &self.fri,
            Weekday::Sat => &self.sat,
            Weekday::Sun => &self.sun,
        }
    }

    /// Every day has the same ranges (handy in tests).
    pub fn every_day(ranges: Vec<TimeRange>) -> Self {
        Self {
            mon: ranges.clone(),
            tue: ranges.clone(),
            wed: ranges.clone(),
            thu: ranges.clone(),
            fri: ranges.clone(),
            sat: ranges.clone(),
            sun: ranges,
        }
    }
}

/// `{ "start": "08:00", "end": "18:00" }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeRange {
    #[serde(with = "hh_mm")]
    pub start: NaiveTime,
    #[serde(with = "hh_mm")]
    pub end: NaiveTime,
}

impl TimeRange {
    pub fn new(start: &str, end: &str) -> Self {
        Self {
            start: NaiveTime::parse_from_str(start, "%H:%M").expect("HH:MM"),
            end: NaiveTime::parse_from_str(end, "%H:%M").expect("HH:MM"),
        }
    }

    /// Ends on the next day.
    pub fn overnight(&self) -> bool {
        self.end <= self.start
    }
}

mod hh_mm {
    use super::*;

    pub fn serialize<S: Serializer>(time: &NaiveTime, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&time.format("%H:%M").to_string())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<NaiveTime, D::Error> {
        let text = String::deserialize(d)?;
        NaiveTime::parse_from_str(&text, "%H:%M").map_err(|_| serde::de::Error::custom(format!("not a time: {text}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_shape_and_validation() {
        let settings = ScheduleSettings {
            active_hours: ActiveHours { mon: vec![TimeRange::new("08:00", "18:00")], ..Default::default() },
            ..Default::default()
        };
        let json = serde_json::to_value(&settings).unwrap();
        assert_eq!(json["intervalMinutes"], 15);
        assert_eq!(json["activeHours"]["mon"][0]["start"], "08:00");
        let back: ScheduleSettings = serde_json::from_value(json).unwrap();
        assert_eq!(back, settings);
        assert!(settings.validate().is_ok());

        assert!(ScheduleSettings { interval_minutes: 0, ..Default::default() }.validate().is_err());
        assert!(ScheduleSettings { interval_minutes: 241, ..Default::default() }.validate().is_err());
        assert!(ScheduleSettings { ads_per_break: 6, ..Default::default() }.validate().is_err());
        let same = ScheduleSettings {
            active_hours: ActiveHours { tue: vec![TimeRange::new("09:00", "09:00")], ..Default::default() },
            ..Default::default()
        };
        assert!(same.validate().unwrap_err().starts_with("Tuesday"));
        assert!(serde_json::from_str::<TimeRange>(r#"{"start":"8am","end":"18:00"}"#).is_err());
    }
}
