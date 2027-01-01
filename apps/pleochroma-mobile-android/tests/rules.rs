//! The source-tree rules of `pleochroma-mobile-android`, on `pleochroma-rules`.

use std::{collections::BTreeMap, path::Path};

use pleochroma_rules::{SourceText, problems, production_files, thread_starts};

/// The shipped files that start a thread of their own, each with why a refusal is answered.
const MAY_START: &[(&str, &str)] = &[
    (
        "src/platform_desktop.rs",
        "the preview tells the caller that the picker or the share failed",
    ),
    (
        "src/library/thumbs.rs",
        "a line in the log; it is started again with the next wish",
    ),
    ("src/cut/export.rs", "\"The cutting sheet could not be built.\""),
    (
        "src/design/render/export.rs",
        "\"The export could not be started.\"",
    ),
    (
        "src/design/props/hdr.rs",
        "the map loads when it is first needed; the import says that no thread could start",
    ),
];

/// Every start of the app answers a refusal; none ends it with a panic.
#[test]
fn the_phone_app_starts_no_thread_that_panics() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut starts = BTreeMap::new();
    for file in production_files(base, &[]).expect("the shipped files") {
        let text = file.text().expect("UTF-8");
        let source = SourceText::new(&file.path, text).expect("a source");
        let found = thread_starts(&source.without_test_items(&[])).len();
        if found > 0 {
            starts.insert(file.path, found);
        }
    }
    assert_eq!(problems(&starts, MAY_START), [] as [String; 0]);
}

// No module of the crate names its file with a path attribute.
pleochroma_rules::path_attribute_test!(no_module_names_its_file_with_a_path_attribute);

/// A line of the README that names the version of a program the build needs.
const fn build_needs(text: &'static str) -> pleochroma_rules::Allow {
    pleochroma_rules::Allow {
        path: "README.md",
        rule: pleochroma_rules::HISTORY,
        text,
        reason: "the version of another program that the build needs",
    }
}

/// What the rules for ids, history and names read in this crate.
const COMMENT_RULES: pleochroma_rules::CommentRules = pleochroma_rules::CommentRules {
    dirs: &["ui"],
    names: &[],
    stays: &[
        build_needs("(Gradle 9.6.0) but **not** `gradle-wrapper.jar` or the `gradlew` scripts. Open"),
        build_needs("Versions: Gradle 9.6.0, AGP 9.4.1 with its built-in Kotlin (no Kotlin plugin), and"),
        build_needs(
            "`androidx.core` 1.15.0. `gradle.properties` carries no compatibility flags, so the build",
        ),
        build_needs(
            "- **External mouse wheel.** Slint 1.19.1 forwards a mouse wheel or a trackpad scroll to the",
        ),
    ],
    ids: ("", 0),
    history: ("", 0),
    forbidden: ("", 0),
};

/// No comment, test name or file name carries the id of a board, no comment tells history and
/// none holds a name that is given up.
#[test]
fn comments_and_names_carry_no_ids_and_no_history() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    pleochroma_rules::assert_comment_rules(base, &COMMENT_RULES);
}

/// Shared comments name the Tier form action independently of any app's button.
#[test]
fn shared_comments_do_not_call_the_action_desktops_save_tier() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates");
    for package in ["pleochroma-editor", "pleochroma-mobile-core"] {
        let files = production_files(&workspace.join(package), &[]).expect("shared sources");
        assert!(!files.is_empty(), "no shared sources for {package}");
        for file in files {
            let text = file.text().expect("UTF-8");
            let source = SourceText::new(&file.path, text).expect("a source");
            for comment in source.comments() {
                assert!(
                    !comment.text.contains("desktop's Save Tier")
                        && !comment.text.contains("saved by \"Save Tier\""),
                    "{package}/{}: the comment names the wrong Tier form action",
                    file.path
                );
            }
        }
    }
}

/// The app is not published as a crate: it ships through Google Play.
#[test]
fn the_manifest_keeps_the_app_off_crates_io() {
    let manifest =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"))
            .expect("the manifest");
    let package = manifest
        .split_once("\n[lib]")
        .map_or(manifest.as_str(), |(package, _)| package);
    assert!(
        package.lines().any(|line| line == "publish = false"),
        "the [package] table says `publish = false`"
    );
}

#[test]
fn phone_screenshots_snapshot_the_library() {
    let code = pleochroma_rules::code_view("ui_screens.rs", include_str!("ui_screens.rs"));
    let compact: String = code.split_whitespace().collect();
    assert!(!compact.contains("fs::copy(library"));
    assert!(compact.contains("snapshot_library(library,"));
}

