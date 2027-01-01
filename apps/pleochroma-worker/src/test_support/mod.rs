//! The one test-support module of `pleochroma-worker`: what every test of this crate shares, so
//! no test file keeps its own copy.
//!
//! # Placement
//!
//! The module exists only in a unit-test build (`cfg(test)`) or with the `test-support` cargo
//! feature, which is off by default and never part of a release build. Integration tests in
//! `tests/` compile the library without `cfg(test)`; they reach the module through the feature,
//! which the crate's own dev-dependency on itself switches on (see `Cargo.toml`).
//!
//! # What it holds
//!
//! - [`WAIT`] and [`wait_for`]: the one wait bound of a test and the poll that uses it.
//! - [`TempDir`]: a temp folder that removes itself on drop (also while a test panics) and never
//!   repeats a name.
//! - Scenes and HDR maps (`worker` feature): [`tiny_scene`], [`scene`], [`scene_in`],
//!   [`heavier_scene`], [`scene_with`], [`zoned_material`], [`unique_hdr`], [`hdr_scene`],
//!   [`tilted_scene`] with [`to_the_eye`] and [`with_sky_axis`] for a reference of the turned
//!   light, [`zircon_scene`] for a birefringent stone.
//! - [`adapter`]: the gate of a GPU test (`require_gpu`): run with an adapter, skip visibly
//!   without one, fail without one under `PLEOCHROMA_REQUIRE_GPU=1`.
//! - [`evidence`]: the line a GPU test prints after its assertions and the check of a saved
//!   log of a GPU round.
//! - [`source::prose`]: the words of a source file without its comment markers, for a test that
//!   holds a doc sentence to the code.
//! - [`compare`] (`worker` feature): [`assert_radiance_close`], the per-pixel relative comparison
//!   of two radiance buffers.
//! - [`args`]: the `serve` arguments and the library file of a test coordinator
//!   ([`args::insecure_args`], [`args::coordinator_args`], [`args::ephemeral_tls`],
//!   [`args::empty_library`]), built in every build.
//! - [`clock::ManualClock`]: a hand-driven, thread-safe [`Clock`](crate::blocks::clock::Clock),
//!   so a deadline is crossed without waiting.
//! - [`trickle::TricklePeer`]: a peer that takes one byte per interval of
//!   [`clock::ManualClock`] time and honours the write timeout armed on it, so a test shows
//!   that a reply is bound by one deadline for the whole reply and not by one per write.
//! - [`wire::ScriptedWire`] (`worker` feature): a connection that reads a script, then EOF, and
//!   keeps what is written.
//! - Server fixtures (`worker` feature): [`ServerFixture`] with its throwaway library, PKI and
//!   client bundles, the asset cache folder pinned inside the guard, and a [`ServeHandle`] that
//!   shuts down when the fixture drops, and [`connect_client`], a plain client socket that gives
//!   up instead of hanging.
//! - Window helpers (`gui` feature): [`gui::FakeBackend`] and readers for a model, a text and a
//!   state of a page, so a window test asserts values and never compares pixels.
//!
//! [`ServeHandle`]: crate::serve::ServeHandle

pub mod temp;

pub mod adapter;
pub mod args;
pub mod clock;
#[cfg(feature = "worker")]
pub mod compare;
pub mod evidence;
#[cfg(test)]
pub mod log_capture;
#[cfg(feature = "worker")]
pub mod scene;
#[cfg(feature = "worker")]
pub mod server;
pub mod source;
#[cfg(feature = "worker")]
pub mod trace;
pub mod trickle;
#[cfg(feature = "worker")]
pub mod wire;

#[cfg(feature = "gui")]
pub mod gui;

#[cfg(test)]
mod tests;

pub use temp::TempDir;

/// Held by every test that installs the log file writer or reads the folder it was installed
/// with: that folder is one process-wide value, so those tests run one after another.
pub static LOG_WRITER_FOLDER: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Takes [`LOG_WRITER_FOLDER`] (a test that panicked while holding it does not block the rest).
pub fn lock_log_writer_folder() -> std::sync::MutexGuard<'static, ()> {
    crate::blocks::lock::lock(&LOG_WRITER_FOLDER)
}

/// Puts the process back to "no log file writer installed": the folder the Log and Settings pages
/// show is forgotten. Hold [`lock_log_writer_folder`] around it and the install it undoes.
pub fn forget_log_writer_folder() {
    crate::settings::log::forget_written_dir();
}

/// The one upper bound of a test that waits for something to happen (a worker joining, a
/// connection closing, a slot freeing).
///
/// A passing test never waits for it; only a failing one
/// does, so it is generous for a loaded machine.
pub const WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Polls `condition` every 10 ms until it holds or `timeout` passes; the last answer.
pub fn wait_for(timeout: std::time::Duration, mut condition: impl FnMut() -> bool) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    while std::time::Instant::now() < deadline {
        if condition() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    condition()
}

#[cfg(feature = "worker")]
pub use compare::assert_radiance_close;
#[cfg(feature = "worker")]
pub use scene::{
    hdr_scene, heavier_scene, scene, scene_in, scene_with, tilted_scene, tiny_scene, to_the_eye,
    unique_hdr, with_sky_axis, zircon_scene, zoned_material,
};
#[cfg(feature = "worker")]
pub use server::{FAST_LIVENESS, ServerFixture, connect_client};
