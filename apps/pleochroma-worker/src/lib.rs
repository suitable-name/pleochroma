//! `pleochroma-worker`: a library server for a `pleochroma`-backed gemstone design catalogue,
//! with optional render capacity on top.
//!
//! **The default build** (`gui`, `gpu`) opens the coordinator window (`gui` module); every
//! command below also runs without it under `--headless`.
//!
//! **Primary role: library server.** Running `serve` with no extra features accepts
//! `pleochroma-net`'s read-only design-library protocol (see [`serve::library`]) over
//! mutual TLS: listing and searching designs, fetching one in full, fetching an
//! attachment's bytes. Clients such as the mobile apps speak this protocol and have no
//! renderer compiled in.
//!
//! **`worker` feature (on by default through `gui`): render capacity.** Gates `RenderRequest`
//! handling, `stream_emit`, `render_core`, `render_cmd`, the `render` subcommand, and
//! `Backend` advertisement in `WELCOME`. See `Cargo.toml` for what it turns on, and
//! [`serve`]'s module docs for how one connection dispatches between the library and
//! render protocols.
//!
//! - `render` (only meaningful with `worker` on): trace a scene straight to a PNG, no
//!   networking. See `render_cmd::run`.
//! - `serve`: the coordinator. Serves the library protocol to viewers (always); under
//!   `worker` also accepts `join`ing workers on a separate worker port (the `coordinator`
//!   module). With `--render` it renders `RenderRequest`s with its own CPU/GPU. See
//!   [`serve::start`] and [`serve::run_until`].
//! - `join` (`worker`): dial a coordinator's worker port and serve its render requests
//!   over that outbound connection. See `join::run`.
//!
//! The three modules named above exist only with the `worker` feature, so their names are plain
//! code spans here: an intra-doc link to them would not resolve in a build without it.
//!
//! # GPU
//!
//! The `gpu` feature (on by default, implies `worker`) routes tracing through
//! `pleochroma`'s GPU megakernel instead of `optics::raytracer::trace_spectral_ray`. The
//! equivalence harness in `crates/pleochroma/examples/gpu_equivalence_harness/` checks it
//! against a real adapter.
//!
//! `pleochroma::renderer::gpu_backend::GpuBackend` is the decline and fallback wrapper
//! this crate and `apps/pleochroma-cut` both drive. It lives in `pleochroma` so that the
//! correctness policy (the HDR-environment decline) is not duplicated and cannot drift.

// Trait-solver resource limit, not a lint: under `--features gpu`, proving the
// `thread::spawn` closure in `serve`'s accept loop is `Send` recurses through `wgpu`'s
// internal types deeper than the default limit. Crate-wide, since it is a no-op without
// `wgpu`. Do not remove: the overflow reproduces on every `--features gpu` build.
#![recursion_limit = "256"]

pub mod admin;
#[cfg(feature = "worker")]
pub mod assets;
pub mod blocks;
pub mod certs;
pub mod cli;
pub mod control;
#[cfg(feature = "worker")]
pub mod coordinator;
pub mod enroll;
pub mod enroll_client;
#[cfg(feature = "gui")]
pub mod gui;
#[cfg(feature = "worker")]
pub mod jobs;
#[cfg(feature = "worker")]
pub mod join;
#[cfg(test)]
mod manifest_tests;
pub mod pki;
pub mod platform;
#[cfg(feature = "worker")]
pub mod png_out;
mod poll;
pub mod radv_workaround;
#[cfg(feature = "worker")]
pub mod render_cmd;
#[cfg(feature = "worker")]
pub mod render_core;
pub mod serve;
pub mod settings;
#[cfg(feature = "worker")]
mod stream_emit;
// The emitter's sub-batch sizing, for the `capture_frame_payloads` example to size its own
// sub-batches the way a stream does.
#[cfg(feature = "worker")]
pub use stream_emit::{BatchRamp, TARGET_SUBBATCH};
// Shared test helpers: unit tests, and `tests/` through the off-by-default `test-support` feature.
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
#[cfg(feature = "worker")]
pub mod validate;
