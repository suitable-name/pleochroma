//! The rules test of `pleochroma-cut-core`, in three parts: the whole tree and two lists of files.
//!
//! The whole tree (`src`, `benches`, `examples`, this folder, the README and the manifest) must
//! have every `.rs` file reached by a module declaration and be well encoded, and it holds no
//! `#[allow]`, `#[expect]` or `cfg_attr(.., allow/expect(..))` lint attribute in code
//! (`the_whole_crate_holds_no_lint_attribute`). The files of `HELD_TO_EVERY_RULE` are held to
//! every rule, the files of `HELD_TO_THE_TEXT_RULES` to file length, spelling, wording and
//! encoding.

use std::path::Path;

use pleochroma_rules::{Allow, Breach, ENCODING, LINT_ATTRIBUTE, Scan, UNWIRED_FILE};

/// The real module directory shared by the color-fit rules.
macro_rules! fit {
    ($rest:literal) => {
        concat!("src/rough_plan/colour_fit/", $rest)
    };
}

// The submodules come after `fit!` so that they can use the macro; they read `HELD_TO_THE_TEXT_RULES` through
// `super`.
mod allow_wording;
mod comments;
mod names;
mod rating_rules;
mod one_definition;
mod spelling;
mod thread_starts;
mod zones;

/// Breaches of the whole-crate part that stay on purpose: one entry per place, with a reason.
/// Empty: no unwired or badly encoded file exists today.
const WHOLE_CRATE_ALLOW: &[Allow] = &[];

/// The files of this crate that are held to every rule.
const HELD_TO_EVERY_RULE: &[&str] = &[
    "src/design/tier.rs",
    "src/design/export/provenance.rs",
    "src/design/export/provenance/tests.rs",
    "src/design/export/planes.rs",
    "tests/doc_facts/main.rs",
];

/// Keep each literal file key in one place. The spelling entry matches the exact
/// source line, while the path itself goes through the same file checks as every other item.
macro_rules! held_files {
    ($($file:expr,)* ; $($key:literal,)*) => {
        const HELD_TO_THE_TEXT_RULES: &[&str] = &[$($file,)* $($key,)*];
        const FILE_KEYS: &[Allow] = &[$(
            Allow {
                path: "tests/rules/main.rs",
                rule: pleochroma_rules::SPELLING,
                text: concat!(stringify!($key), ","),
                reason: "Literal source path in the list, checked against the crate on disk.",
            },
        )*];
    };
}

