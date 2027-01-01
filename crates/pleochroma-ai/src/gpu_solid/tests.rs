//! Opt-in GPU fixtures. Do not run without an explicitly authorized CUDA host.
use super::*;
use pleochroma::geometry::stone_metrics::{
    build_solid_mesh_and_measure_with_vertices, build_solid_mesh_geom, feasible_plane_triples,
    mesh_volume,
};

fn box_planes(scale: f64) -> Vec<(DVec3, f64)> {
    [
        DVec3::X,
        DVec3::NEG_X,
        DVec3::Y,
        DVec3::NEG_Y,
        DVec3::Z,
        DVec3::NEG_Z,
    ]
    .map(|n| (n, scale))
    .to_vec()
}

#[test]
#[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
fn cancelling_a_solid_tile_does_not_cache_a_result_or_latch_fatal_health() {
    let flag = Arc::new(AtomicBool::new(false));
    let solid = GpuSolid::new_cuda_scoped(0, Arc::clone(&flag)).unwrap();
    let planes = box_planes(1.0);

    let polls = std::cell::Cell::new(0);
    let cancelled = || {
        polls.set(polls.get() + 1);
        // The small box uses one tile. The fifth poll runs after its readback.
        polls.get() >= 5
    };
    let interrupted = solid.width_inner(&planes, &cancelled);
    assert!(matches!(solid.latch(interrupted), Err(reason) if reason == ENUMERATION_CANCELLED));
    assert!(solid.widths.lock().unwrap().is_empty());
    assert!(solid.build_widths.lock().unwrap().is_empty());
    assert!(solid.check().is_ok());

    let width = solid
        .measure_width(&planes)
        .unwrap()
        .expect("complete width");
    close(width, 2.0);
    assert_eq!(solid.diagnostics().cuda_arrangements, 1);
    flag.store(true, Ordering::Relaxed);
    assert!(matches!(solid.measure_width(&planes), Err(reason) if reason == ENUMERATION_CANCELLED));
    assert!(
        matches!(solid.build_and_measure(&planes, &[]), Err(reason) if reason == ENUMERATION_CANCELLED)
    );
    assert!(
        matches!(solid.feasible_plane_triples(&planes, 1.0), Err(reason) if reason == ENUMERATION_CANCELLED)
    );
    assert!(solid.check().is_ok());
    assert_eq!(solid.diagnostics().cuda_failures, 0);

    let failure = solid.latch::<()>(Err("injected CUDA driver failure".into()));
    assert!(failure.is_err());
    assert_eq!(solid.check().unwrap_err(), "injected CUDA driver failure");
}

fn close(a: f64, b: f64) {
    assert!(
        (a - b).abs() <= 2e-12 * a.abs().max(b.abs()).max(f64::MIN_POSITIVE),
        "{a} != {b}"
    );
}

fn check_planar(gpu: &GpuSolid, planes: &[(DVec3, f64)]) {
    let actual = gpu.build_and_measure(planes, &[]).expect("GPU arrangement");
    let (expected, measured) = build_solid_mesh_and_measure_with_vertices(planes);
    match (actual.status, expected) {
        (SolidStatus::Closed(a), SolidStatus::Closed(b)) => {
            assert_eq!(a.facet_id, b.facet_id);
            assert_eq!(a.indices, b.indices);
            assert_eq!(a.rings.len(), b.rings.len());
            assert_eq!(a.positions.len(), b.positions.len());
            for (a, b) in a.positions.iter().zip(&b.positions) {
                let error = (*a - *b).abs().max_element();
                assert!(error <= 2e-12 * a.abs().max_element().max(1e-30));
            }
            let (expected, vertices) = measured.expect("CPU metrics");
            let got = actual.metrics.expect("GPU metrics");
            close(got.volume, expected.volume);
            close(got.width_axis, expected.width_axis);
            close(got.length_axis, expected.length_axis);
            close(got.total_height, expected.total_height);
            close(got.width_caliper, expected.width_caliper);
            close(got.length_caliper, expected.length_caliper);
            assert_eq!(got.vertex_count, expected.vertex_count);
            assert_eq!(actual.vertices.len(), vertices.len());
            for (a, b) in actual.vertices.iter().zip(vertices) {
                assert!((*a - b).abs().max_element() <= 2e-12 * a.abs().max_element().max(1e-30));
            }
        }
        (SolidStatus::Unbounded { escaping: a }, SolidStatus::Unbounded { escaping: b }) => {
            assert_eq!(a, b)
        }
        (
            SolidStatus::Degenerate {
                vertex_count: a,
                volume: va,
            },
            SolidStatus::Degenerate {
                vertex_count: b,
                volume: vb,
            },
        ) => {
            assert_eq!(a, b);
            assert_eq!(va, vb);
        }
        (a, b) => panic!("GPU/CPU status mismatch: {a:?}, {b:?}"),
    }
}

