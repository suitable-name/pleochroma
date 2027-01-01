//! The 103-tier timing measurement. Gated off `wasm32` (on top of `#[ignore]`) because
//! `Instant::now` panics on `wasm32-unknown-unknown` (see the crate README).

#![cfg(not(target_arch = "wasm32"))]

use crate::{
    mesh_cache::CachedMesh,
    raster::{SolidRasterizer, SolidStyle},
};
use glam::DVec3;
use pleochroma::{
    geometry::stone_metrics::{SolidStatus, build_solid_mesh},
    optics::raytracer::Camera,
};

/// The CrackOtto-Step design, read from the design library (`pleochroma_vault::test_designs`;
/// `None` when it is missing, and the test skips); mirrors `raster/tests.rs`'s
/// `crackotto_step_planes` helper (one `ScaleReference` bootstrap per block, since every
/// tier in this design is meet-derived).
fn crackotto_step_planes() -> Option<Vec<(DVec3, f64)>> {
    use pleochroma::geometry::meet_solver;
    let text = pleochroma_vault::test_designs::asc(
        pleochroma_vault::test_designs::TestDesign::CrackOttoStep,
    )?;
    let schedule = pleochroma_formats::asc::parse_asc(&text).expect("fixture must parse");
    let mut inputs = meet_solver::meet_tier_inputs_from_asc(&schedule);
    let blocks = meet_solver::classify_blocks(&inputs);
    for block in [
        meet_solver::Block::Crown,
        meet_solver::Block::Pavilion,
        meet_solver::Block::Girdle,
    ] {
        let anchored = inputs.iter().zip(&blocks).any(|(t, &b)| {
            b == block && matches!(t.constraint, meet_solver::MeetConstraint::ScaleReference(_))
        });
        if anchored {
            continue;
        }
        if let Some(i) = (0..inputs.len()).find(|&i| blocks[i] == block) {
            inputs[i].constraint =
                meet_solver::MeetConstraint::ScaleReference(schedule.tiers[i].mast);
        }
    }
    let normals = meet_solver::try_tier_instance_normals(schedule.gear_teeth_abs(), &inputs)
        .expect("valid tier inputs");
    let solved = meet_solver::solve_meet_points(schedule.gear_teeth_abs(), &inputs);
    Some(
        normals
            .iter()
            .zip(solved.iter().map(|s| s.mast))
            .flat_map(|(ns, m)| ns.iter().map(move |&n| (n, m)))
            .collect(),
    )
}

/// Timing measurement, not a correctness check.
#[test]
#[ignore = "timing measurement, not a correctness check -- run with \
            --release --ignored --nocapture"]
fn timing_cache_build_and_render_prepared_103_tier() {
    let Some(planes) = crackotto_step_planes() else {
        return;
    };
    let mesh = match build_solid_mesh(&planes) {
        SolidStatus::Closed(mesh) => mesh,
        other => panic!("CrackOtto-Step must close: {other:?}"),
    };

    let build_start = std::time::Instant::now();
    let prepared = CachedMesh::build(mesh.clone(), planes.len()).expect("a test mesh is tiny");
    let build_elapsed = build_start.elapsed();
    println!(
        "CrackOtto-Step (103 tiers) cache build (simplify {} facets): {build_elapsed:?} \
         (target < 10 ms, else move to the worker thread -- which it already runs on)",
        prepared.rings.len()
    );

    let camera = Camera::new(0.6, 0.35, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let style = SolidStyle::default();

    let mut plain = SolidRasterizer::new(800, 600);
    plain.render(&mesh, &camera, &style); // warm-up
    let iters = 100u32;
    let start = std::time::Instant::now();
    for _ in 0..iters {
        plain.render(&mesh, &camera, &style);
    }
    let render_per_frame = start.elapsed() / iters;

    let mut fast = SolidRasterizer::new(800, 600);
    fast.render_prepared(&prepared, &camera, &style); // warm-up
    let start = std::time::Instant::now();
    for _ in 0..iters {
        fast.render_prepared(&prepared, &camera, &style);
    }
    let prepared_per_frame = start.elapsed() / iters;

    println!(
        "CrackOtto-Step (103 tiers) 800x600: render {render_per_frame:?}/frame, \
         render_prepared {prepared_per_frame:?}/frame (must not be slower)"
    );
}