#[test]
fn the_removal_toast_undo_button_reaches_the_pending_action() {
    let toast = pleochroma_rules::code_view("toast.slint", include_str!("../ui/shell/toast.slint"));
    assert!(toast.contains("if root.can-undo: IconButton"));
    assert!(toast.contains("clicked => { root.undo(); }"));

    let app = pleochroma_rules::code_view("app.slint", include_str!("../ui/app.slint"));
    assert!(app.contains("can-undo: Shell.toast-can-undo;"));
    assert!(app.contains("undo => { Shell.toast-undo(); }"));

    let actions = pleochroma_rules::code_view(
        "actions.rs",
        include_str!("../src/design/tiers/actions.rs"),
    );
    assert!(actions.contains(".on_toast_undo("));
    assert!(actions.contains("toast::take_removal_undo(window)"));
    assert!(actions.contains("action.apply_to(app)"));
}

/// A `FocusScope` over a `TouchArea` takes the first tap for the keyboard focus, so that the
/// control needs two.
#[test]
fn no_focus_scope_takes_the_first_tap_from_a_touch_area() {
    pleochroma_rules::assert_no_press_thief(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")),
        &["ui"],
        3,
        &[],
    );
}

/// The Optimize page reads its form on the window thread and leaves every solve and every
/// hinge measurement to the worker.
#[test]
fn the_optimize_page_never_solves_on_the_window_thread() {
    let hits = |text: &str| {
        let code = pleochroma_rules::code_view("optimization.rs", text);
        [
            "build_run_plan(",
            "prepare_anchor_hinges(",
            "measure_anchor_hinges(",
            ".solve()",
        ]
        .iter()
        .map(|needle| code.matches(needle).count())
        .sum::<usize>()
    };
    assert_eq!(
        hits(include_str!("../src/design/optimization.rs")),
        0,
        "the page solves or measures on the window thread"
    );
    assert_eq!(
        hits("fn f() { let p = optimize_view::build_run_plan(&d, &f)?; }"),
        1
    );
    assert_eq!(
        hits("// let p = optimize_view::build_run_plan(&d, &f)?;"),
        0
    );
}

/// The Optimize page reads its two custom numbers with the reader of the core.
#[test]
fn the_optimize_page_reads_its_numbers_in_the_core() {
    let code = pleochroma_rules::code_view(
        "optimization.rs",
        include_str!("../src/design/optimization.rs"),
    );
    assert_eq!(code.matches("parse::<").count(), 0);
    assert_eq!(code.matches("optimization::custom_number(").count(), 2);
}

/// The places of `code` that give a text field the input type for decimal numbers.
fn drops_keys(code: &str) -> usize {
    code.matches("InputType.decimal").count() + code.matches("input-type: decimal").count()
}

/// No text field drops the comma and the operators before the reader of the number sees them.
#[test]
fn no_field_lets_slint_drop_the_comma() {
    for (sample, expected) in [
        ("Field { input-type: InputType.decimal; }", 1),
        ("LineEdit { input-type: decimal; }", 1),
        ("Field { input-type: InputType.number; }", 0),
        ("// InputType.decimal", 0),
    ] {
        let code = pleochroma_rules::code_view("a.slint", sample);
        assert_eq!(drops_keys(&code), expected, "{sample}");
    }
    let files = pleochroma_rules::Scan::new(env!("CARGO_MANIFEST_DIR"))
        .dir("ui")
        .walk()
        .expect("the ui folder can be walked");
    let mut read = Vec::new();
    let mut found = Vec::new();
    for file in files
        .iter()
        .filter(|file| Path::new(&file.path).extension().is_some_and(|ending| ending == "slint"))
    {
        let text = file.text().expect("UTF-8");
        let code = pleochroma_rules::code_view(&file.path, text);
        if drops_keys(&code) > 0 {
            found.push(file.path.as_str());
        }
        read.push(file.path.as_str());
    }
    assert_eq!(found, [] as [&str; 0]);
    assert!(read.len() > 30, "only {} Slint files", read.len());
    for path in ["ui/design/retarget.slint", "ui/design/deep_solve.slint"] {
        assert!(read.contains(&path), "{path} was not read");
    }
}

/// Fails when the card on the picture reads a metric row by its position, or draws
/// something else than the list the core picked by label.
#[test]
fn the_picture_card_reads_no_row_by_position() {
    let card = include_str!("../ui/design/viewport/design_viewport.slint");
    for needle in [
        concat!("metric-labels", "["),
        concat!("metric-values", "["),
        concat!("metric-meanings", "["),
        concat!("picture-card-rows", "["),
    ] {
        assert!(!card.contains(needle), "the card indexes a model: {needle}");
    }
    assert!(card.contains(concat!("figures: PropsModel.", "picture-card-rows;")));
    assert!(card.contains(concat!("notice: PropsModel.", "picture-card-notice;")));
}
