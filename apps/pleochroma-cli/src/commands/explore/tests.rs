//! The reports of `explore` built from a hand-made result (no run needed), the progress lines, the
//! files of `--write-designs`, and one real run at the Quick size.

use super::{
    ProgressLines, Run, config_for,
    figures::{Group, Row},
    json, path_files, run_streaming, text,
};
use crate::{
    args::{Command, ExploreArgs, lighting_name, parse},
    load::{Loaded, from_bytes},
    materials::Catalogue,
    outcome::{EXIT_IO, EXIT_OK},
    testing,
};
use pleochroma::color::metrics::{PATTERN_MODEL_VERSION, PatternFigures, TiltMeans, TiltWindow};
use pleochroma_cut_core::{
    CANONICAL_LIGHTING_PRESET, CutMeets,
    explore::{
        BaseSummary, Cost, EXPLORE_MODEL_VERSION, ExploreBudget, ExploreProgress, ExploreResult,
        ExploreStage, FamilyTried, GateFailureKind, Gated, GirdleState, GuardedFigure, MoveFamily,
        MoveParams, NotTried, Path, PathFigures, PathId, PathStep, Region, ScoredOn, ShapeFigures,
        TableUpFigures, TriedSummary, Weakness, WeaknessKind, WeaknessValue,
    },
};
use serde_json::Value;
use std::collections::BTreeMap;
mod json_csv;
mod observations;
mod threads;
mod weight;
/// The parsed `explore` command of the words `parts`.
fn args_from(parts: &[&str]) -> ExploreArgs {
    let words: Vec<String> = parts.iter().map(|part| (*part).to_string()).collect();
    match parse(&words) {
        Ok(Command::Explore(args)) => args,
        other => panic!("{parts:?} should parse as explore: {other:?}"),
    }
}

/// The figures of a stone whose table-up brilliance is `90 + shift`.
fn figures(shift: f32, rated_deg: u16, facets: usize) -> PathFigures {
    PathFigures {
        table_up: TableUpFigures {
            brilliance_pct: 90.0 + shift,
            fire_index: 1.5,
            scintillation_pct: 50.0,
            windowing_pct: 10.0,
            extinction_pct: 5.0,
            doubling_arcmin: 0.0,
            aset: None,
            fire_and_scintillation_measured: true,
            measured: true,
        },
        pattern: PatternFigures::default(),
        pattern_second_grid: PatternFigures::default(),
        dark_pocket_pct: 1.0,
        small_tilt_windowing_pct: Some([1.0, 2.0, 3.0, 4.0]),
        tilt: TiltWindow {
            max_tilt_deg: rated_deg,
            axes: Vec::new(),
        },
        tilt_means: TiltMeans {
            brilliance: 80.0,
            windowing: 12.0,
            extinction: 8.0,
        },
        tilt_rating_range_deg: rated_deg,
        shape: ShapeFigures {
            volumetric_yield: Some(0.4),
            carat_weight: None,
            depth_pct: Some(60.0),
            table_width_pct: Some(55.0),
            crown_height_pct: Some(15.0),
            pavilion_depth_pct: Some(43.0),
            girdle_thickness_pct: None,
            facet_count: facets,
            tier_count: 9,
            smallest_facet_area_w2: None,
            smallest_facet_mm: None,
        },
    }
}

/// What the gate found, with the tiers `floating` lacking a meet point.
fn gated(floating: Vec<usize>, shape: ShapeFigures) -> Gated {
    Gated {
        meets: CutMeets {
            tiers: Vec::new(),
            size: 1.0,
            place: Vec::new(),
        },
        floating,
        girdle: GirdleState::Level,
        table_set_by_size: false,
        outline_changed: false,
        snapped: Vec::new(),
        shape,
        planes_hash: 7,
    }
}

