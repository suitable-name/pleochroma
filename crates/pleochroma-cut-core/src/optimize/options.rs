//! The extended request and result types of the optimizer.
//!
//! [`OptimizeOptions`] is what [`super::optimize_design_with`] may vary beyond
//! [`super::OptimizeConfig`]'s search knobs, and the guards it keeps. [`OptimizeResult`] is
//! the plain [`super::OptimizeOutcome`] plus the mast changes and the ranked alternatives.
//!
//! # Why a second struct and not more fields on `OptimizeConfig`
//!
//! [`super::OptimizeConfig`] is `Copy` and is stored inside `RetargetMode`
//! (`pleochroma-editor`), which is `Copy` too; and `OptimizeOutcome` is built by full
//! struct literal in the web crates. Putting a `BTreeMap` into the first, or two more
//! fields into the second, would break those crates for no gain. So the extra request
//! lives here, the extra answer lives in [`OptimizeResult`], and the older types, the
//! entry point ([`super::optimize_design`]) and the apply function
//! ([`super::apply_optimize_outcome`]) keep their signatures. An outcome is only applied
//! when it carries provenance.

use super::{
    look::{LookGuard, LookReport, RowSearch},
    objective::{ObjectiveComponents, ToneGoal},
    search::{AngleChange, OptimizeOutcome},
};
use crate::{
    design::Design,
    explore::sense::{S5_SEVERITY_SCALE_PCT, S5_TILT_LIMIT_PCT},
    meet_preservation::PreservationPolicy,
};
use glam::DVec3;
use pleochroma::{
    color::metrics::{FaceUpTone, PATTERN_MODEL_VERSION, PatternRequest},
    geometry::meet_solver::MeetConstraint,
    optics::raytracer::LightingPreset,
};
use std::collections::{BTreeMap, BTreeSet};

/// How many distinct `Fast`-good states a run keeps beyond the candidates it was asked
/// for, as fallbacks for the full-fidelity gate (see [`OptimizeOptions::pool_capacity`]).
/// Each fallback can add one full-fidelity score. The slowest median in the Linux
/// optical-model-2 calibration on 12-tier designs was 30.08 s per full score. If the
/// gate rejects every state, the search backs the closest state toward the start and
/// can attempt up to three more full scores before giving up.
pub const FULL_GATE_RESERVE: usize = 6;

/// The most ranked alternatives a run keeps, whatever [`OptimizeOptions::keep_candidates`]
/// asks for. The apps ask for at most five; the gate checks each proposed alternative.
pub const MAX_KEPT_CANDIDATES: usize = 64;