#[test]
#[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
fn scaled_unbounded_near_boundary_dedup_and_degenerate_parity() {
    let gpu = GpuSolid::new_cuda(0).expect("CUDA device");
    for scale in [2.0_f64.powi(-40), 1.0, 2.0_f64.powi(40)] {
        check_planar(&gpu, &box_planes(scale));
    }
    let mut planes = box_planes(1.0);
    planes.pop();
    check_planar(&gpu, &planes);
    let mut planes = box_planes(1.0);
    let normal = DVec3::new(1.0, 0.002, 0.0).normalize();
    planes.push((normal, 1.0 - 1e-5));
    check_planar(&gpu, &planes);
    planes.extend([
        planes[0],
        planes[0],
        (DVec3::new(1.0, 1e-8, 0.0).normalize(), 1.0),
    ]);
    check_planar(&gpu, &planes);
    let mut flat = box_planes(1.0);
    flat[2].1 = 0.0;
    flat[3].1 = 0.0;
    check_planar(&gpu, &flat);
    gpu.check().expect("no native failures");
}

#[test]
#[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
fn parallel_planes_closer_than_the_face_tolerance_own_one_face() {
    let gpu = GpuSolid::new_cuda(0).expect("CUDA device");
    let permutations = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    let offsets = [1.000030, 1.000000, 1.000015];
    for scale in [2.0_f64.powi(-20), 1.0, 2.0_f64.powi(20)] {
        for permutation in permutations {
            let mut planes: Vec<_> = permutation
                .into_iter()
                .map(|index| (DVec3::X, offsets[index] * scale))
                .collect();
            planes.extend(box_planes(scale).into_iter().skip(1));
            let binding = permutation.iter().position(|&i| i == 1).unwrap();
            let built = gpu
                .build_and_measure(&planes, &[])
                .expect("GPU arrangement");
            let SolidStatus::Closed(mesh) = built.status else {
                panic!("expected closed cube");
            };
            assert_eq!(mesh.rings.len(), 6);
            assert_eq!(mesh.rings.iter().filter(|(facet, _)| *facet < 3).count(), 1);
            assert!(mesh.rings.iter().any(|(facet, _)| *facet == binding));
            assert_cube_edges_closed(&mesh);
            let metrics = built.metrics.expect("GPU metrics");
            close(metrics.volume, 8.0 * scale.powi(3));
            close(metrics.width_axis, 2.0 * scale);
            close(metrics.length_axis, 2.0 * scale);
            close(metrics.total_height, 2.0 * scale);
        }
    }
    gpu.check().expect("no native failures");
}

#[test]
#[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
fn two_plane_owner_keeps_existing_geometry_parity() {
    let gpu = GpuSolid::new_cuda(0).expect("CUDA device");
    for outer in [1.0 + 5e-9, 1.0 + 5e-6, 1.0 + 1.5e-5] {
        for first in [true, false] {
            let mut planes = box_planes(1.0);
            if first {
                planes.insert(0, (DVec3::X, outer));
            } else {
                planes.push((DVec3::X, outer));
            }
            check_planar(&gpu, &planes);
            let built = gpu
                .build_and_measure(&planes, &[])
                .expect("GPU arrangement");
            close(built.metrics.expect("GPU metrics").volume, 8.0);
        }
    }
    gpu.check().expect("no native failures");
}

fn assert_cube_edges_closed(mesh: &pleochroma::geometry::stone_metrics::SolidMesh) {
    let mut edges = BTreeMap::new();
    for (_, vertices) in &mesh.rings {
        assert_eq!(vertices.len(), 4);
        for (&a, &b) in vertices.iter().zip(vertices.iter().cycle().skip(1)) {
            let point_bits =
                |v: DVec3| v.to_array().map(|x| if x == 0.0 { 0 } else { x.to_bits() });
            let mut edge = [point_bits(a), point_bits(b)];
            edge.sort_unstable();
            *edges.entry(edge).or_insert(0_u32) += 1;
        }
    }
    assert_eq!(edges.len(), 12);
    assert!(edges.into_values().all(|count| count == 2));
}

