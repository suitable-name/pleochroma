//! The sweep of all axes, which reads the extras of every pose beside its three stored curves.

use super::{
    super::{finished::FinishedStone, prepared::PreparedEval, profile::EVALUATIONS_PER_AXIS},
    PoseRater, PoseReading, UNSAMPLED, WorkerSpawnError, assemble_axes, evaluate_axes, gate_chunk,
    pose_sinks::{PoseExtras, rate_pose_with_extras, table_facet},
    resolve_threads, run_poses, sweep_poses,
};
use crate::{geometry::tool::StoneGeometry, optics::materials::GemMaterial};

/// One pose of a sweep of all axes.
#[derive(Debug, Clone, Copy)]
pub(in crate::color::metrics) struct RatedPose {
    pub(in crate::color::metrics) reading: PoseReading,
    pub(in crate::color::metrics) extras: PoseExtras,
}

/// Rates poses with their extras, on the prepared stone `prepared` whose table is the surface
/// `table`.
#[derive(Clone, Copy)]
pub(in crate::color::metrics) struct ExtrasRater<'p, 'a> {
    pub(in crate::color::metrics) prepared: Option<&'p PreparedEval<'a>>,
    pub(in crate::color::metrics) table: Option<u16>,
}

impl PoseRater for ExtrasRater<'_, '_> {
    type Rated = RatedPose;

    fn rate(&self, yaw: f32, pitch: f32) -> RatedPose {
        let (reading, extras) = rate_pose_with_extras(self.prepared, yaw, pitch, self.table);
        RatedPose { reading, extras }
    }

    fn unsampled(&self) -> RatedPose {
        RatedPose {
            reading: UNSAMPLED,
            extras: PoseExtras::NONE,
        }
    }
}

/// The surface number of the table of `stone`. A table an entry cannot name is none: the
/// trace itself refuses such a stone.
pub(in crate::color::metrics) fn table_surface(stone: StoneGeometry<'_>) -> Option<u16> {
    table_facet(stone).and_then(|facet| u16::try_from(facet).ok())
}

/// [`super::sweep_axes`] with the extras of every pose.
pub(in crate::color::metrics) fn sweep_axes_with_extras(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    azimuths_deg: &[f32],
    max_threads: Option<usize>,
) -> Vec<[RatedPose; EVALUATIONS_PER_AXIS]> {
    let table = table_surface(stone.geometry());
    let prepared = PreparedEval::new_finished(stone, material);
    let rater = ExtrasRater {
        prepared: prepared.as_ref(),
        table,
    };
    assemble_axes(&run_poses(
        rater,
        &sweep_poses(azimuths_deg),
        resolve_threads(max_threads),
    ))
}

/// [`super::sweep_axes_gated`] with the extras of every pose; `None` when the gate stopped
/// the sweep.
pub(in crate::color::metrics) fn sweep_axes_gated_with_extras(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    azimuths_deg: &[f32],
    max_threads: Option<usize>,
    gate: &mut dyn FnMut(usize) -> bool,
) -> Result<Option<Vec<[RatedPose; EVALUATIONS_PER_AXIS]>>, WorkerSpawnError> {
    let table = table_surface(stone.geometry());
    let prepared = PreparedEval::new_finished(stone, material);
    let threads = resolve_threads(max_threads);
    let rater = ExtrasRater {
        prepared: prepared.as_ref(),
        table,
    };
    evaluate_axes(rater, azimuths_deg, threads, gate_chunk(threads), gate)
}