/// What [`super::optimize_design_with`] may vary beyond the search knobs of
/// [`super::OptimizeConfig`], and the guards it keeps while it does.
///
/// [`Default`] asks for nothing extra: with it, `optimize_design_with` searches the
/// same space [`super::optimize_design`] does and returns the same outcome.
#[derive(Debug, Clone, PartialEq)]
pub struct OptimizeOptions {
    /// Independent angles the caller permits to move. Derived followers still follow
    /// their relations; unselected meet constraints are never replaced with pins.
    pub only_tiers: Option<BTreeSet<usize>>,
    /// Immutable operation-start baseline, captured automatically when absent.
    pub preservation_baseline:
        Option<std::sync::Arc<crate::meet_preservation::MeetPreservationBaseline>>,
    /// Hard operation-specific geometric motion limits.
    pub preservation_policy: crate::meet_preservation::PreservationPolicy,
    /// Let `ScaleReference` tiers move too.
    ///
    /// Every imported design pins every tier to a `ScaleReference` mast, which the
    /// search otherwise never varies. When this is on, a `ScaleReference` tier that has
    /// an entry in [`Self::anchor_hinges`] joins the free set, and whenever its angle
    /// changes its mast is recomputed so the plane keeps passing through its hinge.
    /// A tier with a target varies by angle only. The solver resolves its depth
    /// from the target, so its stored mast never moves and no hinge is needed.
    pub vary_anchored: bool,
    /// Per tier index, the point (in design units) the tier's first facet turns about
    /// when its angle changes. Only read for explicit pins with [`Self::vary_anchored`]
    /// on. An entry for a tier with a target is ignored.
    pub anchor_hinges: BTreeMap<usize, DVec3>,
    /// Per tier index, the signed angle range in degrees (inclusive) the tier may be
    /// searched in. A candidate outside its range is rejected, and a coordinate step
    /// that overshoots is clamped to the range edge as long as it still moves the
    /// tier. A reversed pair is read as `(low, high)`. Non-finite pairs are ignored.
    /// Equal finite ends lock the angle without removing independent mast freedom.
    pub angle_bounds: BTreeMap<usize, (f64, f64)>,
    /// Keeps the girdle: when `Some(fraction)`, a candidate whose girdle band vanishes
    /// or is thinner than `fraction` times the starting design's band is rejected,
    /// and so is a candidate whose band is thinner than `fraction` times the starting
    /// band at its THINNEST point (or runs to a knife edge there, or loses a girdle
    /// wall), and a candidate that loses a table facet the starting design had.
    /// `None` (the default) keeps none of these guards. `Some(0.5)` means "at least
    /// half the girdle thickness".
    pub min_girdle_fraction: Option<f64>,
    /// The fraction the band's THINNEST point must keep, when it differs from
    /// [`Self::min_girdle_fraction`]. `None` (the default) applies `min_girdle_fraction` to
    /// both figures, the overall band and its thinnest point. Only read when
    /// `min_girdle_fraction` is `Some`.
    ///
    /// A caller whose two floors differ (such as a retarget gate) sets both, so neither
    /// figure is held to the stricter floor.
    pub min_girdle_thinnest_fraction: Option<f64>,
    /// How many ranked alternatives to return in [`OptimizeResult::candidates`].
    /// `0` and `1` (the default) both mean the best one only; a request above
    /// [`MAX_KEPT_CANDIDATES`] is read as that cap. Each additional alternative that
    /// passes the gate normally adds a full-fidelity score. Rejections may use more of
    /// the states kept in [`Self::pool_capacity`] or trigger backoff.
    pub keep_candidates: usize,
    /// Two alternatives count as different only when some free angle differs by at
    /// least this many degrees. `None` uses [`super::OptimizeConfig::min_step_deg`].
    pub candidate_separation_deg: Option<f64>,
    /// Keeps the stone's look: when `Some`, every candidate's score (the fast one in the
    /// search and the final full one) adds [`ShapeTarget::penalty`] of the candidate's
    /// table size and crown-to-pavilion ratio, and so does the starting design's own
    /// score, so scores stay comparable. `None` (the default) adds nothing and every
    /// result is bit-for-bit what it was before this field existed. The reported
    /// [`ObjectiveComponents`] stay the raw optical figures; the penalty is in the
    /// score only. A target whose weight is not positive and finite adds nothing either and
    /// counts as `None` everywhere, the run's provenance included.
    pub shape_target: Option<ShapeTarget>,
    /// The facet turn a projection is judged by, when it differs from the proposal's own: one
    /// slope-tangent change per tier ([`crate::meet_preservation::tangent_changes`] of the
    /// request against the original).
    ///
    /// A policy whose bounds follow the turn
    /// ([`crate::meet_preservation::PreservationPolicy::bounds_follow_turn`]) grants the
    /// travel of this request and no more. A Retarget projects its anchored candidate and then
    /// a refit built on that result. Without this field the refit would start from the first
    /// projection's repaired angles, and a repair that turned a tier further than requested
    /// would enlarge the allowance the refit is judged by. The editor sets it to the anchored
    /// candidate's turn for both projections. `None` (the default) reads the turn from the
    /// seed, which for a plain proposal is the request itself. A vector whose length is not
    /// the tier count is ignored like `None`. It is not part of the scoring identity: an
    /// Optimize search never sets it, and the policy it widens is in the identity.
    pub turn_request: Option<std::sync::Arc<[f64]>>,
    /// Keeps the design's look: when `Some`, every state the search accepts and every
    /// result it returns must keep each facet's share of its zone within the guard's
    /// tolerance and, when the guard asks for it, the order of the rows. `None` (the
    /// default) applies no look gate and the run takes the same path as one without this
    /// field. Part of the scoring identity when `Some`.
    pub look_guard: Option<LookGuard>,
    /// The row search of a keep-look run: coordinated row moves before the per-tier
    /// stages. Only read when [`Self::look_guard`] is `Some`. `None` (the default) skips it,
    /// and [`Self::with_look_mode`] does not turn it on.
    pub row_search: Option<RowSearch>,
    /// Measure a `LookReport` for every returned candidate (free mode). Only the final
    /// `Full` scoring measures it, so the search itself is unchanged. Never part of the
    /// scoring identity.
    pub look_badges: bool,
    /// The look that [`Self::look_guard`] holds the results to and that the reports of
    /// [`Self::look_badges`] read against, when it is not the look of the starting design.
    ///
    /// A Retarget starts its search from the shifted stone and holds the results to the look
    /// of the design before the shift. `None` (the default) measures the starting design, and
    /// so does a baseline with another number of tiers than the design. Part of the scoring
    /// identity when a look guard is set.
    pub look_baseline: Option<std::sync::Arc<super::look::LookBaseline>>,
    /// A pattern term: when `Some`, every measured candidate also gets the screening stack of
    /// the term's request, and `weight * severity(goal)` is added to its score where the shape
    /// penalty is added. The starting design pays the same term, so scores stay comparable.
    ///
    /// `None` (the default) adds nothing and every result, provenance string and golden is bit
    /// for bit what it was before this field existed. A term whose weight is not positive and
    /// finite adds nothing either and counts as `None` everywhere, the run's provenance
    /// included. Part of the scoring identity when active.
    pub pattern_term: Option<PatternTerm>,
}