/// A path of `family` that is 1.0 better than the base in table-up brilliance and has 10 more
/// facets (the base has 57).
fn path(number: u32, family: MoveFamily, floating: Vec<usize>, rated_deg: u16) -> Path {
    let params = MoveParams {
        tier_codes: vec!["P3".to_string()],
        angle_deg: Some(38.5),
        count_change: Some(10),
        ..MoveParams::new(family)
    };
    let own = figures(1.0, rated_deg, 67);
    Path {
        id: PathId(number),
        parent: None,
        family,
        params: params.clone(),
        steps: vec![PathStep {
            family,
            params: params.clone(),
            design: testing::template(),
            utility: 0.42,
            full_figures: true,
            figures: Some(own.clone()),
        }],
        chain: vec![params],
        design: testing::template(),
        addresses: WeaknessKind::ViewerReflection,
        gated: gated(floating, own.shape),
        figures: own,
        base_figures: figures(0.0, rated_deg, 57),
        utility: 0.42,
        costs: vec![Cost {
            figure: GuardedFigure::TableUpBrilliance,
            worsening: 1.2,
            cost: 0.1,
        }],
    }
}

/// A what-was-tried summary whose numbers add up: 2 move types tried, 15 designs, 4 that could not
/// be cut, 1 too sensitive, 7 worse and 3 shown; the girdle family is off.
fn tried_summary() -> TriedSummary {
    let mut families: Vec<FamilyTried> = MoveFamily::ALL
        .into_iter()
        .map(FamilyTried::tried)
        .collect();
    families[MoveFamily::Culet.index()] = FamilyTried {
        seeds: 10,
        too_sensitive: 1,
        worse: 4,
        shown: 2,
        gate_failures: BTreeMap::from([(GateFailureKind::MoreFloatingTiers, 3)]),
        ..FamilyTried::tried(MoveFamily::Culet)
    };
    families[MoveFamily::Table.index()] = FamilyTried {
        seeds: 5,
        worse: 3,
        shown: 1,
        gate_failures: BTreeMap::from([(GateFailureKind::OutOfOrder, 1)]),
        ..FamilyTried::tried(MoveFamily::Table)
    };
    families[MoveFamily::Girdle.index()] =
        FamilyTried::skipped(MoveFamily::Girdle, NotTried::OptionOff);
    TriedSummary { families }
}

/// A summary with `tried` move types tried (three seeds each) of which the first `shown` have one
/// path in the result.
fn short_summary(tried: usize, shown: usize) -> TriedSummary {
    let families = MoveFamily::ALL
        .into_iter()
        .enumerate()
        .map(|(position, family)| {
            if position < tried {
                FamilyTried {
                    seeds: 3,
                    worse: 2 + usize::from(position >= shown),
                    shown: usize::from(position < shown),
                    ..FamilyTried::tried(family)
                }
            } else {
                FamilyTried::skipped(family, NotTried::NotApplicable)
            }
        })
        .collect();
    TriedSummary { families }
}

/// A result of the design with the given paths, rated over `rated_deg`.
fn result_of(paths: Vec<Path>, rated_deg: u16, tried: TriedSummary) -> ExploreResult {
    let base = figures(0.0, rated_deg, 57);
    ExploreResult {
        observations: observations::measured_base(),
        base: BaseSummary {
            figures: base,
            floating: Vec::new(),
            girdle: GirdleState::Level,
            tier_count: 9,
            facet_count: 57,
        },
        weaknesses: vec![Weakness {
            kind: WeaknessKind::ViewerReflection,
            region: Region::Center,
            severity: 0.62,
            values: vec![(WeaknessValue::CenterObserverPct, 27.0)],
        }],
        paths,
        tried,
        stopped_early: false,
        model_version: EXPLORE_MODEL_VERSION,
        tilt_rating_range_deg: rated_deg,
        scored_on: ScoredOn::ThisComputer,
    }
}

/// The three paths of the standard result: two culet paths and a table path, all meet-point.
fn three_paths(rated_deg: u16) -> ExploreResult {
    result_of(
        vec![
            path(1, MoveFamily::Culet, Vec::new(), rated_deg),
            path(2, MoveFamily::Culet, Vec::new(), rated_deg),
            path(3, MoveFamily::Table, Vec::new(), rated_deg),
        ],
        rated_deg,
        tried_summary(),
    )
}

/// What the reports print for `result` under the command line `args`.
fn run_of<'a>(args: &'a ExploreArgs, result: &'a ExploreResult) -> Run<'a> {
    Run {
        name: "Round",
        file: "round.psdd",
        material: "Diamond",
        args,
        config: config_for(args),
        result,
        notes: vec!["an assumption".to_string()],
        written: Vec::new(),
    }
}