held_files! {
    // One line per file.
    "src/rough_plan/fit/objective.rs",
    "src/rough_plan/fit/polish.rs",
    "src/rough_plan/fit/tests_scored.rs",
    "src/native/tests/custom_material/gem_data.rs",
    "src/optimize/search/sweep.rs",
    "src/design/hinge.rs",
    "tests/doc_facts/color_fit.rs",
    "src/rough_plan/shape/hull/adopt_tests.rs",
    "src/design/tests/anchor_blocks.rs",
    "src/design/construct.rs",
    "tests/doc_facts/zoning_validation.rs",
    "src/design/export/planes/steps_tests.rs",
    "src/optimize/search/config.rs",
    "tests/doc_facts/shared_fixtures.rs",
    "tests/doc_facts/cut_meets.rs",
    "src/explore/moves/remove.rs",
    "src/explore/moves/split.rs",
    "src/explore/moves/girdle.rs",
    "src/explore/moves/merge.rs",
    "src/explore/helpers.rs",
    "src/optimize/tests/driven.rs",
    "src/optimize/tests/search_results/apply.rs",
    "tests/doc_facts/corpus_probe.rs",
    "src/rough_plan/orientation/tests_search_shared.rs",
    "src/rough_plan/orientation/mod.rs",
    "src/material/color/validation_tests.rs",
    "src/edit/apply_surface.rs",
    "src/rough_plan/fit/orient.rs",
    "src/optimize/tests/search_results/axial_tries.rs",
    "tests/doc_facts/source_tree.rs",
    "src/rough_plan/locate/mod.rs",
    "tests/doc_facts/file_lengths.rs",
    "tests/doc_facts/asc_import.rs",
    "tests/rules/zones.rs",
    "tests/rules/one_definition.rs",
    "src/design/tests/plane_ranges.rs",
    "tests/doc_facts/planner_and_edits.rs",
    "src/orbit/mod.rs",
    "src/orbit/model.rs",
    "src/edit/apply_frosting.rs",
    "tests/doc_facts/concave_table_row.rs",
    "src/rough_plan/shape/hull/inclusion.rs",
    "src/rough_plan/shape/tests_inclusions_lock.rs",
    "src/rough_plan/photometry/exif.rs",
    "src/rough_plan/photometry/noise.rs",
    "src/rough_plan/photometry/tests_encoding.rs",
    "src/rough_plan/photometry/consistency.rs",
    "src/rough_plan/photometry/decode.rs",
    "src/rough_plan/photometry/tests_cl_more.rs",
    "src/rough_plan/photometry/tests_raw.rs",
    "src/rough_plan/camera_spectral/calibrate.rs",
    "src/rough_plan/camera_spectral/response.rs",
    "src/rough_plan/camera_spectral/fallback.rs",
    "src/rough_plan/camera_spectral/backlight.rs",
    "src/rough_plan/camera_spectral/csv.rs",
    "src/rough_plan/photometry/demosaic.rs",
    "src/rough_plan/locate/triangulate/tests_inside.rs",
    "src/rough_plan/locate/test_support.rs",
    "src/rough_plan/locate/calibrate/diagonal.rs",
    "src/rough_plan/locate/trace.rs",
    "src/rough_plan/camera_spectral/linalg.rs",
    "src/rough_plan/uniform.rs",
    "src/rough_plan/shaped/grid.rs",
    "src/rough_plan/zoned_plan/tests_photo.rs",
    "src/rough_plan/zoned_plan/photo.rs",
    "src/rough_plan/zoned_plan/tests/hostile.rs",
    fit!("test_rng.rs"),
    fit!("test_timing.rs"),
    fit!("zones/test_support.rs"),
    "tests/zoning_validation/recovery/tests_generator.rs",
    "tests/zoning_validation/recovery/report.rs",
    "tests/zoning_validation/boundary.rs",
    "tests/zoning_validation/determinism.rs",
    "tests/zoning_validation/cross_check.rs",
    "tests/zoning_validation/timing_bench.rs",
    "tests/zoning_validation/synth/main_tracer.rs",
    "tests/zoning_validation/synth/metrics.rs",
    "src/optimize/apply.rs",
    "src/optimize/tests/apply_label.rs",
    "src/design/targets/search/tests.rs",
    "src/rough_plan/pipeline.rs",
    "src/rough_plan/pipeline/plain.rs",
    "src/rough_plan/pipeline/shaped.rs",
    "src/rough_plan/pipeline/stages.rs",
    "src/rough_plan/pipeline/fit_lanes.rs",
    "src/rough_plan/pipeline/tests_support.rs",
    "src/rough_plan/pipeline/tests_lanes.rs",
    "src/rough_plan/pipeline/tests_hooks.rs",
    "src/rough_plan/pipeline/tests_stages.rs",
    "src/rough_plan/plan.rs",
    "src/rough_plan/refine.rs",
    "src/rough_plan/fit/mod.rs",
    "src/material/gem_data/table.rs",
    "src/material/gem_data/table/rows_1.rs",
    "src/material/gem_data/table/rows_2.rs",
    "src/material/gem_data/table/rows_3.rs",
    "src/material/pattern/typical.rs",
    "src/meet_preservation/tests/authoring.rs",
    "src/design/cut_meets/brute_force_tests.rs",
    "tests/doc_facts/optimizer.rs",
    "src/optimize/tests/clean_code.rs",
    "src/optimize/tests/mod.rs",
    "src/optimize/candidate.rs",
    "src/optimize/candidate/solve_tests.rs",
    "src/optimize/tests/rich_quartz.rs",
    "src/optimize/search/multi.rs",
    "src/optimize/tests/candidate_search.rs",
    "src/optimize/tests/frosted_scoring.rs",
    "src/optimize/tests/timing_concave.rs",
    "examples/pgo_train_cutcore.rs",
    "src/rough_plan/locate/tests_rig.rs",
    "src/optimize/tests/timing_axial.rs",
    "src/optimize/tests/cost_probe.rs",
    "src/optimize/tests/fixtures.rs",
    "src/design/tests/fixtures.rs",
    "src/optimize/search/sweep/tests.rs",
    "tests/zoning_validation/recovery.rs",
    "tests/zoning_validation/suggestion.rs",
    fit!("zones/tests/refine.rs"),
    fit!("zones/tests/refine_base.rs"),
    "tests/zoning_validation/synth.rs",
    "tests/zoning_validation/synth/jpeg.rs",
    fit!("zones/segment.rs"),
    fit!("zones/edit.rs"),
    "tests/doc_facts/examples.rs",
    "src/rough_plan/shape/mesh/tests.rs",
    "src/rough_plan/fit/tests.rs",
    "src/meet_preservation/tests/branch.rs",
    "src/manufacturability/concave_checks/reference_tests.rs",
    "src/yield_metrics/report.rs",
    "src/meet_preservation/tests/census.rs",
    "src/rough_plan/fit/tests_mesh.rs",
    "src/optimize/tests/anchored.rs",
    fit!("solve/extremes/surrogate.rs"),
    "src/design/cut_meets/reanchor.rs",
    "src/design/cut_meets/stone_walk.rs",
    fit!("solve/models/chromophore.rs"),
    fit!("solve/select.rs"),
    fit!("solve/fitter/warnings.rs"),
    fit!("solve/problem/pass.rs"),
    fit!("solve/par.rs"),
    "src/optimize/options.rs",
    "src/optimize/tests/optimize_design.rs",
    "src/optimize/tests/search_results.rs",
    "src/optimize/tests/objective_weights.rs",
    fit!("solve/predict.rs"),
    "src/rough_plan/locate/tests.rs",
    "src/rough_plan/locate/result.rs",
    "src/rough_plan/locate/triangulate.rs",
    "src/rough_plan/locate/rig.rs",
    "src/rough_plan/photometry/tests_cl_cost.rs",
    "src/rough_plan/photometry/calibrate.rs",
    "src/rough_plan/photometry/srgb.rs",
    "src/rough_plan/shaped/dp_capped.rs",
    "tests/doc_facts/crate_docs.rs",
    "src/design/tests/documented_behaviour.rs",
    "src/design/tests/large_fixture_speed.rs",
    "src/design/tests/fresh_and_refractive.rs",
    "src/design/tests/asc_import.rs",
    "src/preform.rs",
    "src/rough_plan/shape/mesh/tests_triangulate.rs",
    "src/rough_plan/shape/mesh/tests_queries.rs",
    "src/rough_plan/shape/mesh/triangulate.rs",
    "src/rough_plan/shape/mesh/ray.rs",
    "src/rough_plan/shape/mesh/volume.rs",
    "src/rough_plan/zoned_plan/tests.rs",
    fit!("zones/tests/axis.rs"),
    fit!("zones/geometry.rs"),
    "src/rough_plan/zoned_plan/codec.rs",
    fit!("solve/output.rs"),
    fit!("zones/fit.rs"),
    fit!("zones/fit/radial.rs"),
    "tests/zoning_validation/synth/rig.rs",
    "tests/zoning_validation/synth/truth.rs",
    "tests/zoning_validation/main.rs",
    "src/optics_hints.rs",
    "src/yield_metrics/tests.rs",
    "src/manufacturability/tests/warning_texts.rs",
    "src/manufacturability/mod.rs",
    "src/edit/tests/annotations.rs",
    "src/edit/tests/property_test.rs",
    "src/lib.rs",
    "src/cutting_sheet/tests/diff_concave.rs",
    "src/cutting_sheet/tests.rs",
    "src/cutting_sheet/mod.rs",
    "src/cutting_sheet/diff.rs",
    "src/material/pattern/variant.rs",
    fit!("solve/mod.rs"),
    "src/material/pattern/variant_tests.rs",
    "src/material/pattern/typical_tests.rs",
    "src/material/tests.rs",
    "src/material/gem_data/tests.rs",
    "src/rough_plan/shape/hull/design_hull.rs",
    "src/rough_plan/shape/mesh/geometry.rs",
    "src/rough_plan/orientation/choices.rs",
    "src/manufacturability/warning.rs",
    "src/manufacturability/concave_checks.rs",
    "src/meet_preservation/network/census.rs",
    "src/meet_preservation/network/checks.rs",
    "src/proportions_windows.rs",
    "src/manufacturability/tests.rs",
    "src/manufacturability/tests/concave_tools.rs",
    "src/meet_preservation/tests/quantised.rs",
    "src/material/pattern/error.rs",
    "src/material/pattern/apply.rs",
    "src/material/pattern/convert.rs",
    "src/rough_plan/pareto.rs",
    "src/material/pattern/codec.rs",
    "src/rough_plan/types.rs",
    "src/material/custom_build.rs",
    "src/rough_plan/piece.rs",
    "src/material/catalogue.rs",
    "src/material/library_row.rs",
    "src/material/library_row/names.rs",
    "src/native/load/restore.rs",
    "src/rough_plan/locate/align.rs",
    "src/rough_plan/locate/solve.rs",
    "src/rough_plan/locate/reproject.rs",
    "src/rough_plan/photometry/tests.rs",
    "src/rough_plan/photometry/resample.rs",
    "src/rough_plan/photometry/mask.rs",
    "src/rough_plan/photometry/hdr.rs",
    "src/meet_preservation/provenance.rs",
    "src/manufacturability/mesh_checks.rs",
    "src/yield_metrics/fit.rs",
    "src/design/frosting.rs",
    "tests/frosting.rs",
    "src/design/concave/table_row.rs",
    "src/design/cut_meets/place_tests.rs",
    "src/material/selection.rs",
    "src/design/export/concave_frame.rs",
    "src/rough_plan/shaped/mod.rs",
    "src/rough_plan/shaped/tests_uniform_pass.rs",
    "src/rough_plan/parallel.rs",
    "src/rough_plan/shaped/tree.rs",
    "src/rough_plan/shaped/rows.rs",
    "src/material/library_row/tests/file_agreement.rs",
    "src/native/save.rs",
    "src/crystal_axis/presets.rs",
    "src/templates/tests.rs",
    "src/templates.rs",
    "src/templates/concave_fixture.rs",
    "src/templates/rows.rs",
    "src/native/tests/fixtures.rs",
    "src/native/tests/untouched_notes.rs",
    "src/templates/tests/meets.rs",
    "src/native/tests/imported_meet_and_drafts.rs",
    "src/optimize/tests/concave_scoring.rs",
    "src/optimize/tests/guard_pool.rs",
    "src/optimize/tests/multistart.rs",
    "src/optimize/multistart.rs",
    "src/optimize/provenance.rs",
    "src/optimize/pool.rs",
    "src/optimize/mod.rs",
    "src/rough_plan/shape/primitives.rs",
    "src/optimize/search.rs",
    "src/design/export/refractive.rs",
    "src/rough_plan/shape/inclusions.rs",
    "src/optimize/search/stages.rs",
    "src/design/export/concave.rs",
    "src/rough_plan/shape/hull/import.rs",
    "src/optimize/search/result/tests.rs",
    "src/optimize/search/result.rs",
    "src/rough_plan/shape/hull/outline.rs",
    "src/rough_plan/shape/mesh/inclusion.rs",
    "src/design/solve.rs",
    "src/design/effects_spec.rs",
    "src/optimize/search/descents.rs",
    "src/rough_plan/shape/mesh/repair.rs",
    "src/edit/edit_type/surface_label.rs",
    "src/design/cut_meets/solids.rs",
    "src/optimize/candidate/warnings.rs",
    "src/rough_plan/shape/mesh.rs",
    "src/design/surface.rs",
    "src/design/cut_meets/pick.rs",
    "src/rough_plan/orientation/resolved.rs",
    "src/design/cut_meets.rs",
    "src/rough_plan/rank.rs",
    "src/rough_plan/fit/ruled.rs",
    "src/design/cut_meets/types.rs",
    "src/rough_plan/shaped/uniform.rs",
    "src/rough_plan/shape/hull/faces.rs",
    "src/design/girdle_level/tests.rs",
    "src/rough_plan/shaped/refine.rs",
    "src/rough_plan/shaped/tests.rs",
    "src/rough_plan/shape/hull.rs",
    "src/design/targets/search.rs",
    "src/explore/base.rs",
    "src/resolve.rs",
    "src/rough_plan/shaped/tests_mesh_perf.rs",
    "src/rough_plan/shaped/tests_mesh.rs",
    "src/design/targets.rs",
    "src/rough_plan/shaped/tests_hulls.rs",
    "src/crystal_axis.rs",
    "src/rough_plan/shaped/tests_plan.rs",
    "src/rough_plan/shaped/tests_pose.rs",
    "src/design/tests/solve_with_cancellation.rs",
    "src/rough_plan/shaped/tests_dp.rs",
    "src/rough_plan/shaped/tests_common.rs",
    "src/design/tests/targets_centers.rs",
    "src/design/tests/targets.rs",
    "src/native/tests/dispersion_model.rs",
    "src/native/tests/custom_material.rs",
    "src/crystal_axis/rules.rs",
    fit!("zones/candidates.rs"),
    fit!("zones/mod.rs"),
    "src/rough_plan/placement.rs",
    "src/rough_plan/mod.rs",
    "tests/zoning_validation/bench_setup.rs",
    "src/native/design_load.rs",
    "src/native/unknown_keys.rs",
    "src/native/effects_io.rs",
    "src/native/design_file.rs",
    "src/rough_plan/shape/mod.rs",
    "src/rough_plan/shape/hull/exact.rs",
    "src/rough_plan/shape/hull/grow.rs",
    "src/rough_plan/shape/base.rs",
    "src/rough_plan/shape/tests_error_mapping.rs",
    "src/rough_plan/shape/tests_pebble.rs",
    "src/rough_plan/shape/tests_inclusion_recipes.rs",
    "src/rough_plan/shape/tests_inclusions_analytic.rs",
    "src/native/convert.rs",
    "src/native/snapshot.rs",
    "src/design/mod.rs",
    "src/crystal_axis/plan_record.rs",
    "src/native/tests/mod.rs",
    "src/edit/tests/relations.rs",
    "src/material/pattern.rs",
    "src/edit/tests/replace_schedule.rs",
    "src/native/tests/loader_and_writer_checks.rs",
    "src/native/variant_io/tests.rs",
    "src/native/variant_io.rs",
    "src/material/pattern/codec_tests.rs",
    "src/edit/tests/guards.rs",
    "src/edit/apply_concave.rs",
    "src/edit/check.rs",
    "src/edit/apply.rs",
    fit!("solve/problem/lab.rs"),
    fit!("solve/problem/residuals.rs"),
    fit!("solve/diagnostics.rs"),
    fit!("solve/outer.rs"),
    fit!("solve/fitter.rs"),
    fit!("solve/tests/timing_fit.rs"),
    "src/orbit/edit.rs",
    "src/cutting_sheet/build.rs",
    "src/design/cutting_order/tests.rs",
    "src/edit/history.rs",
    "src/design/labelling/tests.rs",
    "src/edit/tests/batch_and_describe.rs",
    "src/design/tests/resolve_dirty_equivalence.rs",
    "src/edit/tests/history_steps.rs",
    "src/design/tier.rs",
    "src/edit/tests/undo_redo_and_validation.rs",
    "src/design/relation/tests.rs",
    "src/edit/tests/restore_path.rs",
    "src/rough_plan/tests.rs",
    "src/rough_plan/tests_stone_cap.rs",
    "src/rough_plan/tests_brute.rs",
    "src/rough_plan/tests_lp_failure.rs",
    "src/rough_plan/lp.rs",
    "src/rough_plan/tests_input.rs",
    "src/rough_plan/shaped/tests_solver_perf.rs",
    "src/rough_plan/tests_lp_dual.rs",
    "src/rough_plan/shape/mesh/build.rs",
    "src/rough_plan/shape/mesh/tests/blockers.rs",
    "src/rough_plan/orientation/tests_merge.rs",
    "src/rough_plan/camera_spectral/tests.rs",
    "src/rough_plan/photometry/tests_mask_and_raw.rs",
    "tests/meet_masts_golden.rs",
    "src/optimize/search/rows/tests.rs",
    "src/optimize/look.rs",
    "src/meet_preservation/tests/walks.rs",
    "src/rough_plan/photometry/mod.rs",
    "src/meet_preservation/tests.rs",
    "src/meet_preservation/shape.rs",
    "src/rough_plan/photometry/raw.rs",
    "src/rough_plan/photometry/linear.rs",
    "src/design/cut_meets/shared_tests.rs",
    "src/rough_plan/fit/tests_search.rs",
    "src/rough_plan/orientation/tests.rs",
    "src/rough_plan/orientation/tests_search.rs",
    "src/rough_plan/shaped/tests_timing_uniform.rs",
    "src/rough_plan/orientation/tests_lock.rs",
    "src/rough_plan/shaped/tests_rules.rs",
    "src/rough_plan/orientation/lock.rs",
    "src/rough_plan/shaped/tests_stone_cap.rs",
    "src/rough_plan/shaped/clip/tests.rs",
    "src/rough_plan/shaped/clip.rs",
    "src/design/export/tests/refractive.rs",
    "src/rough_plan/shape/tests_inclusions_primitives.rs",
    "src/design/export/tests.rs",
    "src/design/tests/core_costs.rs",
    "src/design/tests/mod.rs",
    "src/design/export/schedule.rs",
    "src/orbit/tests.rs",
    "src/design/cut_meets/tests.rs",
    "src/rough_plan/shape/hull/simplify.rs",
    "src/edit/tests/coalescing.rs",
    "src/edit/tests/remap_and_schedule.rs",
    "src/rough_plan/shape/hull/quick.rs",
    "src/design/export/concave_frame_tests.rs",
    "src/design/export/concave_tests.rs",
    "src/edit/tests/concave_flat_interplay.rs",
    "tests/surface/main.rs",
    "src/crystal_axis/sentence.rs",
    "src/cutting_sheet/orientation.rs",
    "src/rough_plan/shaped/tests_grid_cap.rs",
    "src/rough_plan/tests_design_cap.rs",
    "src/rough_plan/tests_rules.rs",
    "src/native/dispersion_dto.rs",
    "src/native/tests/pattern.rs",
    "src/native/tests/color_variant.rs",
    "src/test_support.rs",
    "src/native/tests/damaged_and_future_values.rs",
    "src/design/render_effects.rs",
    "src/design/cut_meets/pick/tests.rs",
    "src/rough_plan/tests_lp.rs",
    "src/rough_plan/tests_assembly.rs",
    "src/rough_plan/shaped/dp.rs",
    "src/material/color.rs",
    "src/material/library_row/tests.rs",
    "src/material/pattern/tests.rs",
    "src/rough_plan/shape/mesh/tests_defects.rs",
    "src/cutting_sheet/tests/template.rs",
    "src/rough_plan/shape/tests_inclusion.rs",
    "src/rough_plan/shape/tests_hull.rs",
    "src/material/selection_tests.rs",
    "tests/rules/main.rs",
    "tests/doc_facts/main.rs",
    "tests/doc_facts/format_versions.rs",
    ;
    // Literal paths whose directory is a Rust module name.
    "src/rough_plan/colour_fit/zones/tests.rs",
    "src/rough_plan/colour_fit/forward/parallel.rs",
    "src/rough_plan/colour_fit/forward/tests_rig.rs",
    "src/rough_plan/colour_fit/forward/tests_more.rs",
    "src/rough_plan/colour_fit/forward/tests_more/light.rs",
    "src/rough_plan/colour_fit/forward/tests_more/record_cache.rs",
    "src/rough_plan/colour_fit/forward/tests_more/spectral.rs",
    "src/rough_plan/colour_fit/forward/records.rs",
    "src/rough_plan/colour_fit/forward/assemble.rs",
    "src/rough_plan/colour_fit/forward/compress.rs",
    "src/rough_plan/colour_fit/forward/cache.rs",
    "src/rough_plan/colour_fit/forward/cache/files.rs",
    "src/rough_plan/colour_fit/forward/lighting.rs",
    "src/rough_plan/colour_fit/forward/evaluate.rs",
    "src/rough_plan/colour_fit/zones/tests/overlay.rs",
    "src/rough_plan/colour_fit/zones/tests_pipeline.rs",
    "src/rough_plan/colour_fit/zones/suggest.rs",
    "src/rough_plan/colour_fit/zones/overlay.rs",
    "src/rough_plan/colour_fit/forward/trace.rs",
    "src/rough_plan/colour_fit/forward/mod.rs",
    "src/rough_plan/colour_fit/solve/linalg.rs",
    "src/rough_plan/colour_fit/solve/lm.rs",
    "src/rough_plan/colour_fit/solve/extremes.rs",
    "src/rough_plan/colour_fit/solve/models.rs",
    "src/rough_plan/colour_fit/solve/tests/priors.rs",
    "src/rough_plan/colour_fit/solve/tests/pipeline.rs",
    "src/rough_plan/colour_fit/solve/tests.rs",
    "src/rough_plan/colour_fit/solve/tests/diag.rs",
    "src/rough_plan/colour_fit/solve/problem.rs",
    "src/rough_plan/colour_fit/solve/seam.rs",
    "src/rough_plan/colour_fit/solve/basis_table.rs",
    "src/rough_plan/colour_fit/solve/tests/warm.rs",
    "src/rough_plan/colour_fit/solve/tests/passes.rs",
    "src/rough_plan/colour_fit/solve/tests/more.rs",
    "src/rough_plan/colour_fit/solve/fitter/multistart.rs",
    "src/rough_plan/colour_fit/solve/fitter/posterior.rs",
}

