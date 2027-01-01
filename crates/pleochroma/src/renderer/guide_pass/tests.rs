use super::*;
use crate::{
    geometry::{cuts::StandardGemCuts, tool::ToolPrimitive},
    optics::raytracer::Ray,
};

/// The prepass spawns no thread below the minimum pixel count per thread, never more
/// threads than rows or than requested, and one per minimum-size block above it.
#[test]
fn the_prepass_spawns_no_thread_for_a_small_image() {
    assert_eq!(scoped_thread_count(32, 64, 64 * 64 - 1), 1);
    assert_eq!(scoped_thread_count(32, 64, MIN_PIXELS_PER_THREAD), 1);
    assert_eq!(scoped_thread_count(32, 64, 2 * MIN_PIXELS_PER_THREAD), 2);
    assert_eq!(scoped_thread_count(0, 64, 100 * MIN_PIXELS_PER_THREAD), 1);
    assert_eq!(scoped_thread_count(32, 3, 100 * MIN_PIXELS_PER_THREAD), 3);
    assert_eq!(scoped_thread_count(4, 64, 100 * MIN_PIXELS_PER_THREAD), 4);
}

#[test]
fn generate_guide_buffers_is_correctly_sized_and_facet_bounded() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let guides = generate_guide_buffers(16, 12, &camera, &planes);

    assert_eq!(guides.depth.len(), 16 * 12);
    assert_eq!(guides.normal.len(), 16 * 12);
    assert_eq!(guides.facet_id.len(), 16 * 12);

    // Looking straight at a centred gem from a reasonable distance, the centre
    // pixel must hit *some* facet, and every recorded facet id must be a valid
    // index into `planes` (or the -1 "miss" sentinel).
    let centre = 6 * 16 + 8;
    assert!(
        guides.facet_id[centre] >= 0,
        "centre pixel should hit the gem"
    );
    for &id in &guides.facet_id {
        assert!(
            id == -1 || usize::try_from(id).is_ok_and(|index| index < planes.len()),
            "facet id {id} out of range for {} planes",
            planes.len()
        );
    }
}

#[test]
fn generate_guide_buffers_handles_zero_area_without_panicking() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.0, 0.0, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let guides = generate_guide_buffers(0, 0, &camera, &planes);
    assert_eq!(guides.depth.len(), 0);
    assert_eq!(guides.normal.len(), 0);
    assert_eq!(guides.facet_id.len(), 0);
}

#[test]
fn a_miss_pixel_gets_the_sentinel_depth_and_facet_id() {
    // A ray aimed far off the gem's silhouette misses every plane.
    let planes = StandardGemCuts::standard_round_brilliant();
    // Pull the camera far back and look at a corner of a tiny image so at least
    // the corner pixels miss.
    let camera = Camera::new(0.0, 1.5, 50.0, 5.0).expect("a fixed pose is a valid camera");
    let guides = generate_guide_buffers(4, 4, &camera, &planes);
    assert!(
        guides.facet_id.contains(&-1),
        "expected at least one miss pixel at this camera distance/fov"
    );
    for (i, &id) in guides.facet_id.iter().enumerate() {
        if id == -1 {
            assert_eq!(guides.depth[i].to_bits(), 1.0e6_f32.to_bits());
            assert_eq!(guides.normal[i], Vec3::ZERO);
        }
    }
}

#[test]
fn generate_guide_buffers_cancellable_matches_the_non_cancellable_version_when_never_cancelled() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let cancel = AtomicBool::new(false);

    let expected = generate_guide_buffers(16, 12, &camera, &planes);
    let actual = generate_guide_buffers_cancellable(16, 12, &camera, &planes, &cancel)
        .expect("an AtomicBool that's never set true must never yield a cancelled result");

    assert_eq!(actual.depth, expected.depth);
    assert_eq!(actual.facet_id, expected.facet_id);
}