/// A path of a culet move then a table move: two steps with the utilities 0.42 and 0.61.
fn two_step_path(number: u32) -> Path {
    let mut own = path(number, MoveFamily::Culet, Vec::new(), 30);
    let second = MoveParams {
        amount: Some(0.9),
        ..MoveParams::new(MoveFamily::Table)
    };
    own.steps.push(PathStep {
        family: MoveFamily::Table,
        params: second.clone(),
        design: testing::template(),
        utility: 0.61,
        full_figures: true,
        figures: Some(figures(2.0, 30, 67)),
    });
    own.family = MoveFamily::Table;
    own.params = second.clone();
    own.chain.push(second);
    own.utility = 0.61;
    own
}

#[test]
fn the_tried_summary_counts_the_designs_that_were_the_same_as_earlier() {
    let args = args_from(&["explore", "a.psdd"]);
    let mut tried = tried_summary();
    tried.families[MoveFamily::Culet.index()].same_as_earlier = 2;
    let totals = super::facts::tried_totals(&tried);
    assert_eq!(totals.same, 2);
    assert_eq!(
        super::facts::tried_line(&totals),
        "2 move types, 15 designs tried: 4 could not be cut to meet points, 1 too sensitive to \
         cutting error, 2 same as an earlier design, 7 other designs without a path, 3 shown."
    );
    let result = result_of(vec![two_step_path(1)], 30, tried);
    let report = text::report(&run_of(&args, &result));
    assert!(
        report.contains("2 same as an earlier design, 7 other designs without a path, 3 shown."),
        "{report}"
    );
    let value: Value =
        serde_json::from_str(&json::report(&run_of(&args, &result))).expect("valid JSON");
    assert_eq!(value["tried"]["families"][0]["same_as_earlier"], 2);
    assert_eq!(value["tried"]["families"][1]["same_as_earlier"], 0);
    let plain = super::facts::tried_line(&super::facts::tried_totals(&tried_summary()));
    assert!(!plain.contains("same as an earlier"), "{plain}");
}

#[test]
fn a_path_of_two_steps_lists_them_under_its_chain_line() {
    let args = args_from(&["explore", "a.psdd"]);
    let result = result_of(
        vec![two_step_path(1), path(2, MoveFamily::Split, Vec::new(), 30)],
        30,
        tried_summary(),
    );
    let report = text::report(&run_of(&args, &result));
    let lines: Vec<&str> = report.lines().map(str::trim_start).collect();
    let chain = lines
        .iter()
        .position(|line| line.starts_with("Moves so far:"))
        .unwrap_or_else(|| panic!("no chain line in:\n{report}"));
    assert!(
        lines[chain].ends_with("Culet facets, then Table size"),
        "{report}"
    );
    assert_eq!(lines[chain + 1], "step 1: Culet facets  +0.42");
    assert_eq!(lines[chain + 2], "step 2: Table size  +0.61");
    assert_eq!(report.matches("step 1:").count(), 1, "{report}");
    assert!(lines[chain + 3].starts_with("Badges:"), "{report}");
}

#[test]
fn a_run_of_one_step_prints_no_step_lines() {
    let args = args_from(&["explore", "a.psdd", "--budget", "quick"]);
    let report = text::report(&run_of(&args, &three_paths(30)));
    assert!(!report.contains("step 1:"), "{report}");
    assert!(!report.contains("steps,"), "{report}");
    assert!(!report.contains("same as an earlier"), "{report}");
}

#[test]
fn the_run_line_names_the_steps_of_a_deep_run() {
    let args = args_from(&["explore", "a.psdd", "--budget", "quick", "--steps", "3"]);
    let result = three_paths(30);
    let report = text::report(&run_of(&args, &result));
    assert!(
        field(&report, "Run").starts_with("quick, 3 steps, up to 8 paths"),
        "{report}"
    );
}

