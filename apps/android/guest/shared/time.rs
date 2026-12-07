use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local, NaiveDateTime};

const HOUR_MS: u64 = 3_600_000;

#[must_use]
pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn local(ms: u64) -> NaiveDateTime {
    let ms = i64::try_from(ms).unwrap_or(i64::MAX);
    DateTime::from_timestamp_millis(ms)
        .unwrap_or_default()
        .with_timezone(&Local)
        .naive_local()
}

fn days_before(at: NaiveDateTime, now: NaiveDateTime) -> i64 {
    (now.date() - at.date()).num_days()
}

fn short(at: NaiveDateTime, now: NaiveDateTime) -> String {
    match days_before(at, now) {
        ..=0 => at.format("%-I:%M %p").to_string(),
        1 => "Yesterday".to_string(),
        2..=6 => at.format("%a").to_string(),
        _ => at.format("%b %-d").to_string(),
    }
}

fn stamp(at: NaiveDateTime, now: NaiveDateTime) -> String {
    let time = at.format("%-I:%M %p");
    match days_before(at, now) {
        ..=0 => format!("Today {time}"),
        1 => format!("Yesterday {time}"),
        2..=6 => format!("{} {time}", at.format("%A")),
        _ => format!("{}, {time}", at.format("%b %-d")),
    }
}

#[must_use]
pub(crate) fn short_ms(at: u64, now: u64) -> String {
    short(local(at), local(now))
}

#[must_use]
pub(crate) fn ago_ms(at: u64, now: u64) -> String {
    let minutes = now.saturating_sub(at) / 60_000;
    match minutes {
        0 => "now".to_string(),
        1..60 => format!("{minutes}m"),
        _ if minutes / 60 < 24 => format!("{}h", minutes / 60),
        _ => format!("{}d", minutes / 60 / 24),
    }
}

#[must_use]
pub(crate) fn stamp_ms(at: u64, now: u64) -> String {
    stamp(local(at), local(now))
}

#[must_use]
pub(crate) fn needs_stamp(before: Option<u64>, at: u64) -> bool {
    before.is_none_or(|b| at.saturating_sub(b) > HOUR_MS)
}