#[test]
fn every_source_file_is_wired_and_well_encoded() {
    let scan = Scan::standard(Path::new(env!("CARGO_MANIFEST_DIR")));
    let breaches: Vec<Breach> = scan
        .check()
        .expect("the crate sources can be read")
        .into_iter()
        .filter(|breach| breach.rule == UNWIRED_FILE || breach.rule == ENCODING)
        .collect();
    pleochroma_rules::assert_breaches_allowed(&breaches, WHOLE_CRATE_ALLOW);
}

// No module of the crate (`src`, `tests`, `benches`, `examples`, the build script)
// names its file with a path attribute; the module tree matches the folder tree.
pleochroma_rules::path_attribute_test!(no_module_names_its_file_with_a_path_attribute);

#[test]
fn the_listed_files_follow_every_rule() {
    let mut scan = Scan::new(Path::new(env!("CARGO_MANIFEST_DIR")));
    for file in HELD_TO_EVERY_RULE {
        scan = scan.file(file);
    }
    let breaches: Vec<Breach> = scan.check().expect("the crate sources can be read");
    pleochroma_rules::assert_breaches_allowed(&breaches, &[]);
}

/// The files of `HELD_TO_THE_TEXT_RULES` are held to file length, spelling, wording and
/// encoding. A listed file that does not exist fails here (the scan cannot read it), and an
/// empty list fails too, so the test can never be vacuous.
#[test]
fn the_listed_files_follow_the_text_rules() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert!(
        !HELD_TO_THE_TEXT_RULES.is_empty(),
        "an empty file list would test nothing"
    );
    let mut scan = Scan::new(base);
    for file in HELD_TO_THE_TEXT_RULES {
        assert!(
            base.join(file).is_file(),
            "listed file does not exist: {file}"
        );
        scan = scan.file(file);
    }
    let breaches: Vec<Breach> = scan.check().expect("the listed files can be read");
    let allowed = [FILE_KEYS, spelling::LITERAL_KEYS, allow_wording::LINE_KEYS].concat();
    pleochroma_rules::assert_breaches_allowed_in_files(&breaches, &allowed, allow_wording::FILES);
}

