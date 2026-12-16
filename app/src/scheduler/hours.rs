//! Active hours and when the next break is due, in a given time zone.
//!
//! Everything is computed on absolute (UTC) instants and only turned into
//! local wall-clock time to compare with the active hours, so an interval is
//! always real elapsed time, across DST changes too. Local times that don't
//! exist (the hour skipped in spring) resolve to the first valid moment after;
//! ones that happen twice (the repeated hour in autumn) to the first.

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};

use crate::scheduler::settings::ActiveHours;

/// How far ahead to look for active time before giving up.
const HORIZON_DAYS: i64 = 8;

/// Whether `at` is inside the active hours.
pub fn is_active<Tz: TimeZone>(tz: &Tz, hours: &ActiveHours, at: DateTime<Utc>) -> bool {
    is_active_local(hours, at.with_timezone(tz).naive_local())
}

fn is_active_local(hours: &ActiveHours, t: NaiveDateTime) -> bool {
    let today = hours.day(t.weekday());
    if today.is_empty() {
        return true;
    }
    let time = t.time();
    let in_today = today.iter().any(|r| {
        if r.overnight() { time >= r.start } else { time >= r.start && time < r.end }
    });
    // Last night's overnight ranges run into this morning.
    let yesterday = hours.day(t.weekday().pred());
    let from_yesterday = yesterday.iter().any(|r| r.overnight() && time < r.end);
    in_today || from_yesterday
}

/// The first active moment at or after `from`, or `None` if there's none
/// within a week (which valid settings can't produce).
pub fn next_active_start<Tz: TimeZone>(tz: &Tz, hours: &ActiveHours, from: DateTime<Utc>) -> Option<DateTime<Utc>> {
    if is_active(tz, hours, from) {
        return Some(from);
    }
    let local_from = from.with_timezone(tz).naive_local();
    let mut best: Option<DateTime<Utc>> = None;
    for offset in 0..=HORIZON_DAYS {
        let date = local_from.date() + Duration::days(offset);
        let ranges = hours.day(date.weekday());
        let starts: Vec<NaiveTime> =
            if ranges.is_empty() { vec![NaiveTime::MIN] } else { ranges.iter().map(|r| r.start).collect() };
        for start in starts {
            let at = resolve_local(tz, date.and_time(start));
            if at >= from && best.is_none_or(|b| at < b) {
                best = Some(at);
            }
        }
        if best.is_some() {
            break;
        }
    }
    best
}

/// When the next timer break is due: one interval after `anchor` (the end of
/// the last break, or when the timer started counting). If that falls outside
/// the active hours, the count starts over when they next begin, so the first
/// break of a period comes one interval into it. `None` if no active period is
/// long enough to fit an interval.
pub fn next_break_at<Tz: TimeZone>(
    tz: &Tz,
    hours: &ActiveHours,
    anchor: DateTime<Utc>,
    interval: Duration,
) -> Option<DateTime<Utc>> {
    let mut candidate = anchor + interval;
    let limit = anchor + Duration::days(HORIZON_DAYS);
    while candidate <= limit {
        if is_active(tz, hours, candidate) {
            return Some(candidate);
        }
        let start = next_active_start(tz, hours, candidate)?;
        candidate = start + interval;
    }
    None
}

/// A local wall-clock time as an instant. Skipped times move forward to the
/// first valid one; repeated times take the first occurrence.
pub fn resolve_local<Tz: TimeZone>(tz: &Tz, local: NaiveDateTime) -> DateTime<Utc> {
    let mut t = local;
    for _ in 0..8 {
        if let Some(at) = tz.from_local_datetime(&t).earliest() {
            return at.with_timezone(&Utc);
        }
        t += Duration::minutes(15);
    }
    // No zone has gaps this long; treat the wall time as UTC rather than panic.
    Utc.from_utc_datetime(&local)
}

/// Midnight starting the local date (for date-range filters and the like).
pub fn local_midnight<Tz: TimeZone>(tz: &Tz, date: NaiveDate) -> DateTime<Utc> {
    resolve_local(tz, date.and_time(NaiveTime::MIN))
}

#[cfg(test)]
mod tests {
    use chrono_tz::America::Detroit;

    use super::*;
    use crate::scheduler::settings::TimeRange;

    /// A wall-clock time in Detroit (Eastern), as UTC.
    fn local(text: &str) -> DateTime<Utc> {
        let naive = NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap();
        resolve_local(&Detroit, naive)
    }

    fn show(t: DateTime<Utc>) -> String {
        t.with_timezone(&Detroit).format("%a %Y-%m-%d %H:%M %Z").to_string()
    }

    fn nine_to_five_weekdays() -> ActiveHours {
        let day = vec![TimeRange::new("09:00", "17:00")];
        ActiveHours {
            mon: day.clone(),
            tue: day.clone(),
            wed: day.clone(),
            thu: day.clone(),
            fri: day,
            sat: vec![],
            sun: vec![],
        }
    }

    #[test]
    fn empty_days_are_active_all_day() {
        let hours = ActiveHours::default();
        assert!(is_active(&Detroit, &hours, local("2026-06-01 03:00")));
        let weekdays = nine_to_five_weekdays();
        // 2026-06-06 is a Saturday: no ranges, so all day.
        assert!(is_active(&Detroit, &weekdays, local("2026-06-06 03:00")));
        // Monday 08:59 isn't; 09:00 is; 17:00 isn't (end is exclusive).
        assert!(!is_active(&Detroit, &weekdays, local("2026-06-01 08:59")));
        assert!(is_active(&Detroit, &weekdays, local("2026-06-01 09:00")));
        assert!(!is_active(&Detroit, &weekdays, local("2026-06-01 17:00")));
    }

