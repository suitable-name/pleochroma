use super::{
    GpuFacetPlane, PLANE_REPUBLISH_EPSILON, cache_accepts, frame_files_masts, frame_is_superseded,
    planes_equal_within, store_solved,
};
use glam::Vec3;
use std::sync::{Arc, Mutex};

/// The cache never moves backwards: a late frame of generation 8 must not overwrite the masts a
/// finish-only edit re-stamped to generation 9, while a newer or equal generation is filed.
#[test]
fn a_late_frame_never_moves_the_cache_generation_backwards() {
    assert!(cache_accepts(None, 0));
    assert!(cache_accepts(Some(8), 9));
    assert!(cache_accepts(Some(9), 9));
    assert!(!cache_accepts(Some(9), 8));

    let cache = Arc::new(Mutex::new(Some((9_u64, Vec::new()))));
    let stamp = || {
        cache
            .lock()
            .expect("the cache locks")
            .as_ref()
            .map(|(generation, _)| *generation)
    };
    store_solved(true, 8, Vec::new(), &cache);
    assert_eq!(stamp(), Some(9));
    store_solved(true, 10, Vec::new(), &cache);
    assert_eq!(stamp(), Some(10));
}

/// A few dozen planes with unit normals spread over yaw/pitch angles.
fn sample_planes() -> Vec<GpuFacetPlane> {
    let mut planes = Vec::new();
    for yaw_step in 0..8_u8 {
        for pitch_step in 0..6_u8 {
            let yaw = f32::from(yaw_step) * 0.7;
            let pitch = f32::from(pitch_step).mul_add(0.4, -1.0);
            let normal = Vec3::new(
                pitch.cos() * yaw.cos(),
                pitch.sin(),
                pitch.cos() * yaw.sin(),
            );
            planes.push(GpuFacetPlane::new(normal, -0.5));
        }
    }
    planes
}

#[test]
fn identical_planes_are_equal() {
    let planes = sample_planes();
    assert!(planes_equal_within(
        &planes,
        &planes.clone(),
        PLANE_REPUBLISH_EPSILON
    ));
}

#[test]
fn a_one_ulp_normal_difference_does_not_republish() {
    let planes = sample_planes();
    let mut perturbed = planes.clone();
    perturbed[3].normal[1] = f32::from_bits(perturbed[3].normal[1].to_bits() + 1);
    assert!(planes_equal_within(
        &planes,
        &perturbed,
        PLANE_REPUBLISH_EPSILON
    ));
}

#[test]
fn a_real_geometry_change_republishes() {
    let planes = sample_planes();
    let mut changed = planes.clone();
    changed[3].normal[1] += 0.01;
    assert!(!planes_equal_within(
        &planes,
        &changed,
        PLANE_REPUBLISH_EPSILON
    ));
}

#[test]
fn different_plane_counts_never_match() {
    let planes = sample_planes();
    assert!(!planes_equal_within(
        &planes,
        &planes[..planes.len() - 1],
        PLANE_REPUBLISH_EPSILON
    ));
}

/// Re-normalising a published plane through `GpuFacetPlane::new` moves a normal by one ULP
/// at most, which the republish tolerance must absorb (twice, since the wobble has period 2).
#[test]
fn gpu_facet_plane_new_round_trip_stays_within_epsilon() {
    let planes = sample_planes();
    let once: Vec<GpuFacetPlane> = planes
        .iter()
        .map(|p| GpuFacetPlane::new(Vec3::from(p.normal), p.d))
        .collect();
    let twice: Vec<GpuFacetPlane> = once
        .iter()
        .map(|p| GpuFacetPlane::new(Vec3::from(p.normal), p.d))
        .collect();
    assert!(planes_equal_within(&planes, &once, PLANE_REPUBLISH_EPSILON));
    assert!(planes_equal_within(
        &planes,
        &twice,
        PLANE_REPUBLISH_EPSILON
    ));
}

#[test]
fn a_camera_follow_frame_behind_the_cache_watermark_is_never_superseded() {
    assert!(!frame_is_superseded(false, 3, 9));
}

#[test]
fn a_planned_frame_behind_the_cache_watermark_is_superseded() {
    assert!(frame_is_superseded(true, 3, 9));
}

#[test]
fn a_planned_frame_at_or_past_the_watermark_is_not_superseded() {
    assert!(!frame_is_superseded(true, 9, 9));
    assert!(!frame_is_superseded(true, 10, 9));
}

/// Masts are filed only from planned frames that are not behind the watermark. A
/// camera-follow frame repeats the worker's last masts under a generation they may not
/// describe (after an unsolvable plan).
#[test]
fn only_a_current_planned_frame_files_its_masts() {
    assert!(frame_files_masts(true, false));
    assert!(!frame_files_masts(true, true), "behind the watermark");
    assert!(!frame_files_masts(false, false), "a camera-follow frame");
    assert!(!frame_files_masts(false, true));
}