/// What a pattern term pulls toward: the weakness whose severity it adds to the score.
///
/// The severity of each goal is read from one screening stack by
/// `crate::explore::sense::goal_severity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PatternGoal {
    /// The share of the center that shows the viewer's own reflection.
    CenterObserver,
    /// How unevenly the light zones are spread over the center.
    CenterEvenness,
    /// How much of the center stays the same under a small rock.
    CenterStatic,
    /// How weak the sparkle of the whole face is.
    FaceSparkle,
    /// How quickly the windowing grows with a small tilt.
    SmallTiltWindow,
    /// The size of the largest dark pocket of the face.
    DarkPocket,
    /// The mean of the center's reflection, one-note, static and face-sparkle severities.
    Lively,
}

/// A data-only pattern term of an optimizer run.
///
/// It stays `Clone + PartialEq` data, so [`OptimizeOptions`] does too and the scoring identity
/// stays honest. Every threshold behind a goal's severity is a start value until the owner's
/// calibration sessions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PatternTerm {
    /// Which weakness the term pulls on.
    pub goal: PatternGoal,
    /// Score points per unit of severity (a severity lies in `0.0..=1.0`).
    pub weight: f32,
    /// The screening stack every measured candidate is traced with.
    pub request: PatternRequest,
}

impl PatternTerm {
    /// Whether the weight is positive and finite, so the term can add anything but zero.
    ///
    /// A term that is not active is the same request as no term at all, see
    /// [`OptimizeOptions::pattern_term`].
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.weight.is_finite() && self.weight > 0.0
    }

    /// The term as the text its run's scoring identity carries: the goal, the weight's bits,
    /// the request's fields (floats by their bits) and the pattern model version, in a fixed
    /// order. The small-tilt goal also names the exact cutoff and scale used in its penalty.
    pub(super) fn identity(&self) -> String {
        let request = &self.request;
        let identity = format!(
            "{:?}/w{:08x}/g{}/r{:08x},{:08x},{:08x}/a{:08x},{:08x}/h{}/v{PATTERN_MODEL_VERSION}",
            self.goal,
            self.weight.to_bits(),
            request.grid,
            request.rock_deg[0].to_bits(),
            request.rock_deg[1].to_bits(),
            request.rock_deg[2].to_bits(),
            request.rock_axes_deg[0].to_bits(),
            request.rock_axes_deg[1].to_bits(),
            u8::from(request.half_cell_shift),
        );
        if self.goal == PatternGoal::SmallTiltWindow {
            format!(
                "{identity}/s5:{:08x},{:08x}",
                S5_TILT_LIMIT_PCT.to_bits(),
                S5_SEVERITY_SCALE_PCT.to_bits(),
            )
        } else {
            identity
        }
    }
}