/// Every output buffer of the cancellable path, normal and path signature included, equals the
/// non-cancellable one when the flag is never set.
#[test]
fn cancellable_matches_the_plain_pass_in_every_buffer() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let cancel = AtomicBool::new(false);

    let expected = generate_guide_buffers_with_index(16, 12, &camera, &planes, 2.42);
    let actual =
        generate_guide_buffers_cancellable_with_index(16, 12, &camera, &planes, 2.42, &cancel)
            .expect("an AtomicBool that's never set true must never yield a cancelled result");

    assert_eq!(actual.depth, expected.depth);
    assert_eq!(actual.normal, expected.normal);
    assert_eq!(actual.facet_id, expected.facet_id);
    assert_eq!(actual.path_sig, expected.path_sig);
    assert!(actual.path_sig.iter().any(|&sig| sig != 0));
}

/// With no planes there is no stone: every pixel carries the miss values, not the
/// intersection routine's sentinel hit (depth 1e30, facet 0).
#[test]
fn an_empty_plane_list_is_all_miss() {
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let guides = generate_guide_buffers_with_index(8, 6, &camera, &[], 2.42);
    let expected = GuideBuffers::miss(8, 6);
    assert_eq!(guides.depth, expected.depth);
    assert_eq!(guides.normal, expected.normal);
    assert_eq!(guides.facet_id, expected.facet_id);
    assert_eq!(guides.path_sig, expected.path_sig);
}

/// The single-thread path (the only one `wasm32` ever takes) must produce exactly
/// the buffers the threaded native path does, for thread counts that split the rows
/// unevenly and for one larger than the row count.
#[test]
fn single_thread_and_multi_thread_paths_produce_identical_guides() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let cancel = AtomicBool::new(false);
    let job = GuideJob {
        width: 21,
        height: 13,
        camera: &camera,
        planes: &planes,
        tools: PreparedTools::none(),
        n_d: 0.0,
        cancel: &cancel,
    };
    let single = generate_with_threads(job, 1).expect("never cancelled");
    assert!(
        single.facet_id.iter().any(|&id| id >= 0),
        "fixture must hit the gem somewhere"
    );
    let bits = |g: &GuideBuffers| -> Vec<u32> {
        g.depth
            .iter()
            .copied()
            .map(f32::to_bits)
            .chain(g.normal.iter().flat_map(|n| n.to_array().map(f32::to_bits)))
            .collect()
    };
    for threads in [2, 3, 7, 64] {
        let multi = generate_with_threads(job, threads).expect("never cancelled");
        assert_eq!(bits(&multi), bits(&single), "{threads} threads");
        assert_eq!(multi.facet_id, single.facet_id, "{threads} threads");
    }
}

/// Regenerating into a buffer that still holds another pose's (and another size's)
/// guides yields exactly the freshly allocated result.
#[test]
fn generating_into_a_reused_buffer_matches_a_fresh_allocation() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let cancel = AtomicBool::new(false);
    let old_camera = Camera::new(1.10, 0.20, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");

    let mut reused = generate_guide_buffers(24, 16, &old_camera, &planes);
    assert!(generate_guide_buffers_into(
        16,
        12,
        &camera,
        &planes,
        &cancel,
        &mut reused
    ));
    let fresh = generate_guide_buffers(16, 12, &camera, &planes);

    assert_eq!(reused.facet_id, fresh.facet_id);
    assert_eq!(reused.depth.len(), fresh.depth.len());
    for (a, b) in reused.depth.iter().zip(&fresh.depth) {
        assert_eq!(a.to_bits(), b.to_bits());
    }
    assert_eq!(reused.normal, fresh.normal);
}

#[test]
fn generate_guide_buffers_cancellable_returns_none_when_pre_cancelled() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let cancel = AtomicBool::new(true);

    let result = generate_guide_buffers_cancellable(64, 64, &camera, &planes, &cancel);
    assert!(
        result.is_none(),
        "a generation cancelled before it starts must not produce buffers"
    );
}