#[test]
fn the_progress_lines_of_a_deep_run_name_the_step() {
    let at = |step, steps, stage, done, total| ExploreProgress {
        stage,
        family: None,
        done,
        total,
        step,
        steps,
    };
    let mut lines = ProgressLines::default();
    assert_eq!(
        lines
            .line(at(1, 3, ExploreStage::Trying, 0, 240))
            .as_deref(),
        Some("explore: step 1/3: Trying moves: 0 of 240")
    );
    assert_eq!(
        lines
            .line(at(2, 3, ExploreStage::Trying, 0, 240))
            .as_deref(),
        Some("explore: step 2/3: Trying moves: 0 of 240")
    );
    assert_eq!(
        lines
            .line(at(3, 3, ExploreStage::Choosing, 0, 0))
            .as_deref(),
        Some("explore: step 3/3: Choosing paths")
    );
    let mut single = ProgressLines::default();
    assert_eq!(
        single
            .line(at(1, 1, ExploreStage::Choosing, 0, 0))
            .as_deref(),
        Some("explore: Choosing paths")
    );
}

#[test]
fn the_budget_depth_follows_the_steps_flag() {
    let deep = config_for(&args_from(&[
        "explore", "a.psdd", "--budget", "quick", "--steps", "3",
    ]));
    assert_eq!(deep.budget, ExploreBudget::quick().with_steps(3));
    assert_eq!(deep.budget.steps, 3);
    let thorough = config_for(&args_from(&["explore", "a.psdd", "--budget", "thorough"]));
    assert_eq!(thorough.budget, ExploreBudget::thorough());
    let shallow = config_for(&args_from(&[
        "explore", "a.psdd", "--budget", "thorough", "--steps", "1",
    ]));
    assert_eq!(shallow.budget, ExploreBudget::thorough().with_steps(1));
    assert_eq!(shallow.budget.steps, 1);
}

#[test]
fn the_tilt_rows_are_headed_with_the_range_the_run_rated_on() {
    for (flag, range) in [("30", 30_u16), ("90", 90)] {
        let args = args_from(&["explore", "a.psdd", "--rate-tilt", flag]);
        let result = three_paths(range);
        let report = text::report(&run_of(&args, &result));
        let heading = format!("Rated tilt, to \u{b1}{range}\u{b0}");
        assert!(report.contains(&heading), "{report}");
        let other = if range == 30 { 90 } else { 30 };
        assert!(
            !report.contains(&format!("Rated tilt, to \u{b1}{other}\u{b0}")),
            "{report}"
        );
        assert!(!report.contains("Tilt average"), "{report}");
    }
}

/// The value of the report's `Label:  value` line, or of an indented fact line of a block.
fn field(report: &str, label: &str) -> String {
    report
        .lines()
        .find_map(|line| line.trim_start().strip_prefix(&format!("{label}:")))
        .unwrap_or_else(|| panic!("no {label} line in:\n{report}"))
        .trim()
        .to_string()
}

#[test]
fn the_text_report_says_what_was_run_and_by_which_models() {
    let args = args_from(&[
        "explore", "a.psdd", "--budget", "quick", "--paths", "5", "--seed", "3",
    ]);
    let result = three_paths(30);
    let report = text::report(&run_of(&args, &result));
    assert_eq!(field(&report, "Design"), "Round (round.psdd)");
    assert_eq!(field(&report, "Material"), "Diamond");
    assert_eq!(
        field(&report, "Run"),
        "quick, up to 5 paths, seed 3, about 3000 units of optics"
    );
    assert_eq!(field(&report, "Moves"), "all that apply");
    assert_eq!(
        field(&report, "Light"),
        lighting_name(CANONICAL_LIGHTING_PRESET)
    );
    assert_eq!(field(&report, "Scored on"), "this computer");
    assert_eq!(field(&report, "Rated tilt"), "to \u{b1}30\u{b0}");
    assert_eq!(
        field(&report, "Model"),
        format!("explore {EXPLORE_MODEL_VERSION}, pattern {PATTERN_MODEL_VERSION}")
    );
    assert_eq!(field(&report, "Result"), "3 paths found.");
    assert_eq!(field(&report, "Utility"), "0.42");
    for phrase in [
        "Weaknesses (1):",
        "S1  Viewer's reflection (center), severity 0.62",
        "center_observer_pct 27.00",
        "Path 1: Culet facets (M1), addresses S1 Viewer's reflection",
        "Path 3: Table size (M3)",
        "Parameters:",
        "tiers P3; angle 38.5000; count +10",
        "Table-up brilliance worse by 1.20 (cost 0.10)",
        "What was tried:",
        "not tried, Keep the Outline is on",
        "2 move types, 15 designs tried: 4 could not be cut to meet points, 1 too sensitive to \
         cutting error, 7 other designs without a path, 3 shown.",
        "step 3, more tiers without a meet point: 3",
        "Notes (1):",
    ] {
        assert!(
            report.contains(phrase),
            "the report lacks {phrase:?}:\n{report}"
        );
    }
    assert!(!report.contains("Designs written"), "{report}");
}