/// The table size and crown-to-pavilion ratio a search should stay near, and how hard.
///
/// The penalty added to a score is `weight * 100 * d`, where
/// `d = sqrt(((t' - t) / t)^2 + ((r' - r) / r)^2)` over the figures that are `Some` on
/// both sides (`t` the table percent, `r` the crown height over the pavilion depth; the
/// primed figures are the candidate's). A figure whose target is `None` or not positive
/// contributes nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeTarget {
    /// The table facet's width as a percentage of the stone's width, to stay near.
    pub table_percent: Option<f64>,
    /// The crown height over the pavilion depth, to stay near.
    pub crown_to_pavilion: Option<f64>,
    /// The score points one unit of relative drift costs per hundred; `0.0` or less, and
    /// a weight that is not finite, switch the penalty off.
    pub weight: f32,
}

impl ShapeTarget {
    /// Whether the weight is positive and finite, so the penalty can be anything but zero.
    ///
    /// A target that is not active is the same request as no target at all, see
    /// [`OptimizeOptions::shape_target`]. An infinite weight would make the penalty of a
    /// stone on its target `NaN`, so it is not active either.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.weight.is_finite() && self.weight > 0.0
    }

    /// The relative drift `d` of a stone with these figures from the target: `0.0` on the
    /// target, `0.1` when one figure is 10 % off and the other is on it.
    #[must_use]
    pub fn distance(&self, table_percent: Option<f64>, crown_to_pavilion: Option<f64>) -> f64 {
        let term = |target: Option<f64>, now: Option<f64>| -> f64 {
            match (target, now) {
                (Some(t), Some(n)) if t.is_finite() && t > 0.0 && n.is_finite() => {
                    let drift = (n - t) / t;
                    drift * drift
                }
                _ => 0.0,
            }
        };
        (term(self.table_percent, table_percent) + term(self.crown_to_pavilion, crown_to_pavilion))
            .sqrt()
    }

    /// The score penalty for a stone with these figures: `weight * 100 * d`, `0.0` when
    /// the target is not active ([`Self::is_active`]).
    #[must_use]
    pub fn penalty(&self, table_percent: Option<f64>, crown_to_pavilion: Option<f64>) -> f32 {
        if !self.is_active() {
            return 0.0;
        }
        // In f64, where `weight * 100.0` is finite for every finite weight: in f32 it can
        // overflow, and an infinite product times a zero drift is `NaN`. A penalty beyond
        // `f32` is infinite, and a score that is not finite certifies nothing.
        pleochroma::cast::f64_to_f32(
            f64::from(self.weight) * 100.0 * self.distance(table_percent, crown_to_pavilion),
        )
    }
}

impl Default for OptimizeOptions {
    fn default() -> Self {
        Self {
            only_tiers: None,
            vary_anchored: false,
            anchor_hinges: BTreeMap::new(),
            preservation_baseline: None,
            preservation_policy: crate::meet_preservation::PreservationPolicy::OPTIMIZE,
            angle_bounds: BTreeMap::new(),
            min_girdle_fraction: None,
            min_girdle_thinnest_fraction: None,
            keep_candidates: 1,
            candidate_separation_deg: None,
            shape_target: None,
            turn_request: None,
            look_guard: None,
            row_search: None,
            look_badges: false,
            look_baseline: None,
            pattern_term: None,
        }
    }
}

/// A zero-width interval locks the angle, including opposite signs of zero.
const fn fixed_angle((low, high): (f64, f64)) -> bool {
    low.is_finite() && low == high
}