#[test]
#[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
fn solid_preflight_preserves_a_live_service_across_capacity_and_cancellation() {
    let gpu = GpuSolid::new_cuda(0).expect("CUDA device");
    let mut planes = box_planes(1.0);
    gpu.build_and_measure(&planes, &[])
        .expect("first valid request");
    while planes.len() < REAL_PLANE_LIMIT {
        planes.push((DVec3::X, 2.0 + planes.len() as f64 * 0.001));
    }
    close(
        gpu.measure_width(&planes).expect("4090 planes").unwrap(),
        2.0,
    );
    planes.push((DVec3::X, 12.0));
    let reason = gpu.measure_width(&planes).unwrap_err();
    assert!(reason.contains("4091") && reason.contains("4090"));
    assert!(
        gpu.measure_extent(&box_planes(1.0), &AtomicBool::new(true))
            .is_err()
    );
    assert!(gpu.measure_width(&[(DVec3::ZERO, 1.0)]).is_err());
    gpu.build_and_measure(&box_planes(1.0), &[])
        .expect("valid after refusal");
    assert_eq!(gpu.diagnostics().cuda_failures, 0);
    gpu.check().expect("service remains live");
}

#[test]
#[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
fn coplanar_tool_faces_follow_the_carved_mesh_of_the_tracer() {
    let gpu = GpuSolid::new_cuda(0).expect("CUDA device");
    let planes = box_planes(1.0);
    // A cylinder along Y whose cap lies exactly in the top facet.
    let flush = ToolPrimitive {
        kind: 1,
        sweep_kind: 0,
        pad: [0; 2],
        origin: [0.0, 0.75, 0.0, 0.3],
        axis: [0.0, 1.0, 0.0, 0.25],
        profile: [0.0; 4],
        sweep_dir: [1.0, 0.0, 0.0, 0.0],
    };
    // A cylinder on the same axis, same radius, overlapping lengths: shared side planes.
    let shifted = ToolPrimitive {
        origin: [0.0, 0.25, 0.0, 0.3],
        axis: [0.0, 1.0, 0.0, 0.5],
        ..flush
    };
    for tools in [
        vec![flush],
        vec![flush, flush],
        vec![flush, shifted],
        vec![shifted, flush],
    ] {
        let actual = gpu
            .build_and_measure(&planes, &tools)
            .expect("CUDA concave mesh");
        let expected = build_solid_mesh_geom(&planes, &tools);
        let (SolidStatus::Closed(a), SolidStatus::Closed(b)) = (actual.status, expected) else {
            panic!("closed concave fixture");
        };
        close(mesh_volume(&a), mesh_volume(&b));
        assert_eq!(a.rings.len(), b.rings.len());
        assert_eq!(a.facet_id, b.facet_id);
    }
    gpu.check().expect("no native failures");
}

#[test]
#[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
fn lexicographic_alias_triples_match_production_and_repeat_deterministically() {
    let gpu = GpuSolid::new_cuda(0).expect("CUDA device");
    let mut planes = box_planes(1.0);
    planes.extend([planes[0], planes[2], planes[4]]);
    let cpu = feasible_plane_triples(&planes, 2.0).expect("CPU triples");
    let actual = gpu
        .feasible_plane_triples(&planes, 2.0)
        .expect("GPU triples")
        .expect("bounded");
    let again = gpu
        .feasible_plane_triples(&planes, 2.0)
        .expect("GPU repeat")
        .expect("bounded");
    assert_eq!(actual, again);
    assert_eq!(actual.len(), cpu.len());
    for ((ta, pa), (tb, pb)) in actual.iter().zip(cpu) {
        assert_eq!(*ta, tb);
        assert!((*pa - pb).abs().max_element() < 2e-12);
    }
}

