//! Doc facts of `pleochroma-cut-core`, shared fixtures and the seams of split files: the points
//! the lanes `RC_1A`, `RC_2` and `RC_3` of the follow-up round saw in passing, pinned against the text
//! they are about.

use std::path::{Path, PathBuf};

use pleochroma_rules::SourceText;

use super::{doc_before, source_tree::files_below};

const TEMPLATE_TESTS: &str = include_str!("../../src/cutting_sheet/tests/template.rs");
/// The file the include of the template test points at; a wrong path would not compile.
const PENTALUME: &str = include_str!("../../src/design/girdle_level/pentalume.asc");
const ERROR: &str = include_str!("../../src/edit/edit_type/error.rs");
const EDIT_TYPE: &str = include_str!("../../src/edit/edit_type.rs");
const SHEET_TESTS: &str = include_str!("../../src/cutting_sheet/tests.rs");
const SHEET_DIFF_CONCAVE: &str = include_str!("../../src/cutting_sheet/tests/diff_concave.rs");
const EXPORT_TESTS: &str = include_str!("../../src/design/export/tests.rs");
const EXPORT_REFRACTIVE: &str = include_str!("../../src/design/export/tests/refractive.rs");
const EXPORT_FOOTNOTES: &str = include_str!("../../src/design/export/tests/concave_footnotes.rs");
const PLANES_STEPS: &str = include_str!("../../src/design/export/planes/steps_tests.rs");
const NATIVE_CUSTOM: &str = include_str!("../../src/native/tests/custom_material.rs");
const FIXTURES: &str = include_str!("../../src/design/tests/fixtures.rs");
const MANUF_TESTS: &str = include_str!("../../src/manufacturability/tests.rs");
const MANUF_CONCAVE: &str = include_str!("../../src/manufacturability/tests/concave_tools.rs");
const MANUF_WARNINGS: &str = include_str!("../../src/manufacturability/tests/warning_texts.rs");
const OPT_CONFIG: &str = include_str!("../../src/optimize/search/config.rs");
const OPT_MOD: &str = include_str!("../../src/optimize/mod.rs");
const OPT_SEARCH: &str = include_str!("../../src/optimize/search.rs");
const OPT_SEARCH_RESULTS: &str = include_str!("../../src/optimize/tests/search_results.rs");
const OPT_CANDIDATE: &str = include_str!("../../src/optimize/candidate.rs");
const HULL: &str = include_str!("../../src/rough_plan/shape/hull.rs");
const HULL_QUICK: &str = include_str!("../../src/rough_plan/shape/hull/quick.rs");
const HULL_OUTLINE: &str = include_str!("../../src/rough_plan/shape/hull/outline.rs");
const MESH_TESTS: &str = include_str!("../../src/rough_plan/shape/mesh/tests.rs");
const MESH_BLOCKERS_TESTS: &str = include_str!("../../src/rough_plan/shape/mesh/tests/blockers.rs");
const SHEET: &str = include_str!("../../src/cutting_sheet/sheet.rs");
const FREED_FIXTURE: &str = include_str!("../../src/test_support/freed.rs");
const TEST_SUPPORT: &str = include_str!("../../src/test_support.rs");
const EXPLORE_GOLDEN: &str = include_str!("../../src/explore/tests/golden.rs");
const OPTICS_HINTS: &str = include_str!("../../src/optics_hints.rs");
const CUT_MEETS_TESTS: &str = include_str!("../../src/design/cut_meets/tests.rs");
const CUT_MEETS_PLACE: &str = include_str!("../../src/design/cut_meets/place_tests.rs");
const CUT_MEETS_SHARED: &str = include_str!("../../src/design/cut_meets/shared_tests.rs");
const PATTERN_TESTS: &str = include_str!("../../src/material/pattern/tests.rs");
const PATTERN_SUPPORT: &str = include_str!("../../src/material/pattern/test_support.rs");
const TABLE_ROW: &str = include_str!("../../src/design/concave/table_row.rs");
const TIER_FORM: &str = include_str!("../../../pleochroma-editor/src/loading/tier_form/mod.rs");
const VAULT_LOCAL: &str = include_str!("../../../pleochroma-vault/src/local/mod.rs");

/// The 1-based numbers of the lines that open a run of two or more blank lines.
fn doubled_blank_lines(text: &str) -> Vec<usize> {
    let mut found = Vec::new();
    let mut previous_blank = false;
    for (at, line) in text.lines().enumerate() {
        let blank = line.trim().is_empty();
        if blank && previous_blank {
            found.push(at + 1);
        }
        previous_blank = blank;
    }
    found
}

