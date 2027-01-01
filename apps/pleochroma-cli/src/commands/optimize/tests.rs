//! Tests of the `optimize` command: the run plan, the reports and the written design.

use super::*;
use crate::{
    load::from_bytes,
    outcome::{EXIT_DESIGN, EXIT_OK},
    testing,
};
use pleochroma_cut_core::{
    CANONICAL_LIGHTING_PRESET, LookGuard, PreformSpec, ScheduleMeta, ShareView,
};
use std::path::PathBuf;

fn args(budget: usize) -> OptimizeArgs {
    OptimizeArgs {
        design: PathBuf::new(),
        preset: ObjectivePreset::Balanced,
        budget,
        starts: 1,
        seed: 0,
        vary_anchored: false,
        candidates: 1,
        keep_look: false,
        share_tolerance: None,
        share_floor: None,
        share_view: None,
        row_search: false,
        row_share: None,
        json: false,
        out: None,
        db: None,
    }
}

fn loaded() -> Loaded {
    Loaded::in_memory(testing::brilliant_at_172(), "brilliant.psdd")
}

#[test]
fn a_pinned_design_is_varied_about_its_girdle_edges_by_default() {
    let design = testing::brilliant_at_172();
    let analysis = analyze(&design);
    let (plan, vary) = plan_for(&design, &analysis, &args(30)).expect("a plan");
    assert!(vary, "every tier of the brilliant is pinned");
    assert!(plan.options.vary_anchored);
    assert!(
        !plan.options.anchor_hinges.is_empty(),
        "the hinges are measured"
    );
    assert_eq!(plan.config.max_evaluations, 30);
    assert_eq!(plan.config.seed, 0);
    assert_eq!(plan.options.keep_candidates, 1);
    assert!(
        plan.options.min_girdle_fraction.is_some(),
        "the girdle is kept"
    );
}

#[test]
fn keep_look_and_its_tuning_reach_the_plan() {
    let design = testing::brilliant_at_172();
    let analysis = analyze(&design);
    let (free, _) = plan_for(&design, &analysis, &args(30)).expect("a plan");
    assert_eq!(free.options.look_guard, None);
    assert_eq!(free.options.row_search, None);
    assert!(free.options.look_badges);

    let mut wanted = args(30);
    wanted.keep_look = true;
    let (plain, _) = plan_for(&design, &analysis, &wanted).expect("a plan");
    assert_eq!(plain.options.look_guard, Some(LookGuard::DEFAULT));
    assert_eq!(
        plain.options.row_search, None,
        "the row search is asked for"
    );
    assert!(!plain.options.look_badges);

    wanted.row_search = true;
    let (rows, _) = plan_for(&design, &analysis, &wanted).expect("a plan");
    assert_eq!(rows.options.row_search, Some(RowSearch::DEFAULT));
    assert_eq!(rows.options.look_guard, Some(LookGuard::DEFAULT));
    wanted.row_search = false;

    wanted.share_tolerance = Some(0.3);
    wanted.share_floor = Some(0.01);
    wanted.share_view = Some(ShareView::TrueArea);
    wanted.row_share = Some(0.25);
    let (tuned, _) = plan_for(&design, &analysis, &wanted).expect("a plan");
    assert_eq!(
        tuned.options.look_guard,
        Some(LookGuard {
            share_tolerance: 0.3,
            share_floor: 0.01,
            keep_row_order: true,
            share_view: ShareView::TrueArea,
        })
    );
    assert_eq!(
        tuned.options.row_search,
        Some(RowSearch { budget_share: 0.25 }),
        "a share alone turns the row search on"
    );

    wanted.keep_look = false;
    let (free_again, _) = plan_for(&design, &analysis, &wanted).expect("a plan");
    assert_eq!(
        free_again.options.row_search, None,
        "no row search without the look guard, whatever the flags say"
    );
}

#[test]
fn a_free_report_has_a_look_column_and_a_json_look_per_candidate() {
    let text = execute(&loaded(), &Catalogue::default(), &args(12))
        .expect("searches")
        .stdout;
    let header = text
        .lines()
        .find(|line| line.starts_with("Rank"))
        .expect("the table header");
    assert!(header.ends_with("Look"), "{header}");
    let start = text
        .lines()
        .find(|line| line.starts_with("Start"))
        .expect("a Start row");
    assert!(start.ends_with(" -"), "the start row has no badge: {start}");

    let mut wanted = args(12);
    wanted.json = true;
    let json: Value = serde_json::from_str(
        &execute(&loaded(), &Catalogue::default(), &wanted)
            .expect("searches")
            .stdout,
    )
    .expect("valid JSON");
    assert_eq!(json["keep_look"], false);
    for candidate in json["candidates"].as_array().expect("candidates") {
        assert!(candidate["look"]["kept"].is_boolean(), "{candidate}");
        assert!(candidate["look"]["lines"].is_array(), "{candidate}");
    }
}