#[test]
#[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
fn concave_gpu_tool_faces_keep_surface_provenance_and_count_cpu_topology() {
    let gpu = GpuSolid::new_cuda(0).expect("CUDA device");
    let planes = box_planes(1.0);
    let tool = ToolPrimitive {
        kind: 0,
        sweep_kind: 0,
        pad: [0; 2],
        origin: [0.0, 1.0, 0.0, 0.4],
        axis: [0.0, 1.0, 0.0, 0.0],
        profile: [0.0; 4],
        sweep_dir: [1.0, 0.0, 0.0, 0.0],
    };
    let tools = [tool];
    let actual = gpu
        .build_and_measure(&planes, &tools)
        .expect("CUDA concave mesh");
    let expected = build_solid_mesh_geom(&planes, &tools);
    let (SolidStatus::Closed(a), SolidStatus::Closed(b)) = (actual.status, expected) else {
        panic!("closed concave fixture");
    };
    close(mesh_volume(&a), mesh_volume(&b));
    assert_eq!(a.facet_id, b.facet_id);
    assert_eq!(a.indices, b.indices);
    assert_eq!(a.edge_visible, b.edge_visible);
    assert_eq!(a.piece_normals, b.piece_normals);
    assert_eq!(a.rings.len(), b.rings.len());
    for ((fa, ra), (fb, rb)) in a.rings.iter().zip(&b.rings) {
        assert_eq!(fa, fb);
        assert_eq!(ra.len(), rb.len());
        for (pa, pb) in ra.iter().zip(rb) {
            assert!((*pa - *pb).abs().max_element() < 2e-12);
        }
    }
    let stats = gpu.diagnostics();
    assert!(stats.cuda_tool_faces > 0);
    assert_eq!(stats.cpu_concave_fallbacks, 1);
    assert!(!stats.cpu_fallback_reasons.is_empty());
    close(
        gpu.measure_width(&planes)
            .expect("planar width")
            .expect("bounded"),
        2.0,
    );
}

#[test]
#[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
fn optical_f32_width_and_fully_carved_width_cache_keep_planar_contract() {
    use pleochroma::geometry::plane::GpuFacetPlane;
    let gpu = GpuSolid::new_cuda(0).expect("CUDA device");
    let (s, c) = 0.23_f32.sin_cos();
    let planes = [
        glam::Vec3::new(c, 0.0, s),
        glam::Vec3::new(-c, 0.0, -s),
        glam::Vec3::Y,
        glam::Vec3::NEG_Y,
        glam::Vec3::new(-s, 0.0, c),
        glam::Vec3::new(s, 0.0, -c),
    ]
    .map(|n| GpuFacetPlane::try_new(n, -1.123_456_7).expect("valid plane"));
    let widened: Vec<_> = planes
        .iter()
        .copied()
        .map(GpuFacetPlane::to_halfspace_f64)
        .collect();
    let expected =
        pleochroma::render_setup::measure_model_width(&planes).expect("CPU optical width");
    close(
        gpu.measure_width(&widened)
            .expect("CUDA width")
            .expect("bounded"),
        expected,
    );
    let flat = box_planes(1.0);
    let tool = ToolPrimitive {
        kind: 0,
        sweep_kind: 0,
        pad: [0; 2],
        origin: [0.0, 0.0, 0.0, 5.0],
        axis: [0.0, 1.0, 0.0, 0.0],
        profile: [0.0; 4],
        sweep_dir: [1.0, 0.0, 0.0, 0.0],
    };
    let carved = gpu
        .build_and_measure(&flat, &[tool])
        .expect("fully carved candidate");
    assert!(matches!(carved.status, SolidStatus::Degenerate { .. }));
    close(
        gpu.measure_width(&flat)
            .expect("planar cached width")
            .expect("planar remains closed"),
        2.0,
    );
    assert!(gpu.diagnostics().width_cache_hits > 0);
}

#[test]
#[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
fn extent_matches_the_tracer_fan_measurement() {
    use pleochroma::geometry::stone_metrics::measure_solid_with_vertices;
    let gpu = GpuSolid::new_cuda(0).expect("CUDA device");
    let long = [
        (DVec3::X, 4.0),
        (DVec3::NEG_X, 4.0),
        (DVec3::Y, 1.0),
        (DVec3::NEG_Y, 1.0),
        (DVec3::Z, 1.0),
        (DVec3::NEG_Z, 1.0),
    ];
    for planes in [box_planes(1.0), long.to_vec()] {
        let (metrics, vertices) = measure_solid_with_vertices(&planes).expect("CPU measurement");
        let radius = vertices.iter().map(|v| v.length()).fold(0.0, f64::max);
        let extent = gpu
            .measure_extent(&planes, &std::sync::atomic::AtomicBool::new(false))
            .expect("CUDA extent")
            .expect("bounded");
        close(extent.width, metrics.width_axis);
        close(extent.radius, radius);
        assert_eq!(
            gpu.measure_width(&planes).expect("CUDA width"),
            Some(extent.width)
        );
    }
}