    #[test]
    fn overnight_ranges_run_into_the_next_day() {
        let hours = ActiveHours {
            fri: vec![TimeRange::new("20:00", "02:00")],
            sat: vec![TimeRange::new("10:00", "12:00")],
            ..ActiveHours::every_day(vec![TimeRange::new("12:00", "13:00")])
        };
        // 2026-06-05 is a Friday.
        assert!(is_active(&Detroit, &hours, local("2026-06-05 23:30")));
        assert!(is_active(&Detroit, &hours, local("2026-06-06 01:59"))); // Saturday, from Friday
        assert!(!is_active(&Detroit, &hours, local("2026-06-06 02:00")));
        assert!(is_active(&Detroit, &hours, local("2026-06-06 10:30"))); // Saturday's own
        assert!(!is_active(&Detroit, &hours, local("2026-06-05 12:30"))); // Friday has only its own range
    }

    #[test]
    fn next_active_start_skips_to_the_next_range() {
        let hours = nine_to_five_weekdays();
        // Friday evening: Saturday is all day, from midnight.
        assert_eq!(show(next_active_start(&Detroit, &hours, local("2026-06-05 18:00")).unwrap()), "Sat 2026-06-06 00:00 EDT");
        // Monday early morning.
        assert_eq!(show(next_active_start(&Detroit, &hours, local("2026-06-01 06:00")).unwrap()), "Mon 2026-06-01 09:00 EDT");
        let weekdays_only = ActiveHours { sat: vec![TimeRange::new("00:00", "00:01")], sun: vec![TimeRange::new("00:00", "00:01")], ..nine_to_five_weekdays() };
        assert_eq!(show(next_active_start(&Detroit, &weekdays_only, local("2026-06-05 17:00")).unwrap()), "Sat 2026-06-06 00:00 EDT");
    }

    #[test]
    fn interval_math() {
        let hours = nine_to_five_weekdays();
        let fifteen = Duration::minutes(15);
        // Inside active hours: one interval after the anchor.
        assert_eq!(show(next_break_at(&Detroit, &hours, local("2026-06-01 10:00"), fifteen).unwrap()), "Mon 2026-06-01 10:15 EDT");
        // Would land after closing: one interval into the next opening.
        assert_eq!(show(next_break_at(&Detroit, &hours, local("2026-06-01 16:50"), fifteen).unwrap()), "Tue 2026-06-02 09:15 EDT");
        // Before opening: counted from the opening.
        assert_eq!(show(next_break_at(&Detroit, &hours, local("2026-06-01 07:00"), fifteen).unwrap()), "Mon 2026-06-01 09:15 EDT");
        // A period shorter than the interval never fits a break.
        let short = ActiveHours::every_day(vec![TimeRange::new("09:00", "09:10")]);
        assert_eq!(next_break_at(&Detroit, &short, local("2026-06-01 07:00"), fifteen), None);
        // All day: just the interval.
        assert_eq!(show(next_break_at(&Detroit, &ActiveHours::default(), local("2026-06-01 23:55"), fifteen).unwrap()), "Tue 2026-06-02 00:10 EDT");
    }

    #[test]
    fn dst_spring_forward() {
        // 2026-03-08 02:00 EST jumps to 03:00 EDT in Detroit.
        let all_day = ActiveHours::default();
        let thirty = Duration::minutes(30);
        // An interval is real elapsed time: 01:45 EST + 30 min = 03:15 EDT.
        assert_eq!(show(next_break_at(&Detroit, &all_day, local("2026-03-08 01:45"), thirty).unwrap()), "Sun 2026-03-08 03:15 EDT");
        // A range starting in the skipped hour starts when the clock resumes.
        let from_230 = ActiveHours::every_day(vec![TimeRange::new("02:30", "05:00")]);
        assert_eq!(show(next_active_start(&Detroit, &from_230, local("2026-03-08 01:00")).unwrap()), "Sun 2026-03-08 03:00 EDT");
        assert!(is_active(&Detroit, &from_230, local("2026-03-08 03:10")));
    }

    #[test]
    fn dst_fall_back() {
        // 2026-11-01 02:00 EDT falls back to 01:00 EST: 01:00–02:00 happens twice.
        let all_day = ActiveHours::default();
        let thirty = Duration::minutes(30);
        let first_0130 = local("2026-11-01 01:30");
        assert_eq!(show(first_0130), "Sun 2026-11-01 01:30 EDT");
        // 30 real minutes after the first 01:30 is the second 01:00.
        assert_eq!(show(next_break_at(&Detroit, &all_day, first_0130, thirty).unwrap()), "Sun 2026-11-01 01:00 EST");
        // A range ending at 01:45 ends at the first 01:45 and is inactive after,
        // even though wall time passes 01:00–01:45 again (an hour is repeated,
        // the range still counts in wall time, so the repeat is active too).
        let till_0145 = ActiveHours::every_day(vec![TimeRange::new("00:30", "01:45")]);
        let second_0115 = first_0130 + Duration::minutes(45); // 01:15 EST
        assert_eq!(show(second_0115), "Sun 2026-11-01 01:15 EST");
        assert!(is_active(&Detroit, &till_0145, second_0115));
        assert!(!is_active(&Detroit, &till_0145, second_0115 + Duration::minutes(30)));
    }
}
