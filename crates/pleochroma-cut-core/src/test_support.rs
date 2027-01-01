//! Shared test fixtures and native-file text helpers for design tests and the application harness.
//!
//! Compiled for this crate's own tests and with the `test-fixtures` cargo feature, like
//! [`Design::concave_fixture`]. The integration tests use them through this public path, so no
//! test file is compiled into two test targets.

mod freed;

pub use freed::PENTALUME_FREED;

use crate::{
    ConcaveFrame, Design,
    native::{DesignExtras, design_to_string},
};

/// A five-tier round brilliant on a 16-tooth gear, four facets per tier.
///
/// Girdle, two pavilion tiers, two crown tiers. Tier 1 is `-42` degrees at `0 4 8 12`, tier 2 is `-38` at `2 6 10 14`,
/// tier 3 is `32` at `0 4 8 12`, tier 4 is `40` at `2 6 10 14`.
///
/// It is the flat part of [`Design::concave_fixture`] (the one `.asc` text of this crate's test
/// fixtures, behind the `test-fixtures` feature that this crate's own dev-dependency turns on),
/// without the concave tiers and in the frame of a new design.
#[must_use]
pub fn fixture() -> Design {
    let mut design = Design::concave_fixture();
    design.concave_tiers.clear();
    design.concave_tier_ids.clear();
    design.concave_frame = ConcaveFrame::default();
    design.ensure_tier_ids();
    design
}

/// The native `.psdd` text of `design`, with no printed proportions and no extras.
///
/// # Panics
///
/// When the design does not save.
#[must_use]
pub fn native_text(design: &Design) -> String {
    design_to_string(design, None, &DesignExtras::default()).expect("the design saves")
}

/// The `version` lines of a native file's text.
#[must_use]
pub fn version_lines(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|line| line.starts_with("version"))
        .collect()
}