/// The reported line numbers are 1-based, as the doc says: in "a", "", "", "b" the run
/// opens at the second blank line, which is line 3 (the 0-based index 2 read as line 2, the
/// first blank line).
#[test]
fn doubled_blank_lines_reports_one_based_line_numbers() {
    assert_eq!(doubled_blank_lines("a\n\n\nb"), vec![3]);
    assert_eq!(doubled_blank_lines("a\n\nb\n\n \n\nc"), vec![5, 6]);
    assert_eq!(doubled_blank_lines("a\n\nb"), [] as [usize; 0]);
}

/// The doc of `format_sheet_indices` says what the code does for an empty list (a dash for
/// a tier that lists no position, no "single facet at azimuth 0"), the paragraph on the round
/// trip in the table-row test doc is written once, and the tier-form doc names the vault
/// function that exists (`reconstruct_asc_schedule_checked`, not the removed `reconstruct_asc_schedule`).
#[test]
fn the_sheet_and_form_docs_say_what_the_code_does() {
    assert_eq!(
        pleochroma_cut_core::format_sheet_indices(&[]),
        "-",
        "the doc names the dash"
    );
    assert!(!SHEET.contains("a single facet at azimuth 0"));
    assert!(SHEET.contains("for an empty list (the tier lists no position)"));
    assert_eq!(
        TABLE_ROW
            .matches("The round trip runs through the real writer")
            .count(),
        1
    );
    assert!(!TIER_FORM.contains("reconstruct_asc_schedule`"));
    assert!(TIER_FORM.contains("reconstruct_asc_schedule_checked"));
    assert!(VAULT_LOCAL.contains("pub fn reconstruct_asc_schedule_checked("));
}

const FREED_TIER: &str = "a -43 0.7130808923813132 0 n P1_Five_broad_mains";
const REISSUE_TIER: &str = "a -44.6 0.7320997926 0 n P1_Five_broad_mains";

/// Counts the identifying P1 rows with a gear position, in raw ASC or decoded Rust literals.
fn pentalume_rows(path: &Path, text: &str) -> [usize; 2] {
    let count = |asc: &str, tier: &str| {
        let words: Vec<_> = asc.split_ascii_whitespace().collect();
        let signature: Vec<_> = tier.split_ascii_whitespace().collect();
        let fields = signature.len();
        words
            .windows(fields + 1)
            .filter(|row| row.starts_with(&signature) && row[fields].parse::<u32>().is_ok())
            .count()
    };
    let counts = |asc: &str| [count(asc, FREED_TIER), count(asc, REISSUE_TIER)];
    if path.extension().is_some_and(|ext| ext == "rs") {
        SourceText::new(path.to_string_lossy().as_ref(), text)
            .expect("Rust source")
            .literals()
            .iter()
            .map(|literal| counts(&literal.text))
            .fold([0, 0], |[freed, reissue], [more_freed, more_reissue]| {
                [freed + more_freed, reissue + more_reissue]
            })
    } else {
        counts(text)
    }
}

fn pentalume_owners() -> [Vec<PathBuf>; 2] {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for folder in ["src", "tests"] {
        files_below(&root.join(folder), &mut files);
    }
    let mut owners = [Vec::new(), Vec::new()];
    for path in files {
        if !path.extension().and_then(std::ffi::OsStr::to_str)
            .is_some_and(|ext| ext == "rs" || ext.eq_ignore_ascii_case("asc"))
        {
            continue;
        }
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|why| panic!("cannot read {}: {why}", path.display()));
        let relative = path.strip_prefix(root).expect("a crate file");
        for (owners, count) in owners.iter_mut().zip(pentalume_rows(relative, &text)) {
            owners.extend(std::iter::repeat_n(relative.to_path_buf(), count));
        }
    }
    owners
}

