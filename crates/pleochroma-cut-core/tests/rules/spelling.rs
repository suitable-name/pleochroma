//! Exact source keys the tests need to read Rust files and inspect declarations.
//!
//! Every entry must match one spelling finding. Changed, duplicate and unused entries fail.

use pleochroma_rules::{Allow, Rules, SPELLING, check_source, evaluate};

const fn key(path: &'static str, text: &'static str, reason: &'static str) -> Allow {
    Allow {
        path,
        rule: SPELLING,
        text,
        reason,
    }
}

const SOURCE: &str = "The include path must resolve the actual Rust module on disk.";
const NAME: &str = "The source assertion must match the declared identifier exactly.";
const MODELS: &str = "tests/doc_facts/planner_and_edits.rs";
const ZONES: &str = "tests/doc_facts/zoning_validation.rs";
const FIT: &str = "tests/doc_facts/color_fit.rs";
const FORWARD: &str = "tests/doc_facts/file_lengths.rs";

pub const LITERAL_KEYS: &[Allow] = &[
    key(
        "tests/rules/main.rs",
        r#"concat!("src/rough_plan/colour_fit/", $rest)"#,
        "Directory shared by the fit module's file keys.",
    ),
    key(
        MODELS,
        r#"const MODELS: &str = include_str!("../../src/rough_plan/colour_fit/solve/models.rs");"#,
        SOURCE,
    ),
    key(
        MODELS,
        r#"include_str!("../../src/rough_plan/colour_fit/solve/models/chromophore.rs");"#,
        SOURCE,
    ),
    key(
        ZONES,
        r#"const ZONES_TESTS: &str = include_str!("../../src/rough_plan/colour_fit/zones/tests.rs");"#,
        SOURCE,
    ),
    key(
        ZONES,
        r#"const ZONES_AXIS: &str = include_str!("../../src/rough_plan/colour_fit/zones/tests/axis.rs");"#,
        SOURCE,
    ),
    key(
        ZONES,
        r#"const ZONES_EDIT: &str = include_str!("../../src/rough_plan/colour_fit/zones/tests/edit.rs");"#,
        SOURCE,
    ),
    key(
        ZONES,
        r#"const ZONES_OVERLAY: &str = include_str!("../../src/rough_plan/colour_fit/zones/tests/overlay.rs");"#,
        SOURCE,
    ),
    key(
        ZONES,
        r#"const ZONES_REFINE: &str = include_str!("../../src/rough_plan/colour_fit/zones/tests/refine.rs");"#,
        SOURCE,
    ),
    key(
        ZONES,
        r#"include_str!("../../src/rough_plan/colour_fit/zones/tests/refine_base.rs");"#,
        SOURCE,
    ),
    key(
        ZONES,
        r#"const SOLVE_TESTS: &str = include_str!("../../src/rough_plan/colour_fit/solve/tests.rs");"#,
        SOURCE,
    ),
    key(
        ZONES,
        r#"const FIT: &str = include_str!("../../src/rough_plan/colour_fit/zones/fit.rs");"#,
        SOURCE,
    ),
    key(
        ZONES,
        r#"const FIT_RADIAL: &str = include_str!("../../src/rough_plan/colour_fit/zones/fit/radial.rs");"#,
        SOURCE,
    ),
    key(
        ZONES,
        r#"ZONES_TESTS.contains("fn bicolour(offset: f64) -> ZonedAbsorption {"),"#,
        NAME,
    ),
    key(
        ZONES,
        r#""fn a_saturated_cube_recovers_its_face_up_colour_in_the_raw_tier(","#,
        NAME,
    ),
    key(
        ZONES,
        r#""fn narrow_line_bicolour_is_judged_against_its_projection(","#,
        NAME,
    ),
    key(
        FIT,
        r#"const REFINE: &str = include_str!("../../src/rough_plan/colour_fit/zones/refine.rs");"#,
        SOURCE,
    ),
    key(
        FIT,
        r#"const FITTER: &str = include_str!("../../src/rough_plan/colour_fit/solve/fitter.rs");"#,
        SOURCE,
    ),
    key(
        FIT,
        r#"const OUTER: &str = include_str!("../../src/rough_plan/colour_fit/solve/outer.rs");"#,
        SOURCE,
    ),
    key(
        FIT,
        r#"const SOLVE_MOD: &str = include_str!("../../src/rough_plan/colour_fit/solve/mod.rs");"#,
        SOURCE,
    ),
    key(
        FIT,
        r#"const FIT_MOD: &str = include_str!("../../src/rough_plan/colour_fit/mod.rs");"#,
        SOURCE,
    ),
    key(
        FIT,
        r#"let text = function_text(OUTER, "fit_colour");"#,
        NAME,
    ),
    key(
        FORWARD,
        r#"include_str!("../../src/rough_plan/colour_fit/forward/tests_more.rs"),"#,
        SOURCE,
    ),
    key(
        FORWARD,
        r#"include_str!("../../src/rough_plan/colour_fit/forward/tests_more/light.rs"),"#,
        SOURCE,
    ),
    key(
        FORWARD,
        r#"include_str!("../../src/rough_plan/colour_fit/forward/tests_more/record_cache.rs"),"#,
        SOURCE,
    ),
    key(
        FORWARD,
        r#"include_str!("../../src/rough_plan/colour_fit/forward/tests_more/spectral.rs"),"#,
        SOURCE,
    ),
];

#[test]
fn a_file_key_covers_only_its_exact_source_line_once() {
    let entry = super::FILE_KEYS[0];
    let one = [entry];
    let scan = |text: &str| check_source(entry.path, text.as_bytes(), &Rules::DEFAULT);
    assert_eq!(evaluate(&scan(entry.text), &one), [] as [String; 0]);
    assert_ne!(evaluate(&[], &one), [] as [String; 0]);
    let duplicate = format!("{}\n{}", entry.text, entry.text);
    assert_ne!(evaluate(&scan(&duplicate), &one), [] as [String; 0]);
    let changed = format!("{} // colour", entry.text);
    assert_ne!(evaluate(&scan(&changed), &one), [] as [String; 0]);
}

#[test]
fn identifiers_are_code_but_spelling_in_prose_and_strings_is_checked() {
    let source = r#"fn fit_colour() {}
/// The colour of the stone.
const LABEL: &str = "Colour";"#;
    let findings = check_source("sample.rs", source.as_bytes(), &Rules::DEFAULT);
    let lines: Vec<_> = findings
        .iter()
        .filter(|b| b.rule == SPELLING)
        .map(|b| b.line)
        .collect();
    assert_eq!(lines, [2, 3]);
}