/// A flag raised between two rows stops the row worker at the next row boundary. The row
/// traced before keeps its exact values (every buffer, normal and path signature included); the
/// rows after it stay as they were, because no pixel of them is written.
#[test]
fn a_flag_raised_mid_run_leaves_the_later_rows_untouched() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let (width, height) = (16_u32, 12_u32);
    let reference = generate_guide_buffers_with_index(width, height, &camera, &planes, 2.42);
    let untouched = GuideBuffers::miss(width, height);
    let row = width as usize;
    assert!(
        reference.depth[row..] != untouched.depth[row..]
            && reference.normal[row..] != untouched.normal[row..]
            && reference.facet_id[row..] != untouched.facet_id[row..]
            && reference.path_sig[row..] != untouched.path_sig[row..],
        "fixture: the rows after the first must hold hits in every buffer"
    );

    let soa = build_plane_soa(&planes);
    let cancel = AtomicBool::new(false);
    let job = GuideJob {
        width,
        height,
        camera: &camera,
        planes: &planes,
        tools: PreparedTools::none(),
        n_d: 2.42,
        cancel: &cancel,
    };
    let mut out = untouched.clone();
    let (depth, depth_rest) = out.depth.split_at_mut(row);
    let (normal, normal_rest) = out.normal.split_at_mut(row);
    let (facet, facet_rest) = out.facet_id.split_at_mut(row);
    let (sig, sig_rest) = out.path_sig.split_at_mut(row);
    // The first row runs with the flag down, ...
    fill_rows(job, &soa, 0, depth, normal, facet, sig);
    // ... the flag goes up, and the worker is handed all the other rows.
    cancel.store(true, Ordering::Relaxed);
    fill_rows(job, &soa, 1, depth_rest, normal_rest, facet_rest, sig_rest);

    assert_eq!(out.depth[..row], reference.depth[..row]);
    assert_eq!(out.normal[..row], reference.normal[..row]);
    assert_eq!(out.facet_id[..row], reference.facet_id[..row]);
    assert_eq!(out.path_sig[..row], reference.path_sig[..row]);
    assert_eq!(out.depth[row..], untouched.depth[row..]);
    assert_eq!(out.normal[row..], untouched.normal[row..]);
    assert_eq!(out.facet_id[row..], untouched.facet_id[row..]);
    assert_eq!(out.path_sig[row..], untouched.path_sig[row..]);
}

#[test]
fn guide_buffers_with_no_tools_match_the_plane_only_entry_point_bit_for_bit() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let old = generate_guide_buffers(16, 12, &camera, &planes);
    let new = generate_guide_buffers_geom(16, 12, &camera, StoneGeometry::planes_only(&planes));
    assert_eq!(old.facet_id, new.facet_id);
    let bits = |b: &GuideBuffers| -> Vec<u32> { b.depth.iter().map(|d| d.to_bits()).collect() };
    assert_eq!(bits(&old), bits(&new));
}

/// Without an index (the plane-only entry points) the signature is all zeros, and the other
/// buffers match the indexed run bit for bit.
#[test]
fn without_an_index_the_signature_is_all_zeros_and_other_buffers_are_unchanged() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let plain = generate_guide_buffers(24, 16, &camera, &planes);
    assert_eq!(plain.path_sig, vec![0; 24 * 16]);
    let zero = generate_guide_buffers_with_index(24, 16, &camera, &planes, 0.0);
    assert_eq!(zero.path_sig, plain.path_sig);
    let indexed = generate_guide_buffers_with_index(24, 16, &camera, &planes, 2.417);
    assert_eq!(indexed.facet_id, plain.facet_id);
    assert_eq!(indexed.normal, plain.normal);
    for (a, b) in indexed.depth.iter().zip(&plain.depth) {
        assert_eq!(a.to_bits(), b.to_bits());
    }
}

