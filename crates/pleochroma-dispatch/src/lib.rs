//! Sample-range scheduling for pleochroma render lanes.
//!
//! This crate is the scheduler a render coordinator runs: several backends ("lanes":
//! a joined remote worker, the coordinator's own CPU/GPU, anything implementing
//! [`WorkerLane`]) contribute disjoint absolute sample ranges to ONE image, and their
//! per-chunk radiance sums are merged into one buffer with an exact sample count.
//!
//! It holds no networking, no GUI and no GPU code. It depends only on the protocol
//! crate (for [`pleochroma_net::SceneState`], the
//! [`LostLight`](pleochroma_net::messages::LostLight) count of what a chunk lost, and the
//! sample validity test `radiance::shuffle::is_valid_sample` the merge applies) and
//! `glam`, so it can be linked into the worker binary as well as the desktop app.
//!
//! # Why merging by plain addition is sound
//!
//! A path sample is identified by `(global_pixel_index, absolute_sample_index)` and
//! nothing else, on every backend. Any set of backends tracing **disjoint** sample
//! ranges of the **same scene at the same resolution** therefore merges by per-pixel
//! addition, divided by the total count. Disjointness is the whole correctness
//! guarantee: [`SampleCursor`] hands out fresh ranges disjoint by construction, and a
//! range given back to it must be one the caller holds and gives up once.
//!
//! # Contents
//!
//! - [`SampleCursor`]: the atomic claim point handing out disjoint sample ranges.
//! - [`WorkerLane`], [`ChunkResult`], [`SampleRange`]: what a lane is and returns.
//! - [`RateModel`], [`ChunkPolicy`]: per-lane throughput calibration and chunk sizing.
//! - [`LanePool`]: N lanes against one cursor for one image epoch, with failure
//!   reclaim, backoff, retirement, cancellation and events; its documentation holds the
//!   run loop, the waiting rule, the panic rule and the progress rule.
//! - [`Merger`]: the deterministic, chunk-start-ordered merge of chunk sums; its
//!   documentation holds the determinism contract.
//! - [`CancelToken`]: a cloneable, one-way cancellation flag, with [`CancelMirror`] to
//!   push it into an `AtomicBool` of the caller.

#[cfg(any(test, feature = "bench-support"))]
pub mod bench_support;
mod cancel;
#[cfg(test)]
mod doc_tests;
mod lane;
mod merge;
mod pool;
mod rate;
mod sample_cursor;

pub use cancel::{CancelMirror, CancelToken};
pub use lane::{ChunkResult, SampleRange, WorkerLane};
pub use merge::{MergeError, Merger, ParkedBudget, Refused};
pub use pool::{
    DEFAULT_MAX_DEFERRALS, LaneFeed, LanePool, MIN_BACKOFF, MergerMismatch, PoolConfig, PoolEvent,
    PoolStatus, RunOver, RunRefused,
};
pub use rate::{ChunkPolicy, DEFAULT_MAX_CHUNK_SAMPLES, MIN_RATE_SPAN, RateModel, marginal_rate};
pub use sample_cursor::SampleCursor;
