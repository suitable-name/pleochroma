//! The checked stone of a finalist: the one place that decides whether it can be measured.

use super::SensedStone;
use crate::{
    design::{AlignedMasts, SolveMismatch},
    explore::types::GatedStone,
};
use glam::DVec3;
use pleochroma::geometry::{
    GpuFacetPlane, StandardGemCuts, cuts::AscPlaneError, plane::FacetPlaneError,
};

/// Why a solved stone cannot be measured, on this computer or on a render server. The first fault
/// is named, in this order.
#[derive(Debug)]
pub enum StoneFault {
    /// The masts do not match the tiers.
    Mismatch(SolveMismatch),
    /// The cutting schedule of the solve has no representable planes (a non-finite mast, say).
    /// The plane builder alone would drop every facet plane of such a schedule and leave the
    /// preform.
    Schedule(AscPlaneError),
    /// Solved plane `index` is one the tracer refuses (a zero or non-finite normal or offset).
    Plane {
        /// Index of the first refused plane.
        index: usize,
        /// Why it was refused.
        error: FacetPlaneError,
    },
}

impl std::fmt::Display for StoneFault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Mismatch(mismatch) => write!(f, "{mismatch}"),
            Self::Plane { index, error } => write!(f, "plane {index} is refused: {error}"),
            Self::Schedule(error) => write!(f, "the cutting instructions are refused: {error}"),
        }
    }
}

/// The solved half-spaces as tracer planes, all or none: the first refused plane is the error.
pub(super) fn checked_planes(flat: &[(DVec3, f64)]) -> Result<Vec<GpuFacetPlane>, StoneFault> {
    flat.iter()
        .enumerate()
        .map(|(index, &(normal, offset))| {
            GpuFacetPlane::try_new(normal.as_vec3(), pleochroma::cast::f64_to_f32(-offset))
                .map_err(|error| StoneFault::Plane { index, error })
        })
        .collect()
}

impl SensedStone {
    /// The stone of a gated finalist, checked: the one the local scorer measures and the one a
    /// render server is sent.
    ///
    /// # Errors
    ///
    /// The [`StoneFault`] of a stone that cannot be measured.
    pub fn of_gated(stone: &GatedStone) -> Result<Self, StoneFault> {
        let masts =
            AlignedMasts::try_new(&stone.design, &stone.solved).map_err(StoneFault::Mismatch)?;
        // The checked entry first: the unchecked plane builder turns a refused schedule into a
        // stone with no facets, which would be measured as a bare preform.
        StandardGemCuts::try_from_asc_schedule(
            &stone.design.to_asc_schedule_from_solved(&stone.solved),
        )
        .map_err(StoneFault::Schedule)?;
        let flat = stone.design.planes_from_aligned(&masts);
        let planes = checked_planes(&flat)?;
        Ok(Self {
            tools: stone.design.tools_for_scoring(&flat),
            finishes: stone
                .design
                .facet_finishes_from_solved(&stone.solved, &planes),
            planes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{SensedStone, StoneFault, checked_planes};
    use crate::explore::tests::gated_brilliant;
    use glam::DVec3;
    use pleochroma::geometry::plane::FacetPlaneError;

    #[test]
    fn a_stone_is_checked_in_one_order_and_the_first_fault_is_named() {
        let stone = gated_brilliant();
        let sensed = SensedStone::of_gated(&stone).expect("a sound stone");
        let flat = stone.design.planes_from_solved(&stone.solved);
        let unchecked = SensedStone::of(&stone.design, &stone.solved, &flat);
        assert_eq!(sensed.finished().geometry().planes.len(), flat.len());
        assert_eq!(sensed.planes, unchecked.planes);
        assert_eq!(sensed.tools, unchecked.tools);
        assert_eq!(sensed.finishes, unchecked.finishes);

        let mut short = gated_brilliant();
        short.solved.pop();
        assert!(matches!(
            SensedStone::of_gated(&short),
            Err(StoneFault::Mismatch(_))
        ));

        let mut broken = gated_brilliant();
        broken.solved[0].mast = f64::NAN;
        let Err(schedule) = SensedStone::of_gated(&broken) else {
            panic!("a mast that is not a number is refused");
        };
        assert!(matches!(schedule, StoneFault::Schedule(_)), "{schedule:?}");
        assert!(
            schedule
                .to_string()
                .starts_with("the cutting instructions are refused: ")
        );

        broken.solved.pop();
        assert!(matches!(
            SensedStone::of_gated(&broken),
            Err(StoneFault::Mismatch(_))
        ));

        let plane = StoneFault::Plane {
            index: 3,
            error: FacetPlaneError::ZeroNormal,
        };
        assert!(plane.to_string().starts_with("plane 3 is refused: "));
    }

    #[test]
    fn the_plane_conversion_names_the_first_refused_plane() {
        let good = (DVec3::Y, 0.5);
        assert_eq!(
            checked_planes(&[good, good])
                .map(|planes| planes.len())
                .ok(),
            Some(2)
        );
        assert!(matches!(
            checked_planes(&[good, (DVec3::ZERO, 1.0)]),
            Err(StoneFault::Plane {
                index: 1,
                error: FacetPlaneError::ZeroNormal
            })
        ));
        assert!(matches!(
            checked_planes(&[(DVec3::Y, f64::NAN)]),
            Err(StoneFault::Plane {
                index: 0,
                error: FacetPlaneError::NonFinite
            })
        ));
        assert!(matches!(checked_planes(&[]), Ok(planes) if planes.is_empty()));
    }
}