#[test]
#[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
fn concurrent_arrangements_on_separate_scratch_sets_match_serial_results() {
    let gpu = GpuSolid::new_cuda(0).expect("CUDA device");
    let mut tilted = box_planes(1.0);
    tilted.push((DVec3::new(1.0, 0.002, 0.0).normalize(), 1.0 - 1e-5));
    let mut open = box_planes(1.0);
    open.pop();
    let cases = [box_planes(1.0), tilted, open];
    let describe = |planes: &[(DVec3, f64)]| {
        let built = gpu.build_and_measure(planes, &[]).expect("arrangement");
        let triples = gpu.feasible_plane_triples(planes, 2.0).expect("triples");
        format!(
            "{:?} {:?} {:?} {triples:?}",
            built.status, built.metrics, built.vertices
        )
    };
    let run = || -> Vec<String> { cases.iter().map(|planes| describe(planes)).collect() };
    let serial = run();
    // More callers than scratch sets: some overlap on separate streams, others queue.
    std::thread::scope(|scope| {
        let callers: Vec<_> = (0..8).map(|_| scope.spawn(run)).collect();
        for caller in callers {
            assert_eq!(caller.join().expect("concurrent caller"), serial);
        }
    });
    gpu.check().expect("no native failures");
}

#[test]
fn build_cache_churn_does_not_evict_optical_widths() {
    use std::{collections::VecDeque, sync::Mutex};
    let optical = Mutex::new(VecDeque::new());
    let builds = Mutex::new(VecDeque::new());
    let planes = [(DVec3::X, 1.0)];
    let extent = SolidExtent {
        width: 2.0,
        radius: 3.0,
    };
    GpuSolid::cache_width(&optical, &planes, Some(extent));
    for i in 0..80 {
        GpuSolid::cache_width(&builds, &[(DVec3::X, f64::from(i))], None);
    }
    let optical = optical.lock().unwrap();
    assert_eq!(optical.len(), 1);
    assert_eq!(optical[0].key, plane_key(&planes));
    assert_eq!(optical[0].extent, Some(extent));
    assert_eq!(builds.lock().unwrap().len(), 64);
}

/// P2-17: a geometry network whose expanded alias surface count exceeds the native 4090 limit
/// is declined before any native capture, counted as an unsupported network, and never latches
/// a geometry failure on the shared service.
#[test]
#[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
fn expanded_alias_network_above_the_plane_limit_is_declined_before_native_capture() {
    use crate::gpu_geometry::{GpuGeometry, PrepareParams, Projection};
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{
        Design,
        meet_preservation::{MeetPreservationBaseline, PreservationPolicy},
    };
    let mut design = Design::concave_fixture();
    design.concave_tiers.clear();
    design.concave_tier_ids.clear();
    let base_planes = design
        .planes_from_solved(&design.solve().expect("fixture solve"))
        .len();
    // Every authored index is one expanded surface; production keeps a single plane for all
    // aliases of this tier. Reach 4091 expanded surfaces with one additional retained plane.
    let mut aliases = design.tiers[0].clone();
    aliases.name = "Aliases".to_owned();
    aliases.angle_deg = 60.0;
    aliases.indices = vec![0.0; REAL_PLANE_LIMIT + 1 - base_planes];
    aliases.constraint = MeetConstraint::ScaleReference(100.0);
    aliases.detached.clear();
    aliases.imported_meet = None;
    aliases.original_notes = None;
    design.tiers.push(aliases);
    design.ensure_tier_ids();
    let solved = design.solve().expect("pinned fixture solve");
    let production = design.planes_from_solved(&solved);
    assert_eq!(production.len(), base_planes + 1);
    assert!(production.len() <= REAL_PLANE_LIMIT);
    let mut baseline_design = Design::concave_fixture();
    baseline_design.concave_tiers.clear();
    baseline_design.concave_tier_ids.clear();
    let baseline = std::sync::Arc::new(
        MeetPreservationBaseline::capture(&baseline_design).expect("fixture baseline"),
    );
    let backend = GpuGeometry::new_cuda(0).expect("CUDA and NVRTC");
    let projection = Projection::prepare(PrepareParams {
        original: &design,
        free: &[],
        anchors: &std::collections::BTreeSet::new(),
        vary_anchored: true,
        only_tiers: None,
        baseline,
        policy: PreservationPolicy::OPTIMIZE,
        backend: std::sync::Arc::clone(&backend),
        original_solved: Some(solved.as_slice()),
    });
    assert!(projection.is_none());
    let diagnostics = backend.diagnostics();
    assert_eq!(
        diagnostics.unsupported_networks, 1,
        "{:?}",
        diagnostics.unsupported_reasons
    );
    assert_eq!(diagnostics.cuda_failures, 0);
    assert!(backend.check().is_ok(), "{:?}", backend.check().err());
}
