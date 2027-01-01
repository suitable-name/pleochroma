//! The harness itself: `until` ends on its deadline on the monotonic clock, not on a number of
//! pumps and not on Slint's mock time. The deadline is checked through `until_by`, which `until`
//! calls, with a clock these checks control.

use super::off_thread::{Held, gate};
use crate::gui_parts::{ANSWER_WAIT, expect, hide_windows, until_by, window};
use pleochroma_worker::{blocks::thread_start::spawn_named, gui::app::AppWindow};
use slint::ComponentHandle;
use std::{
    cell::Cell,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use uiprobe::prelude::*;

/// More pumps than a wait that only counts them would make.
const MANY_PUMPS: u32 = 80;

/// A clock reading just short of the deadline.
const NEARLY: Duration = ANSWER_WAIT.saturating_sub(Duration::from_millis(1));

/// The value the held helper answers with.
const HELD_ANSWER: u32 = 4711;

/// Releases and joins the held worker even when a check exits before its normal join.
struct HeldHelper {
    held: Held,
    thread: Option<thread::JoinHandle<()>>,
}

impl HeldHelper {
    fn join(&mut self) -> bool {
        self.held.open();
        self.thread.take().is_none_or(|thread| thread.join().is_ok())
    }
}

impl Drop for HeldHelper {
    fn drop(&mut self) {
        let _ = self.join();
    }
}

/// A helper thread that waits inside a gate, then answers [`HELD_ANSWER`] through `window`.
fn held_answer(window: &AppWindow) -> Result<(HeldHelper, Arc<AtomicU32>), Finding> {
    let (gate, held) = gate();
    let answer = Arc::new(AtomicU32::new(0));
    let for_thread = Arc::clone(&answer);
    let weak = window.as_weak();
    let helper = spawn_named("harness-held-answer", move || {
        gate.pass();
        let _ =
            weak.upgrade_in_event_loop(move |_| for_thread.store(HELD_ANSWER, Ordering::SeqCst));
    })
    .map_err(|error| {
        Finding::simple("pages", format!("the answer thread did not start: {error}"))
    })?;
    let helper = HeldHelper { held, thread: Some(helper) };
    helper.held.started()?;
    Ok((helper, answer))
}

/// Queues a closure for the UI thread and returns the flag it sets.
fn queued_marker() -> Result<Arc<AtomicBool>, Finding> {
    let ran = Arc::new(AtomicBool::new(false));
    let for_loop = Arc::clone(&ran);
    slint::invoke_from_event_loop(move || for_loop.store(true, Ordering::SeqCst))
        .map_err(|error| Finding::simple("pages", format!("nothing can be queued: {error}")))?;
    Ok(ran)
}

/// The answer is released only after [`MANY_PUMPS`] pumps and after mock
/// time has passed the whole wait, while the clock stays short of the deadline. A wait bounded
/// by a pump count or by mock time gives up first.
pub(super) fn a_late_answer_before_the_deadline_is_seen() -> Result<(), Finding> {
    let window = window(0)?;
    let (mut helper, answer) = held_answer(&window)?;
    let marker = queued_marker()?;
    // Ends a broken run; the clock under test does not move by itself.
    let guard = Instant::now();
    let mut pumps = 0_u32;
    let mut marker_ran_first = false;
    let outcome = until_by(
        "the held answer arrives",
        || {
            if guard.elapsed() < Duration::from_secs(30) {
                NEARLY
            } else {
                ANSWER_WAIT
            }
        },
        || {
            pumps += 1;
            if pumps == MANY_PUMPS {
                pump(12_000);
                marker_ran_first =
                    marker.load(Ordering::SeqCst) && answer.load(Ordering::SeqCst) == 0;
                helper.held.open();
            }
            answer.load(Ordering::SeqCst) == HELD_ANSWER
        },
    );
    let joined = helper.join();
    outcome?;
    expect(joined, "the helper thread of the held answer panicked")?;
    expect(
        marker_ran_first,
        "the queued marker did not run before the held answer was released",
    )?;
    expect(
        pumps >= MANY_PUMPS,
        "the answer was seen before it was released",
    )
}

/// The answer is withheld, so the wait goes on short of the deadline and
/// ends, naming itself, at the first reading that reaches it. A wait that succeeds unanswered or
/// ends at another reading fails.
pub(super) fn an_unanswered_wait_ends_at_the_deadline() -> Result<(), Finding> {
    let window = window(0)?;
    let (mut helper, answer) = held_answer(&window)?;
    let pumps = Cell::new(0_u32);
    let outcome = until_by(
        "the withheld answer arrives",
        || {
            if pumps.get() < MANY_PUMPS {
                NEARLY
            } else {
                ANSWER_WAIT
            }
        },
        || {
            pumps.set(pumps.get() + 1);
            answer.load(Ordering::SeqCst) == HELD_ANSWER
        },
    );
    let joined = helper.join();
    expect(joined, "the helper thread of the withheld answer panicked")?;
    expect(
        outcome.is_err_and(|finding| {
            finding.check == "pages"
                && finding.detail == "never happened: the withheld answer arrives"
        }),
        "an unanswered wait did not end with its labelled finding",
    )?;
    expect(
        pumps.get() == MANY_PUMPS,
        "an unanswered wait did not end exactly at its deadline",
    )
}

/// An answer queued before the wait is seen in the first round, without
/// asking the clock, also when the clock already reads the deadline. A wait that asks the clock
/// before the condition fails.
pub(super) fn a_queued_answer_needs_no_time() -> Result<(), Finding> {
    let _window = window(0)?;
    let marker = queued_marker()?;
    let mut asked = false;
    until_by(
        "the queued answer arrives",
        || {
            asked = true;
            ANSWER_WAIT
        },
        || marker.load(Ordering::SeqCst),
    )?;
    expect(!asked, "a queued answer was not seen in the first round")
}

/// Closing the last window repeatedly leaves callbacks ready for the very next pump.
pub(super) fn a_queued_answer_survives_last_window_closes() -> Result<(), Finding> {
    hide_windows()?;
    for _ in 0..3 {
        let opened = window(0)?;
        expect(opened.window().is_visible(), "the probe window never opened")?;
        let weak = opened.as_weak();
        hide_windows()?;
        expect(!opened.window().is_visible(), "the last probe window never hid")?;
        drop(opened);
        expect(weak.upgrade().is_none(), "the hidden probe window stayed alive")?;
    }

    let marker = queued_marker()?;
    expect(!marker.load(Ordering::SeqCst), "queueing ran the marker synchronously")?;
    let mut asked = false;
    until_by(
        "the marker arrives after the last window closes",
        || {
            asked = true;
            ANSWER_WAIT
        },
        || marker.load(Ordering::SeqCst),
    )?;
    expect(!asked, "a last-window close delayed the marker beyond the first pump")
}
