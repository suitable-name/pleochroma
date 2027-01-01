//! What the planner knows about the design of a planned stone: where it sits in the planner's
//! caliper frame and how wide it is, combined from the design's solved mesh and placement.
//!
//! The numbers a stone's piece of rough (`pleochroma_cut_core::rough_plan::stone_preform_planes`)
//! and its color need to move into the design's own frame and to be shown at the stone's real
//! size. This module holds the pure combination; a front end keeps its own design meshes and
//! registers them where its actions run on the UI thread.

use super::design_mesh::DesignMesh;
use crate::rough_planner::hand_off::DesignInfo;
use pleochroma_cut_core::rough_plan::DesignPlacement;

/// Whether `width` can be a design's width: finite and positive.
const fn is_width(width: f64) -> bool {
    width.is_finite() && width > 0.0
}

/// The placement and the width of a design from its solved mesh and placement.
///
/// `None` when the mesh's caliper width is not finite and positive.
#[must_use]
pub fn design_info_of(mesh: &DesignMesh, placement: DesignPlacement) -> Option<DesignInfo> {
    let width_units = mesh.caliper_width();
    is_width(width_units).then_some(DesignInfo {
        placement,
        width_units,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_finite_positive_number_is_a_width() {
        assert!(is_width(2.5));
        assert!(!is_width(0.0));
        assert!(!is_width(-1.0));
        assert!(!is_width(f64::NAN));
        assert!(!is_width(f64::INFINITY));
    }

    #[test]
    fn a_mesh_without_width_gives_no_design_info() {
        let placement = DesignPlacement {
            width_dir: [1.0, 0.0],
            centre_units: [0.0; 3],
        };
        assert!(design_info_of(&DesignMesh { facets: Vec::new() }, placement).is_none());
    }
}