#[test]
fn the_objective_and_seed_reach_the_search() {
    let design = testing::brilliant_at_172();
    let analysis = analyze(&design);
    let mut wanted = args(10);
    wanted.preset = ObjectivePreset::LowWindowing;
    wanted.seed = 7;
    wanted.candidates = 3;
    let (plan, _) = plan_for(&design, &analysis, &wanted).expect("a plan");
    assert_eq!(plan.config.seed, 7);
    assert_eq!(plan.config.weights, ObjectivePreset::LowWindowing.weights());
    assert_eq!(plan.options.keep_candidates, 3);
}

#[test]
fn a_design_that_does_not_close_is_refused() {
    let empty = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        Vec::new(),
    );
    let loaded = Loaded::in_memory(empty, "empty.psdd");
    let error = execute(&loaded, &Catalogue::default(), &args(10)).expect_err("no stone");
    assert_eq!(error.code, EXIT_DESIGN, "{}", error.message);
}

#[test]
fn a_short_search_reports_a_start_row_and_a_status() {
    let outcome = execute(&loaded(), &Catalogue::default(), &args(12)).expect("searches");
    assert_eq!(outcome.exit, EXIT_OK);
    assert_eq!(outcome.files.len(), 0);
    let text = outcome.stdout;
    assert!(text.contains("Objective:"), "{text}");
    // The ranking table: a header line and the unchanged design as its first row.
    assert!(text.lines().any(|line| line.starts_with("Rank")), "{text}");
    assert!(text.lines().any(|line| line.starts_with("Start")), "{text}");
    // The header labels are padded to the longest one ("Objective:"), so the number of
    // spaces after "Material:" is not part of what the line says.
    let material = text
        .lines()
        .find_map(|line| line.strip_prefix("Material:"))
        .expect("a Material line");
    assert_eq!(material.trim(), "refractive index 1.7200", "{text}");
}

#[test]
fn the_tone_presets_reach_the_search_and_the_report_names_the_goal() {
    let design = testing::brilliant_at_172();
    let analysis = analyze(&design);
    let mut wanted = args(10);
    wanted.preset = ObjectivePreset::LightenDark;
    let (plan, _) = plan_for(&design, &analysis, &wanted).expect("a plan");
    assert_eq!(plan.config.weights, ObjectivePreset::LightenDark.weights());
    let outcome = execute(&loaded(), &Catalogue::default(), &wanted).expect("searches");
    assert!(outcome.stdout.contains("Tone"), "{}", outcome.stdout);
    assert!(
        outcome
            .stdout
            .contains("the search favored a lighter stone"),
        "{}",
        outcome.stdout
    );
}

#[test]
fn the_same_search_gives_the_same_report() {
    let first = execute(&loaded(), &Catalogue::default(), &args(10)).expect("searches");
    let second = execute(&loaded(), &Catalogue::default(), &args(10)).expect("searches");
    assert_eq!(first.stdout, second.stdout);
}

#[test]
fn end_to_end_a_file_is_written_exactly_when_a_candidate_was_found() {
    let design = testing::brilliant_at_172();
    let input = testing::write_design("optimize-e2e.psdd", &design);
    let target = testing::temp_path("optimize-e2e-out.psdd")
        .to_string_lossy()
        .into_owned();
    let outcome = testing::run(&[
        "optimize",
        &input,
        "--budget",
        "20",
        "--candidates",
        "1",
        "--json",
        "--out",
        &target,
    ]);
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    let value: Value = serde_json::from_str(&outcome.stdout).expect("valid JSON");
    // The face-up tone is always reported, weighted or not, under the run's own light.
    assert_eq!(
        value["tone_lighting"],
        lighting_name(CANONICAL_LIGHTING_PRESET),
        "{}",
        outcome.stdout
    );
    assert!(value["tone_goal"].is_null(), "{}", outcome.stdout);
    assert!(
        value["start"]["tone"]["l_star"].is_number(),
        "{}",
        outcome.stdout
    );
    assert_eq!(
        value["start"]["tone"]["srgb"].as_array().map(Vec::len),
        Some(3)
    );
    let found = !value["candidates"]
        .as_array()
        .expect("candidates")
        .is_empty();
    assert_eq!(
        outcome.files.len(),
        usize::from(found),
        "{}",
        outcome.stdout
    );
    if found {
        let saved = testing::file_text(&outcome, &target).expect("the design is saved");
        let again = from_bytes("saved.psdd", saved.as_bytes()).expect("opens");
        assert_ne!(testing::shape(&again.design), testing::shape(&design));
        assert_eq!(value["written"], target.as_str());
    } else {
        assert!(
            outcome.stderr.contains("nothing was written"),
            "{}",
            outcome.stderr
        );
        assert!(value["written"].is_null());
    }
}

