//! Timing tools for the two per-candidate costs of scoring a concave design: resolving its tools
//! (`Design::tools_for_scoring`) and measuring the carved volume (`Design::carved_metrics`),
//! both on the concave fixture with the default objective (`yield_weight == 0`).
//!
//! Two ignored tests. Run them one at a time (the tool-call count is process-wide), for example
//!
//! ```text
//! cargo test -p pleochroma-cut-core --release --lib -- --ignored timing_tools_for_scoring --nocapture
//! cargo test -p pleochroma-cut-core --release --lib -- --ignored timing_carved_volume --nocapture
//! ```

use super::{
    super::{
        CANONICAL_LIGHTING_PRESET, ObjectiveWeights, OptimizeConfig, SearchHooks, candidate,
        optimize_design_with,
    },
    anchored::anchored_options,
    timing_axial::set_serial_pairs,
};
use crate::{
    design::{
        Design,
        timing_support::{self, mean_ms},
    },
    manufacturability::{DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, check_manufacturability},
};
use pleochroma::{
    geometry::stone_metrics::{
        SolidStatus, build_solid_mesh, build_solid_mesh_and_measure, build_solid_mesh_geom,
        measure_solid, mesh_volume,
    },
    optics::materials::GemMaterial,
};
use std::time::Instant;

/// What one optimizer run on `design` did: the `tools_for_scoring` calls it made, its candidate
/// evaluations, and its wall time in milliseconds. With `serial` the two candidates of a pair
/// run one after the other.
fn counted_run(design: &Design, serial: bool) -> (usize, usize, f64) {
    set_serial_pairs(serial);
    timing_support::arm_tools_count();
    let start = Instant::now();
    let result = optimize_design_with(
        design,
        &GemMaterial::diamond(),
        &OptimizeConfig::default(),
        &anchored_options(design),
        &SearchHooks::default(),
    );
    let wall_ms = start.elapsed().as_secs_f64() * 1e3;
    let calls = timing_support::disarm_tools_count();
    set_serial_pairs(false);
    let evaluations = result.map_or(0, |found| found.outcome.evaluations);
    (calls, evaluations, wall_ms)
}

/// The time of one `Design::tools_for_scoring` call on the concave fixture, and how often an
/// optimizer run with the default budget calls it.
#[test]
#[ignore = "timing tool: measures Design::tools_for_scoring per call and its call count in one \
            optimizer run on the concave fixture; run with --release -- --ignored --nocapture"]
fn timing_tools_for_scoring_per_candidate() {
    println!(
        "MEASURE columns (tools_for_scoring): first line: the fixture's size and the mean \
         ms of one call (tools = tool primitives it returns, planes = the flat stone's planes). \
         run lines: one optimizer run with the default budget and the options that let the \
         anchored tiers move; pairs=serial runs the two candidates of a pair one after the \
         other, so run_wall_ms is the time of a serial run; tools_calls = calls made in the run \
         (baseline and final scorings included), calls_per_eval = tools_calls / evals, \
         tools_ms = tools_calls x the one-call mean, share_of_wall = tools_ms / run_wall_ms (for \
         pairs=two_threads this is thread time over wall time and can pass the serial share)."
    );
    let design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture pins every mast");
    let planes = design.planes_from_solved(&solved);
    let tools = design.tools_for_scoring(&planes).len();
    let (one_ms, reps) = mean_ms(|| design.tools_for_scoring(&planes));
    let tiers = design.tiers.len();
    let concave_tiers = design.concave_tiers.len();
    let placements = design.concave_placement_count();
    let plane_count = planes.len();
    println!(
        "MEASURE tool_resolve case=concave_fixture tiers={tiers} concave_tiers={concave_tiers} \
         placements={placements} tools={tools} planes={plane_count} \
         tools_for_scoring_ms={one_ms:.3} reps={reps}"
    );
    for (pairs, serial) in [("serial", true), ("two_threads", false)] {
        let (calls, evals, wall_ms) = counted_run(&design, serial);
        let calls_per_eval = calls as f64 / evals.max(1) as f64;
        let tools_ms = calls as f64 * one_ms;
        let share = tools_ms / wall_ms;
        println!(
            "MEASURE tool_resolve case=concave_fixture run=default_budget pairs={pairs} evals={evals} \
             tools_calls={calls} calls_per_eval={calls_per_eval:.3} run_wall_ms={wall_ms:.3} \
             tools_ms={tools_ms:.3} share_of_wall={share:.3}"
        );
    }
}