impl OptimizeOptions {
    /// Switches keep-look mode on or off.
    ///
    /// On: the policy becomes [`PreservationPolicy::KEEP_LOOK`], the look guard takes its
    /// default, and no per-candidate look report is measured (the gates already hold every
    /// result to the look). The row search stays as the request has it, which is off unless
    /// the caller set [`Self::row_search`] ([`RowSearch`] says why it is not a default).
    /// Off: the guard and the row search are removed, every returned candidate carries a
    /// look report, and the policy is left as it is.
    #[must_use]
    pub const fn with_look_mode(mut self, keep_look: bool) -> Self {
        if keep_look {
            self.preservation_policy = PreservationPolicy::KEEP_LOOK;
            self.look_guard = Some(LookGuard::DEFAULT);
            self.look_badges = false;
        } else {
            self.look_guard = None;
            self.row_search = None;
            self.look_badges = true;
        }
        self
    }

    /// Whether this request lets an independent angle move. A target takes precedence
    /// over any stored constraint or hinge. Its depth remains solver-owned.
    #[must_use]
    pub fn may_vary(&self, design: &Design, index: usize) -> bool {
        let Some(tier) = design.tiers.get(index) else {
            return false;
        };
        if !super::candidate::angle_is_variable(tier.angle_deg)
            || self
                .only_tiers
                .as_ref()
                .is_some_and(|set| !set.contains(&index))
            || self
                .angle_bounds
                .get(&index)
                .copied()
                .is_some_and(fixed_angle)
            || design.is_tier_driven(index)
        {
            return false;
        }
        if design.tier_target(index).is_some() {
            return self.vary_anchored;
        }
        !matches!(tier.constraint, MeetConstraint::ScaleReference(_))
            || self.anchored_hinge(design, index).is_some()
    }

    /// The hinge `design`'s tier `index` turns about, if this request lets that tier
    /// vary as an anchored tier: [`Self::vary_anchored`] is on, the tier is a
    /// `ScaleReference` tier with a finite hinge, and the tier has no tier target.
    pub(super) fn anchored_hinge(&self, design: &Design, index: usize) -> Option<DVec3> {
        if !self.vary_anchored {
            return None;
        }
        let tier = design.tiers.get(index)?;
        if !matches!(tier.constraint, MeetConstraint::ScaleReference(_))
            || design.tier_target(index).is_some()
        {
            return None;
        }
        self.anchor_hinges
            .get(&index)
            .copied()
            .filter(|hinge| hinge.is_finite())
    }

    /// This request with the values that would break a run made usable for `design`: the
    /// look guard's tolerance and floor and the row search's share through their own
    /// `sanitised`, and every finite nonzero angle range widened to hold its tier's starting angle (a
    /// tier whose angle lies outside its own range could otherwise move nowhere; the editor
    /// widens its ranges the same way). A valid request comes back equal.
    pub(super) fn sanitised_for(&self, design: &Design) -> Self {
        let mut request = self.clone();
        request.look_guard = request.look_guard.as_ref().map(LookGuard::sanitised);
        request.row_search = request.row_search.map(RowSearch::sanitised);
        for (&index, bounds) in &mut request.angle_bounds {
            let (first, second) = *bounds;
            let Some(tier) = design.tiers.get(index) else {
                continue;
            };
            if !(first.is_finite() && second.is_finite()) || fixed_angle(*bounds) {
                continue;
            }
            let start = tier.angle_deg;
            let (mut low, mut high) = (first.min(second), first.max(second));
            if start.is_finite() {
                low = low.min(start);
                high = high.max(start);
            }
            // A range that already holds its start keeps the caller's order and values.
            if low.to_bits() != first.min(second).to_bits()
                || high.to_bits() != first.max(second).to_bits()
            {
                *bounds = (low, high);
            }
        }
        request
    }

