//! Inputs to the design verdict and the closure result of its geometry check.

use super::{AxisFact, GirdleLevelFact, MeetFacts, PatternNote, label_of};
use crate::retarget::metrics::MetricColumn;
use pleochroma::geometry::stone_metrics::SolidIncompleteReason;
use pleochroma_cut_core::ManufacturabilityWarning;
use std::collections::BTreeSet;

/// Whether, and how well, the design solves.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SolveFacts {
    /// The design has no tiers yet: there is nothing to judge.
    #[default]
    Empty,
    /// It does not solve; the sentence says why.
    DoesNotSolve(String),
    /// It solves, but the facets do not enclose a stone; the sentence says what is wrong.
    NotClosed(String),
    /// Reconstruction stopped before the solid could be classified.
    Incomplete(SolidIncompleteReason),
    /// It solves and closes.
    Closed,
}

/// A tier whose facets let light out: a pavilion tier below the critical angle for the
/// design's material, or a crown tier the crown-aware estimate says leaks through the crown.
#[derive(Debug, Clone, PartialEq)]
pub struct TierWindowing {
    /// The tier's position in `design.tiers`.
    pub tier: usize,
    /// The tier's name (may be empty).
    pub name: String,
    /// The tier's angle from the horizontal, degrees, as a magnitude.
    pub angle_deg: f64,
    /// The critical angle for the material, degrees.
    pub critical_deg: f64,
    /// The margin past the critical angle (negative here): `angle_deg - critical_deg` for a
    /// pavilion tier, the crown-window margin for a crown tier.
    pub margin_deg: f64,
    /// `true` for a crown tier, whose margin is the crown-aware ESTIMATE (it follows one ray
    /// through the crown facet onto the design's main pavilion facet on the same side, so it
    /// assumes the design's main pavilion angle and nothing else about the stone). The reason
    /// text says so. No fix is offered for those.
    pub crown_estimate: bool,
    /// Whether [`super::FixAction::SteepenPavilion`] is offered for it (a pavilion tier that no
    /// relation drives and that can reach the safe angle).
    pub fixable: bool,
}

/// One proportion judged against the reference windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProportionFact {
    /// What was judged, as the start of a sentence ("The table width").
    pub label: &'static str,
    /// `0` within, `1` near, `2` outside, `-1` nothing to judge.
    pub level: i32,
    /// The reference window's explanation.
    pub reason: String,
}

/// A windowing reading taken with the stone tilted away from the table-up pose.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TiltWindowing {
    /// The tilt of the stone from the table-up pose, degrees.
    pub tilt_deg: f32,
    /// Windowing at that tilt, in percent: the share of the face that is a window, which is
    /// looked straight through.
    pub pct: f32,
}

/// Everything [`super::evaluate`] reads.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct VerdictInputs {
    /// Whether the design solves and closes.
    pub solve: SolveFacts,
    /// The manufacturability findings (the mast-free ones only while the design does not
    /// solve or solid reconstruction is incomplete).
    pub warnings: Vec<ManufacturabilityWarning>,
    /// Tiers where only some facets vanish and the vanished ones can be told apart, so
    /// [`super::FixAction::RemoveVanished`] can drop just those.
    pub partial_vanish_fixable: BTreeSet<usize>,
    /// Pavilion tiers below the critical angle.
    pub windowing: Vec<TierWindowing>,
    /// The five proportions judged by the windows of the design's shape class, the same figures
    /// and windows as the Preform tab's chips
    /// ([`crate::view_model::yield_report::proportion_verdicts_with_girdle`]): table width, crown
    /// angle, pavilion angle, total depth and girdle thickness, in that order. Empty when the
    /// stone does not measure.
    pub proportions: Vec<ProportionFact>,
    /// The crown has facets but no table.
    pub missing_table: bool,
    /// The measured table-up optics, when they are known.
    ///
    /// A figure that is not finite means the optics were not measured: [`super::evaluate`]
    /// leaves such a column out as a whole (and [`Self::with_optics`] drops it), so a
    /// non-finite figure never reads as a good stone.
    pub optics: Option<MetricColumn>,
    /// The tilted windowing reading at the design's own index, with the tilt it was measured
    /// at, when the range worker has measured it. Read only while
    /// [`super::WINDOWING_CHECK_READS_TILT`] is on.
    pub small_tilt_windowing: Option<TiltWindowing>,
    /// What a person reads for every tier, in schedule order: the tier's own name, or its
    /// standard code (`P2`, `C1`) when the name is empty or old-style (`3`, `A`)
    /// ([`crate::retarget::plan::tier_display_names`]). The reasons call a tier by this. Empty
    /// (the default) falls back to the name each finding carries.
    pub tier_names: Vec<String>,
    /// How the crystal axis stands against the material's orientation rule, when the material
    /// has one: an informational note, see [`super::axis_fact`].
    pub axis: Option<AxisFact>,
    /// The note about the pattern, when a stored sensing result of this design generation was
    /// handed in and one of its weaknesses feeds the note ([`super::pattern_note()`]).
    pub pattern: Option<PatternNote>,
    /// The tiers with no point to cut to, when the stone closes.
    pub meets: Option<MeetFacts>,
    /// The girdle, when it is not level.
    pub girdle_level: Option<GirdleLevelFact>,
    /// Millimetres per design unit, from the design's girdle width (the yield report's
    /// scale); `None` without one, and the reasons give percentages instead.
    pub mm_per_unit: Option<f64>,
}

impl VerdictInputs {
    /// These inputs with the crystal-axis note filled in (the material is known on the worker).
    /// The inputs are taken by value and returned, so a builder chain does not clone them.
    #[must_use]
    pub fn with_axis(mut self, axis: Option<AxisFact>) -> Self {
        self.axis = axis;
        self
    }

    /// What the reasons call tier number `tier` (0-based) whose own name is `name`: the
    /// display name in [`Self::tier_names`] when there is one, otherwise [`label_of`].
    pub(super) fn label(&self, name: &str, tier: usize) -> String {
        self.tier_names
            .get(tier)
            .filter(|shown| !shown.trim().is_empty())
            .map_or_else(|| label_of(name, tier), Clone::clone)
    }

    /// These inputs with `optics` filled in (the measurement arrived after the rest).
    ///
    /// A column with a non-finite figure means the optics were not measured and is left out.
    #[must_use]
    pub fn with_optics(mut self, optics: Option<MetricColumn>) -> Self {
        self.optics = optics.filter(super::measured::figures_are_finite);
        self
    }

    /// These inputs with the tilted windowing reading filled in (it arrives after the rest).
    #[must_use]
    pub const fn with_small_tilt_windowing(
        mut self,
        small_tilt_windowing: Option<TiltWindowing>,
    ) -> Self {
        self.small_tilt_windowing = small_tilt_windowing;
        self
    }

    /// `true` when there is nothing to judge (the design has no tiers).
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        matches!(self.solve, SolveFacts::Empty)
    }
}
