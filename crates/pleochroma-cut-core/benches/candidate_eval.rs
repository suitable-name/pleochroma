//! The pieces of one optimizer candidate evaluation, timed alone, and the public paths the
//! application runs them through (`project_preserved_design`, `optimize_design_with`).
//!
//! Fixture: RBC-445 (12 tiers), the small real meet-derived design the `cost_probe` test
//! uses; the 103-tier CrackOtto-Step design appears for `solve` and the Fast objective
//! only (its Full objective and the optimizer's inner loop take minutes, not a bench).
//! Reference timings on a 16-core AVX-512 host, release: RBC-445 `Full` 1.2-1.4 s, `Fast`
//! 2.0-2.4 ms; mesh plus measure plus manufacturability 1.5-3 ms; CrackOtto-Step `solve`
//! about 5.9 s.
//!
//! The fixture builder repeats `optimize/tests/fixtures.rs` (private to the crate's test
//! tree) against the public API, which a bench cannot reach otherwise; the RBC-445 and
//! CrackOtto-Step texts come from the design library (`pleochroma_vault::test_designs`), as
//! they do for the test tree. A bench whose design is missing returns without measuring.
//!
//! What a candidate pays inside a search is timed by the pieces below and by the public
//! paths the application runs them through: `project_preserved_design` (the gate every
//! candidate passes first), `score_finished_design` (the stone, its concave tools and its
//! yield), and `optimize_design_with` with and without the girdle guard.
//!
//! Run: `cargo bench -p pleochroma-cut-core --bench candidate_eval`.

use divan::black_box;
use glam::{DVec3, Vec3};
use pleochroma::{
    geometry::{
        GpuFacetPlane,
        meet_solver::SolvedTier,
        stone_metrics::{
            SolidMetrics, SolidStatus, build_solid_mesh, build_solid_mesh_and_measure,
            measure_solid,
        },
    },
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{
    DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, Design, ObjectiveFidelity, PreformSpec,
    check_manufacturability, evaluate_objective,
    manufacturability::{
        check_manufacturability_flat_with_geometry, check_manufacturability_with_geometry,
    },
    optimize::{
        CANONICAL_LIGHTING_PRESET, ObjectiveWeights, OptimizeConfig, OptimizeOptions, ScoringSetup,
        SearchHooks, optimize_design_with, project_preserved_design, score_finished_design,
    },
};
use pleochroma_vault::test_designs::{self, TestDesign};

fn main() {
    divan::main();
}

/// "RBC-445" (PC 13.156), 12 tiers, from the design library the optimizer's tests read;
/// `None` (the bench returns without measuring) when the library or the design is missing.
fn rbc_445() -> Option<String> {
    test_designs::asc(TestDesign::Rbc445)
}

/// The 103-tier CrackOtto-Step design the cost probe measures, from the design library; `None`
/// when the library or the design is missing.
fn crackotto_step() -> Option<String> {
    test_designs::asc(TestDesign::CrackOttoStep)
}

/// A real [`Design`] with genuine meet-derived structure from raw `.asc` text: every tier
/// keeps its file's meet constraint, and each block without a scale anchor gets one
/// (its first tier's recorded mast), otherwise the solve has no scale.
fn design_from_asc(text: &str) -> Design {
    let schedule = pleochroma_formats::asc::parse_asc(text).expect("fixture must parse");
    Design::from_asc_schedule_with_meets(PreformSpec::block(2.0, 1.0, 2.0), &schedule)
}

/// The solved design with the plane lists every stage works from.
struct Solved {
    design: Design,
    tiers: Vec<SolvedTier>,
    planes: Vec<(DVec3, f64)>,
    gpu_planes: Vec<GpuFacetPlane>,
}

impl Solved {
    fn new(text: &str) -> Self {
        let design = design_from_asc(text);
        let solved = design.solve().expect("fixture must solve");
        let planes = design.planes_from_solved(&solved);
        // The objective's own conversion (`optimize/objective.rs::to_gpu_planes`).
        #[expect(
            clippy::cast_possible_truncation,
            reason = "f32 is the GPU plane precision; plane normals and offsets are in the normal float range"
        )]
        let gpu_planes = planes
            .iter()
            .map(|&(n, m)| {
                GpuFacetPlane::new(Vec3::new(n.x as f32, n.y as f32, n.z as f32), -m as f32)
            })
            .collect();
        Self {
            design,
            tiers: solved,
            planes,
            gpu_planes,
        }
    }
}

