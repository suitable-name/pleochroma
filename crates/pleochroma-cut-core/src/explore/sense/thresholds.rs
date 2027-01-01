//! The thresholds, bands and scales of the detectors S1 to S12.
//!
//! Every one is a start value until the owner's calibration sessions. Where the design of a detector gives a
//! number it is used; where it gives none (a floor, a band, a scale) the value is a placeholder
//! chosen here and flagged in its doc line.

/// The poses of the rock stack the dark pocket's rule is stated for.
pub const ROCK_STACK_POSES: usize = 13;

/// A dark pocket is dark in at least this many of the [`ROCK_STACK_POSES`] poses (S6).
///
/// Start value until the calibration. A screening stack scales it with
/// [`super::dark_pocket_min_poses_for`].
pub const DARK_POCKET_MIN_POSES: usize = 10;

/// The least severity a fired detector reports, so a weakness just past its threshold still counts.
///
/// Start value until the calibration.
pub const FIRED_SEVERITY_FLOOR: f32 = 0.05;

/// S1: the center's share of viewer's reflection, in percent, from which it fires.
///
/// Start value until the calibration.
pub const S1_CENTER_OBSERVER_MIN_PCT: f32 = 20.0;
/// S1: the center's share must also be at least this many times the face's.
///
/// Start value until the calibration.
pub const S1_FACE_RATIO_MIN: f32 = 2.0;
/// S1: a face with at least this share of viewer's reflection, in percent, fires as well: most of
/// the stone goes dark looking straight down, however the center compares with the rest.
///
/// Start value until the calibration.
pub const S1_FACE_OBSERVER_MIN_PCT: f32 = 50.0;
/// S1: the excess, in percentage points, that reads as full severity.
///
/// Start value until the calibration.
pub const S1_SEVERITY_SCALE_PCT: f32 = 30.0;

/// S2: the center's light mix below this (0 to 1) fires.
///
/// Start value until the calibration.
pub const S2_EVENNESS_MAX: f32 = 0.45;
/// S2: one zone with at least this share of the center's light, in percent, fires ...
///
/// Start value until the calibration.
pub const S2_ONE_ZONE_MIN_PCT: f32 = 70.0;
/// S2: ... when the center's dark share, in percent, is also below this.
///
/// Start value until the calibration.
pub const S2_DARK_MAX_PCT: f32 = 3.0;
/// S2: the light mix shortfall that reads as full severity.
///
/// Start value until the calibration.
pub const S2_EVENNESS_SCALE: f32 = 0.3;
/// S2: the zone share excess, in percentage points, that reads as full severity.
///
/// Start value until the calibration.
pub const S2_ONE_ZONE_SCALE_PCT: f32 = 30.0;

/// S3: the center's static area, in percent, from which it fires.
///
/// Start value until the calibration.
pub const S3_CENTER_MIN_PCT: f32 = 60.0;
/// S3: the face's static area, in percent, from which it fires.
///
/// Start value until the calibration.
pub const S3_FACE_MIN_PCT: f32 = 55.0;
/// S3: the excess, in percentage points, that reads as full severity.
///
/// Start value until the calibration.
pub const S3_SEVERITY_SCALE_PCT: f32 = 30.0;

/// S4: the center's pattern size over the mid region's, from which it fires.
///
/// Start value until the calibration.
pub const S4_GRAIN_RATIO_MIN: f32 = 2.5;
/// S4: fewer virtual facets than this in the center fires.
///
/// Start value until the calibration.
pub const S4_MIN_VIRTUAL_FACETS: u32 = 12;
/// S4: the ratio excess that reads as full severity.
///
/// Start value until the calibration.
pub const S4_RATIO_SCALE: f32 = 2.5;

/// S5: the windowing, in percent, at 5, 10 or 15 degrees of tilt from which the window "opens".
///
/// A copy of the editor's windowing Check at a tilt
/// (`pleochroma_editor::figure_limits::WINDOWING_TILT_CHECK_PCT`); a test there keeps them
/// equal.
pub const S5_TILT_LIMIT_PCT: f32 = 16.0;
/// S5: it fires only while table-up windowing is below this, in percent.
///
/// A copy of the editor's table-up windowing Check
/// (`pleochroma_editor::figure_limits::WINDOWING_CHECK_PCT`); a test there keeps them equal.
pub const S5_TABLE_UP_LIMIT_PCT: f32 = 15.0;
/// S5: the windowing excess, in percentage points, that reads as full severity.
///
/// Start value until the calibration.
pub const S5_SEVERITY_SCALE_PCT: f32 = 15.0;
/// The tilts, in degrees, of the four small-tilt readings (the 20 degree one is reported, not judged).
pub const SMALL_TILT_DEG: [f32; 4] = [5.0, 10.0, 15.0, 20.0];

/// S6: a dark pocket of at least this share of the face, in percent, fires.
///
/// Start value until the calibration.
pub const S6_MIN_POCKET_PCT: f32 = 3.0;
/// S6: the pocket excess, in percentage points of the face, that reads as full severity.
///
/// Start value until the calibration.
pub const S6_SEVERITY_SCALE_PCT: f32 = 12.0;

/// S7: a face Contrast (0 to 100) below this fires.
///
/// Start value until the calibration.
pub const S7_CONTRAST_FLOOR: f32 = 6.0;

/// S8: the fire index fires below this fraction of the reference stone's in the same material.
///
/// Start value until the calibration.
pub const S8_FIRE_FRACTION: f32 = 0.6;

/// S9: the face's lit-edge share ("Sparkle"), in percent, must be below this ...
///
/// Start value until the calibration.
pub const S9_EDGE_BAND_MAX_PCT: f32 = 5.0;
/// S9: ... and the face's flashes when rocked, in percent, below this.
///
/// Start value until the calibration.
pub const S9_FLIP_BAND_MAX_PCT: f32 = 10.0;

/// S10: a yield below this share of the preform, in percent, fires.
///
/// Start value until the calibration.
pub const S10_YIELD_FLOOR_PCT: f32 = 25.0;
/// S10: a total depth below this share of the width, in percent, fires.
///
/// Start value until the calibration.
pub const S10_DEPTH_MIN_PCT: f32 = 45.0;
/// S10: a total depth above this share of the width, in percent, fires.
///
/// Start value until the calibration.
pub const S10_DEPTH_MAX_PCT: f32 = 80.0;
/// S10: the depth distance outside the band, in percentage points, that reads as full severity.
///
/// Start value until the calibration.
pub const S10_DEPTH_SCALE_PCT: f32 = 20.0;

/// S11: the smallest facet reads as awkward below this many times the undersize floor.
///
/// Start value until the calibration (three times the floor).
pub const S11_SMALL_FACET_FACTOR: f64 = 3.0;
/// S11: more facets than this reads as awkward to cut.
///
/// Start value until the calibration.
pub const S11_FACET_COUNT_MAX: usize = 150;
/// S11: the severity each cuttability issue adds.
///
/// Start value until the calibration.
pub const S11_SEVERITY_PER_ISSUE: f32 = 0.25;

/// S12: a rim lighter than the center by more than this many L* points fires.
///
/// Start value until the calibration.
pub const S12_LIGHTNESS_STEP: f32 = 8.0;
/// S12: the step excess, in L* points, that reads as full severity.
///
/// Start value until the calibration.
pub const S12_SEVERITY_SCALE: f32 = 20.0;
