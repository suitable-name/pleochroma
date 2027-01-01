//! Ignored visual/timing smoke tests of [`SolidRasterizer`] against real fixtures. They
//! check nothing that a regular test does not, and run only on request (`--ignored`).

use super::*;
use glam::DVec3;
use pleochroma::{
    geometry::stone_metrics::{SolidStatus, build_solid_mesh},
    optics::raytracer::Camera,
};
// The module is not built on `wasm32`: it writes files, reads the design library and
// calls `Instant::now`, none of which exist there.
use pleochroma::geometry::{cuts::StandardGemCuts, meet_solver, plane::GpuFacetPlane};

/// The standard round brilliant as `build_solid_mesh` input: converts
/// `GpuFacetPlane`'s `n . x + d <= 0` planes to the `n . x <= m` pairs.
#[cfg(not(target_arch = "wasm32"))]
fn rbc_planes() -> Vec<(DVec3, f64)> {
    StandardGemCuts::standard_round_brilliant()
        .into_iter()
        .map(GpuFacetPlane::to_halfspace_f64)
        .collect()
}

/// The 103-tier "CrackOtto-Step" design (PC 05.115) from `pleochroma-cut-core`'s
/// design file, read from the design library (`pleochroma_vault::test_designs`; `None` when it
/// is missing, and the test skips). Its tiers are meet-solved, so each block (crown,
/// pavilion, girdle) without a `ScaleReference` gets one here, reimplemented
/// over `pleochroma::geometry::meet_solver` so this test does not depend on
/// `pleochroma-cut-core`.
#[cfg(not(target_arch = "wasm32"))]
fn crackotto_step_planes() -> Option<Vec<(DVec3, f64)>> {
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

/// Writes a PNG to the system temp dir. Gated off on `wasm32` (on top of
/// `#[ignore]`) because the crate has no filesystem there; see the crate README.
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "writes a PNG to the system temp dir -- a visual smoke test, not a \
            correctness check; run explicitly with --ignored"]
fn renders_the_standard_round_brilliant_without_panicking() {
    let planes = rbc_planes();
    let mesh = match build_solid_mesh(&planes) {
        SolidStatus::Closed(mesh) => mesh,
        other => panic!("RBC-445 must close: {other:?}"),
    };
    let camera = Camera::new(0.6, 0.35, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let style = SolidStyle::default();
    let mut rasterizer = SolidRasterizer::new(800, 600);
    rasterizer.render(&mesh, &camera, &style);

    let visible = rasterizer.pick().iter().filter(|&&p| p != 0).count();
    assert!(
        visible > 1000,
        "expected a substantial visible silhouette, got {visible} px"
    );

    let image = image::RgbaImage::from_raw(800, 600, rasterizer.color().to_vec())
        .expect("color buffer length must match 800x600 RGBA8");
    let path = std::env::temp_dir().join("pleochroma_cut_solid_preview_rbc.png");
    image
        .save(&path)
        .expect("PNG write to the temp dir must succeed");
    println!("wrote {}", path.display());
}

/// Timing with `std::time::Instant`. Gated off on `wasm32` (on top of `#[ignore]`):
/// `Instant::now` panics there at runtime.
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "timing measurement, not a correctness check -- run with \
            --release --ignored --nocapture"]
fn timing_rbc_445_800x600() {
    let planes = rbc_planes();
    let mesh = match build_solid_mesh(&planes) {
        SolidStatus::Closed(mesh) => mesh,
        other => panic!("RBC-445 must close: {other:?}"),
    };
    let camera = Camera::new(0.6, 0.35, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let style = SolidStyle::default();
    let mut rasterizer = SolidRasterizer::new(800, 600);
    rasterizer.render(&mesh, &camera, &style); // warm-up

    let iters = 200u32;
    let start = std::time::Instant::now();
    for _ in 0..iters {
        rasterizer.render(&mesh, &camera, &style);
    }
    let per_frame = start.elapsed() / iters;
    println!("RBC-445 800x600: {per_frame:?} per frame over {iters} iterations (target < 1 ms)");
}

/// Timing with `std::time::Instant`; gated off on `wasm32` like
/// [`timing_rbc_445_800x600`].
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "timing measurement, not a correctness check -- run with \
            --release --ignored --nocapture"]
fn timing_crackotto_step_103_tier_800x600() {
    // `test_designs::asc` prints the "skipped: ..." line to stderr when the library or the
    // design is missing, so this return is a reported skip, not a silent one.
    let Some(planes) = crackotto_step_planes() else {
        return;
    };
    let mesh = match build_solid_mesh(&planes) {
        SolidStatus::Closed(mesh) => mesh,
        other => panic!("CrackOtto-Step must close: {other:?}"),
    };
    let camera = Camera::new(0.6, 0.35, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let style = SolidStyle::default();
    let mut rasterizer = SolidRasterizer::new(800, 600);
    rasterizer.render(&mesh, &camera, &style); // warm-up

    let iters = 100u32;
    let start = std::time::Instant::now();
    for _ in 0..iters {
        rasterizer.render(&mesh, &camera, &style);
    }
    let per_frame = start.elapsed() / iters;
    println!(
        "CrackOtto-Step (103 tiers) 800x600: {per_frame:?} per frame over {iters} \
         iterations (target < 5 ms)"
    );
}
