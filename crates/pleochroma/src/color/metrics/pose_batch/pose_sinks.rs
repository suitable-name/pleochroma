//! One pose of a sweep: one trace of the ledger, summed as it runs, with nothing kept.
//!
//! The sinks and the counting rule are those the figures of a kept trace are summed with
//! ([`sum_pose_figures`](crate::color::metrics::sum_pose_figures)), so a sweep pose and the
//! pose entry point give the same bits for the same sky and head. A sweep of all axes also
//! reads the extras ([`PoseExtras`]) from the same trace; every other sweep asks for none and
//! pays for none.

use glam::DVec3;

use super::{
    super::{
        ledger::{
            AppearanceSink, BudgetSink, EnergyRecord, Head, Leaf, LeafPaths, LedgerSink, PoseFrame,
            Sky, comparison_head, path_facet, trace_pose,
        },
        model::{FACE_GRID, STANDARD_HEAD_DEG},
        pose_figures::{coverage_of, refusal, status_of},
        prepared::PreparedEval,
        sweep::NO_EXTRA_READING,
    },
    PoseReading,
};
use crate::{
    geometry::{plane::GpuFacetPlane, tool::StoneGeometry},
    observation::{Observation, ObservationCoverage, ObservationReason},
};

/// The least `y` of a unit normal of a table: within half a degree of the stone's axis.
const TABLE_NORMAL_Y: f64 = 0.99996;

/// The table of the stone: the facet whose outward normal has the largest `y`, if that `y` is
/// within half a degree of `+y`; `None` for a stone without one.
///
/// Among planes of the same `y` the one with the smallest offset wins, since only that one
/// bounds the solid; among identical planes the first, the one a ray is said to enter through.
pub(in crate::color::metrics) fn table_facet(stone: StoneGeometry<'_>) -> Option<usize> {
    stone
        .planes
        .iter()
        .copied()
        .map(GpuFacetPlane::to_halfspace_f64)
        .enumerate()
        .filter(|(_, (normal, _))| normal.y >= TABLE_NORMAL_Y)
        .min_by(|(_, (a, near_a)), (_, (b, near_b))| {
            b.y.total_cmp(&a.y).then_with(|| near_a.total_cmp(near_b))
        })
        .map(|(index, _)| index)
}

/// What one pose shows besides the three stored curves; see
/// [`AxisExtras`](crate::color::metrics::AxisExtras) for the figures. Every field is in
/// percent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::color::metrics) struct PoseExtras {
    pub(in crate::color::metrics) glare: f32,
    pub(in crate::color::metrics) head_shadow: f32,
    pub(in crate::color::metrics) leak: f32,
    pub(in crate::color::metrics) dark_sky: f32,
    pub(in crate::color::metrics) unresolved: f32,
    pub(in crate::color::metrics) open_brilliance: f32,
    pub(in crate::color::metrics) other_brilliance: f32,
    pub(in crate::color::metrics) other_windowing: f32,
    pub(in crate::color::metrics) other_extinction: f32,
    pub(in crate::color::metrics) even_brightness: f32,
    pub(in crate::color::metrics) fading_brightness: f32,
    pub(in crate::color::metrics) table_brilliance: f32,
    pub(in crate::color::metrics) table_windowing: f32,
    pub(in crate::color::metrics) table_head_shadow: f32,
    pub(in crate::color::metrics) even_table_brightness: f32,
    pub(in crate::color::metrics) fading_table_brightness: f32,
}

impl PoseExtras {
    /// The extras of a pose without a reading: every figure is [`NO_EXTRA_READING`].
    pub(in crate::color::metrics) const NONE: Self = Self {
        glare: NO_EXTRA_READING,
        head_shadow: NO_EXTRA_READING,
        leak: NO_EXTRA_READING,
        dark_sky: NO_EXTRA_READING,
        unresolved: NO_EXTRA_READING,
        open_brilliance: NO_EXTRA_READING,
        other_brilliance: NO_EXTRA_READING,
        other_windowing: NO_EXTRA_READING,
        other_extinction: NO_EXTRA_READING,
        even_brightness: NO_EXTRA_READING,
        fading_brightness: NO_EXTRA_READING,
        table_brilliance: NO_EXTRA_READING,
        table_windowing: NO_EXTRA_READING,
        table_head_shadow: NO_EXTRA_READING,
        even_table_brightness: NO_EXTRA_READING,
        fading_table_brightness: NO_EXTRA_READING,
    };
}

/// What a pose is traced for.
#[derive(Clone, Copy)]
enum PoseAsk {
    /// The three stored curves.
    Curves,
    /// The three stored curves and the extras; `table` is the surface of the stone's table.
    Extras { table: Option<u16> },
}

