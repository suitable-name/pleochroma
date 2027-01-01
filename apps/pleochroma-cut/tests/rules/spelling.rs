//! The spelling rule of `pleochroma-cut`: every comment, string literal and Slint text of
//! `src`, `ui`, `tests` and `test-support/src` spells "color" (owner rule: user-facing text and
//! docs are American).
//!
//! Identifiers, module names, serde keys, stored settings keys and file-format keys keep their
//! names, because a rename would break stored files. A string that is such a key (or the name
//! of a Slint component, a file or a stored table) is an `AllowFile` entry below, with its
//! reason.

use pleochroma_rules::{AllowFile, BRITISH_FORM, Breach, SPELLING, british_forms, uncovered};

use super::app;

const SLINT_NAME: &str =
    "The name of a Slint component, callback, file or import path: an identifier, not prose.";
const FILE_NAME: &str = "The name of a file or folder on disk: a path, not prose.";
const STORED_NAME: &str = "A stored name (an SQLite table, a TOML table of a saved plan file, a cache folder): renaming it would break stored files.";
const FORMAT_KEY: &str = "A field name of the ASS subtitle format that ffmpeg reads, or the inline name of a local variable in a format string: not prose.";
const NEGATIVE_CHECK: &str =
    "A test that asserts the text does not hold the British word: the word is the data.";
const CODE_NAME: &str =
    "The name of a Rust item, a field or a harness scenario: an identifier, not prose.";

/// A text with the British word between its parts, so that this file does not spell it itself.
macro_rules! brit {
    (capital $before:literal, $after:literal) => {
        concat!($before, "Col", "our", $after)
    };
    ($before:literal, $after:literal) => {
        concat!($before, "col", "our", $after)
    };
}

const fn allow(path: &'static str, term: &'static str, reason: &'static str) -> AllowFile {
    AllowFile {
        path,
        rule: SPELLING,
        term,
        reason,
    }
}

/// The shared UI import folder used by a particular step file.
const fn rough_color_step_import(path: &'static str) -> AllowFile {
    allow(path, brit!("components/rough_", "/"), SLINT_NAME)
}

