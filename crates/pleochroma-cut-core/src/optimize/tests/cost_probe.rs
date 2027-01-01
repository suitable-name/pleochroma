//! Cost probe: ignored by default, run explicitly --
//! `cargo test -p pleochroma-cut-core --release --lib cost_probe -- --ignored --nocapture`
//!
//! Times one full objective evaluation (`Design::solve` + `evaluate_objective`) at both
//! fidelities, on RBC-445 (12 tiers) and CrackOtto-Step (103 tiers). The figures are
//! discussed in the parent module's "Cost" section.

use super::{
    super::{ObjectiveFidelity, evaluate_objective, objective},
    fixtures::{design_with_real_meet_structure, rbc_445},
};
use crate::{
    design::Design,
    manufacturability::{
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, check_manufacturability_with_geometry,
    },
};
use pleochroma::{
    geometry::{
        meet_solver::SolvedTier,
        stone_metrics::{SolidStatus, build_solid_mesh, measure_solid},
    },
    optics::materials::GemMaterial,
};
use pleochroma_vault::test_designs::{self, TestDesign};
use std::time::Instant;

fn report(name: &str, design: &Design) {
    let material = GemMaterial::diamond();

    let start = Instant::now();
    let solved = design.solve().expect("must solve");
    let solve_time = start.elapsed();

    let planes = design.planes_from_solved(&solved);
    let gpu_planes = objective::to_gpu_planes(&planes);

    let start = Instant::now();
    let _ = evaluate_objective(&gpu_planes, &material, ObjectiveFidelity::Fast);
    let fast_metrics_time = start.elapsed();

    let start = Instant::now();
    let _ = evaluate_objective(&gpu_planes, &material, ObjectiveFidelity::Full);
    let full_metrics_time = start.elapsed();

    println!(
        "{name} ({} tiers): solve={solve_time:?} fast_metrics={fast_metrics_time:?} \
         full_metrics={full_metrics_time:?} | one Fast eval (solve+fast)={:?} | \
         one Full eval (solve+full, e.g. the before/after report)={:?}",
        design.tiers.len(),
        solve_time + fast_metrics_time,
        solve_time + full_metrics_time,
    );
    report_geometry(name, design, &solved);
}

/// One line per call `evaluate_candidate` makes around the metrics, each timed alone:
/// the plane list, the mesh, the manufacturability check given that geometry, the solid
/// measurement and the (per-run) preform measure. An evaluation builds the mesh and the
/// measurement in one pass, so their sum here overstates it.
fn report_geometry(name: &str, design: &Design, solved: &[SolvedTier]) {
    let start = Instant::now();
    let planes = design.planes_from_solved(solved);
    println!("{name}: planes_from_solved={:?}", start.elapsed());

    let start = Instant::now();
    let status = build_solid_mesh(&planes);
    println!("{name}: build_solid_mesh={:?}", start.elapsed());

    let start = Instant::now();
    let metrics = measure_solid(&planes);
    println!("{name}: measure_solid={:?}", start.elapsed());

    if let SolidStatus::Closed(mesh) = &status {
        let start = Instant::now();
        let _ = check_manufacturability_with_geometry(
            design,
            solved,
            Some(mesh),
            metrics.as_ref(),
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        );
        println!(
            "{name}: check_manufacturability_with_geometry={:?}",
            start.elapsed()
        );
    }

    let start = Instant::now();
    let _ = measure_solid(&design.preform.planes());
    println!("{name}: preform measure_solid={:?}", start.elapsed());
}

#[test]
#[ignore = "timing measurement, not a correctness check -- run with \
            --release --ignored --nocapture, see module doc comment"]
fn cost_probe_small_real_meet_derived_design() {
    let Some(design) = rbc_445() else {
        return;
    };
    report("RBC-445", &design);
}

#[test]
#[ignore = "timing measurement, not a correctness check -- run with \
            --release --ignored --nocapture, see module doc comment"]
fn cost_probe_large_real_meet_derived_design() {
    let Some(text) = test_designs::asc(TestDesign::CrackOttoStep) else {
        return;
    };
    let design = design_with_real_meet_structure("CrackOtto-Step", &text);
    assert_eq!(
        design.tiers.len(),
        103,
        "fixture must have its real tier count"
    );
    report("CrackOtto-Step", &design);
}
