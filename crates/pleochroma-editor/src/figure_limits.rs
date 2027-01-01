//! Every limit on an optical figure, in one place.
//!
//! These are the verdict's Check and Problem limits, the limits of the refractive-index range,
//! the shares the pattern note names, the sentence on the viewer's reflection and the flags of
//! the figure cards.
//!
//! The modules that judge a figure take its limit from here. The noise bands of a *change* of a
//! figure are not limits; they are in [`crate::figure_change`].
//!
//! # Where a value comes from
//!
//! The limits on table-up windowing, extinction and brilliance, on windowing at a tilt, on the
//! refractive-index range and on the card flags are whole numbers ranked over the design
//! library. Each whole-percent threshold aims to flag as many paired readings as the
//! corresponding threshold on the earlier figure model. Check and Problem limits are ordered,
//! and a range limit is calibrated jointly with its margin on the same axis. The three
//! limits on pattern shares have no earlier reading to rank against and are set by hand.
//! `apps/pleochroma-cli/docs/calibration-inputs.md` says where each of their values comes from.

#[cfg(test)]
mod tests;

/// The optical figure model these limits rate. Stored RI ranges use their own threshold version
/// ([`crate::ri_range::THRESHOLD_VERSION`]).
pub const FIGURE_LIMITS_VERSION: u32 = 2;

/// Windowing above this many percent of the stone is worth a look.
///
/// A window is looked straight through and sends the eye no light of its own.
pub const WINDOWING_CHECK_PCT: f32 = 15.0;

/// Windowing above this many percent is a real problem.
pub const WINDOWING_PROBLEM_PCT: f32 = 28.0;

/// Whether the windowing Check also reads the tilted reading
/// ([`crate::verdict::TiltWindowing`]) and takes the larger of the two readings.
///
/// Off: the tilt reading is not judged.
pub const WINDOWING_CHECK_READS_TILT: bool = false;

/// The tilted windowing reading above this many percent is worth a look.
pub const WINDOWING_TILT_CHECK_PCT: f32 = 16.0;

/// The tilted windowing reading above this many percent is a real problem.
pub const WINDOWING_TILT_PROBLEM_PCT: f32 = 31.0;

/// Extinction above this many percent is worth a look: much of the face reads dark.
pub const EXTINCTION_CHECK_PCT: f32 = 33.0;

/// Extinction above this many percent is a real problem.
pub const EXTINCTION_PROBLEM_PCT: f32 = 53.0;

/// Brilliance (light returned to the eye, table up) below this many percent is worth a look:
/// the stone reads dull.
pub const BRILLIANCE_CHECK_BELOW_PCT: f32 = 27.0;

/// Brilliance below this many percent is a real problem.
pub const BRILLIANCE_PROBLEM_BELOW_PCT: f32 = 12.0;

/// Windowing, in percent, that never counts against an index however the design does at its own.
pub const WINDOWING_LIMIT_PCT: f32 = 16.0;

/// Percentage points of windowing, above the design's own value, still allowed at a lower index.
pub const WINDOWING_MARGIN_POINTS: f32 = 8.0;

/// Percentage points of tilted brilliance, below the design's own value, still allowed at a
/// higher index.
pub const BRILLIANCE_MARGIN_POINTS: f32 = 8.0;

/// Extinction, in percent, that never counts against an index however the design does at its own.
pub const EXTINCTION_LIMIT_PCT: f32 = 32.0;

/// Percentage points of extinction, above the design's own value, still allowed at a higher
/// index.
pub const EXTINCTION_MARGIN_POINTS: f32 = 10.0;

/// A share below this many percent is not put into words: the sentence says "Part".
pub const MIN_SHARE_PCT: f32 = 7.5;

/// A share at or above this many percent is said as "Nearly all".
pub const NEARLY_ALL_PCT: f32 = 95.0;

/// A reflection share under this many percent reads "leaves the center" in the sentence.
///
/// So small a part of the center is no shape to name, so the sentence says it leaves.
pub const REFLECTION_GONE_PCT: f32 = 5.0;

/// A figure card flags Windowing above this many percent.
pub const WINDOWING_FLAG_PCT: f32 = 10.0;

/// A figure card flags Extinction above this many percent.
pub const EXTINCTION_FLAG_PCT: f32 = 9.0;