/// The strings and comment lines that keep the British spelling on purpose.
const KEPT: &[AllowFile] = &[
    allow("tests/rules/file_dialogs.rs", brit!("src/gui/rough_", ""), FILE_NAME),
    allow("tests/thread_locals_are_listed.rs", brit!("src/gui/rough_", ""), FILE_NAME),
    allow("tests/rules/materials.rs", brit!("src/gui/rough_", ""), FILE_NAME),
    allow(
        "tests/rules/ui_inventory.rs",
        brit!("rough_", "_window.slint"),
        SLINT_NAME,
    ),
    allow(
        "tests/rules/ui_inventory.rs",
        brit!("components/rough_", ""),
        SLINT_NAME,
    ),
    allow(
        "src/bridge/optical_overlay/snapshot.rs",
        brit!("contains(\"", "\")"),
        NEGATIVE_CHECK,
    ),
    allow(
        "src/gui/optics/color_variants_section/tests.rs",
        brit!("contains(\"", "\")"),
        NEGATIVE_CHECK,
    ),
    allow(
        "test-support/src/series_ass.rs",
        brit!(capital "Primary", ""),
        FORMAT_KEY,
    ),
    allow(
        "test-support/src/series_ass.rs",
        brit!(capital "Secondary", ""),
        FORMAT_KEY,
    ),
    allow(
        "test-support/src/series_ass.rs",
        brit!(capital "Outline", ""),
        FORMAT_KEY,
    ),
    allow(
        "test-support/src/series_ass.rs",
        brit!(capital "Back", ""),
        FORMAT_KEY,
    ),
    allow(
        "test-support/src/series_ass.rs",
        brit!("{", "}"),
        FORMAT_KEY,
    ),
    allow(
        brit!("src/gui/rough_", "/wizard/actions/trace_cache.rs"),
        brit!("rough_", "_cache"),
        STORED_NAME,
    ),
    allow(
        brit!("src/gui/rough_", "/accept_guard/write/tests.rs"),
        brit!("rough_", ""),
        STORED_NAME,
    ),
    allow(
        brit!("src/gui/rough_", "/accept_guard/write/tests.rs"),
        brit!("rough_", "_photo"),
        STORED_NAME,
    ),
    allow(
        "src/gui/rough_plan/saved/atomic.rs",
        brit!("rough_", ""),
        STORED_NAME,
    ),
    allow(
        "src/gui/rough_plan/saved/atomic.rs",
        brit!("rough_", "_photo"),
        STORED_NAME,
    ),
    allow(
        "src/gui/rough_plan/saved/atomic/tests.rs",
        brit!("rough_", "_photo"),
        STORED_NAME,
    ),
    allow(
        "src/gui/rough_plan/saved/sections.rs",
        brit!("\"", "\""),
        STORED_NAME,
    ),
    allow(
        "src/gui/rough_plan/saved/tests_sections.rs",
        brit!("[", "]"),
        STORED_NAME,
    ),
    allow(
        "src/gui/rough_plan/saved/tests_sections.rs",
        brit!("", ".zoned_json"),
        STORED_NAME,
    ),
    allow(
        "src/harness_support/windows.rs",
        brit!(capital "Rough", "Window"),
        SLINT_NAME,
    ),
    allow(
        "tests/ui_harness/coverage_allow.rs",
        brit!(capital "Rough", "Window"),
        SLINT_NAME,
    ),
    allow(
        "tests/ui_harness/scenarios/coverage/overlays.rs",
        brit!("coverage_rough_", "_window"),
        SLINT_NAME,
    ),
    allow(
        "tests/ui_harness/scenarios/coverage/rows_compare_click.rs",
        brit!(capital "Rough", "Window"),
        SLINT_NAME,
    ),
    allow(
        "tests/ui_harness/scenarios/secondary_windows.rs",
        brit!("open_rough_", ""),
        SLINT_NAME,
    ),
    allow(
        "tests/ui_harness/scenarios/secondary_windows.rs",
        brit!(capital "Rough", "Window"),
        SLINT_NAME,
    ),
    allow("ui/exports.slint", brit!("rough_", "_window.slint"), SLINT_NAME),
    allow(
        brit!("ui/rough_", "_window.slint"),
        brit!("components/rough_", "/"),
        SLINT_NAME,
    ),
    allow("ui/README.md", brit!("", "_available"), SLINT_NAME),
    allow("ui/README.md", brit!("rough_", ""), SLINT_NAME),
    allow("ui/README.md", brit!("", "_problem"), SLINT_NAME),
    allow("ui/README.md", brit!(capital "Rough", "Window"), SLINT_NAME),
    allow(
        "tests/rules/messages.rs",
        brit!(capital "Rough", "Window"),
        SLINT_NAME,
    ),
    allow(
        "tests/rules/messages.rs",
        brit!("rough_", "_window.slint"),
        FILE_NAME,
    ),
    allow("tests/rules/keyboard_home.rs", brit!("src/gui/rough_", ""), FILE_NAME),
    allow(
        "tests/rules/keyboard_home.rs",
        brit!(capital "Rough", "Window"),
        SLINT_NAME,
    ),
    allow("tests/rules/publishing.rs", brit!("src/gui/rough_", ""), FILE_NAME),
    allow("tests/rules/vault_access.rs", brit!("src/gui/rough_", ""), FILE_NAME),
    allow("tests/rules/vault_access.rs", brit!("", "_zones"), CODE_NAME),
    allow("tests/rules/window_theme.rs", brit!(capital "Rough", ""), SLINT_NAME),
    allow("tests/rules/threads/tables.rs", brit!("src/gui/rough_", ""), FILE_NAME),
    allow("tests/rules/materials.rs", brit!("write_back_base_", ""), CODE_NAME),
    allow(
        "tests/ui_units/menus/planner.rs",
        brit!("", "_problem_text"),
        SLINT_NAME,
    ),
    allow(
        "tests/ui_harness/scenarios/coverage/rows_compare_click.rs",
        brit!("rough_", "_led_choice_stays"),
        CODE_NAME,
    ),
    allow(
        "tests/ui_harness/scenarios/planner_hand_off/seeding.rs",
        brit!("rough_", ""),
        STORED_NAME,
    ),
    allow(
        brit!("src/gui/rough_", "/store_tests/stored_rows.rs"),
        brit!("src/gui/rough_", ""),
        FILE_NAME,
    ),
    allow(
        "test-support/src/video_frame.rs",
        brit!(capital "Rough", "Window"),
        SLINT_NAME,
    ),
    allow(
        "test-support/ui-units/ui/rough_controls.slint",
        brit!("components/rough_", "/"),
        SLINT_NAME,
    ),
    allow(
        "test-support/ui-units/ui/units.slint",
        brit!("components/rough_", "/"),
        SLINT_NAME,
    ),
    // The Rough Color wizard's paths and Slint names after its steps moved into their files.
    allow(
        brit!("src/gui/rough_", "/wizard/actions/trace_cache.rs"),
        brit!("ui/rough_", "_window/accept.slint"),
        FILE_NAME,
    ),
    allow(
        "tests/doc_facts/rough_color.rs",
        brit!(capital "", "AcceptStep"),
        SLINT_NAME,
    ),
    allow(
        "tests/rules/controls/planner.rs",
        brit!(capital "", "ReloadPill"),
        SLINT_NAME,
    ),
    allow(
        "tests/rules/controls/planner.rs",
        brit!(capital "", "AcceptPill"),
        SLINT_NAME,
    ),
    allow(
        "tests/rules/field_bindings.rs",
        brit!(capital "", "SurfacesStep"),
        SLINT_NAME,
    ),
    allow(
        "tests/rules/manual/retired_names.rs",
        brit!("ui/components/rough_", "/"),
        FILE_NAME,
    ),
    allow(
        "tests/rules/manual/retired_names.rs",
        brit!("ui/rough_", "_window/"),
        FILE_NAME,
    ),
    allow(
        "tests/rules/manual/retired_names.rs",
        brit!("src/gui/rough_", "/"),
        FILE_NAME,
    ),
    allow(
        "tests/rules/manual/retired_names.rs",
        brit!("ui/rough_", "_window.slint"),
        FILE_NAME,
    ),
    allow(
        "tests/rules/screens.rs",
        brit!("ui/rough_", "_window/fit.slint"),
        FILE_NAME,
    ),
    allow(
        "tests/ui_harness/coverage_allow.rs",
        brit!("rough_", "_window/"),
        SLINT_NAME,
    ),
    allow(
        "tests/ui_harness/coverage_allow.rs",
        brit!(capital "", "PhotosStep"),
        SLINT_NAME,
    ),
    allow(
        "tests/ui_harness/coverage_allow.rs",
        brit!(capital "", "FitStep"),
        SLINT_NAME,
    ),
    allow(
        "tests/ui_harness/coverage_allow.rs",
        brit!(capital "", "AcceptStep"),
        SLINT_NAME,
    ),
    allow(
        "tests/ui_harness/coverage_allow.rs",
        brit!(capital "", "CompareStep"),
        SLINT_NAME,
    ),
    allow(
        brit!("ui/rough_", "_window.slint"),
        brit!("rough_", "_window/"),
        SLINT_NAME,
    ),
    rough_color_step_import(brit!("ui/rough_", "_window/accept.slint")),
    rough_color_step_import(brit!("ui/rough_", "_window/calibration.slint")),
    rough_color_step_import(brit!("ui/rough_", "_window/compare.slint")),
    rough_color_step_import(brit!("ui/rough_", "_window/fit.slint")),
    rough_color_step_import(brit!("ui/rough_", "_window/masks.slint")),
    rough_color_step_import(brit!("ui/rough_", "_window/photos.slint")),
    rough_color_step_import(brit!("ui/rough_", "_window/rig.slint")),
    rough_color_step_import(brit!("ui/rough_", "_window/surfaces.slint")),
];

