//! What a test holds instead of a browser: the pool's task queue, clock, console and Workers,
//! natively.
//!
//! Everything here is state of the calling thread, so one test thread is one browser tab and
//! tests run in parallel without seeing each other. Nothing runs by itself: tasks run when
//! [`tasks::run_until_stalled`] is called (or a Worker's message or a timer is delivered),
//! time moves with [`clock::advance`], and a Worker computes when the test asks it to.
//!
//! What it does not stand in for: the Worker's loader script, its own thread, the `blob:`
//! request behind a cancel URL and the GPU Worker's program (a test scripts that one with
//! [`workers::answer`]).

pub mod clock;
pub mod console;
pub mod tasks;
pub mod workers;

#[cfg(test)]
mod tests;
