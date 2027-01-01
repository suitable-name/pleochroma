//! The JSON and CSV forms of the report of `explore`, built from a hand-made result.

use super::{args_from, json, path, result_of, run_of, three_paths, tried_summary, two_step_path};
use crate::args::lighting_name;
use pleochroma::color::metrics::PATTERN_MODEL_VERSION;
use pleochroma_cut_core::{
    CANONICAL_LIGHTING_PRESET,
    explore::{EXPLORE_MODEL_VERSION, ExploreBudget, MoveFamily},
};
use serde_json::Value;

#[test]
fn a_json_path_lists_one_object_per_step() {
    let args = args_from(&["explore", "a.psdd"]);
    let result = result_of(
        vec![two_step_path(1), path(2, MoveFamily::Split, Vec::new(), 30)],
        30,
        tried_summary(),
    );
    let value: Value =
        serde_json::from_str(&json::report(&run_of(&args, &result))).expect("valid JSON");
    let two = value["paths"][0]["steps"].as_array().expect("steps");
    assert_eq!(two.len(), 2);
    assert_eq!(two[0]["family"], "culet");
    assert_eq!(two[0]["utility"], 0.42);
    assert_eq!(two[0]["params"]["tier_codes"][0], "P3");
    assert_eq!(two[0]["figures"]["table_up_brilliance_pct"], 91.0);
    assert_eq!(two[1]["family"], "table");
    assert_eq!(two[1]["utility"], 0.61);
    assert_eq!(two[1]["params"]["amount"], 0.9);
    assert_eq!(two[1]["figures"]["table_up_brilliance_pct"], 92.0);
    let one = value["paths"][1]["steps"].as_array().expect("steps");
    assert_eq!(one.len(), 1);
    assert_eq!(one[0]["family"], "split");
    assert_eq!(one[0]["utility"], 0.42);
}

#[test]
fn a_step_without_figures_has_no_figures_key() {
    let args = args_from(&["explore", "a.psdd"]);
    let mut bare = path(1, MoveFamily::Culet, Vec::new(), 30);
    bare.steps[0].figures = None;
    let result = result_of(vec![bare], 30, tried_summary());
    let value: Value =
        serde_json::from_str(&json::report(&run_of(&args, &result))).expect("valid JSON");
    let step = &value["paths"][0]["steps"][0];
    assert!(step.get("figures").is_none(), "{step}");
    assert_eq!(step["family"], "culet");
}

#[test]
fn the_json_header_gives_the_depth_of_the_run() {
    let quick = args_from(&["explore", "a.psdd", "--budget", "quick"]);
    let result = three_paths(30);
    let value: Value =
        serde_json::from_str(&json::report(&run_of(&quick, &result))).expect("valid JSON");
    let budget = ExploreBudget::quick();
    assert_eq!(value["steps"], 1);
    assert_eq!(value["carry"].as_array().map(Vec::len), Some(0));
    assert_eq!(value["probe_per_family"], budget.probe_per_family);
    assert_eq!(value["probe_evaluations"], budget.probe_evaluations);
    assert_eq!(value["refine_scope"], "seed");
    assert_eq!(
        value["later_seeds_per_family"],
        budget.later_seeds_per_family
    );
    assert_eq!(
        value["later_probe_per_design"],
        budget.later_probe_per_design
    );
    assert_eq!(value["later_keep_per_design"], budget.later_keep_per_design);

    let deep = args_from(&["explore", "a.psdd", "--budget", "quick", "--steps", "3"]);
    let value: Value =
        serde_json::from_str(&json::report(&run_of(&deep, &result))).expect("valid JSON");
    let wanted = ExploreBudget::quick().with_steps(3);
    assert_eq!(value["steps"], 3);
    let carry: Vec<usize> = value["carry"]
        .as_array()
        .expect("carry")
        .iter()
        .filter_map(|entry| entry.as_u64().and_then(|count| usize::try_from(count).ok()))
        .collect();
    assert_eq!(carry, wanted.carry[..2].to_vec());
    assert!(carry.iter().all(|&count| count > 0), "{carry:?}");
}

#[test]
fn the_json_has_sorted_keys_the_versions_and_the_rating_range() {
    let args = args_from(&["explore", "a.psdd", "--rate-tilt", "90"]);
    let result = three_paths(90);
    let text = json::report(&run_of(&args, &result));
    let keys: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with("  \"") && !line.starts_with("   "))
        .filter_map(|line| line.split('"').nth(1))
        .collect();
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    assert_eq!(keys, sorted, "the top-level keys are sorted");
    assert!(keys.len() > 15, "{keys:?}");

    let value: Value = serde_json::from_str(&text).expect("valid JSON");
    assert_eq!(value["model_version"], EXPLORE_MODEL_VERSION);
    assert_eq!(value["pattern_model_version"], PATTERN_MODEL_VERSION);
    assert_eq!(value["tilt_rating_range_deg"], 90);
    assert_eq!(value["design"], "Round");
    assert_eq!(value["file"], "round.psdd");
    assert_eq!(value["lighting"], lighting_name(CANONICAL_LIGHTING_PRESET));
    assert_eq!(value["scored_on"], "this_computer");
    assert_eq!(value["stopped_early"], false);
    assert_eq!(value["status"], "3 paths found.");
    assert_eq!(value["notes"][0], "an assumption");
    assert_eq!(value["options"]["keep_outline"], true);
    assert!(value["options"]["moves"].is_null());
    assert_eq!(value["weaknesses"][0]["code"], "S1");
    assert_eq!(
        value["weaknesses"][0]["values"][0]["name"],
        "center_observer_pct"
    );
    assert_eq!(value["tried"]["designs_tried"], 15);
    assert_eq!(
        value["tried"]["families"].as_array().map(Vec::len),
        Some(12)
    );
    assert_eq!(
        value["tried"]["families"][0]["gate_failures"]["more_floating_tiers"],
        3
    );
    assert_eq!(value["tried"]["families"][7]["not_tried"], "option_off");
}