/// The sky and head the three stored curves are read under: the rated standard.
///
/// With [`extra_pairs`] and [`comparison_pairs`] the one place that names the pairs of a sweep.
fn standard_pair() -> (Sky, Head) {
    (Sky::standard(), Head::soft(STANDARD_HEAD_DEG))
}

/// The even and the fading dome with the hard head of the comparison.
fn comparison_pairs() -> [(Sky, Head); 2] {
    let hard = comparison_head();
    [(Sky::even_dome(), hard), (Sky::fading_dome(), hard)]
}

/// The pairs the extras add after [`standard_pair`]: the standard dome without a head, the
/// other motion, then [`comparison_pairs`].
fn extra_pairs() -> [(Sky, Head); 4] {
    let [even, fading] = comparison_pairs();
    [
        (Sky::standard(), Head::none()),
        (Sky::other_motion(), Head::soft(STANDARD_HEAD_DEG)),
        even,
        fading,
    ]
}

/// The sinks of the table cells alone.
struct TableSinks {
    /// The surface of the table.
    facet: u16,
    /// The standard pair, then [`comparison_pairs`].
    budget: BudgetSink,
    areas: AppearanceSink,
}

impl TableSinks {
    fn new(eye: glam::Vec3, facet: u16) -> Self {
        let (sky, head) = standard_pair();
        let pairs = std::iter::once((sky.clone(), head)).chain(comparison_pairs());
        Self {
            facet,
            budget: BudgetSink::new(eye, pairs),
            areas: AppearanceSink::new(eye, sky, head),
        }
    }

    /// Brilliance, Windowing, head shadow and the two brightness figures of the table cells;
    /// `None` without a sample on the table.
    fn finish(self) -> Option<[f32; 5]> {
        let energy = self.budget.finish();
        let areas = self.areas.finish();
        let records = energy.records?;
        let [rated, even, fading] = records.as_slice() else {
            return None;
        };
        if (areas.on_stone, areas.counts.samples()) != (energy.on_stone, rated.samples) {
            return None;
        }
        Some([
            rated.brilliance_pct,
            areas.appearance?.window_pct,
            rated.head_shadow_pct,
            even.brightness_pct,
            fading.brightness_pct,
        ])
    }
}

/// The sinks the extras of one pose add to those of the curves.
struct ExtraSinks {
    /// The classes under the other motion.
    other: AppearanceSink,
    table: Option<TableSinks>,
}

impl ExtraSinks {
    fn new(eye: glam::Vec3, table: Option<u16>) -> Self {
        Self {
            other: AppearanceSink::new(eye, Sky::other_motion(), Head::soft(STANDARD_HEAD_DEG)),
            table: table.map(|facet| TableSinks::new(eye, facet)),
        }
    }

    /// The extras of a pose whose energy sums are `records` (the standard pair, then
    /// [`extra_pairs`]) over `on_stone` cells; `None` when a sink counted another face.
    fn finish(self, records: &[EnergyRecord], on_stone: u32) -> Option<PoseExtras> {
        let [rated, open, other, even, fading] = records else {
            return None;
        };
        let budget = rated.budget?;
        let motion = self.other.finish();
        if (motion.on_stone, motion.counts.samples()) != (on_stone, rated.samples) {
            return None;
        }
        let motion_face = motion.appearance?;
        let [
            table_brilliance,
            table_windowing,
            table_head_shadow,
            even_table_brightness,
            fading_table_brightness,
        ] = self
            .table
            .and_then(TableSinks::finish)
            .unwrap_or([NO_EXTRA_READING; 5]);
        Some(PoseExtras {
            glare: budget.glare_pct,
            head_shadow: budget.head_shadow_pct,
            leak: budget.leak_pct,
            dark_sky: budget.dark_sky_pct,
            unresolved: budget.unresolved_pct,
            open_brilliance: open.brilliance_pct,
            other_brilliance: other.brilliance_pct,
            other_windowing: motion_face.window_pct,
            other_extinction: motion_face.extinct_pct,
            even_brightness: even.brightness_pct,
            fading_brightness: fading.brightness_pct,
            table_brilliance,
            table_windowing,
            table_head_shadow,
            even_table_brightness,
            fading_table_brightness,
        })
    }
}

/// The sinks one pose of a sweep is traced into.
struct PoseSinks {
    budget: BudgetSink,
    areas: AppearanceSink,
    extras: Option<ExtraSinks>,
}