/// The freed fixture is public through test support and re-exported to the design tests.
/// The meet-point reissue is owned by the design fixtures. Each ASC body occurs only once.
#[test]
fn the_pentalume_texts_and_the_pattern_rows_live_in_one_place() {
    assert_eq!(FREED_FIXTURE.matches(FREED_TIER).count(), 1);
    assert_eq!(FIXTURES.matches(REISSUE_TIER).count(), 1);
    assert_eq!(
        pentalume_owners(),
        [
            vec![PathBuf::from("src/test_support/freed.rs")],
            vec![PathBuf::from("src/design/tests/fixtures.rs")],
        ]
    );
    let public = pleochroma_cut_core::test_support::PENTALUME_FREED;
    assert_eq!(pentalume_rows(Path::new("freed.asc"), public), [1, 0]);
    assert!(TEST_SUPPORT.contains("mod freed;"));
    assert!(TEST_SUPPORT.contains("pub use freed::PENTALUME_FREED;"));
    assert!(FIXTURES.contains("pub use crate::test_support::PENTALUME_FREED;"));
    for (file, text, binding, consumer) in [
        ("explore/tests/golden.rs", EXPLORE_GOLDEN, "tests::fixtures::PENTALUME_FREED", "design_from_asc(PENTALUME_FREED)"),
        ("optics_hints.rs", OPTICS_HINTS, "tests::fixtures::PENTALUME_FREED", "parse_asc(PENTALUME_FREED)"),
        ("cutting_sheet/tests/template.rs", TEMPLATE_TESTS, "tests::fixtures::PENTALUME_REISSUE", "design_from_asc(PENTALUME_REISSUE)"),
        ("design/cut_meets/tests.rs", CUT_MEETS_TESTS, "tests::fixtures::PENTALUME_FREED", "design_from_asc(PENTALUME_FREED)"),
        ("design/cut_meets/place_tests.rs", CUT_MEETS_PLACE, "tests::fixtures::PENTALUME_REISSUE", "parse_asc(PENTALUME_REISSUE)"),
        ("design/cut_meets/shared_tests.rs", CUT_MEETS_SHARED, "tests::{PENTALUME_FREED,", "design_from_asc(PENTALUME_FREED)"),
    ] {
        let code = SourceText::new(file, text).expect("Rust source").code();
        assert!(code.contains(binding) && code.contains(consumer), "{file} lost its shared fixture");
        assert!(!text.contains(FREED_TIER), "{file} inlines the freed Pentalume");
        assert!(!text.contains(REISSUE_TIER), "{file} inlines the reissue");
        assert!(!text.contains("GemCad 5.0"), "{file} inlines an ASC text");
    }
    assert!(!PATTERN_TESTS.contains("fn filled("));
    assert!(!PATTERN_TESTS.contains("const ROWS"));
    assert!(PATTERN_SUPPORT.contains("pub(super) fn filled_mixed("));
    assert!(PATTERN_SUPPORT.contains("pub(super) const MIXED_ROWS:"));
    assert!(PATTERN_TESTS.contains("test_support::{MIXED_ROWS as ROWS, OTHER_ROWS, filled_mixed as filled}"));
}

#[test]
fn the_pentalume_row_scan_finds_a_copy_in_another_fixture_file() {
    let copied = pleochroma_cut_core::test_support::PENTALUME_FREED;
    let rust = format!("const COPIED: &str = {copied:?};");
    let marker = format!("const MARKER: &str = {FREED_TIER:?};");
    assert_eq!(pentalume_rows(Path::new("tests/new_case.rs"), &rust), [1, 0]);
    assert_eq!(pentalume_rows(Path::new("tests/new_case.asc"), copied), [1, 0]);
    assert_eq!(pentalume_rows(Path::new("tests/new_case.rs"), &marker), [0, 0]);
    assert_eq!(pentalume_rows(Path::new("tests/new_case.rs"), FIXTURES), [0, 1]);
    assert_eq!(pentalume_rows(Path::new("pentalume.asc"), PENTALUME), [0, 0]);
}

fn assert_no_doubled_blank_lines(name: &str, text: &str) {
    let found = doubled_blank_lines(text);
    assert!(found.is_empty(), "{name}: doubled blank lines at {found:?}");
}

/// One line ending for the whole file: every line ends in CRLF, or none does.
fn assert_one_line_ending(name: &str, text: &str) {
    let crlf = text.matches("\r\n").count();
    let lf = text.matches('\n').count();
    assert!(
        crlf == 0 || crlf == lf,
        "{name}: mixed line endings, {crlf} CRLF of {lf} lines"
    );
}

/// The braces of `text` outside strings, characters and comments, as the depth at the end and
/// the lowest depth met; a balanced file ends at 0 and never goes below 0.
fn brace_depth(text: &str) -> (i64, i64) {
    let chars: Vec<char> = text.chars().collect();
    let (mut depth, mut lowest, mut at) = (0_i64, 0_i64, 0_usize);
    while at < chars.len() {
        match chars[at] {
            '/' if chars.get(at + 1) == Some(&'/') => {
                while at < chars.len() && chars[at] != '\n' {
                    at += 1;
                }
                continue;
            }
            '"' => {
                at += 1;
                while at < chars.len() && chars[at] != '"' {
                    at += if chars[at] == '\\' { 2 } else { 1 };
                }
            }
            '\'' => {
                // A character literal is `'x'` or `'\x'`; anything else is a lifetime.
                if chars.get(at + 1) == Some(&'\\') && chars.get(at + 3) == Some(&'\'') {
                    at += 3;
                } else if chars.get(at + 2) == Some(&'\'') {
                    at += 2;
                }
            }
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                lowest = lowest.min(depth);
            }
            _ => {}
        }
        at += 1;
    }
    (depth, lowest)
}