/// Fails when a form of the report does not name the figure model of its values, or the
/// CSV column is not the last one.
#[test]
fn the_json_names_the_figure_model() {
    let args = args_from(&["explore", "a.psdd"]);
    let result = three_paths(30);
    let run = run_of(&args, &result);
    let value: Value = serde_json::from_str(&json::report(&run)).expect("valid JSON");
    assert_eq!(value["figure_model"], 2);
    let csv = json::csv(&run);
    let mut lines = csv.lines();
    let header = lines.next().expect("a header");
    assert!(
        header.ends_with(",finalist_batches,figure_model"),
        "{header}"
    );
    assert!(lines.all(|line| line.ends_with(",2")), "{csv}");
}

#[test]
fn a_json_path_carries_its_figures_changes_gate_and_costs() {
    let args = args_from(&["explore", "a.psdd"]);
    let result = three_paths(30);
    let value: Value =
        serde_json::from_str(&json::report(&run_of(&args, &result))).expect("valid JSON");
    let paths = value["paths"].as_array().expect("paths");
    assert_eq!(paths.len(), 3);
    let first = &paths[0];
    assert_eq!(first["number"], 1);
    assert_eq!(first["id"], 1);
    assert_eq!(first["move"], "culet");
    assert_eq!(first["move_id"], "M1");
    assert_eq!(first["label"], "Culet facets");
    assert_eq!(first["addresses"], "S1");
    assert_eq!(first["params"]["tier_codes"][0], "P3");
    assert_eq!(first["params"]["angle_deg"], 38.5);
    assert_eq!(first["params"]["count_change"], 10);
    assert_eq!(first["figures"]["rated_tilt_brilliance_pct"], 80.0);
    assert_eq!(first["figures"]["table_up_brilliance_pct"], 91.0);
    assert_eq!(first["changes"]["table_up_brilliance_pct"], 1.0);
    assert_eq!(first["changes"]["facet_count"], 10.0);
    assert_eq!(first["figures"]["pattern_window_tilt_10_pct"], 2.0);
    assert!(first["figures"]["table_up_contrast"].is_null());
    assert_eq!(first["gate"]["meet_point"], true);
    assert_eq!(first["gate"]["badges"][0], "Meet-point");
    assert_eq!(first["costs"][0]["figure"], "table_up_brilliance");
    assert_eq!(first["costs"][0]["worsening"], 1.2);
    assert_eq!(paths[2]["move"], "table");
    // The same keys in every path and in the base.
    let base: Vec<&String> = value["base"]["figures"]
        .as_object()
        .expect("base")
        .keys()
        .collect();
    let own: Vec<&String> = first["figures"]
        .as_object()
        .expect("figures")
        .keys()
        .collect();
    assert_eq!(base, own);
}

#[test]
fn the_csv_has_a_header_a_row_for_the_design_and_a_row_for_each_path() {
    let args = args_from(&["explore", "a.psdd", "--csv"]);
    let result = three_paths(30);
    let report = json::csv(&run_of(&args, &result));
    let lines: Vec<&str> = report.lines().collect();
    assert_eq!(lines.len(), 5, "{report}");
    let header: Vec<&str> = lines[0].split(',').collect();
    assert_eq!(header[0], "path");
    for row in &lines[1..] {
        assert_eq!(row.split(',').count(), header.len(), "{row}");
    }
    let column = |name: &str| {
        header
            .iter()
            .position(|known| *known == name)
            .unwrap_or_else(|| panic!("no column {name}: {header:?}"))
    };
    let base: Vec<&str> = lines[1].split(',').collect();
    let first: Vec<&str> = lines[2].split(',').collect();
    assert_eq!(base[0], "0");
    assert_eq!(first[0], "1");
    assert_eq!(first[1], "culet");
    assert_eq!(first[column("move_id")], "M1");
    assert_eq!(
        first[column("model_version")],
        EXPLORE_MODEL_VERSION.to_string()
    );
    assert_eq!(
        first[column("pattern_model_version")],
        PATTERN_MODEL_VERSION.to_string()
    );
    assert_eq!(first[column("tilt_rating_range_deg")], "30");
    assert_eq!(first[column("table_up_brilliance_pct")], "91.00");
    assert_eq!(first[column("table_up_brilliance_pct_change")], "1.00");
    assert_eq!(base[column("table_up_brilliance_pct")], "90.00");
    assert_eq!(base[column("table_up_brilliance_pct_change")], "");
    assert_eq!(first[column("facet_count_change")], "10");
    assert_eq!(
        base[column("table_up_contrast")],
        "",
        "a figure that was not measured is empty"
    );
}