/// The carved-volume step of one candidate on the concave fixture at `yield_weight == 0`, and
/// its share of one candidate's evaluation.
#[test]
#[ignore = "timing tool: measures the carved-volume step per candidate and its share of one \
            candidate evaluation on the concave fixture; run with --release -- --ignored \
            --nocapture"]
fn timing_carved_volume_per_candidate() {
    println!(
        "MEASURE columns (carved volume): the concave fixture scored with the default objective. \
         candidate_ms = one evaluate_candidate (solve, arrangement, gates, tools, carved \
         metrics, Fast optics, score). Parts, each timed alone: solve_ms, planes_ms, \
         arrange_ms (mesh and flat metrics in one pass), tools_ms (tools_for_scoring), \
         flat_mesh_ms (build_solid_mesh of the flat planes, which carved_metrics builds again \
         inside build_solid_mesh_geom), carved_geom_ms (build_solid_mesh_geom: flat mesh and \
         carving), volume_ms (mesh_volume of the carved mesh), carved_ms = Design::carved_metrics \
         (the carved step of a candidate). Shares of candidate_ms: carved_share (the step as a \
         whole), volume_share (the volume alone: the most that skipping the volume could save, \
         since the carve's closing is read whatever the weight), flat_mesh_share (the most that \
         handing carved_metrics the mesh the candidate already built could save)."
    );
    let design = Design::concave_fixture();
    let material = GemMaterial::diamond();
    let weights = ObjectiveWeights::default();
    let solved = design.solve().expect("the fixture pins every mast");
    let planes = design.planes_from_solved(&solved);
    let flat = measure_solid(&planes);
    let tools = design.tools_for_scoring(&planes);
    let SolidStatus::Closed(carved_mesh) = build_solid_mesh_geom(&planes, &tools) else {
        println!("MEASURE carved_volume case=concave_fixture skipped=the_carve_does_not_close");
        return;
    };
    let baseline = candidate::BaselineWarningCounts::count(&check_manufacturability(
        &design,
        &solved,
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    ))
    .with_carve_closed(true);
    let (candidate_ms, candidate_reps) = mean_ms(|| {
        candidate::evaluate_candidate(
            &design,
            &candidate::Scoring::for_test(
                &material,
                &weights,
                &baseline,
                CANONICAL_LIGHTING_PRESET,
                None,
                None,
                candidate::preform_volume(&design),
            ),
        )
    });
    let (solve_ms, _) = mean_ms(|| design.solve());
    let (planes_ms, _) = mean_ms(|| design.planes_from_solved(&solved));
    let (arrange_ms, _) = mean_ms(|| build_solid_mesh_and_measure(&planes));
    let (tools_ms, _) = mean_ms(|| design.tools_for_scoring(&planes));
    let (flat_mesh_ms, _) = mean_ms(|| build_solid_mesh(&planes));
    let (carved_geom_ms, _) = mean_ms(|| build_solid_mesh_geom(&planes, &tools));
    let (volume_ms, _) = mean_ms(|| mesh_volume(&carved_mesh));
    let (carved_ms, _) = mean_ms(|| Design::carved_metrics(flat, &planes, &tools));
    let yield_weight = weights.yield_weight;
    let tiers = design.tiers.len();
    let tool_count = tools.len();
    let plane_count = planes.len();
    let carved_share = carved_ms / candidate_ms;
    let volume_share = volume_ms / candidate_ms;
    let flat_mesh_share = flat_mesh_ms / candidate_ms;
    println!(
        "MEASURE carved_volume case=concave_fixture tiers={tiers} tools={tool_count} planes={plane_count} \
         yield_weight={yield_weight} candidate_ms={candidate_ms:.3} reps={candidate_reps} \
         solve_ms={solve_ms:.3} planes_ms={planes_ms:.3} arrange_ms={arrange_ms:.3} \
         tools_ms={tools_ms:.3} flat_mesh_ms={flat_mesh_ms:.3} \
         carved_geom_ms={carved_geom_ms:.3} volume_ms={volume_ms:.3} carved_ms={carved_ms:.3} \
         carved_share={carved_share:.3} volume_share={volume_share:.3} \
         flat_mesh_share={flat_mesh_share:.3}"
    );
}
