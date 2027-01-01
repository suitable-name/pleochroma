//! The detached zones of a refinement run through `refine_zone_geometry`.

use std::sync::atomic::AtomicBool;

use glam::DVec3;
use pleochroma::optics::zoning::{Zone, ZoneShape};

use super::{
    RefineOptions, ZoneEdit, ZoneLocks, ZoneParameter, apply_with_locks, refine_zone_geometry,
};
use crate::rough_plan::colour_fit::{
    forward::SurfaceMap,
    solve::{FitConfig, FitInputs},
    test_timing::{RigScene, bicolour, smooth_truth, synthetic_photos},
};

/// The result of `refine_zone_geometry` names the zone whose boundary has left the mesh,
/// and only it. The stone has a bicolor boundary at x = 0 (zone 1, free) and a second half space
/// at x = 50 mm, far outside the 10 mm cube (zone 2, locked so that it stays there). The photos
/// are those of this very geometry, so the refinement starts at its optimum; the number of
/// evaluations is not asserted (only the offset of zone 2 is locked, so its other parameters
/// stay free). The list is filled by the line in
/// `refine_zone_geometry` that runs the surface check on the refined geometry: without it the
/// result lists nothing and this test fails.
#[test]
fn the_refinement_result_names_the_zone_that_is_off_the_mesh_and_only_it() {
    let scene = RigScene::new(8, 32, 1);
    let surfaces = SurfaceMap::polished();
    let mut zoned = bicolour(0.0);
    let absorption = zoned.zones[0].absorption.clone();
    zoned.zones.push(Zone {
        shape: ZoneShape::HalfSpace {
            normal: DVec3::X,
            offset: 50.0,
        },
        absorption,
    });
    let records = scene.trace(&surfaces, Some(&zoned));
    let photos = synthetic_photos(&records, &*smooth_truth(3));
    let (_, locks) = apply_with_locks(
        &zoned,
        &ZoneLocks::new(),
        &ZoneEdit::Lock {
            zone: 2,
            parameter: ZoneParameter::Offset,
        },
    )
    .expect("a lock");
    let config = FitConfig {
        seeds: 2,
        stage1_iterations: 6,
        finalists: 1,
        threads: 1,
        mc_variance_scale: 0.0,
        ..FitConfig::default()
    };
    let inputs = FitInputs {
        forward: scene.input(&surfaces, None),
        observed: &photos,
        config: &config,
        surfaces_for_roughness: None,
    };
    let result = refine_zone_geometry(
        &inputs,
        &zoned,
        &locks,
        &RefineOptions::default(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .expect("the refinement runs");
    assert_eq!(result.detached_zones, [2], "only the zone at 50 mm is off");
}