/// `Design::solve`, RBC-445.
#[divan::bench(sample_count = 50)]
fn solve_rbc445(bencher: divan::Bencher) {
    let Some(text) = rbc_445() else {
        return;
    };
    let design = design_from_asc(&text);
    bencher.bench_local(|| black_box(black_box(&design).solve()));
}

/// `Design::solve`, CrackOtto-Step (103 tiers; seconds per call).
#[divan::bench(sample_count = 3)]
fn solve_crackotto(bencher: divan::Bencher) {
    let Some(text) = crackotto_step() else {
        return;
    };
    let design = design_from_asc(&text);
    bencher.bench_local(|| black_box(black_box(&design).solve()));
}

/// `Design::planes_from_solved`, RBC-445.
#[divan::bench(sample_count = 100)]
fn planes_from_solved_rbc445(bencher: divan::Bencher) {
    let Some(text) = rbc_445() else {
        return;
    };
    let fixture = Solved::new(&text);
    bencher.bench_local(|| {
        black_box(black_box(&fixture.design).planes_from_solved(black_box(&fixture.tiers)))
    });
}

/// `build_solid_mesh`, RBC-445.
#[divan::bench(sample_count = 100)]
fn build_solid_mesh_rbc445(bencher: divan::Bencher) {
    let Some(text) = rbc_445() else {
        return;
    };
    let fixture = Solved::new(&text);
    bencher.bench_local(|| black_box(build_solid_mesh(black_box(&fixture.planes))));
}

/// `measure_solid`, RBC-445.
#[divan::bench(sample_count = 100)]
fn measure_solid_rbc445(bencher: divan::Bencher) {
    let Some(text) = rbc_445() else {
        return;
    };
    let fixture = Solved::new(&text);
    bencher.bench_local(|| black_box(measure_solid(black_box(&fixture.planes))));
}

/// `check_manufacturability_with_geometry` given the mesh and metrics, RBC-445.
#[divan::bench(sample_count = 100)]
fn check_manufacturability_with_geometry_rbc445(bencher: divan::Bencher) {
    let Some(text) = rbc_445() else {
        return;
    };
    let fixture = Solved::new(&text);
    let SolidStatus::Closed(mesh) = build_solid_mesh(&fixture.planes) else {
        panic!("RBC-445 must close");
    };
    let metrics: Option<SolidMetrics> = measure_solid(&fixture.planes);
    bencher.bench_local(|| {
        black_box(check_manufacturability_with_geometry(
            black_box(&fixture.design),
            black_box(&fixture.tiers),
            Some(black_box(&mesh)),
            metrics.as_ref(),
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        ))
    });
}

/// The public `check_manufacturability` (computes its own geometry), RBC-445, to compare
/// against the shared-geometry variant above.
#[divan::bench(sample_count = 100)]
fn check_manufacturability_rbc445(bencher: divan::Bencher) {
    let Some(text) = rbc_445() else {
        return;
    };
    let fixture = Solved::new(&text);
    bencher.bench_local(|| {
        black_box(check_manufacturability(
            black_box(&fixture.design),
            black_box(&fixture.tiers),
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        ))
    });
}

/// `check_manufacturability_flat_with_geometry`: the checks the optimizer's candidate path
/// runs (the concave tool checks left out), RBC-445.
#[divan::bench(sample_count = 100)]
fn check_manufacturability_flat_with_geometry_rbc445(bencher: divan::Bencher) {
    let Some(text) = rbc_445() else {
        return;
    };
    let fixture = Solved::new(&text);
    let SolidStatus::Closed(mesh) = build_solid_mesh(&fixture.planes) else {
        panic!("RBC-445 must close");
    };
    let metrics: Option<SolidMetrics> = measure_solid(&fixture.planes);
    bencher.bench_local(|| {
        black_box(check_manufacturability_flat_with_geometry(
            black_box(&fixture.design),
            black_box(&fixture.tiers),
            Some(black_box(&mesh)),
            metrics.as_ref(),
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        ))
    });
}

/// `build_solid_mesh_and_measure`: the one arrangement walk that gives the mesh and the
/// measures together, RBC-445 (what the gate and the candidate path call).
#[divan::bench(sample_count = 100)]
fn build_solid_mesh_and_measure_rbc445(bencher: divan::Bencher) {
    let Some(text) = rbc_445() else {
        return;
    };
    let fixture = Solved::new(&text);
    bencher.bench_local(|| black_box(build_solid_mesh_and_measure(black_box(&fixture.planes))));
}

