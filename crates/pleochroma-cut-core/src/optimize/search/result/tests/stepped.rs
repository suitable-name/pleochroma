//! A step cut of eight-fold symmetry whose meets, volume and score are worked out by hand, for
//! the tests of the last step of the search.
//!
//! Every facet of a step shares the azimuths of the girdle, so a changed angle keeps the meets
//! by symmetry and the cross-section at any height is a regular octagon. With the yield as the
//! only weight the score of a state is its yield loss, which is a sum of frustums.

use super::*;
use crate::{
    design::{ConstraintTier, ScheduleMeta},
    meet_preservation::PreservationPolicy,
    optimize::tests::fixtures::{pinned_mast, yield_only_weights},
    preform::PreformSpec,
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use std::f64::consts::{FRAC_PI_2, FRAC_PI_8};

/// Tier positions of the steps the search may move (the steps next to the girdle stay).
pub(super) const C2: usize = 2;
pub(super) const C3: usize = 3;
pub(super) const C4: usize = 4;
pub(super) const P2: usize = 7;
pub(super) const P3: usize = 8;
pub(super) const P4: usize = 9;
pub(super) const P5: usize = 10;
const FREE: [usize; 7] = [C2, C3, C4, P2, P3, P4, P5];

const TABLE_HEIGHT: f64 = 0.32;
/// `(radius, height)` of the step edges on the crown, from the girdle to the table.
const CROWN: [(f64, f64); 5] = [
    (1.0, 0.02),
    (0.86, 0.14),
    (0.70, 0.23),
    (0.52, 0.29),
    (0.30, TABLE_HEIGHT),
];
/// The same on the pavilion (heights counted downwards), from the girdle to the culet.
const PAVILION: [(f64, f64); 6] = [
    (1.0, 0.02),
    (0.80, 0.25),
    (0.62, 0.39),
    (0.44, 0.49),
    (0.24, 0.56),
    (0.0, 0.60),
];
/// The preform block: 2.4 by 2.4 by 1.4.
const PREFORM_VOLUME: f64 = 8.064;

fn tier(name: &str, angle_deg: f64, indices: &[f64], mast: f64) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_owned(),
        indices: indices.to_vec(),
        constraint: MeetConstraint::ScaleReference(mast),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// The angle (degrees from the table) and mast of the facet through two step edges.
fn step(from: (f64, f64), to: (f64, f64)) -> (f64, f64) {
    let angle = (to.1 - from.1).atan2(from.0 - to.0);
    let mast = from.0.mul_add(angle.sin(), from.1 * angle.cos());
    (angle.to_degrees(), mast)
}

/// The fixture: table, crown steps C1 to C4, girdle, pavilion steps P1 to P5.
pub(super) fn stepped() -> Design {
    let eight: Vec<f64> = (0..8).map(|i| f64::from(12 * i)).collect();
    let mut tiers = vec![tier("Table", 0.0, &[], TABLE_HEIGHT)];
    for (number, edge) in CROWN.windows(2).enumerate() {
        let (angle, mast) = step(edge[0], edge[1]);
        tiers.push(tier(&format!("C{}", number + 1), angle, &eight, mast));
    }
    tiers.push(tier("Girdle", 90.0, &eight, 1.0));
    for (number, edge) in PAVILION.windows(2).enumerate() {
        let (angle, mast) = step(edge[0], edge[1]);
        tiers.push(tier(&format!("P{}", number + 1), -angle, &eight, mast));
    }
    Design::new(
        PreformSpec::block(1.2, 1.0, 1.4),
        ScheduleMeta::standard_round_brilliant(),
        tiers,
    )
}

/// [`stepped`] with one concave tier that does not resolve: a concave design that is scored as
/// the flat stone.
pub(super) fn concave() -> Design {
    let mut design = stepped();
    let mut tool = Design::concave_fixture().concave_tiers.swap_remove(0);
    tool.diameter_ratio = 0.0;
    design.concave_tiers = vec![tool];
    design.ensure_concave_tier_ids();
    design
}

/// `design` with each listed tier made steeper by so many degrees (flatter when negative).
pub(super) fn turned(design: &Design, changes: &[(usize, f64)]) -> Design {
    let mut state = design.clone();
    for &(index, degrees) in changes {
        let angle = state.tiers[index].angle_deg;
        state.tiers[index].angle_deg = angle.signum().mul_add(degrees, angle);
    }
    state
}

/// The `(angle from the table in radians, mast)` of the tier at `index`.
fn line(design: &Design, index: usize) -> (f64, f64) {
    (
        design.tiers[index].angle_deg.abs().to_radians(),
        pinned_mast(design, index),
    )
}

/// The `(radius, height)` where two facet lines `r sin a + h cos a = m` cross.
fn crossing((a1, m1): (f64, f64), (a2, m2): (f64, f64)) -> (f64, f64) {
    let (s1, c1) = a1.sin_cos();
    let (s2, c2) = a2.sin_cos();
    let det = s1.mul_add(c2, -(c1 * s2));
    (
        m1.mul_add(c2, -(c1 * m2)) / det,
        s1.mul_add(m2, -(m1 * s2)) / det,
    )
}

/// The volume of one half of the stone divided by the octagon factor, from the facet lines in
/// order away from the girdle and the line that closes the half (table or culet).
///
/// # Panics
/// When a facet has vanished: the hand formula then does not describe the stone.
fn half(lines: &[(f64, f64)], closing: (f64, f64)) -> f64 {
    let mut chain = vec![(FRAC_PI_2, 1.0)];
    chain.extend_from_slice(lines);
    chain.push(closing);
    let edges: Vec<(f64, f64)> = chain.windows(2).map(|p| crossing(p[0], p[1])).collect();
    // The girdle prism below the first edge, then one frustum per step.
    let mut volume = edges[0].1;
    for edge in edges.windows(2) {
        let ((r0, h0), (r1, h1)) = (edge[0], edge[1]);
        assert!(h1 > h0 && r1 < r0, "a facet vanished: {edges:?}");
        let frustum = (h1 - h0) / 3.0 * r1.mul_add(r1, r0.mul_add(r0, r0 * r1));
        volume += frustum;
    }
    volume
}

/// The yield loss of `design` in percent, worked out from its facet planes.
pub(super) fn loss(design: &Design) -> f64 {
    let crown: Vec<_> = (1..=4).map(|i| line(design, i)).collect();
    let pavilion: Vec<_> = (6..=10).map(|i| line(design, i)).collect();
    let volume = 8.0
        * FRAC_PI_8.tan()
        * (half(&crown, (0.0, TABLE_HEIGHT)) + half(&pavilion, (FRAC_PI_2, 0.0)));
    100.0 * (1.0 - volume / PREFORM_VOLUME)
}

/// [`loss`] as the score the gate compares.
pub(super) fn score_of(design: &Design) -> f32 {
    pleochroma::cast::f64_to_f32(loss(design))
}

/// The table's width in percent of the stone's width.
pub(super) fn table_percent(design: &Design) -> f64 {
    100.0 * crossing(line(design, C4), (0.0, TABLE_HEIGHT)).0
}

/// What the last step of the search borrows, with the yield as the only weight and the steps of
/// [`FREE`] as the tiers the projection may move.
pub(super) struct Rig {
    pub(super) design: Design,
    pub(super) preservation: Arc<MeetPreservationBaseline>,
    pub(super) material: GemMaterial,
    pub(super) weights: ObjectiveWeights,
    pub(super) warnings: BaselineWarningCounts,
    pub(super) space: SearchSpace,
}

impl Rig {
    pub(super) fn new() -> Self {
        Self::of(stepped(), &OptimizeOptions::default())
    }

    pub(super) fn of(design: Design, options: &OptimizeOptions) -> Self {
        let preservation = Arc::new(MeetPreservationBaseline::capture(&design).expect("captures"));
        let solved = design.solve().expect("every tier is pinned");
        let warnings = BaselineWarningCounts::count(&check_manufacturability(
            &design,
            &solved,
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        ));
        let mut space = SearchSpace::new(options, BTreeMap::new());
        space.feasible = Some(FeasibleSpace {
            baseline: preservation.clone(),
            free: FREE.to_vec(),
            masts: Vec::new(),
            policy: PreservationPolicy::OPTIMIZE,
            turn_request: None,
        });
        Self {
            design,
            preservation,
            material: GemMaterial::diamond(),
            weights: yield_only_weights(),
            warnings,
            space,
        }
    }

    pub(super) fn context(&self) -> SearchContext<'_> {
        SearchContext {
            cancel: None,
            material: &self.material,
            weights: &self.weights,
            baseline_warnings: &self.warnings,
            lighting: CANONICAL_LIGHTING_PRESET,
            space: &self.space,
            guard: None,
            shape_target: None,
            pattern_term: None,
            preform_volume: preform_volume(&self.design),
            look_gate: None,
            look_badges: None,
        }
    }

    /// A baseline whose `Full` score is `before_score`.
    pub(super) fn baseline(&self, before_score: f32) -> Baseline {
        Baseline {
            preservation: self.preservation.clone(),
            facts: self
                .preservation
                .validate(&self.design, PreservationPolicy::OPTIMIZE)
                .expect("the design validates against its own capture"),
            before: ObjectiveComponents {
                windowing_pct: 1.0,
                extinction_pct: 2.0,
                tilt_brilliance_pct: 3.0,
            },
            before_score,
            before_score_fast: before_score,
            before_yield_loss_pct: score_of(&self.design),
            tone_before: None,
            warnings: self.warnings,
            free: FREE.to_vec(),
            anchors: BTreeMap::new(),
            guard: None,
            look: None,
        }
    }
}

/// [`build_result`] with these states.
pub(super) fn run(
    ctx: &SearchContext<'_>,
    baseline: &Baseline,
    design: &Design,
    current: &Design,
    rivals: &[Rival],
    keep: usize,
    summary: &SearchRunSummary,
) -> Result<(OptimizeResult, RankedCandidates), WorkerSpawnError> {
    let hooks = SearchHooks {
        cancel: ctx.cancel,
        on_progress: None,
        on_start: None,
    };
    build_result(&ResultInputs {
        design,
        current,
        rivals,
        keep,
        ctx,
        baseline,
        hooks: &hooks,
        summary,
    })
}

/// The tiers a candidate's angle changes name.
pub(super) fn moved(candidate: &OptimizeCandidate) -> Vec<usize> {
    candidate
        .changes
        .iter()
        .map(|change| change.index)
        .collect()
}