    /// The number of ranked results to keep: at least one and at most
    /// [`MAX_KEPT_CANDIDATES`], so no request can overflow the pool's size or ask for an
    /// allocation of its own making.
    pub(super) fn candidate_capacity(&self) -> usize {
        self.keep_candidates.clamp(1, MAX_KEPT_CANDIDATES)
    }

    /// The separation, in degrees, two alternatives must have: the request's own
    /// ([`Self::candidate_separation_deg`]) or `min_step_deg`, read the way the pool reads it
    /// (a non-finite or tiny value becomes the pool's smallest separation).
    pub(super) fn separation_deg(&self, min_step_deg: f64) -> f64 {
        super::pool::sanitised_separation(self.candidate_separation_deg.unwrap_or(min_step_deg))
    }

    /// How many distinct `Fast`-good states a run keeps for the full-fidelity gate: the
    /// candidates wanted plus [`FULL_GATE_RESERVE`] fallbacks.
    ///
    /// The search accepts on the `Fast` (table-up) objective and the result is gated on the
    /// `Full` (tilt-sweep) one, and the two can disagree. With only `keep_candidates` states a
    /// run could then propose no change. The reserve gives the gate more distinct states to
    /// try. They are scored only when the better-ranked ones fail (see
    /// `search::result::build_result`), so a run whose states pass pays nothing for it.
    #[must_use]
    pub fn pool_capacity(&self) -> usize {
        self.candidate_capacity() + FULL_GATE_RESERVE
    }

    /// [`Self::shape_target`] unless its weight is not positive and finite.
    ///
    /// That switches the penalty off, so the request is `None` and the search, its scores
    /// and its provenance treat it as `None`.
    pub(super) fn active_shape_target(&self) -> Option<ShapeTarget> {
        self.shape_target.filter(ShapeTarget::is_active)
    }

    /// [`Self::pattern_term`] unless its weight is not positive and finite.
    ///
    /// That switches the term off, so the request is `None` and the search, its scores and its
    /// provenance treat it as `None`.
    pub(super) fn active_pattern_term(&self) -> Option<PatternTerm> {
        self.pattern_term.filter(PatternTerm::is_active)
    }
}

/// One accepted mast change: tier `index`'s `ScaleReference` mast moves.
///
/// The mast goes from `from_mast` to `to_mast`. A coupled projection may change a mast
/// without changing that tier's angle; callers must apply these independently.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MastChange {
    /// Tier position this refers to.
    pub index: usize,
    /// The tier's mast before the change, in design units.
    pub from_mast: f64,
    /// The tier's mast after the change, in design units.
    pub to_mast: f64,
}

impl MastChange {
    /// Whether this change starts at the exact stored pin on an editable tier and
    /// keeps its storage sign. The solver consumes the magnitude of either sign.
    /// Geometry and operation provenance still need their own checks.
    #[must_use]
    pub fn is_valid_for(&self, design: &Design) -> bool {
        let Some(tier) = design.tiers.get(self.index) else {
            return false;
        };
        let MeetConstraint::ScaleReference(stored) = tier.constraint else {
            return false;
        };
        stored.to_bits() == self.from_mast.to_bits()
            && stored.is_finite()
            && stored != 0.0
            && self.to_mast.is_finite()
            && self.to_mast != 0.0
            && stored.is_sign_negative() == self.to_mast.is_sign_negative()
            && design.tier_target(self.index).is_none()
    }
}

