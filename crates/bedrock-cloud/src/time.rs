//! Dates without a time zone library.

use std::time::{SystemTime, UNIX_EPOCH};

use bedrock::templates::{date_of_day, day_number};

/// Seconds since 1970.
pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs() as i64)
}

fn parts(time: i64) -> (i64, i64, i64, i64, i64, i64) {
    let (year, month, day) = date_of_day(time.div_euclid(86_400));
    let rest = time.rem_euclid(86_400);
    (year, month, day, rest / 3600, rest / 60 % 60, rest % 60)
}

/// `20261231T235959Z`
pub fn compact(time: i64) -> String {
    let (year, month, day, hour, minute, second) = parts(time);
    format!("{year:04}{month:02}{day:02}T{hour:02}{minute:02}{second:02}Z")
}

/// `2026-12-31T23:59:59Z`
pub fn iso(time: i64) -> String {
    let (year, month, day, hour, minute, second) = parts(time);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

pub fn from_iso(text: &str) -> Option<i64> {
    let day = day_number(text.get(..10)?)?;
    let mut clock = text.get(11..19)?.split(':').map(|part| part.parse::<i64>().ok());
    Some(day * 86_400 + clock.next()?? * 3600 + clock.next()?? * 60 + clock.next()??)
}

/// `Thu, 31 Dec 2026 23:59:59 GMT` for RSS.
pub fn rfc822(time: i64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (year, month, day, hour, minute, second) = parts(time);
    let weekday = DAYS[time.div_euclid(86_400).rem_euclid(7) as usize];
    let month = MONTHS[(month - 1).clamp(0, 11) as usize];
    format!("{weekday}, {day:02} {month} {year} {hour:02}:{minute:02}:{second:02} GMT")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_written_and_read() {
        let time = 1_798_761_599;
        assert_eq!((iso(time).as_str(), compact(time).as_str()), ("2026-12-31T23:59:59Z", "20261231T235959Z"));
        assert_eq!(rfc822(time), "Thu, 31 Dec 2026 23:59:59 GMT");
        assert_eq!(from_iso(&iso(time)), Some(time));
        assert_eq!(from_iso("nonsense"), None);
    }
}
