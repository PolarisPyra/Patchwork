//! When something happened, in the few words a list row or a chat's day stamp has room for, in
//! the phone's own time zone.

// Rust guideline compliant 2026-10-09

use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local, NaiveDateTime};

/// One hour in milliseconds: messages further apart than this get a day stamp between them.
const HOUR_MS: u64 = 3_600_000;

/// Milliseconds since the Unix epoch, now.
#[must_use]
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// `ms` since the Unix epoch as the phone's local date and time.
fn local(ms: u64) -> NaiveDateTime {
    let ms = i64::try_from(ms).unwrap_or(i64::MAX);
    DateTime::from_timestamp_millis(ms)
        .unwrap_or_default()
        .with_timezone(&Local)
        .naive_local()
}

/// How many calendar days `at` falls before `now`: 0 the same day, 1 the day before.
fn days_before(at: NaiveDateTime, now: NaiveDateTime) -> i64 {
    (now.date() - at.date()).num_days()
}

/// A list row's time: "2:05 PM" today, "Yesterday", the weekday this week, else "Nov 28".
fn short(at: NaiveDateTime, now: NaiveDateTime) -> String {
    match days_before(at, now) {
        ..=0 => at.format("%-I:%M %p").to_string(),
        1 => "Yesterday".to_string(),
        2..=6 => at.format("%a").to_string(),
        _ => at.format("%b %-d").to_string(),
    }
}

/// A chat's day stamp: "Today 2:05 PM", "Yesterday 6:20 PM", "Monday 9:30 AM" this week, else
/// "Nov 28, 6:20 PM".
fn stamp(at: NaiveDateTime, now: NaiveDateTime) -> String {
    let time = at.format("%-I:%M %p");
    match days_before(at, now) {
        ..=0 => format!("Today {time}"),
        1 => format!("Yesterday {time}"),
        2..=6 => format!("{} {time}", at.format("%A")),
        _ => format!("{}, {time}", at.format("%b %-d")),
    }
}

/// [`short`] for two moments in milliseconds since the Unix epoch.
#[must_use]
pub fn short_ms(at: u64, now: u64) -> String {
    short(local(at), local(now))
}

/// How long before `now` the moment `at` was, as a list row shows it: "now", "5m", "3h", "2d".
#[must_use]
pub fn ago_ms(at: u64, now: u64) -> String {
    let minutes = now.saturating_sub(at) / 60_000;
    match minutes {
        0 => "now".to_string(),
        1..60 => format!("{minutes}m"),
        _ if minutes / 60 < 24 => format!("{}h", minutes / 60),
        _ => format!("{}d", minutes / 60 / 24),
    }
}

/// [`stamp`] for two moments in milliseconds since the Unix epoch.
#[must_use]
pub fn stamp_ms(at: u64, now: u64) -> String {
    stamp(local(at), local(now))
}

/// Whether a message sent at `at` gets a day stamp above it: the first one does, and so does one
/// sent more than an hour after the message before it.
#[must_use]
pub fn needs_stamp(before: Option<u64>, at: u64) -> bool {
    before.is_none_or(|b| at.saturating_sub(b) > HOUR_MS)
}

#[cfg(test)]
mod tests {
    use super::{HOUR_MS, ago_ms, needs_stamp, short, stamp};
    use chrono::{NaiveDate, NaiveDateTime};

    fn at(day: u32, hour: u32, min: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 11, day)
            .and_then(|d| d.and_hms_opt(hour, min, 0))
            .expect("a real date")
    }

    #[test]
    fn a_row_shows_the_time_today_and_the_day_before_that() {
        let now = at(30, 14, 0);
        assert_eq!(short(at(30, 0, 5), now), "12:05 AM");
        assert_eq!(short(at(30, 9, 5), now), "9:05 AM");
        assert_eq!(short(at(30, 12, 0), now), "12:00 PM");
        assert_eq!(short(at(30, 14, 5), now), "2:05 PM");
        assert_eq!(short(at(29, 23, 0), now), "Yesterday");
        assert_eq!(short(at(26, 8, 0), now), "Thu");
        assert_eq!(short(at(2, 8, 0), now), "Nov 2");
    }

    #[test]
    fn a_day_stamp_names_the_day_and_the_time() {
        let now = at(30, 14, 0);
        assert_eq!(stamp(at(30, 9, 41), now), "Today 9:41 AM");
        assert_eq!(stamp(at(29, 18, 20), now), "Yesterday 6:20 PM");
        assert_eq!(stamp(at(26, 8, 0), now), "Thursday 8:00 AM");
        assert_eq!(stamp(at(2, 8, 0), now), "Nov 2, 8:00 AM");
    }

    #[test]
    fn a_row_shows_how_long_ago_in_one_short_word() {
        let minute = 60_000;
        let now = 1_000 * 24 * 60 * minute;
        assert_eq!(ago_ms(now - 30_000, now), "now");
        assert_eq!(ago_ms(now - 5 * minute, now), "5m");
        assert_eq!(ago_ms(now - 3 * 60 * minute, now), "3h");
        assert_eq!(ago_ms(now - 2 * 24 * 60 * minute, now), "2d");
        assert_eq!(ago_ms(now + minute, now), "now");
    }

    #[test]
    fn a_stamp_goes_above_the_first_message_and_after_an_hours_gap() {
        assert!(needs_stamp(None, 5));
        assert!(!needs_stamp(Some(0), HOUR_MS));
        assert!(needs_stamp(Some(0), HOUR_MS + 1));
    }
}