#[test]
fn a_restricted_run_names_its_move_types_and_switches() {
    let args = args_from(&[
        "explore",
        "a.psdd",
        "--moves",
        "split,culet",
        "--block",
        "pavilion",
        "--keep-outline",
        "no",
    ]);
    let result = three_paths(30);
    let report = text::report(&run_of(&args, &result));
    assert_eq!(field(&report, "Moves"), "culet, split");
    assert!(report.contains("keep outline no"), "{report}");
    assert!(report.contains("only the pavilion"), "{report}");
}

#[test]
fn a_path_is_badged_meet_point_only_when_no_tier_floats() {
    let args = args_from(&["explore", "a.psdd"]);
    let good = three_paths(30);
    let report = text::report(&run_of(&args, &good));
    assert!(report.contains("Badges"), "{report}");
    assert!(
        report.contains("Meet-point; Girdle level; +10 facets"),
        "{report}"
    );

    let floating = result_of(
        vec![path(1, MoveFamily::Culet, vec![4], 30)],
        30,
        tried_summary(),
    );
    let report = text::report(&run_of(&args, &floating));
    assert!(!report.contains("Meet-point"), "{report}");
    assert!(report.contains("1 tier without a meet point"), "{report}");
    assert!(report.contains("Without a meet point"), "{report}");
    assert!(
        report.contains("this path needs one depth set by measurement"),
        "the base was a meet-point design: {report}"
    );
    let value: Value =
        serde_json::from_str(&json::report(&run_of(&args, &floating))).expect("valid JSON");
    let gate = &value["paths"][0]["gate"];
    assert_eq!(gate["meet_point"], false);
    assert_eq!(gate["needs_measured_depth"], true);
    assert_eq!(gate["floating_tiers"].as_array().map(Vec::len), Some(1));
}

#[test]
fn the_result_sentence_follows_the_number_of_paths() {
    let sentence = |paths: Vec<Path>, tried: TriedSummary| {
        let result = result_of(paths, 30, tried);
        super::facts::result_sentence(&result)
    };
    let one = |number| path(number, MoveFamily::Culet, Vec::new(), 30);
    assert_eq!(sentence(Vec::new(), short_summary(11, 0)), "No path found.");
    assert_eq!(
        sentence(vec![one(1)], short_summary(11, 1)),
        "One path found. The other 10 of the 11 move types tried yielded no paths."
    );
    assert_eq!(
        sentence(vec![one(1), one(2)], short_summary(11, 2)),
        "Two paths found. The other 9 of the 11 move types tried yielded no paths."
    );
    assert_eq!(
        sentence(vec![one(1), one(2), one(3)], short_summary(11, 3)),
        "3 paths found."
    );
    let mut stopped = result_of(vec![one(1)], 30, short_summary(4, 1));
    stopped.stopped_early = true;
    assert!(
        super::facts::result_sentence(&stopped)
            .ends_with(" Stopped early: this is what had finished.")
    );
}

#[test]
fn the_what_was_tried_line_adds_up() {
    let totals = super::facts::tried_totals(&tried_summary());
    assert_eq!(totals.families, 2);
    assert_eq!(totals.designs, 15);
    assert_eq!(
        totals.gate + totals.sensitive + totals.worse + totals.shown,
        totals.designs,
        "every design is accounted for"
    );
    assert_eq!(
        super::facts::tried_line(&totals),
        "2 move types, 15 designs tried: 4 could not be cut to meet points, 1 too sensitive to \
         cutting error, 7 other designs without a path, 3 shown."
    );
}

