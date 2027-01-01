//! No rating of the optimizer follows a lighting.
//! No rating of the optimizer or of Design Paths reads a figure shown for comparison.

use std::path::{Path, PathBuf};

/// The production code of `file`, a path relative to the crate, comments and literals blanked.
fn production(file: &str) -> String {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(base.join(file)).expect("the file is UTF-8");
    pleochroma_rules::production_part(&text)
}

/// The identifier that ends `text`.
fn last_word(text: &str) -> &str {
    let start = text
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .map_or(0, |at| at + 1);
    &text[start..]
}

/// The names declared with the type of a lighting preset.
fn preset_names(code: &str) -> Vec<&str> {
    let typed = concat!(": ", "Lighting", "Preset");
    code.match_indices(typed)
        .map(|(at, _)| last_word(&code[..at]))
        .collect()
}

/// The names of the functions of `code`.
fn function_names(code: &str) -> Vec<&str> {
    code.split("fn ")
        .skip(1)
        .filter_map(|rest| rest.split(['(', '<']).next())
        .collect()
}

/// What in `code` lets a lighting reach a rating: a preset that is not named as the tone's, or
/// a function that says it rates under something.
fn breaches(code: &str) -> Vec<&str> {
    let tones = concat!("tone", "_lighting");
    let under = concat!("_un", "der");
    let params = preset_names(code).into_iter().filter(|name| *name != tones);
    let functions = function_names(code)
        .into_iter()
        .filter(|name| name.contains(under));
    params.chain(functions).collect()
}

/// The production sources below `folder`, relative to the crate: every `.rs` file outside a
/// `tests` folder whose name does not mark it as a test file.
fn sources_below(folder: &str, out: &mut Vec<String>) {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let entries = std::fs::read_dir(base.join(folder)).expect("the source folder can be read");
    for entry in entries {
        let path: PathBuf = entry.expect("a folder entry").path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("a UTF-8 name");
        let below = format!("{folder}/{name}");
        if path.is_dir() {
            if name != "tests" {
                sources_below(&below, out);
            }
        } else if path.extension().is_some_and(|ext| ext == "rs") && !name.ends_with("tests.rs") {
            out.push(below);
        }
    }
}

/// F7/03: no production source of the optimizer or of Design Paths names the rock difference,
/// the share Fire could not judge or the mean color spread. All three are shown for comparison
/// and feed no objective. Fails when one of them is read there.
#[test]
fn the_rock_difference_feeds_no_objective() {
    let needles = [
        concat!("rock", "_difference"),
        concat!("fire", "_unpaired_pct"),
        concat!("fire", "_spread_deg"),
    ];
    let mut files = Vec::new();
    sources_below("src/optimize", &mut files);
    sources_below("src/explore", &mut files);
    // An empty or partial walk proves nothing.
    for wanted in [
        "src/optimize/objective.rs",
        "src/optimize/search/result.rs",
        "src/explore/utility.rs",
        "src/explore/moves/split.rs",
    ] {
        assert!(
            files.iter().any(|file| file == wanted),
            "the walk missed {wanted}"
        );
    }
    // The scan reads the code: a figure the objective does read is found.
    assert!(production("src/optimize/objective.rs").contains("windowing_pct"));

    let found: Vec<(&str, &str)> = files
        .iter()
        .flat_map(|file| {
            let code = production(file);
            needles
                .into_iter()
                .filter(move |needle| code.contains(needle))
                .map(|needle| (file.as_str(), needle))
        })
        .collect();
    assert_eq!(found, [] as [(&str, &str); 0]);
}

/// C14/01: every lighting preset a function of the objective takes is the tone's, and no
/// function of it rates under a lighting; the pattern term names no preset. Fails when a rating
/// takes a preset again.
#[test]
fn a_lighting_parameter_of_the_objective_is_the_tones() {
    let objective = production("src/optimize/objective.rs");
    // The two tone entry points and the helper they share; an empty scan proves nothing.
    assert!(
        preset_names(&objective).len() >= 3,
        "the scan found no preset"
    );
    assert!(
        function_names(&objective).len() >= 10,
        "the scan found no function"
    );
    assert_eq!(breaches(&objective), [] as [&str; 0]);

    let pattern = production("src/optimize/pattern_term.rs");
    assert!(
        function_names(&pattern).contains(&"pattern_penalty"),
        "the scan found no pattern term"
    );
    assert!(!pattern.contains(concat!("Lighting", "Preset")));

    // The rule sees what it is there to refuse.
    let sample = concat!("pub fn rate_un", "der(preset: Lighting", "Preset) {}\n");
    assert_eq!(breaches(sample), ["preset", concat!("rate_un", "der")]);
}
