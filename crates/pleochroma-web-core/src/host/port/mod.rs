//! What the pool needs from whatever runs it: tasks, the clock, the console, timers, cancel
//! URLs and Workers.
//!
//! The browser half (`browser`, wasm32) calls the page's own APIs; the native half
//! (`native`) runs on [`crate::host::native`], which a test drives. Both give the rest of
//! the pool exactly the same items, and no file of the pool outside this folder knows which
//! one it has.

#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(target_arch = "wasm32")]
pub use browser::{
    CancelUrl, Timer, WorkerHandle, error, hardware_concurrency, now_ms, spawn_local, warn,
};

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use native::{
    CancelUrl, Timer, WorkerHandle, error, hardware_concurrency, now_ms, spawn_local, warn,
};

/// Why a Worker could not be started from `url`.
fn spawn_error(url: &str, reason: &str) -> String {
    format!("could not start a worker from {url}: {reason}")
}

/// Why a message could not be posted to a Worker.
fn post_error(reason: &str) -> String {
    format!("posting to a worker: {reason}")
}
