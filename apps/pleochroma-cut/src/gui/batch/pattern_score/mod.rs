//! The final scoring of a Design Paths run on a render server (blueprint 7.4).
//!
//! A finalist of a run is already solved when it is scored, so a render server can measure it from its
//! planes: [`RemoteScorer`] sends one `PatternScoreRequest` per finalist and turns the reply back into
//! the same `MeasuredFigures` this computer's `measure_stone` would have measured. It implements the
//! search's `FinalScorer` seam, so the search treats a server like this computer.
//!
//! The worker's half is `pleochroma-worker`'s `serve::pattern_score`; the protocol is
//! `pleochroma_net::messages::pattern`.

mod remote_lane;

pub use remote_lane::RemoteScorer;
