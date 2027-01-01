//! The pure verdicts of the waits that end a step, and the pure rules of the forms a route types
//! into. They live in the library (`pleochroma_cut::harness_support::verdicts` and
//! `pleochroma_cut::harness_effects::forms`), where their unit tests run in the ordinary module
//! tree; this module only gives the harness its short path.

pub use pleochroma_cut::harness_effects::forms::*;
pub use pleochroma_cut::harness_support::verdicts::*;
