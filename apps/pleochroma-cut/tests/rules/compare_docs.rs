//! What the comments of the comparison say about it.

use pleochroma_cut_test_support::app_source::{parts, source, sources};
use pleochroma_rules::{SourceText, flat, module_doc};

const FOLDER: &str = "src/gui/editor/compare";
const MODULE: &str = "src/gui/editor/compare/mod.rs";

/// Sentences that describe an earlier comparison. Written in two parts, so this file is not
/// taken for one that says them.
const RETIRED: &[&str] = &[
    concat!("window ", "only"),
    concat!("viewport's ", "lighting"),
    concat!("Only one ", "session"),
    concat!("one live ", "session"),
    concat!("Keep ", "after"),
    concat!("embedded in the ", "Retarget dialog"),
];

/// The text of every comment of `file`, on one line.
fn comment_text(file: &SourceText) -> String {
    let lines: Vec<String> = file.comments().into_iter().map(|line| line.text).collect();
    flat(&lines.join(" "))
}

/// The names of the modules `file` declares in the program: not those of a test build or of
/// the screen harness.
fn shipped_modules(file: &SourceText) -> Vec<String> {
    file.without_test_items(&["ui-harness"])
        .code()
        .lines()
        .filter_map(|line| line.trim().strip_prefix("mod ")?.strip_suffix(';'))
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_module_of_tests_or_of_the_harness_is_not_shipped() {
    let sample = SourceText::new(
        "mod.rs",
        "mod shown;\n#[cfg(any(test, feature = \"ui-harness\"))]\nmod settled;\n\
         #[cfg(test)]\nmod tests;\n#[cfg(not(test))]\nmod live;\n",
    )
    .expect("a Rust sample");
    assert_eq!(shipped_modules(&sample), ["shown", "live"]);
}

#[test]
fn the_comparison_docs_say_what_it_does_now() {
    let mut files = sources(FOLDER, "rs");
    files.push(source("ui/models/compare.slint"));
    files.extend(parts(
        "ui/components/editor_inspector/optimize_tab.slint",
    ));
    for file in &files {
        let comments = comment_text(file);
        for retired in RETIRED {
            assert!(
                !comments.contains(retired),
                "{} says {retired:?}",
                file.path()
            );
        }
    }

    let module = source(MODULE);
    let doc = flat(&module_doc(module.text()).expect("the module has a doc"));
    let names = shipped_modules(&module);
    assert!(names.len() >= 9, "{names:?}");
    for name in names {
        assert!(
            doc.contains(&format!("`{name}`")),
            "the doc of the module does not name {name}"
        );
    }
    assert!(doc.contains("Each has a session of its own."), "{doc}");
}

/// The rules of the shared crate are tested there, each by the test named here, and the test
/// files of the comparison hold no copy of them.
#[test]
fn the_shared_rules_are_tested_in_the_shared_crate() {
    let tests: Vec<SourceText> = sources(FOLDER, "rs")
        .into_iter()
        .filter(|file| file.path().contains("/tests"))
        .collect();
    assert!(tests.len() > 3, "only {} test files", tests.len());
    for file in &tests {
        let code = file.code();
        let mut forms = vec![
            "clamp_split_fraction(",
            "rolled_compare_orbits",
            "ray_frames_obey",
        ];
        if code.contains("FrameBook") {
            forms.push(".accept(");
        }
        let lines: Vec<usize> = crate::hits("SHARED_COPY", file, &forms)
            .iter()
            .map(|hit| hit.line)
            .collect();
        assert!(lines.is_empty(), "{}: lines {lines:?}", file.path());
    }

    let homes: [(&str, &[&str]); 2] = [
        (
            "session_tests.rs",
            &[
                "split_fraction_clamps_and_nan_falls_back_to_the_centre",
                "a_stale_frame_is_dropped_and_solid_never_paints_over_traced",
                "traced_never_starts_while_the_button_is_held",
            ],
        ),
        (
            "rolled_tests.rs",
            &[
                "rolled_compare_orbits_follow_screen_drag_directions",
                "rolled_compare_orbits_still_clamp_at_the_poles",
                "ray_frames_obey_the_same_generation_gate_and_never_fall_back_to_solid",
            ],
        ),
    ];
    for (file, names) in homes {
        let code = source(&format!(
            "../../crates/pleochroma-editor/src/compare_view/tests/{file}"
        ))
        .code();
        for name in names {
            assert!(
                code.contains(&format!("fn {name}(")),
                "{file} lacks {name}"
            );
        }
    }
}

#[test]
fn the_shared_session_says_girdle_width() {
    let comments = comment_text(&source(
        "../../crates/pleochroma-editor/src/compare_view/session.rs",
    ));
    assert!(comments.contains("the design's own girdle width"));
    assert!(!comments.contains(concat!("girdle ", "diameter")));
}
