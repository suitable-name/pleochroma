//! A stepped sweep of the axes a video plays.

use super::{
    AxisProfile, FinishedStone, GemMaterial, PROFILE_AZIMUTHS_DEG, SweepProgress, WorkerSpawnError,
    evaluate_azimuths_profiles_stepped,
};

/// A selected axis could not be swept.
#[derive(Debug)]
pub enum TiltAxisSelectionError {
    /// An axis index outside the standard azimuths.
    InvalidAxis(usize),
    /// A worker could not start.
    Worker(WorkerSpawnError),
}

impl std::fmt::Display for TiltAxisSelectionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidAxis(axis) => write!(formatter, "No standard tilt axis {axis}"),
            Self::Worker(error) => std::fmt::Display::fmt(error, formatter),
        }
    }
}

impl std::error::Error for TiltAxisSelectionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidAxis(_) => None,
            Self::Worker(error) => Some(error),
        }
    }
}

/// Sweeps only the selected standard axes at full resolution, with facet finishes and extras.
/// Returns profiles in request order, including duplicates. An empty selection does no work.
///
/// Progress uses the original axis indices. The first selected axis reports the shared pole;
/// duplicate axes add no evaluations. Returning `false` from `step` stops the sweep and returns
/// `None`, using the same batching and worker cap as the stepped sweep of all axes.
///
/// # Errors
/// Returns an error before sweeping if any index is outside [`PROFILE_AZIMUTHS_DEG`],
/// or if a worker cannot start.
pub fn evaluate_selected_axes_profiles_stepped_finished_threaded(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    axes: &[usize],
    max_threads: Option<usize>,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Result<Option<Vec<AxisProfile>>, TiltAxisSelectionError> {
    const UNASSIGNED: usize = PROFILE_AZIMUTHS_DEG.len();
    if axes.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let mut slots = [UNASSIGNED; PROFILE_AZIMUTHS_DEG.len()];
    let mut unique = [0; PROFILE_AZIMUTHS_DEG.len()];
    let mut azimuths = [0.0; PROFILE_AZIMUTHS_DEG.len()];
    let mut count = 0;
    for &axis in axes {
        let slot = slots.get_mut(axis).ok_or(TiltAxisSelectionError::InvalidAxis(axis))?;
        if *slot == UNASSIGNED {
            *slot = count;
            unique[count] = axis;
            azimuths[count] = PROFILE_AZIMUTHS_DEG[axis];
            count += 1;
        }
    }

    let swept = evaluate_azimuths_profiles_stepped(
        stone,
        material,
        &azimuths[..count],
        max_threads,
        &mut |progress| step(SweepProgress { axis: unique[progress.axis], ..progress }),
    )
    .map_err(TiltAxisSelectionError::Worker)?;
    Ok(swept.map(|profiles| {
        if count == axes.len() {
            profiles
        } else {
            axes.iter()
                .map(|&axis| profiles[slots[axis]].clone())
                .collect()
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        color::metrics::{evaluate_all_axes_profiles_stepped_finished_threaded, ledger::test_stones::shallow_roof},
        geometry::tool::StoneGeometry,
        optics::raytracer::FacetFinish,
    };

    const POSES_PER_AXIS: usize = 181;

    fn profile_bits(profile: &AxisProfile) -> Vec<u32> {
        let extras = profile.extras.as_ref().expect("a full axis has extras");
        [
            &profile.brilliance,
            &profile.extinction,
            &profile.windowing,
            &extras.glare_pct,
            &extras.head_shadow_pct,
            &extras.leak_pct,
            &extras.dark_sky_pct,
            &extras.unresolved_pct,
            &extras.open_brilliance_pct,
            &extras.other_brilliance_pct,
            &extras.other_windowing_pct,
            &extras.other_extinction_pct,
            &extras.even_brightness_pct,
            &extras.fading_brightness_pct,
            &extras.table_brilliance_pct,
            &extras.table_windowing_pct,
            &extras.table_head_shadow_pct,
            &extras.even_table_brightness_pct,
            &extras.fading_table_brightness_pct,
        ]
        .into_iter()
        .flatten()
        .map(|value| value.to_bits())
        .collect()
    }

    #[test]
    fn a_reordered_subset_matches_every_bit_and_only_steps_its_unique_poses() {
        let planes = shallow_roof(40.0);
        let finishes = [FacetFinish::Polished, FacetFinish::Frosted];
        let stone = FinishedStone::new(StoneGeometry::planes_only(&planes), &finishes);
        let material = GemMaterial::diamond();
        let all = evaluate_all_axes_profiles_stepped_finished_threaded(
            stone, &material, Some(2), &mut |_| true,
        )
        .expect("full sweep starts")
        .expect("full sweep finishes");
        let axes = [3, 0, 3];
        let mut steps = Vec::new();
        let subset = evaluate_selected_axes_profiles_stepped_finished_threaded(
            stone, &material, &axes, Some(2), &mut |progress| {
                steps.push(progress);
                true
            },
        )
        .expect("subset starts")
        .expect("subset finishes");

        assert_eq!(subset.len(), axes.len());
        assert_ne!(profile_bits(&all[3]), profile_bits(&all[0]), "use distinguishable axes");
        for (profile, axis) in subset.iter().zip(axes) {
            assert!(profile.measured && all[axis].measured);
            assert_eq!(profile_bits(profile), profile_bits(&all[axis]), "axis {axis}");
        }

        let total = 2 * POSES_PER_AXIS - 1;
        assert_eq!(steps.len(), total);
        for (done, progress) in steps.into_iter().enumerate() {
            let axis = if done < POSES_PER_AXIS { 3 } else { 0 };
            assert_eq!(progress, SweepProgress { axis, done, total });
        }
    }

    #[test]
    fn an_invalid_or_empty_selection_never_steps() {
        let stone = FinishedStone::polished(StoneGeometry::planes_only(&[]));
        let material = GemMaterial::diamond();
        let mut never = |_| panic!("no pose may be admitted");
        let empty = evaluate_selected_axes_profiles_stepped_finished_threaded(
            stone, &material, &[], Some(1), &mut never,
        );
        assert!(empty.expect("valid selection").expect("no cancellation").is_empty());
        let invalid = evaluate_selected_axes_profiles_stepped_finished_threaded(
            stone, &material, &[0, 4], Some(1), &mut never,
        );
        assert!(matches!(invalid, Err(TiltAxisSelectionError::InvalidAxis(4))));
    }

    #[test]
    fn a_subset_stops_at_the_first_refused_pose_without_returning_partial_curves() {
        let planes = shallow_roof(40.0);
        let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
        let material = GemMaterial::diamond();
        let mut steps = Vec::new();
        let result = evaluate_selected_axes_profiles_stepped_finished_threaded(
            stone, &material, &[2, 1], Some(2), &mut |progress| {
                steps.push(progress);
                progress.axis == 2
            },
        );
        assert!(result.expect("the sweep starts").is_none());
        assert_eq!(steps.len(), POSES_PER_AXIS + 1);
        assert_eq!(steps[POSES_PER_AXIS], SweepProgress {
            axis: 1,
            done: POSES_PER_AXIS,
            total: 2 * POSES_PER_AXIS - 1,
        });
    }
}