/// The template test reads `pentalume.asc` with the path as it resolves from its
/// own folder (`src/cutting_sheet/tests/`), two levels up, and the file is there and is a design.
#[test]
fn the_template_test_includes_pentalume_by_its_new_relative_path() {
    assert!(
        TEMPLATE_TESTS.contains("include_str!(\"../../design/girdle_level/pentalume.asc\")"),
        "template.rs lost the include of pentalume.asc by the path from its own folder"
    );
    assert!(
        !TEMPLATE_TESTS.contains("include_str!(\"../design/"),
        "template.rs still carries the path of the folder it was moved out of"
    );
    assert!(
        PENTALUME.lines().count() > 10,
        "the included pentalume.asc is empty"
    );
}

/// `EditError` is documented in `edit_type/error.rs`, a child of `edit_type`,
/// where `Edit` is defined; the link `super::Edit` therefore resolves from the child.
#[test]
fn the_edit_error_doc_links_edit_through_super() {
    let doc = doc_before(ERROR, "pub struct EditError").join(" ");
    assert!(
        doc.contains("[`Edit`](super::Edit)"),
        "the EditError doc lost its link to Edit through super: {doc}"
    );
    assert!(
        EDIT_TYPE.lines().any(|line| line == "pub enum Edit {"),
        "Edit is no longer defined in the parent module edit_type.rs"
    );
    assert!(
        EDIT_TYPE.lines().any(|line| line == "mod error;"),
        "error.rs is no longer a direct child of edit_type.rs"
    );
}

/// The round brilliant, the custom garnet and the picked-lower-girdle fixtures
/// are defined once, in `design/tests/fixtures.rs`, and no test file keeps its own copy.
#[test]
fn the_sheet_and_export_tests_share_one_copy_of_their_fixtures() {
    for name in [
        "fn round_brilliant_design(",
        "fn custom_garnet(",
        "fn brilliant_with_a_picked_lower_girdle(",
    ] {
        assert!(
            // The fixtures are `pub` (the editor's tests take them through the
            // `test-fixtures` feature); one definition, in either visibility, is the rule.
            FIXTURES.contains(&format!("pub(crate) {name}"))
                || FIXTURES.contains(&format!("pub {name}")),
            "fixtures.rs does not define {name}"
        );
        for (file, text) in [
            ("cutting_sheet/tests.rs", SHEET_TESTS),
            ("cutting_sheet/tests/diff_concave.rs", SHEET_DIFF_CONCAVE),
            ("cutting_sheet/tests/template.rs", TEMPLATE_TESTS),
            ("design/export/tests.rs", EXPORT_TESTS),
            ("design/export/tests/refractive.rs", EXPORT_REFRACTIVE),
            ("design/export/tests/concave_footnotes.rs", EXPORT_FOOTNOTES),
            ("design/export/planes/steps_tests.rs", PLANES_STEPS),
            ("native/tests/custom_material.rs", NATIVE_CUSTOM),
        ] {
            assert!(!text.contains(name), "{file} defines its own {name}");
        }
    }
    for (file, text, uses) in [
        (
            "cutting_sheet/tests.rs",
            SHEET_TESTS,
            "fixtures::{custom_garnet, round_brilliant_design}",
        ),
        (
            "design/export/planes/steps_tests.rs",
            PLANES_STEPS,
            "fixtures::round_brilliant_design",
        ),
        (
            "design/export/tests/refractive.rs",
            EXPORT_REFRACTIVE,
            "fixtures::custom_garnet",
        ),
        (
            "native/tests/custom_material.rs",
            NATIVE_CUSTOM,
            "fixtures::custom_garnet",
        ),
        (
            "cutting_sheet/tests/diff_concave.rs",
            SHEET_DIFF_CONCAVE,
            "fixtures::brilliant_with_a_picked_lower_girdle",
        ),
    ] {
        assert!(
            text.contains(uses),
            "{file} does not use the shared fixture {uses}"
        );
    }
}