/// A miss pixel carries signature 0 and every gem pixel a non-zero one.
#[test]
fn signature_is_zero_exactly_on_misses() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let guides = generate_guide_buffers_with_index(48, 32, &camera, &planes, 2.417);
    assert!(guides.facet_id.contains(&-1), "fixture needs a miss pixel");
    assert!(
        guides.facet_id.iter().any(|&id| id >= 0),
        "fixture needs a hit pixel"
    );
    for (i, &id) in guides.facet_id.iter().enumerate() {
        assert_eq!(guides.path_sig[i] == 0, id < 0, "pixel {i}, facet {id}");
    }
}

/// The signature, like the other buffers, does not depend on the thread count.
#[test]
fn signature_is_identical_for_one_two_and_eight_threads() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let cancel = AtomicBool::new(false);
    let job = GuideJob {
        width: 61,
        height: 37,
        camera: &camera,
        planes: &planes,
        tools: PreparedTools::none(),
        n_d: 2.417,
        cancel: &cancel,
    };
    let single = generate_with_threads(job, 1).expect("never cancelled");
    let distinct: std::collections::HashSet<u32> = single.path_sig.iter().copied().collect();
    assert!(
        distinct.len() > 4,
        "a brilliant seen at this pose must show several interior regions"
    );
    for threads in [2, 8] {
        let multi = generate_with_threads(job, threads).expect("never cancelled");
        assert_eq!(multi.path_sig, single.path_sig, "{threads} threads");
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn guide_rows_are_written_once_by_real_workers_across_the_split() {
    use crate::renderer::thread_audit::{Stage, WorkAudit};
    use std::sync::Arc;

    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).unwrap();
    let geometry = StoneGeometry::planes_only(&planes);
    for (width, height, max_workers) in [(63, 129, 1), (64, 128, 2), (65, 127, 2), (129, 129, 4)] {
        let run = |threads, cancel: &AtomicBool| {
            let mut out = GuideBuffers::miss(width, height);
            let complete = generate_guide_buffers_into_geom_threads(
                width,
                height,
                &camera,
                geometry,
                GuideRun {
                    n_d: 2.417,
                    threads,
                    cancel,
                },
                &mut out,
            );
            (complete, out)
        };
        let never = AtomicBool::new(false);
        let (complete, expected) = run(1, &never);
        assert!(complete);
        assert!(expected.path_sig.iter().any(|&signature| signature != 0));
        for threads in [1, 2, 4] {
            let workers = threads.min(max_workers);
            let (outcome, audit) =
                WorkAudit::capture(Stage::Guide, workers, None, || run(threads, &never));
            assert!(outcome.0);
            audit.assert_exact_partitions(height as usize, 1);
            let actual = outcome.1;
            assert_eq!(actual.depth, expected.depth);
            assert_eq!(actual.normal, expected.normal);
            assert_eq!(actual.facet_id, expected.facet_id);
            assert_eq!(actual.path_sig, expected.path_sig);
            if max_workers == 4 {
                let cancel = Arc::new(AtomicBool::new(false));
                let ((complete, _), audit) =
                    WorkAudit::capture(Stage::Guide, workers, Some(Arc::clone(&cancel)), || {
                        run(threads, &cancel)
                    });
                assert!(!complete);
                audit.assert_stopped_in_first_phase(height as usize);
            }
        }
    }
}

/// The refraction depends on the index, so the regions move when it does.
#[test]
fn signature_regions_change_with_the_index() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let diamond = generate_guide_buffers_with_index(64, 48, &camera, &planes, 2.417);
    let glass = generate_guide_buffers_with_index(64, 48, &camera, &planes, 1.52);
    assert_ne!(diamond.path_sig, glass.path_sig);
    assert_eq!(diamond.facet_id, glass.facet_id);
}

