//! Vault template listing and variable substitution (`{{date}}`, `{{title}}`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Converts a UTC UNIX timestamp (seconds) into YYYY-MM-DD.
pub fn format_utc_date_from_unix_secs(secs: i64) -> String {
    let (y, m, d) = date_of_day(secs.div_euclid(86_400));
    format!("{y:04}-{m:02}-{d:02}")
}

/// Year, month and day of a day counted from 1970-01-01.
pub fn date_of_day(days: i64) -> (i64, i64, i64) {
    // Howard Hinnant civil_from_days algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Days from 1970-01-01 to a `YYYY-MM-DD` date.
pub fn day_number(date: &str) -> Option<i64> {
    if !is_valid_date(date) {
        return None;
    }
    let number = |range: std::ops::Range<usize>| date[range].parse::<i64>().ok();
    let (y, m, d) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Seconds the computer's clock is ahead of UTC right now.
pub fn utc_offset_secs() -> i64 {
    let Some((date, secs)) = local_time() else {
        return 0;
    };
    let local = day_number(&date).unwrap_or_default() * 86_400 + secs;
    // Offsets are multiples of 15 minutes; rounding hides the time between both readings.
    ((local - unix_now()) as f64 / 900.0).round() as i64 * 900
}

/// Returns today's date in the computer's time zone as `YYYY-MM-DD`.
pub fn today_date() -> String {
    local_time().map_or_else(|| format_utc_date_from_unix_secs(unix_now()), |(date, _)| date)
}

/// The local date and time as `YYYYMMDDHHMMSS`, a name no other note has.
pub fn time_name() -> String {
    let (date, secs) = local_time().unwrap_or_else(|| (today_date(), unix_now().rem_euclid(86_400)));
    format!("{}{:02}{:02}{:02}", date.replace('-', ""), secs / 3600, secs / 60 % 60, secs % 60)
}

/// How far the clock of this computer is ahead of UTC.
pub fn utc_offset_seconds() -> i64 {
    let offset = local_time().and_then(|(date, secs)| Some(day_number(&date)? * 86_400 + secs - unix_now()));
    // All time zones are whole quarters of an hour.
    offset.map_or(0, |offset| (offset as f64 / 900.0).round() as i64 * 900)
}

/// `2026-12-31`
pub fn today() -> String {
    let (year, month, day) = date_of_day((unix_now() + utc_offset_secs()).div_euclid(86_400));
    format!("{year:04}-{month:02}-{day:02}")
}

/// `2026-12-31 09:05`
pub fn local_stamp() -> String {
    let minutes = (unix_now() + utc_offset_secs()).rem_euclid(86_400) / 60;
    format!("{} {:02}:{:02}", today(), minutes / 60, minutes % 60)
}

/// Local date and the seconds since midnight.
#[cfg(windows)]
fn local_time() -> Option<(String, i64)> {
    /// Win32 `SYSTEMTIME`.
    #[repr(C)]
    #[derive(Default)]
    struct SystemTimeParts {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(out: *mut SystemTimeParts);
    }
    let mut now = SystemTimeParts::default();
    // SAFETY: `now` is a valid, writable struct with the exact SYSTEMTIME layout, and
    // GetLocalTime only writes to it.
    unsafe { GetLocalTime(&mut now) };
    let date = format!("{:04}-{:02}-{:02}", now.year, now.month, now.day);
    let secs = i64::from(now.hour) * 3600 + i64::from(now.minute) * 60 + i64::from(now.second);
    is_valid_date(&date).then_some((date, secs))
}

#[cfg(not(windows))]
fn local_time() -> Option<(String, i64)> {
    None
}

/// Whether `date` is a real calendar day written as `YYYY-MM-DD`.
pub fn is_valid_date(date: &str) -> bool {
    let bytes = date.as_bytes();
    let is_shaped = bytes.len() == 10
        && bytes.iter().enumerate().all(|(i, b)| match i {
            4 | 7 => *b == b'-',
            _ => b.is_ascii_digit(),
        });
    if !is_shaped {
        return false;
    }
    let number = |range: std::ops::Range<usize>| date[range].parse::<u32>().unwrap_or(0);
    let (year, month, day) = (number(0..4), number(5..7), number(8..10));
    let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&day)
}

/// `true` for a note that is only a pattern for new ones.
pub fn is_template(vault_root: &Path, note: &Path) -> bool {
    note.strip_prefix(vault_root).is_ok_and(|note| note.starts_with("templates"))
}

/// How many of the sorted notes are no templates.
pub fn count_own(vault_root: &Path, notes: &[PathBuf]) -> usize {
    let dir = vault_root.join("templates");
    let start = notes.partition_point(|note| *note < dir);
    notes.len() - notes[start..].partition_point(|note| note.starts_with(&dir))
}

/// Lists sorted `.md` files inside `<vault_root>/templates`, or empty if missing.
pub fn list_templates(vault_root: &Path) -> io::Result<Vec<PathBuf>> {
    let dir = vault_root.join("templates");
    if !dir.is_dir() {
        return Ok(Vec::new());
    }

    let mut paths = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("md"))
        {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

/// Replaces `{{date}}` and `{{title}}` placeholders in a template string.
pub fn render_template(raw: &str, title: &str, date: &str) -> String {
    raw.replace("{{date}}", date).replace("{{title}}", title)
}

/// Reads a template note via `vault::read_note` and renders it with today's UTC date.
pub fn apply_template(template_path: &Path, title: &str) -> io::Result<String> {
    let raw = crate::vault::read_note(template_path)?;
    Ok(render_template(&raw, title, &today_date()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::write_note;

    #[test]
    fn day_numbers_roundtrip() {
        assert_eq!(day_number("1970-01-01"), Some(0));
        assert_eq!(day_number("2026-12-21"), Some(20_808));
        assert_eq!(day_number("2026-02-30"), None);
        for day in (-1_000..40_000).step_by(37) {
            let (y, m, d) = date_of_day(day);
            assert_eq!(day_number(&format!("{y:04}-{m:02}-{d:02}")), Some(day));
        }
        let offset = utc_offset_secs();
        assert!(offset.abs() <= 14 * 3600 && offset % 900 == 0);
    }

    #[test]
    fn today_is_a_valid_date_and_impossible_days_are_rejected() {
        assert!(is_valid_date(&today_date()));
        assert!(is_valid_date("2028-02-29"));
        for bad in ["2026-02-29", "2026-13-01", "2026-04-31", "2026-99-99", "2026-1-01", "日26-01-01"] {
            assert!(!is_valid_date(bad), "{bad}");
        }
    }

    #[test]
    fn list_templates_handles_missing_and_populated_dirs() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();

        assert!(list_templates(root).expect("missing dir").is_empty());

        let tdir = root.join("templates");
        let b = tdir.join("meeting.MD");
        let a = tdir.join("daily.md");
        write_note(&b, "meeting").expect("write meeting");
        write_note(&a, "daily").expect("write daily");
        write_note(&tdir.join("ignore.txt"), "txt").expect("write txt");

        let found = list_templates(root).expect("list");
        assert_eq!(found, vec![a, b]);
    }

    #[test]
    fn render_template_substitutes_date_and_title() {
        let raw = "# {{title}}\nCreated: {{date}}\nRef: {{title}} ({{date}})\n";
        let rendered = render_template(raw, "Kickoff", "2026-12-20");
        assert_eq!(
            rendered,
            "# Kickoff\nCreated: 2026-12-20\nRef: Kickoff (2026-12-20)\n"
        );
    }

    #[test]
    fn formats_utc_date_handles_epoch_and_leap_years() {
        assert_eq!(format_utc_date_from_unix_secs(0), "1970-01-01");
        assert_eq!(format_utc_date_from_unix_secs(951_782_400), "2000-02-29");
        assert_eq!(format_utc_date_from_unix_secs(1_709_164_800), "2024-02-29");
    }
}