impl PoseSinks {
    /// Empty sinks of the view at `yaw` and `pitch` (radians).
    fn new(yaw: f32, pitch: f32, ask: PoseAsk) -> Self {
        // Subtracted from zero so that no component is a negative zero, as in a ledger.
        let eye = (DVec3::ZERO - PoseFrame::of(yaw, pitch).forward).as_vec3();
        let (sky, head) = standard_pair();
        let more = matches!(ask, PoseAsk::Extras { .. }).then(extra_pairs);
        let pairs = std::iter::once((sky.clone(), head)).chain(more.into_iter().flatten());
        Self {
            budget: BudgetSink::new(eye, pairs),
            areas: AppearanceSink::new(eye, sky, head),
            extras: match ask {
                PoseAsk::Curves => None,
                PoseAsk::Extras { table } => Some(ExtraSinks::new(eye, table)),
            },
        }
    }

    /// Brilliance, Extinction and Windowing of the pose, and its extras; no value without a
    /// sample, and none when the two sinks counted another face.
    fn finish(self) -> (PoseReading, PoseExtras) {
        let energy = self.budget.finish();
        let areas = self.areas.finish();
        let coverage = coverage_of(&energy);
        let records = energy.records.as_deref().unwrap_or_default();
        let values = records
            .first()
            .filter(|record| {
                (areas.on_stone, areas.counts.samples()) == (energy.on_stone, record.samples)
            })
            .zip(areas.appearance)
            .map(|(record, face)| [record.brilliance_pct, face.extinct_pct, face.window_pct]);
        let extras = self
            .extras
            .filter(|_| values.is_some())
            .and_then(|extras| extras.finish(records, energy.on_stone))
            .unwrap_or(PoseExtras::NONE);
        (Observation::new(values, coverage), extras)
    }
}

impl LedgerSink for PoseSinks {
    fn cell(
        &mut self,
        i: u16,
        j: u16,
        leaves: &[Leaf],
        paths: &[LeafPaths],
        facets: &[u16],
        unresolved: f32,
    ) {
        self.budget.cell(i, j, leaves, paths, facets, unresolved);
        self.areas.cell(i, j, leaves, paths, facets, unresolved);
        let Some(extras) = &mut self.extras else {
            return;
        };
        extras.other.cell(i, j, leaves, paths, facets, unresolved);
        // A cell's first facet entry is the surface its ray enters through.
        if let Some(table) = &mut extras.table
            && facets
                .first()
                .is_some_and(|&entry| path_facet(entry) == table.facet)
        {
            table.budget.cell(i, j, leaves, paths, facets, unresolved);
            table.areas.cell(i, j, leaves, paths, facets, unresolved);
        }
    }

    fn miss(&mut self, i: u16, j: u16) {
        // Only the curve sinks count cells; a miss changes nothing in the others.
        self.budget.miss(i, j);
        self.areas.miss(i, j);
    }
}

/// Traces the view at `yaw` and `pitch` (radians) into the sinks of `ask`; `Err` is the
/// reading of a pose that cannot be traced.
///
/// A stone without planes or without a solid has no geometry, and a pose whose angles are no
/// numbers is refused; neither is a reading of zero.
fn traced_sinks(
    prepared: Option<&PreparedEval<'_>>,
    yaw: f32,
    pitch: f32,
    ask: PoseAsk,
) -> Result<PoseSinks, PoseReading> {
    let Some(eval) = prepared else {
        return Err(Observation::unavailable(ObservationReason::NoGeometry, 0));
    };
    let without_value = |status| Observation::new(None, ObservationCoverage::new(status, 0, 0));
    if let Some(status) = refusal((yaw, pitch), FACE_GRID) {
        return Err(without_value(status));
    }
    let mut sinks = PoseSinks::new(yaw, pitch, ask);
    match trace_pose(eval, yaw, pitch, FACE_GRID, Some(1), &mut sinks) {
        Ok(()) => Ok(sinks),
        Err(error) => Err(without_value(status_of(error))),
    }
}

/// Traces the view at `yaw` and `pitch` (radians) on the calling thread and reads its three
/// percentages under the standard.
pub(super) fn rate_pose(prepared: Option<&PreparedEval<'_>>, yaw: f32, pitch: f32) -> PoseReading {
    traced_sinks(prepared, yaw, pitch, PoseAsk::Curves)
        .map_or_else(|refused| refused, |sinks| sinks.finish().0)
}

/// [`rate_pose`] that also reads the extras of the pose, the table cells being those entered
/// through the surface `table`.
pub(super) fn rate_pose_with_extras(
    prepared: Option<&PreparedEval<'_>>,
    yaw: f32,
    pitch: f32,
    table: Option<u16>,
) -> (PoseReading, PoseExtras) {
    traced_sinks(prepared, yaw, pitch, PoseAsk::Extras { table })
        .map_or_else(|refused| (refused, PoseExtras::NONE), PoseSinks::finish)
}