/// Reusing a buffer yields the fresh signature, including after a size change.
#[test]
fn signature_survives_buffer_reuse() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let cancel = AtomicBool::new(false);
    let old_camera = Camera::new(1.10, 0.20, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let mut reused = generate_guide_buffers_with_index(24, 16, &old_camera, &planes, 2.417);
    assert!(generate_guide_buffers_into_with_index(
        16,
        12,
        &camera,
        &planes,
        2.417,
        &cancel,
        &mut reused
    ));
    let fresh = generate_guide_buffers_with_index(16, 12, &camera, &planes, 2.417);
    assert_eq!(reused.path_sig, fresh.path_sig);
}

#[test]
fn guide_buffers_encode_tool_facet_ids_above_the_plane_count() {
    let planes = StandardGemCuts::standard_round_brilliant();
    // A groove across the table, seen from almost straight above.
    let tools = [ToolPrimitive::cylinder(
        Vec3::new(0.0, 0.44, 0.0),
        Vec3::X,
        0.3,
        2.0,
    )];
    let camera = Camera::new(0.0, 1.5, 4.0, 20.0).expect("a fixed pose is a valid camera");
    let guides = generate_guide_buffers_geom(
        24,
        24,
        &camera,
        StoneGeometry {
            planes: &planes,
            tools: &tools,
        },
    );
    let first_tool_id = i32::try_from(planes.len()).expect("the plane count fits i32");
    assert!(
        guides.facet_id.contains(&first_tool_id),
        "the groove floor must appear as tool facet {first_tool_id}"
    );
    assert!(guides.facet_id.iter().all(|&id| id <= first_tool_id));
}

/// The six planes of the cube with half-width 1: +X, -X, +Y (index 2), -Y (index 3), +Z, -Z.
fn unit_cube_soa() -> PlanesSoA32 {
    let planes: Vec<GpuFacetPlane> = [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ]
    .into_iter()
    .map(|axis| GpuFacetPlane::new(axis, -1.0))
    .collect();
    build_plane_soa(&planes)
}

#[test]
fn a_normal_incidence_ray_signs_its_entry_and_exit_facets() {
    let soa = unit_cube_soa();
    let ray = Ray {
        origin: Vec3::new(0.1, 5.0, 0.2),
        dir: Vec3::NEG_Y,
    };
    let first =
        intersect_stone_soa(ray, &soa, soa.len(), PreparedTools::none()).expect("the ray meets +Y");
    assert_eq!(first.facet_idx, 2);
    // Straight down: the ray enters +Y (2) and leaves through -Y (3) without a reflection.
    let expected = fnv_mix(fnv_mix(0x811c_9dc5, 2), 3 | SIG_EXIT_BIT).max(1);
    assert_eq!(
        path_signature(ray, &first, &soa, PreparedTools::none(), 1.76),
        expected
    );
    // No refraction without an index above 1: no signature.
    assert_eq!(
        path_signature(ray, &first, &soa, PreparedTools::none(), 1.0),
        0
    );
    assert_eq!(
        path_signature(ray, &first, &soa, PreparedTools::none(), f32::NAN),
        0
    );
}

#[test]
fn a_slanted_ray_with_a_total_reflection_signs_a_longer_chain() {
    let soa = unit_cube_soa();
    // Enters +Y near the +X edge at 45 degrees: the refracted ray meets +X at an angle beyond
    // the critical one and reflects before it leaves through -Y.
    let ray = Ray {
        origin: Vec3::new(-2.1, 4.0, 0.2),
        dir: Vec3::new(1.0, -1.0, 0.0).normalize(),
    };
    let first =
        intersect_stone_soa(ray, &soa, soa.len(), PreparedTools::none()).expect("the ray meets +Y");
    assert_eq!(first.facet_idx, 2);
    let exit_only = fnv_mix(fnv_mix(0x811c_9dc5, 2), 3 | SIG_EXIT_BIT).max(1);
    let signature = path_signature(ray, &first, &soa, PreparedTools::none(), 1.76);
    assert_ne!(signature, 0);
    assert_ne!(
        signature, exit_only,
        "the reflection at +X changes the chain"
    );
}