/// `shape/tests_inclusions_analytic.rs` is held to the 800-line limit by the text rules list
/// and is under it.
#[test]
fn the_analytic_inclusion_tests_stay_under_the_file_limit() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let file = "src/rough_plan/shape/tests_inclusions_analytic.rs";
    assert!(
        HELD_TO_THE_TEXT_RULES.contains(&file),
        "{file} is not held to the text rules"
    );
    let lines = std::fs::read_to_string(base.join(file))
        .expect("the file is UTF-8")
        .lines()
        .count();
    assert!(lines <= 800, "{file} has {lines} lines, the limit is 800");
}

/// The whole crate (`src`, `tests`, `benches`, `examples`, the build script) holds
/// no `#[allow]`, `#[expect]` or `cfg_attr(.., allow/expect(..))` lint attribute in code; a
/// sample inside a comment or a string literal is not code and not a breach. The scan covers
/// every listed file and all the rest of the crate. The self-checks prove
/// the rule still sees a plain and a `cfg_attr` attribute.
#[test]
fn the_whole_crate_holds_no_lint_attribute() {
    let sample = pleochroma_rules::check_source(
        "a.rs",
        b"#[expect(clippy::x)]\nfn f() {}\n",
        &pleochroma_rules::Rules::DEFAULT,
    );
    assert!(sample.iter().any(|b| b.rule == LINT_ATTRIBUTE));
    let nested = pleochroma_rules::check_source(
        "b.rs",
        b"#![cfg_attr(target_os = \"android\", expect(clippy::x))]\nfn f() {}\n",
        &pleochroma_rules::Rules::DEFAULT,
    );
    assert!(nested.iter().any(|b| b.rule == LINT_ATTRIBUTE));
    let breaches: Vec<Breach> = Scan::standard(Path::new(env!("CARGO_MANIFEST_DIR")))
        .check()
        .expect("the crate sources can be read")
        .into_iter()
        .filter(|breach| breach.rule == LINT_ATTRIBUTE)
        .collect();
    pleochroma_rules::assert_breaches_allowed(&breaches, &[]);
}

/// The legacy triple of a color variant is solved where a file is written, never kept in
/// a process-wide cache: `native/variant_io.rs` holds no static, lazy cell, thread-local or lock.
#[test]
fn the_variant_color_code_holds_no_process_wide_cache() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text =
        std::fs::read_to_string(base.join("src/native/variant_io.rs")).expect("the file is UTF-8");
    // The lifetime `'static` is no static item; without it a `static` item still shows.
    let text = text.replace("'static ", "");
    for token in ["static ", "LazyLock", "OnceLock", "thread_local", "Mutex"] {
        assert!(!text.contains(token), "variant_io.rs holds `{token}`");
    }
    // The triple a document keeps is owned by that document's memo, never by the process.
    let memo = std::fs::read_to_string(base.join("src/native/compat_color.rs"))
        .expect("the file is UTF-8")
        .replace("'static ", "");
    for token in ["static ", "LazyLock", "OnceLock", "thread_local"] {
        assert!(!memo.contains(token), "compat_color.rs holds `{token}`");
    }
}
