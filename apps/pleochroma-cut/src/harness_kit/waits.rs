//! Bounded real-time waits while the test backend pumps the event loop.

use super::app::{pump, wait_until};
use crate::{
    MainWindow,
    harness_effects::waits::{not_reached, stays_while},
    harness_support::{
        solid_view_unsettled,
        view_work::{ViewFacts, unsettled_reason},
    },
};
use slint::ComponentHandle;
use std::time::{Duration, Instant};

/// The usual bound for a worker result to reach the window.
pub const WORKER: Duration = Duration::from_secs(30);

/// Waits for the condition to become true.
///
/// # Errors
///
/// The name of the condition and the timeout if it never becomes true.
pub fn reach(what: &str, timeout: Duration, condition: impl FnMut() -> bool) -> Result<(), String> {
    wait_until(timeout, condition)
        .then_some(())
        .ok_or_else(|| not_reached(what, timeout))
}

/// Checks that the condition stays true throughout the requested time.
///
/// # Errors
///
/// The name of the condition and the time when it first failed.
pub fn stays(what: &str, real_time: Duration, mut condition: impl FnMut() -> bool) -> Result<(), String> {
    let start = Instant::now();
    stays_while(
        what,
        real_time,
        &mut || start.elapsed(),
        &mut || {
            pump(10);
            std::thread::sleep(Duration::from_millis(5));
        },
        &mut condition,
    )
}

/// Pumps debounce timers, then waits for the Solid preview workers and their frames.
///
/// # Errors
///
/// The timeout and the last reason the view was unsettled.
pub fn settle_solid_view(ui: &MainWindow) -> Result<(), String> {
    pump(250);
    let mut last = None;
    let end = reach("the solid view", WORKER, || {
        last = if ui.window().is_visible() {
            solid_view_unsettled()
        } else {
            unsettled_reason(&ViewFacts::default())
        };
        last.is_none()
    });
    end.map_err(|timeout| match last {
        Some(why) => format!("{timeout} ({why})"),
        None => timeout,
    })
}

/// Waits while advancing the mock clock by the real time that passes between turns.
pub fn wait_real(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    let mut last = start;
    loop {
        let now = Instant::now();
        let ms = u64::try_from(now.duration_since(last).as_millis()).unwrap_or(10);
        last = now;
        pump(ms.clamp(5, 100));
        if condition() {
            return true;
        }
        if start.elapsed() >= timeout {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
