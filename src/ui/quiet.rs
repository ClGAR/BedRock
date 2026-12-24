//! Lets BedRock rest. Every message builds and draws the whole window again, so the regular
//! look at files and timers only becomes a message when there may be something to do.

use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

use super::{App, Message, launch};
use crate::vault;

/// Looks per second: two. For this many looks after the last thing that happened, each one counts.
/// That is longer than the short waits after typing and saving.
const AWAKE: u8 = 20;
/// Later only every tenth look counts, which is every five seconds.
const RARE: u8 = 10;

static LEFT: AtomicU8 = AtomicU8::new(AWAKE);
static SKIPPED: AtomicU8 = AtomicU8::new(0);

/// Whether this look counts, and what is remembered: looks left while awake, looks skipped.
fn next(left: u8, skipped: u8, has_news: bool) -> (bool, u8, u8) {
    if has_news {
        (true, AWAKE, 0)
    } else if left > 0 {
        (true, left - 1, 0)
    } else if skipped + 1 >= RARE {
        (true, 0, 0)
    } else {
        (false, 0, skipped + 1)
    }
}

/// Called twice a second, outside of the window.
pub fn look() -> Option<Message> {
    let has_news = vault::take_news() || launch::has_link();
    let (counts, left, skipped) = next(LEFT.load(Relaxed), SKIPPED.load(Relaxed), has_news);
    LEFT.store(left, Relaxed);
    SKIPPED.store(skipped, Relaxed);
    counts.then_some(Message::PollWatcher)
}

/// Called after every message.
pub fn after(app: &App, was_look: bool) {
    if !was_look || is_waiting(app) {
        LEFT.store(AWAKE, Relaxed);
    }
}

/// Something runs whose end is only seen by looking.
fn is_waiting(app: &App) -> bool {
    let extra = &app.extra;
    app.dirty_since.is_some()
        || extra.loading.is_some()
        || extra.picking.is_some()
        || extra.background.is_loading()
        || extra.cover.is_loading()
        || extra.recorder.is_running()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rests_after_a_while_and_wakes_at_once() {
        let run = |mut left, looks: usize| {
            let mut skipped = 0;
            let mut count = 0;
            for _ in 0..looks {
                let (counts, l, s) = next(left, skipped, false);
                (left, skipped) = (l, s);
                count += usize::from(counts);
            }
            (count, left, skipped)
        };
        assert_eq!(run(AWAKE, 20), (20, 0, 0));
        assert_eq!(run(0, 9), (0, 0, 9));
        assert_eq!(run(0, 100), (10, 0, 0));
        assert_eq!(next(0, 4, true), (true, AWAKE, 0));
    }
}