#[test]
fn the_progress_lines_name_the_stages_and_skip_repeats() {
    let step = |stage, family, done, total| ExploreProgress {
        stage,
        family,
        done,
        total,
        step: 1,
        steps: 1,
    };
    let mut lines = ProgressLines::default();
    let mut said = Vec::new();
    for progress in [
        step(ExploreStage::Sensing, None, 0, 1),
        step(ExploreStage::Trying, Some(MoveFamily::Culet), 1, 240),
        step(ExploreStage::Trying, Some(MoveFamily::Split), 2, 240),
        step(ExploreStage::Trying, None, 240, 240),
        step(ExploreStage::Refining, Some(MoveFamily::Culet), 1, 24),
        step(ExploreStage::Refining, Some(MoveFamily::Culet), 2, 24),
        step(ExploreStage::Refining, Some(MoveFamily::Split), 3, 24),
        step(ExploreStage::Scoring, None, 5, 24),
        step(ExploreStage::Scoring, None, 6, 24),
        step(ExploreStage::Choosing, None, 0, 0),
    ] {
        said.extend(lines.line(progress));
    }
    assert_eq!(
        said,
        vec![
            "explore: Looking at your design",
            "explore: Trying moves: 1 of 240",
            "explore: Trying moves: 240 of 240",
            "explore: Refining 1 of 24: Culet facets",
            "explore: Refining 3 of 24: Pavilion split",
            "explore: Scoring 5 of 24",
            "explore: Choosing paths",
        ]
    );
}

#[test]
fn the_request_follows_the_command_line() {
    let args = args_from(&[
        "explore",
        "a.psdd",
        "--budget",
        "quick",
        "--paths",
        "3",
        "--seed",
        "5",
        "--rate-tilt",
        "90",
    ]);
    let config = config_for(&args);
    assert_eq!(config.seed, 5);
    assert_eq!(config.budget, ExploreBudget::quick());
    assert_eq!(config.max_paths, 3);
    assert_eq!(config.tilt_rating_range_deg, 90);
    assert_eq!(config.lighting, CANONICAL_LIGHTING_PRESET);
    let plain = config_for(&args_from(&["explore", "a.psdd"]));
    assert_eq!(plain.budget, ExploreBudget::standard());
    assert_eq!(plain.max_paths, 8);
    assert_eq!(plain.tilt_rating_range_deg, 30);
}

#[test]
fn a_change_is_signed_and_a_change_that_rounds_to_nothing_has_no_sign() {
    let row = |value, decimals| Row {
        group: Group::TableUp,
        key: "table_up_brilliance_pct",
        label: "Brilliance",
        value,
        decimals,
    };
    let base = row(Some(90.0), 2);
    assert_eq!(row(Some(91.0), 2).change_text(&base), "+1.00");
    assert_eq!(row(Some(89.0), 2).change_text(&base), "-1.00");
    assert_eq!(row(Some(90.001), 2).change_text(&base), "0.00");
    assert_eq!(row(Some(89.999), 2).change_text(&base), "0.00");
    assert_eq!(row(None, 2).change_text(&base), "n/a");
    assert_eq!(row(Some(91.0), 2).change_text(&row(None, 2)), "n/a");
    assert_eq!(row(Some(60.0), 0).change_text(&row(Some(57.0), 0)), "+3");
    assert_eq!(row(None, 2).value_text(), "n/a");
}

#[test]
fn the_parameters_of_a_move_read_as_a_short_list() {
    let none = MoveParams::new(MoveFamily::Crown);
    assert_eq!(super::facts::params_text(&none), "none");
    let params = MoveParams {
        tier_codes: vec!["C1".to_string(), "C2".to_string()],
        angle_deg: Some(-41.25),
        angle_offset_deg: Some(0.8),
        amount: Some(1.06),
        teeth: Some(-2),
        corner_tiers: vec![0, 3],
        extra: vec![("share", 0.5)],
        ..MoveParams::new(MoveFamily::Turn)
    };
    assert_eq!(
        super::facts::params_text(&params),
        "tiers C1, C2; angle 41.2500; angle offset +0.8000; amount 1.0600; teeth -2; \
         corner at rows 1, 4; share 0.5000"
    );
}

