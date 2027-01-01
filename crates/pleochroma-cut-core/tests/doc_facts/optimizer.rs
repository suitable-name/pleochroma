//! Doc facts of `pleochroma-cut-core`: the optimizer's texts against the
//! code they describe, and the shape of the bench and of the public surface.

const MOD: &str = include_str!("../../src/optimize/mod.rs");
const POLISH: &str = include_str!("../../src/optimize/polish.rs");
const COST_PROBE: &str = include_str!("../../src/optimize/tests/cost_probe.rs");
const CONFIG: &str = include_str!("../../src/optimize/search/config.rs");
const STAGES: &str = include_str!("../../src/optimize/search/stages.rs");
const OBJECTIVE: &str = include_str!("../../src/optimize/objective.rs");
const PROVENANCE: &str = include_str!("../../src/optimize/provenance.rs");
const MATERIALIZE: &str = include_str!("../../src/optimize/materialize.rs");
const CONSTRAINED: &str = include_str!("../../src/optimize/constrained.rs");
const BENCH: &str = include_str!("../../benches/candidate_eval.rs");
const MULTISTART: &str = include_str!("../../src/optimize/multistart.rs");
const MULTI: &str = include_str!("../../src/optimize/search/multi.rs");

/// The body of `declaration` in `text`: the lines after it up to the first line that is a
/// closing brace at the declaration's own indent.
fn body_of<'a>(text: &'a str, declaration: &str) -> Vec<&'a str> {
    let mut lines = text.lines();
    for line in lines.by_ref() {
        if line.trim_start().starts_with(declaration) {
            break;
        }
    }
    lines.take_while(|line| line.trim() != "}").collect()
}

/// The module doc does not call the search single-threaded, and does not say the
/// pair-level threads are the only parallelism (the lanes of a multi-start run are another).
#[test]
fn the_module_doc_does_not_deny_the_threads_the_search_uses() {
    for phrase in ["no threading of its own", "only parallelism available"] {
        assert!(
            !MOD.contains(phrase),
            "optimize/mod.rs still says: {phrase}"
        );
    }
    assert!(MOD.contains("scoped threads of its own"));
    assert!(MOD.contains("lanes of a multi-start run"));
}

/// The cost rule reads the same everywhere: eight evaluations per free tier are
/// fewer than four sweeps for any number of tiers (a sweep costs `2 * free + 4`), never "eight
/// sweeps".
#[test]
fn the_cost_rule_is_stated_as_fewer_than_four_sweeps() {
    assert!(!MOD.contains("each start gets eight sweeps"));
    assert!(MOD.contains("fewer than four"));
    assert!(MOD.contains("sweeps, since a sweep costs `2 * free + 4` evaluations"));
    assert!(CONFIG.contains("fewer than four sweeps"));
}

/// The polish stage's doc names the function that wires in the scoring closure, and the
/// cost probe's command line has the test flags after the `--`.
#[test]
fn the_polish_doc_and_the_probe_command_name_what_exists() {
    assert!(POLISH.contains("search::stages::run_polish_stage"));
    assert!(!POLISH.contains("search::stages::run_search` wires"));
    assert!(STAGES.contains("pub(super) fn run_polish_stage("));
    assert!(COST_PROBE.contains("--lib cost_probe -- --ignored --nocapture"));
    assert!(!COST_PROBE.contains("--ignored --nocapture cost_probe"));
}

/// The rationale of `OptimizeConfig::lighting` is the comparability of runs, not "the
/// preset the viewport shows" (every desktop caller passes the canonical preset).
#[test]
fn the_lighting_field_is_not_motivated_by_the_viewport() {
    assert!(!CONFIG.contains("viewport shows"));
    assert!(CONFIG.contains("scores stay comparable between runs"));
}