/// One ranked alternative of an [`OptimizeResult`]: a complete set of changes and
/// what the design measures like after them, scored at full fidelity.
#[derive(Debug, Clone, PartialEq)]
pub struct OptimizeCandidate {
    /// Portable source and score identity; complete depths and accepted authoring snapshot.
    pub provenance: Option<super::OptimizationProvenance>,
    /// Immutable original geometry and full authoring identity for stale-result rejection.
    pub preservation_baseline:
        Option<std::sync::Arc<crate::meet_preservation::MeetPreservationBaseline>>,
    /// The angle changes, one per modified tier, in tier order.
    pub changes: Vec<AngleChange>,
    /// The mast changes that go with them (empty unless anchored tiers were varied).
    pub mast_changes: Vec<MastChange>,
    /// Windowing, extinction and tilt brilliance of the design after the changes.
    pub after: ObjectiveComponents,
    /// The combined score after the changes, the internal loss (lower is better).
    pub score: f32,
    /// `100.0 -` the yield percentage after the changes.
    pub yield_loss_pct: f32,
    /// The face-up tone after the changes (table-up pose, under the lighting the run
    /// toned under), measured at full fidelity whether or not the tone was weighted. `None` =
    /// not measured (a hand-built candidate) or unavailable (the tone could not be taken: an
    /// invalid lighting spectrum or no geometry); never a black swatch.
    pub tone: Option<FaceUpTone>,
    /// How the design after the changes compares with the starting design's look. `Some`
    /// only in free mode with [`OptimizeOptions::look_badges`].
    pub look: Option<LookReport>,
}

/// What [`super::optimize_design_with`] found: the familiar [`OptimizeOutcome`] for
/// the best result, the mast changes that go with it, and the ranked alternatives.
#[derive(Debug, Clone, PartialEq)]
pub struct OptimizeResult {
    /// The best result, in the same shape [`super::optimize_design`] returns.
    /// `outcome.changes` and `outcome.after` describe the first of [`Self::candidates`].
    pub outcome: OptimizeOutcome,
    /// The mast changes that go with `outcome.changes`. Empty unless
    /// [`OptimizeOptions::vary_anchored`] was on and an anchored tier moved.
    pub mast_changes: Vec<MastChange>,
    /// The best alternatives, best first, at most [`OptimizeOptions::keep_candidates`]
    /// of them. Every entry changes something and scores no worse than the starting
    /// design; empty when the search found nothing better.
    pub candidates: Vec<OptimizeCandidate>,
    /// The face-up tone of the starting design (table-up pose, under
    /// [`Self::lighting`]), measured at the start. `None` = not measured (a result built by
    /// hand) or unavailable (the tone could not be taken); never a black swatch.
    pub tone_before: Option<FaceUpTone>,
    /// The tone goal the run optimized for: `Some` iff the weights carried a tone term
    /// (`tone_weight > 0.0`).
    pub tone_goal: Option<ToneGoal>,
    /// The lighting the run toned under ([`super::OptimizeConfig::lighting`]), so a front
    /// end can label the swatches.
    pub lighting: LightingPreset,
    /// How many starts the search ran: `1` for a single descent (the default
    /// [`super::OptimizeConfig::starts`]), more for a multi-start run (possibly fewer
    /// than asked, see [`super::effective_starts`]). A keep-look run whose row search moved
    /// the stone may descend twice ([`RowSearch`](super::RowSearch)); the starts of both
    /// descents count.
    pub starts_run: usize,
    /// The start the first (best) of [`Self::candidates`] was found on, the one that passed
    /// the final `Full` gate; `0` is the design's own descent (always `0` for a single-start
    /// run, and for a result with no candidate). That candidate may be a pool state of a start
    /// other than the one with the best `Fast` score. In a keep-look run that descended twice the starts of the descent from the rows come
    /// first, then those of the descent from the starting design.
    pub best_start: usize,
    /// Whether the run searched with [`OptimizeOptions::look_guard`]. The front ends read
    /// it for their status texts.
    pub keep_look: bool,
}

impl OptimizeResult {
    /// A result that proposes no change; the tone fields are filled by the caller.
    pub(super) const fn unchanged(
        outcome: OptimizeOutcome,
        lighting: LightingPreset,
        tone_before: Option<FaceUpTone>,
        tone_goal: Option<ToneGoal>,
    ) -> Self {
        Self {
            outcome,
            mast_changes: Vec::new(),
            candidates: Vec::new(),
            tone_before,
            tone_goal,
            lighting,
            starts_run: 1,
            best_start: 0,
            keep_look: false,
        }
    }

    /// The best alternative, if the search found one.
    #[must_use]
    pub fn best_candidate(&self) -> Option<&OptimizeCandidate> {
        self.candidates.first()
    }
}