#[test]
fn the_designs_are_named_after_the_input_the_path_and_the_move() {
    let args = args_from(&["explore", "x.psdd", "--write-designs", "out"]);
    let result = three_paths(30);
    let loaded = Loaded::in_memory(testing::template(), "x.psdd");
    let files = path_files(&loaded, &Catalogue::default(), &args, &result).expect("files");
    let names: Vec<_> = files.iter().map(|(path, _)| path.clone()).collect();
    assert_eq!(
        names,
        vec![
            std::path::Path::new("out").join("x_path01_culet.psdd"),
            std::path::Path::new("out").join("x_path02_culet.psdd"),
            std::path::Path::new("out").join("x_path03_table.psdd"),
        ]
    );
    let reopened = from_bytes("p.psdd", files[0].1.as_bytes()).expect("a design file");
    assert_eq!(
        testing::shape(&reopened.design),
        testing::shape(&testing::template())
    );
    let none = args_from(&["explore", "x.psdd"]);
    assert_eq!(
        path_files(&loaded, &Catalogue::default(), &none, &result).expect("no files"),
        [] as [(std::path::PathBuf, String); 0]
    );
}

#[test]
fn a_path_is_never_written_over_the_input() {
    let result = three_paths(30);
    for input in ["x.psdd", "x_path01_culet.psdd"] {
        let args = args_from(&["explore", input, "--write-designs", "."]);
        let loaded = Loaded::in_memory(testing::template(), input);
        let files = path_files(&loaded, &Catalogue::default(), &args, &result).expect("files");
        assert_eq!(files.len(), 3);
        for (target, _) in files {
            assert_ne!(target, std::path::Path::new(".").join(input));
        }
    }
}

#[test]
fn a_folder_that_does_not_exist_is_refused_before_the_run() {
    let input = testing::write_design("explore-folder.psdd", &testing::template());
    let missing = testing::temp_path("explore-no-such-folder")
        .to_string_lossy()
        .into_owned();
    let args = args_from(&["explore", &input, "--write-designs", &missing, "--quiet"]);
    let error = run_streaming(&args, &mut std::io::sink()).expect_err("no folder");
    assert_eq!(error.code, EXIT_IO);
    assert!(
        error.message.contains("is not an existing folder"),
        "{}",
        error.message
    );
}

#[test]
fn explore_end_to_end_prints_the_shape_of_the_report() {
    let input = testing::write_design("explore-e2e.psdd", &testing::template());
    let outcome = testing::run(&[
        "explore", &input, "--budget", "quick", "--paths", "3", "--seed", "1", "--json", "--quiet",
    ]);
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    assert!(!outcome.stderr.contains("explore:"), "{}", outcome.stderr);
    let value: Value = serde_json::from_str(&outcome.stdout).expect("valid JSON");
    assert_eq!(value["model_version"], EXPLORE_MODEL_VERSION);
    assert_eq!(value["pattern_model_version"], PATTERN_MODEL_VERSION);
    assert_eq!(value["tilt_rating_range_deg"], 30);
    assert_eq!(value["budget"], "quick");
    assert_eq!(value["steps"], 1);
    assert_eq!(value["seed"], 1);
    assert_eq!(value["scored_on"], "this_computer");
    assert!(value["status"].is_string(), "{}", outcome.stdout);
    assert!(value["weaknesses"].is_array());
    let paths = value["paths"].as_array().expect("paths");
    assert!(paths.len() <= 3, "{}", outcome.stdout);
    let base_keys: Vec<&String> = value["base"]["figures"]
        .as_object()
        .expect("base figures")
        .keys()
        .collect();
    assert!(
        base_keys
            .iter()
            .any(|key| key.as_str() == "rated_tilt_brilliance_pct"),
        "{base_keys:?}"
    );
    for path in paths {
        let keys: Vec<&String> = path["figures"]
            .as_object()
            .expect("figures")
            .keys()
            .collect();
        assert_eq!(keys, base_keys);
        assert!(path["gate"]["badges"].is_array());
        assert!(path["utility"].is_number());
        assert!(path["params"]["move_id"].is_string());
        assert_eq!(path["steps"].as_array().map(Vec::len), Some(1));
    }
    assert_eq!(
        value["tried"]["families"].as_array().map(Vec::len),
        Some(MoveFamily::ALL.len())
    );
}