pub fn open_spelling() -> Vec<Breach> {
    let hits: Vec<_> = app().breaches.iter().filter(|hit| hit.rule == SPELLING).cloned().collect();
    let (open, problems) = uncovered(&hits, &[], KEPT);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    open
}

#[test]
fn rough_color_step_permissions_keep_other_spellings_open() {
    const PATH: &str = "tests/ui_harness/coverage_allow.rs";
    let folder = brit!("rough_", "_window/");
    let component = brit!(capital "", "FitStep");
    let terms = [folder, component];
    let entries: Vec<_> = KEPT
        .iter()
        .copied()
        .filter(|entry| entry.path == PATH && terms.contains(&entry.term))
        .collect();
    assert_eq!(entries.len(), 2);

    let prose = brit!("|Choose a different ", ".");
    let unrelated = brit!(capital "|", "Temperature");
    let suffix = format!("|{component}_extra");
    let extended_path = brit!("|rough_", "_window_extra/fit.slint");
    for (extra, remaining) in [
        ("", 0),
        (prose, 1),
        (unrelated, 1),
        (suffix.as_str(), 1),
        (extended_path, 1),
    ] {
        let sample = format!("const TARGET: &str = \"{folder}fit.slint|{component}{extra}\";");
        let hits: Vec<_> = super::breaches_of(PATH, sample.as_bytes())
            .into_iter()
            .filter(|hit| hit.rule == SPELLING)
            .collect();
        assert_eq!(hits.len(), 1, "{sample}");
        let (open, problems) = uncovered(&hits, &[], &entries);
        assert_eq!(problems, [] as [String; 0], "{sample}");
        assert_eq!(open.len(), remaining, "{sample}");
    }
}

#[test]
fn the_kit_strings_follow_the_color_spelling() {
    const KIT: &str = "../../crates/pleochroma-ui-kit/ui/";
    let text = brit!("Text { text: \"the ", "\"; }\n");
    let found = british_forms("../../crates/pleochroma-ui-kit/ui/a.slint", text);
    assert_eq!(
        found.iter().map(|hit| hit.rule).collect::<Vec<_>>(),
        [BRITISH_FORM]
    );
    let files = app().files.iter().filter(|file| file.path.starts_with(KIT));
    assert!(files.count() > 10, "missing UI kit");
    let british: Vec<_> = app()
        .breaches
        .iter()
        .filter(|hit| hit.rule == BRITISH_FORM && hit.path.starts_with(KIT))
        .collect();
    assert_eq!(british, [] as [&Breach; 0]);
}

#[test]
fn the_spelling_rule_sees_a_comment_a_string_and_a_slint_text() {
    for (path, source) in [
        ("a.rs", brit!("// the ", " of it\n")),
        ("a.rs", brit!("const A: &str = \"the ", "\";\n")),
        ("a.slint", brit!("Text { text: \"the ", "\"; }\n")),
    ] {
        let found = super::breaches_of(path, source.as_bytes());
        assert!(found.iter().any(|hit| hit.rule == SPELLING), "{path}: {source:?}");
    }
}