/// The bench times the path the application runs, not only its pieces: the projection,
/// the shared-geometry gate and score, and whole `optimize_design_with` runs.
#[test]
fn the_bench_times_the_path_the_application_runs() {
    for name in [
        "fn project_preserved_design_rbc445(",
        "fn optimize_design_with_rbc445(",
        "fn optimize_design_with_guard_rbc445(",
        "fn build_solid_mesh_and_measure_rbc445(",
        "fn score_finished_design_fast_rbc445(",
        "fn check_manufacturability_flat_with_geometry_rbc445(",
    ] {
        assert!(BENCH.contains(name), "the bench lacks {name}");
    }
    assert!(BENCH.contains("project_preserved_design("));
    assert!(BENCH.contains("optimize_design_with("));
}

/// The public objective wrappers without a caller are gone, `matches_scoring`
/// with them; the entry points the application uses stay.
#[test]
fn the_unused_public_objective_wrappers_are_gone() {
    for name in [
        "pub fn evaluate_objective_threaded(",
        "pub fn evaluate_objective_with_tone(",
        "pub fn evaluate_objective_with_tone_under(",
        "pub fn evaluate_objective_with_tone_under_threaded(",
        "pub fn evaluate_objective_under_threaded(",
        "pub fn evaluate_objective_geom_under_threaded(",
        "pub fn evaluate_objective_geom_under(",
        "pub fn evaluate_objective_with_tone_geom_under_threaded(",
        "pub fn evaluate_objective_under(",
        "pub fn evaluate_objective_finished_under(",
        "pub fn evaluate_objective_finished_under_threaded(",
        "pub fn evaluate_objective_with_observed_tone_finished_under_threaded(",
    ] {
        assert!(!OBJECTIVE.contains(name), "objective.rs still has {name}");
    }
    assert!(
        !PROVENANCE.contains("matches_scoring"),
        "no caller, removed"
    );
    assert!(OBJECTIVE.contains("pub fn evaluate_objective_with_observed_tone_finished_threaded("));
    assert!(OBJECTIVE.contains("pub fn evaluate_objective_finished("));
}

/// No field of the multi-start driver's types exists for the tests only: production types
/// are not shaped by their tests (the tests read the driver through a probe on their engine),
/// and `PolishResult` carries only what production reads.
#[test]
fn the_search_types_have_no_test_only_fields() {
    for (file, text, declaration) in [
        (
            "multistart.rs",
            MULTISTART,
            "pub(super) struct StartState {",
        ),
        (
            "multistart.rs",
            MULTISTART,
            "pub(super) struct MultiOutcome {",
        ),
    ] {
        let body = body_of(text, declaration);
        assert!(body.len() > 5, "{file}: {declaration} not found");
        assert!(
            body.iter().all(|line| !line.contains("cfg(test)")),
            "{file}: {declaration} has a #[cfg(test)] field"
        );
    }
    assert!(
        !MULTISTART.contains("best_angles"),
        "MultiOutcome::best_angles is back"
    );
    assert!(
        !MULTI.contains("fn free_angles("),
        "the real engine fills a test-only angles field again"
    );
    let polish = body_of(POLISH, "pub(super) struct PolishResult {");
    let fields: Vec<&str> = polish
        .iter()
        .filter_map(|line| line.trim().strip_prefix("pub(super) "))
        .filter_map(|field| field.split(':').next())
        .collect();
    assert_eq!(fields, ["evaluations", "cancelled"]);
}

/// The materialization error is `#[non_exhaustive]`, has no blanket conversion to a
/// tier-0 edit error, and the hinge floor in the projection is the named constant, not a
/// second literal.
#[test]
fn the_materialization_error_and_the_hinge_floor_are_clean() {
    let lines: Vec<&str> = MATERIALIZE.lines().collect();
    let at = lines
        .iter()
        .position(|line| *line == "pub enum MaterializeError {")
        .expect("the enum is declared");
    assert_eq!(lines[at - 1], "#[non_exhaustive]");
    assert!(!MATERIALIZE.contains("impl From<MaterializeError> for EditError"));
    assert!(MATERIALIZE.contains("pub fn into_edit_error(self, tier_count: usize)"));
    assert!(CONSTRAINED.contains("mast <= MIN_HINGE_MAST"));
    assert!(!CONSTRAINED.contains("mast <= 1e-9"));
}
