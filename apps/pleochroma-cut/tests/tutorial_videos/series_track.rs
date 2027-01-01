//! What a design video logs while it is recorded, for the vertical pass: where the cursor went,
//! when text was typed, which shots the director asked for and when each step began.
//!
//! The recorder wrapper (`debug_rec`) reports the cursor and the typing, the director the shots
//! and the steps. Nothing is logged unless [`begin`] was called, so a tutorial video pays
//! nothing. One log per thread, like the debug log: the harness films on one thread.

use crate::series_plan::{Event, ShotKind};
use std::{cell::RefCell, time::Duration};

/// The log of the recording that is running, and where the cursor is.
struct Log {
    events: Vec<Event>,
    cursor: (f64, f64),
}

thread_local! {
    static LOG: RefCell<Option<Log>> = const { RefCell::new(None) };
}

/// Runs `f` on the log when one is being kept.
fn with_log(f: impl FnOnce(&mut Log)) {
    LOG.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut()
            && let Some(log) = guard.as_mut()
        {
            f(log);
        }
    });
}

/// A video time in whole milliseconds.
fn ms(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

/// Starts an empty log; the cursor is at `cursor` (logical pixels).
pub fn begin(cursor: (f32, f32)) {
    let log = Log {
        events: Vec::new(),
        cursor: (f64::from(cursor.0), f64::from(cursor.1)),
    };
    LOG.with(|cell| *cell.borrow_mut() = Some(log));
}

/// Ends the log and hands over what it holds (nothing when none was kept).
#[must_use]
pub fn take() -> Vec<Event> {
    LOG.with(|cell| cell.borrow_mut().take())
        .map_or_else(Vec::new, |log| log.events)
}

/// The cursor glided between `from` and `to` (video time) and is now at `at`.
pub fn cursor(from: Duration, to: Duration, at: (f32, f32)) {
    with_log(|log| {
        log.cursor = (f64::from(at.0), f64::from(at.1));
        log.events.push(Event::Cursor {
            from_ms: ms(from),
            to_ms: ms(to),
            x: log.cursor.0,
            y: log.cursor.1,
        });
    });
}

/// Text was typed between `from` and `to`, into the field the cursor is on.
pub fn typed(from: Duration, to: Duration) {
    with_log(|log| {
        log.events.push(Event::Type {
            from_ms: ms(from),
            to_ms: ms(to),
            x: log.cursor.0,
            y: log.cursor.1,
        });
    });
}

/// The whole window is to show from `at` on.
pub fn whole(at: Duration) {
    with_log(|log| {
        log.events.push(Event::Shot {
            t: ms(at),
            shot: ShotKind::Whole,
            rect: None,
        });
    });
}

/// The region `rect` (left, top, width, height; logical pixels) is to show from `at` on.
pub fn region(at: Duration, rect: (f32, f32, f32, f32)) {
    with_log(|log| {
        log.events.push(Event::Shot {
            t: ms(at),
            shot: ShotKind::Region,
            rect: Some([
                f64::from(rect.0),
                f64::from(rect.1),
                f64::from(rect.2),
                f64::from(rect.3),
            ]),
        });
    });
}

/// A step begins at `at`: the two lines of the caption bar, and whether a part of the video
/// starts here.
pub fn step(at: Duration, title: &str, detail: &str, opens_part: bool) {
    with_log(|log| {
        log.events.push(Event::Step {
            t: ms(at),
            title: title.to_owned(),
            detail: detail.to_owned(),
            opens_part,
        });
    });
}