/// The start row of a short search over `design`, as JSON.
fn start_of(design: Design) -> Value {
    let loaded = Loaded::in_memory(design, "fixture.psdd");
    let mut wanted = args(10);
    wanted.json = true;
    // Every tier of the fixture is a pinned (scale reference) one, as in the brilliant the
    // other tests use, so nothing is free without turning the anchored tiers about their
    // girdle edges. The tab does that by default (`default_vary_anchored`); say it here.
    wanted.vary_anchored = true;
    let outcome = execute(&loaded, &Catalogue::default(), &wanted).expect("searches");
    let value: Value = serde_json::from_str(&outcome.stdout).expect("valid JSON");
    value["start"].clone()
}

/// Fails when the report of a search does not name the figure model of its values.
#[test]
fn the_json_names_the_figure_model() {
    let mut wanted = args(10);
    wanted.json = true;
    let outcome = execute(&loaded(), &Catalogue::default(), &wanted).expect("searches");
    let value: Value = serde_json::from_str(&outcome.stdout).expect("valid JSON");
    assert_eq!(value["figure_model"], 2);
    let text = execute(&loaded(), &Catalogue::default(), &args(10)).expect("searches");
    assert!(
        text.stdout.contains("\nFigure model 2\n"),
        "{}",
        text.stdout
    );
}

/// `--json` keeps `score` as the internal loss and adds `display_score`, `100 - score`
/// (higher is better), which is the figure the text table prints.
#[test]
fn the_json_keeps_the_loss_and_adds_the_display_score() {
    let start = start_of(testing::brilliant_at_172());
    let loss = start["score"].as_f64().expect("the loss");
    let shown = start["display_score"].as_f64().expect("the display score");
    assert!(
        (loss + shown - 100.0).abs() < 0.011,
        "loss {loss} and display score {shown} must add up to 100"
    );
    assert!((0.0..=100.0).contains(&shown), "{shown}");

    let text = execute(&loaded(), &Catalogue::default(), &args(10))
        .expect("searches")
        .stdout;
    let row = text
        .lines()
        .find(|line| line.starts_with("Start"))
        .expect("a Start row");
    assert!(
        row.contains(&format!("{shown:.2}")),
        "the table shows the display score {shown:.2}: {row}"
    );
}

/// The search scores the stone with its concave tools: the start row of the concave
/// fixture is not the start row of the same design without its concave tiers, and its
/// yield loss (the carved volume against the same rough) is the larger.
#[test]
fn a_concave_design_is_searched_with_its_tools() {
    let carved = start_of(testing::concave());
    let shell = start_of(testing::concave_shell());
    assert_ne!(carved, shell, "the tools are part of the start row");
    let loss = |start: &Value| start["yield_loss_pct"].as_f64().expect("a yield loss");
    assert!(loss(&carved) > loss(&shell), "{carved} against {shell}");
}

#[test]
fn the_change_table_reads_magnitudes_and_a_difference_with_its_sign() {
    let mut design = testing::brilliant_at_172();
    let tier = design
        .tier_position_by_name("Pavilion Main")
        .expect("the standard brilliant has a Pavilion Main");
    design.tiers[tier].angle_deg = -41.0;
    let rows = change_rows(
        &design,
        &[AngleChange {
            index: tier,
            from_deg: -41.0,
            to_deg: -41.5,
        }],
    );
    // The stored angles are negative; the report shows 41 and 41.5, and half a degree
    // steeper is +0.5 whichever side of the girdle the tier is on.
    assert_eq!(
        rows,
        vec![vec![
            (tier + 1).to_string(),
            "Pavilion Main".to_string(),
            "41.0000".to_string(),
            "41.5000".to_string(),
            "+0.5000".to_string(),
        ]]
    );
}

#[test]
fn the_change_table_names_an_old_style_tier_by_its_standard_code() {
    let mut design = testing::brilliant_at_172();
    let tier = design
        .tier_position_by_name("Pavilion Main")
        .expect("the standard brilliant has a Pavilion Main");
    design.tiers[tier].name = "3".to_string();
    let code = pleochroma_cut_core::compute_tier_labels(&design.tiers)[tier]
        .code
        .clone();
    let rows = change_rows(
        &design,
        &[AngleChange {
            index: tier,
            from_deg: -41.0,
            to_deg: -40.0,
        }],
    );
    assert_eq!(rows[0][1], code);
    assert_ne!(rows[0][1], "3", "the old-style name is not shown");
    assert_eq!(rows[0][4], "-1.0000", "one degree flatter");
}
