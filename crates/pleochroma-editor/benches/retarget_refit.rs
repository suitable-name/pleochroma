//! Cost of one flat refit probe, of the refit itself, and of a whole Retarget check.
//!
//! Benchmarks use the public API only:
//!
//! - `probe_*`: one full-mesh probe (`refit::flat_area_at` with `AreaMethod::FullMesh`): the
//!   plane rebuild with one mast changed, `build_solid_mesh`, the flat's ring area.
//! - `refit_full_mesh` / `refit_clipped`: `retarget::refit::refit_flats_by` over a candidate
//!   whose pinned flats are all 0.7 x lower (bigger) than the design's, with
//!   `AreaMethod::FullMesh` (a mesh at every probe) and `AreaMethod::Clipped` (one mesh per
//!   flat, other probes clip the flat's facet out of its own plane).
//! - `check_fixed_crown`: `check::check_retarget` with the plan and materials built beforehand
//!   and the crown fixed, so the flats change size and the refit runs; the three metric
//!   columns are measured as the dialog measures them (`MetricsRequest::Measure`).
//!
//! A bisection makes two bracket probes plus the halvings to one `f32` step of the plane
//! offset (about 27 for a table at scale 1): the bracket is `[1e-4, 3.0] * scale` and it ends
//! when its two ends round to the same or to neighbouring `f32` plane offsets. A flat whose
//! bracket does not enclose the target stops after 2 probes.
//!
//! A full-mesh refit costs one probe per step; a clipped refit builds about one mesh per flat.
//!
//! Run: `cargo bench -p pleochroma-editor --bench retarget_refit`.

use divan::black_box;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{Design, MaterialSelection};
use pleochroma_editor::{
    material_lookup::{StoneMaterial, design_stone_material},
    retarget::{
        CrownShift, RetargetPlan,
        anchors::scale_reference_mast,
        build_plan,
        check::{CheckInputs, MetricsRequest, check_retarget},
        refit::{AreaMethod, flat_area_at, refit_flats_by},
        test_fixtures::template_fixture,
        validity::{StoneAnalysis, analyze},
        view::resolved_material_from_selection_for_design,
    },
};

// Fixture template names.
const OVAL: &str = "Oval Brilliant";
const CUSHION: &str = "Cushion Brilliant";
const EMERALD: &str = "Emerald Step Cut";
const ROUND: &str = "Standard Round Brilliant";

fn main() {
    divan::main();
}

/// A candidate whose pinned flats are all lower (bigger) than the design's, that candidate's
/// analysis, and the design's own analysis: the inputs of `refit_flats_by`.
fn refit_inputs(name: &str) -> (Design, StoneAnalysis, StoneAnalysis) {
    let (design, original) = template_fixture(name);
    let mut candidate_design = design.clone();
    for flat in &original.flats {
        if let Some(mast) = scale_reference_mast(&design, flat.tier_index) {
            candidate_design.tiers[flat.tier_index].constraint =
                MeetConstraint::ScaleReference(0.7 * mast);
        }
    }
    let candidate = analyze(&candidate_design, false)
        .expect("the design with its flats lowered must still solve and close");
    (candidate_design, candidate, original)
}

/// `refit_flats_by` over the lowered-flats candidate.
fn refit(bencher: divan::Bencher, name: &str, method: AreaMethod) {
    let (design, candidate, original) = refit_inputs(name);
    bencher.bench_local(|| {
        black_box(refit_flats_by(
            method,
            black_box(&design),
            &candidate,
            black_box(&original),
            &|| false,
        ))
    });
}

/// A target material other than the template's own, so the angles move.
fn target_selection(design: &Design) -> MaterialSelection {
    let current = design.material.name.as_deref().unwrap_or("Diamond");
    let name = if current == "Sapphire" {
        "Quartz"
    } else {
        "Sapphire"
    };
    MaterialSelection {
        name: Some(name.to_string()),
        specific_gravity_override: None,
        refractive_index_override: None,
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    }
}

