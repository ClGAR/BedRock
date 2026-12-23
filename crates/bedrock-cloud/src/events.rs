//! Progress as one JSON object per line, for the app and for scripts.

use std::io::Write;
use std::sync::Mutex;

use serde_json::{Value, json};

pub fn emit(event: Value) {
    // Unit tests and a closed app have nobody who reads.
    if cfg!(test) {
        return;
    }
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{event}").and_then(|()| out.flush());
}

/// What is being counted: its name, how much is done and how much there is.
static COUNT: Mutex<(String, usize, usize)> = Mutex::new((String::new(), 0, 0));

/// More of what [`progress`] named last is done.
pub fn step(more: usize) {
    let (text, done, all) = {
        let mut count = COUNT.lock().unwrap_or_else(|lock| lock.into_inner());
        count.1 = (count.1 + more).min(count.2);
        count.clone()
    };
    if all > 0 {
        emit(json!({ "event": "progress", "text": text, "done": done, "all": all }));
    }
}

pub fn progress(text: &str, done: usize, all: usize) {
    *COUNT.lock().unwrap_or_else(|lock| lock.into_inner()) = (text.to_string(), done, all);
    emit(json!({ "event": "progress", "text": text, "done": done, "all": all }));
}

pub fn waiting(seconds: u64, reason: &str) {
    emit(json!({ "event": "waiting", "seconds": seconds, "text": reason }));
}