/// The two `mod` lines of the sheet tests are lines of their own after the last
/// test, and the file has one line ending throughout.
#[test]
fn the_sheet_tests_declare_their_child_modules_on_lines_of_their_own() {
    for line in ["mod diff_concave;", "mod template;"] {
        assert_eq!(
            SHEET_TESTS.lines().filter(|l| *l == line).count(),
            1,
            "cutting_sheet/tests.rs must declare `{line}` once, on its own line"
        );
    }
    assert!(
        SHEET_TESTS.ends_with("mod template;\n") || SHEET_TESTS.ends_with("mod template;\r\n"),
        "cutting_sheet/tests.rs does not end with its module lines"
    );
    assert_one_line_ending("cutting_sheet/tests.rs", SHEET_TESTS);
    assert_no_doubled_blank_lines("cutting_sheet/tests.rs", SHEET_TESTS);
}

/// The manufacturability test files hold no stray closing brace: the braces of
/// each balance outside strings and comments and never close more than they opened.
#[test]
fn the_manufacturability_test_files_have_balanced_braces() {
    for (file, text) in [
        ("manufacturability/tests.rs", MANUF_TESTS),
        ("manufacturability/tests/concave_tools.rs", MANUF_CONCAVE),
        ("manufacturability/tests/warning_texts.rs", MANUF_WARNINGS),
    ] {
        let (end, lowest) = brace_depth(text);
        assert_eq!(lowest, 0, "{file}: a `}}` closes more than was opened");
        assert_eq!(
            end, 0,
            "{file}: braces do not balance, depth {end} at the end"
        );
    }
}

/// The `OptimizeConfig` doc points at the "Determinism" section where it is, the
/// docs of the `optimize` module in `optimize/mod.rs`, and no longer at the "parent module",
/// which is `search` now.
#[test]
fn the_optimize_config_doc_names_the_module_that_holds_the_determinism_section() {
    let doc = doc_before(OPT_CONFIG, "pub struct OptimizeConfig").join(" ");
    assert!(
        !doc.contains("parent module"),
        "the OptimizeConfig doc names its parent module, which is `search`: {doc}"
    );
    assert!(
        doc.contains("\"Determinism\" section of the `optimize` module docs"),
        "the OptimizeConfig doc lost the pointer to the optimize module docs: {doc}"
    );
    assert!(
        OPT_MOD.lines().any(|line| line == "//! # Determinism"),
        "optimize/mod.rs has no Determinism section"
    );
    // `search.rs` is a direct child of `optimize`, so its own pointer to the parent is right.
    assert!(OPT_SEARCH.contains("see the parent module's \"Determinism\" section"));
}

/// The seams between the files (before `AngleChange` in `search.rs`, before `mod
/// apply;` in `tests/search_results.rs`, before `mod pair;` in `candidate.rs`) hold one blank line,
/// as rustfmt writes it.
#[test]
fn the_optimize_split_seams_hold_one_blank_line() {
    for (file, text) in [
        ("optimize/search.rs", OPT_SEARCH),
        ("optimize/tests/search_results.rs", OPT_SEARCH_RESULTS),
        ("optimize/candidate.rs", OPT_CANDIDATE),
    ] {
        assert_no_doubled_blank_lines(file, text);
    }
    let lf = |text: &str| text.replace("\r\n", "\n");
    assert!(lf(OPT_SEARCH_RESULTS).contains("\n\nmod apply;\n"));
    assert!(lf(OPT_CANDIDATE).contains("\n\nmod pair;\n"));
    assert!(OPT_SEARCH.contains("pub struct AngleChange {"));
}

/// `hull.rs` (after `QUICK_HULL_POINTS`), the hull modules and the mesh tests (at
/// the old blocker-rows seam) hold no doubled blank line.
#[test]
fn the_hull_and_mesh_files_hold_no_doubled_blank_lines() {
    let hull = HULL.replace("\r\n", "\n");
    assert!(hull.contains("const QUICK_HULL_POINTS: usize = 4096;\n\n"));
    for (file, text) in [
        ("shape/hull.rs", HULL),
        ("shape/hull/quick.rs", HULL_QUICK),
        ("shape/hull/outline.rs", HULL_OUTLINE),
        ("shape/mesh/tests.rs", MESH_TESTS),
        ("shape/mesh/tests/blockers.rs", MESH_BLOCKERS_TESTS),
    ] {
        assert_no_doubled_blank_lines(file, text);
    }
}

/// These files have one line ending each, no CRLF lines mixed with
/// LF ones.
#[test]
fn the_hull_and_mesh_files_have_one_line_ending_each() {
    for (file, text) in [
        ("shape/hull.rs", HULL),
        ("shape/hull/quick.rs", HULL_QUICK),
        ("shape/hull/outline.rs", HULL_OUTLINE),
        ("shape/mesh/tests.rs", MESH_TESTS),
        ("shape/mesh/tests/blockers.rs", MESH_BLOCKERS_TESTS),
    ] {
        assert_one_line_ending(file, text);
    }
}