/// `score_finished_design` at `Fast`: the stone with its concave tools and facet finishes, the
/// carved yield and the objective in one call, RBC-445 (the public form of what a candidate
/// score builds from planes it already has).
#[divan::bench(sample_count = 100)]
fn score_finished_design_fast_rbc445(bencher: divan::Bencher) {
    let Some(text) = rbc_445() else {
        return;
    };
    let fixture = Solved::new(&text);
    let material = GemMaterial::diamond();
    let weights = ObjectiveWeights::default();
    bencher.bench_local(|| {
        black_box(score_finished_design(
            black_box(&fixture.design),
            black_box(&fixture.tiers),
            black_box(&fixture.planes),
            black_box(&material),
            ScoringSetup {
                weights: &weights,
                fidelity: ObjectiveFidelity::Fast,
                lighting: CANONICAL_LIGHTING_PRESET,
            },
            None,
        ))
    });
}

/// `project_preserved_design` of the unchanged design: what every candidate of a search pays
/// before it is scored (the authoring check, the gate's solve and arrangement), RBC-445.
#[divan::bench(sample_count = 20)]
fn project_preserved_design_rbc445(bencher: divan::Bencher) {
    let Some(text) = rbc_445() else {
        return;
    };
    let design = design_from_asc(&text);
    let options = OptimizeOptions::default();
    bencher.bench_local(|| {
        black_box(project_preserved_design(
            black_box(&design),
            black_box(&design),
            black_box(&options),
            None,
        ))
    });
}

/// A whole `optimize_design_with` on the small budget the application's quick run uses (no
/// polish stage, eight evaluations), RBC-445: the path the pieces above add up to, with the
/// baseline and final `Full` scorings every run pays.
#[divan::bench(sample_count = 3)]
fn optimize_design_with_rbc445(bencher: divan::Bencher) {
    let Some(text) = rbc_445() else {
        return;
    };
    let design = design_from_asc(&text);
    let material = GemMaterial::diamond();
    let config = OptimizeConfig {
        max_evaluations: 8,
        polish_start_step_deg: None,
        ..OptimizeConfig::default()
    };
    let options = OptimizeOptions::default();
    bencher.bench_local(|| {
        black_box(optimize_design_with(
            black_box(&design),
            black_box(&material),
            black_box(&config),
            black_box(&options),
            &SearchHooks::default(),
        ))
    });
}

/// [`optimize_design_with_rbc445`] with the girdle guard on, so every candidate also passes
/// the guard's girdle-band and table-ring checks.
#[divan::bench(sample_count = 3)]
fn optimize_design_with_guard_rbc445(bencher: divan::Bencher) {
    let Some(text) = rbc_445() else {
        return;
    };
    let design = design_from_asc(&text);
    let material = GemMaterial::diamond();
    let config = OptimizeConfig {
        max_evaluations: 8,
        polish_start_step_deg: None,
        ..OptimizeConfig::default()
    };
    let options = OptimizeOptions {
        min_girdle_fraction: Some(0.5),
        ..OptimizeOptions::default()
    };
    bencher.bench_local(|| {
        black_box(optimize_design_with(
            black_box(&design),
            black_box(&material),
            black_box(&config),
            black_box(&options),
            &SearchHooks::default(),
        ))
    });
}

/// `evaluate_objective` at `Fast` (one canonical pose), RBC-445.
#[divan::bench(sample_count = 100)]
fn objective_fast_rbc445(bencher: divan::Bencher) {
    let Some(text) = rbc_445() else {
        return;
    };
    let fixture = Solved::new(&text);
    let material = GemMaterial::diamond();
    bencher.bench_local(|| {
        black_box(evaluate_objective(
            black_box(&fixture.gpu_planes),
            black_box(&material),
            ObjectiveFidelity::Fast,
        ))
    });
}

/// `evaluate_objective` at `Fast`, CrackOtto-Step.
#[divan::bench(sample_count = 30)]
fn objective_fast_crackotto(bencher: divan::Bencher) {
    let Some(text) = crackotto_step() else {
        return;
    };
    let fixture = Solved::new(&text);
    let material = GemMaterial::diamond();
    bencher.bench_local(|| {
        black_box(evaluate_objective(
            black_box(&fixture.gpu_planes),
            black_box(&material),
            ObjectiveFidelity::Fast,
        ))
    });
}

/// `evaluate_objective` at `Full` (the 724-pose tilt sweep), RBC-445.
#[divan::bench(sample_count = 5)]
fn objective_full_rbc445(bencher: divan::Bencher) {
    let Some(text) = rbc_445() else {
        return;
    };
    let fixture = Solved::new(&text);
    let material = GemMaterial::diamond();
    bencher.bench_local(|| {
        black_box(evaluate_objective(
            black_box(&fixture.gpu_planes),
            black_box(&material),
            ObjectiveFidelity::Full,
        ))
    });
}
