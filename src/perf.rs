//! Opt-in timing log: set `BEDROCK_PERF=1` to append to `%TEMP%\bedrock-perf.log`.
//! Silent (one cached env check) when unset. Logs message names only, never note content.

use std::fmt::{self, Write as _};
use std::fs::File;
use std::io::Write as _;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

struct Log {
    start: Instant,
    file: Mutex<File>,
}

static LOG: OnceLock<Option<Log>> = OnceLock::new();

fn log() -> Option<&'static Log> {
    LOG.get_or_init(|| {
        if std::env::var_os("BEDROCK_PERF").is_none_or(|v| v != "1") {
            return None;
        }
        let file = File::create(std::env::temp_dir().join("bedrock-perf.log")).ok()?;
        Some(Log {
            start: Instant::now(),
            file: Mutex::new(file),
        })
    })
    .as_ref()
}

/// Starts the clock. Call first thing in `main`.
pub fn init() {
    let _ = log();
}

/// Runs `f`, logging `<ms since start>\t<stage>\t<µs taken>\t<detail>` when enabled.
pub fn time<T>(stage: &str, detail: &str, f: impl FnOnce() -> T) -> T {
    let Some(log) = log() else {
        return f();
    };
    let begin = Instant::now();
    let out = f();
    record(log, stage, begin.elapsed(), detail);
    out
}

fn record(log: &Log, stage: &str, took: Duration, detail: &str) {
    if let Ok(mut file) = log.file.lock() {
        let _ = writeln!(
            file,
            "{:.3}\t{stage}\t{}\t{detail}",
            log.start.elapsed().as_secs_f64() * 1000.0,
            took.as_micros()
        );
    }
}

struct NameOnly(String);

impl fmt::Write for NameOnly {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let end = s.find(|c: char| !c.is_alphanumeric()).unwrap_or(s.len());
        self.0.push_str(&s[..end]);
        if end < s.len() { Err(fmt::Error) } else { Ok(()) }
    }
}

/// Variant name of a `Debug` enum value, without its payload. Empty when logging is off.
pub fn variant_name(value: &impl fmt::Debug) -> String {
    let mut name = NameOnly(String::new());
    if log().is_some() {
        let _ = write!(name, "{value:?}");
    }
    name.0
}