/// The plan and the current gem a check needs, built once per bench: the plan targets a
/// material other than the template's own, and the current gem is the design's own material
/// as the editor resolves it (none when the design names none).
fn check_inputs(design: &Design) -> (RetargetPlan, Option<StoneMaterial>) {
    let selection = target_selection(design);
    let target = resolved_material_from_selection_for_design(&selection, &[], design)
        .expect("the target material is in the catalog");
    let plan = build_plan(design, &target, CrownShift::fixed(), &[])
        .expect("the template has a valid source index");
    let current = design_stone_material(design, &[]).ok();
    (plan, current)
}

/// Which mast one probe evaluates.
#[derive(Clone, Copy)]
enum Mast {
    /// The authored mast: where the bisection ends up for an unchanged flat.
    Authored,
    /// The bracket's low end, `1e-4 * scale`: a flat hugging the girdle plane.
    BracketLow,
    /// The bracket's high end, `3 * scale`: a flat far above the stone.
    BracketHigh,
}

fn probe(bencher: divan::Bencher, name: &str, which: Mast) {
    let (design, analysis) = template_fixture(name);
    let flat = analysis
        .flats
        .first()
        .copied()
        .expect("the template has a flat tier");
    let scale = analysis
        .solved
        .iter()
        .map(|tier| tier.mast.abs())
        .fold(0.0_f64, f64::max);
    let mast = match which {
        Mast::Authored => analysis.solved[flat.tier_index].mast,
        Mast::BracketLow => 1e-4 * scale,
        Mast::BracketHigh => 3.0 * scale,
    };
    bencher.bench_local(|| {
        black_box(flat_area_at(
            AreaMethod::FullMesh,
            black_box(&design),
            black_box(&analysis),
            flat.tier_index,
            black_box(mast),
        ))
    });
}

fn check(bencher: divan::Bencher, name: &str) {
    let (design, _) = template_fixture(name);
    let (plan, current) = check_inputs(&design);
    let inputs = CheckInputs {
        girdle: None,
        design: &design,
        plan: &plan,
        current_gem: current.as_ref(),
        metrics: MetricsRequest::Measure,
    };
    bencher.bench_local(|| black_box(check_retarget(&inputs)));
}

macro_rules! fixture_benches {
    ($module:ident, $name:expr) => {
        mod $module {
            use super::*;

            /// One refit probe at the authored mast.
            #[divan::bench(sample_count = 50)]
            fn probe_authored(bencher: divan::Bencher) {
                probe(bencher, $name, Mast::Authored);
            }

            /// One refit probe at the bracket's low end.
            #[divan::bench(sample_count = 50)]
            fn probe_bracket_low(bencher: divan::Bencher) {
                probe(bencher, $name, Mast::BracketLow);
            }

            /// One refit probe at the bracket's high end.
            #[divan::bench(sample_count = 50)]
            fn probe_bracket_high(bencher: divan::Bencher) {
                probe(bencher, $name, Mast::BracketHigh);
            }

            /// The whole flat refit with a mesh at every probe.
            #[divan::bench(sample_count = 5, sample_size = 1)]
            fn refit_full_mesh(bencher: divan::Bencher) {
                refit(bencher, $name, AreaMethod::FullMesh);
            }

            /// The whole flat refit with clipped probes.
            #[divan::bench(sample_count = 20, sample_size = 1)]
            fn refit_clipped(bencher: divan::Bencher) {
                refit(bencher, $name, AreaMethod::Clipped);
            }

            /// `check_retarget` with the plan and materials built beforehand and the crown fixed.
            #[divan::bench(sample_count = 5, sample_size = 1)]
            fn check_fixed_crown(bencher: divan::Bencher) {
                check(bencher, $name);
            }
        }
    };
}

fixture_benches!(round, ROUND);
fixture_benches!(oval, OVAL);
fixture_benches!(cushion, CUSHION);
fixture_benches!(emerald, EMERALD);
