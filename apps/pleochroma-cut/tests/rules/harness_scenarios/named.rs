//! No scenario is named by the number of a board.

use pleochroma_cut_test_support::app_source::sources;
use pleochroma_rules::flat;

/// The names that begin with a letter, one or two digits and `_`: the number of a board, no topic.
fn numbered(names: &[String]) -> Vec<String> {
    names
        .iter()
        .filter(|name| {
            let mut bytes = name.bytes();
            let letter = bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic());
            let rest = &name.as_bytes()[usize::from(letter)..];
            let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
            letter && (1..=2).contains(&digits) && rest.get(digits) == Some(&b'_')
        })
        .cloned()
        .collect()
}

/// The folders and the file stem of `path` below the scenarios.
fn scenario_path_parts(path: &str) -> Vec<String> {
    path.split_once("scenarios/")
        .map_or(path, |(_, below)| below)
        .trim_end_matches(".rs")
        .split('/')
        .map(str::to_owned)
        .collect()
}

/// The text of each `name: ".."` in `code`.
fn scenario_names(code: &str) -> Vec<String> {
    flat(code)
        .split("name: \"")
        .skip(1)
        .filter_map(|rest| rest.split_once('"'))
        .map(|(name, _)| name.to_owned())
        .collect()
}

/// No scenario file, folder of scenarios or scenario has the number of a board in front of its
/// name.
#[test]
fn no_scenario_is_named_by_a_board() {
    let samples = [
        "h3_panels",
        "k12_menus",
        "panels",
        "help_window",
        "trials_2",
        "h3",
        "hdr2_lighting",
        "h123_panels",
        "3d_view",
    ]
    .map(str::to_owned);
    assert_eq!(numbered(&samples), ["h3_panels", "k12_menus"]);
    assert_eq!(numbered(&[]), [] as [String; 0]);

    let files = sources("tests/ui_harness/scenarios", "rs");
    let paths: Vec<String> = files
        .iter()
        .flat_map(|file| scenario_path_parts(file.path()))
        .collect();
    let names: Vec<String> = files
        .iter()
        .flat_map(|file| scenario_names(&file.code_and_strings()))
        .collect();
    assert!(names.len() > 200, "only {} names were read", names.len());
    for found in [numbered(&paths), numbered(&names)] {
        assert_eq!(
            found,
            [] as [String; 0],
            "name the file or the scenario by its topic:"
        );
    }
}
