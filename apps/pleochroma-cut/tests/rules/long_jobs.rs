//! Only the registry of long jobs writes a running flag, so that none can be left behind.

use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_rules::SourceText;

use crate::hits;

const RULE: &str = "RUNNING_FLAG";

/// The writers that only the registry may call.
const SETTERS: &[&str] = &[
    "set_solve_running(",
    "set_deep_solve_running(",
    "set_optimize_running(",
    "set_busy_action(",
    "set_preview_batch_running(",
    "set_tilt_batch_running(",
    "set_import_running(",
];

/// The globals whose `set_running` is a flag of a long job; other globals have one of their own.
const RUNNING_GLOBALS: &[&str] = &["SweepModel", "RiBatchModel"];

/// The statements of `code` that call `set_running(` and name a global of a long job.
fn running_statements(source: &SourceText) -> usize {
    source
        .code()
        .split([';', '{', '}'])
        .filter(|statement| {
            statement.contains("set_running(")
                && RUNNING_GLOBALS.iter().any(|name| statement.contains(name))
        })
        .count()
}

fn breaches(source: &SourceText) -> usize {
    hits(RULE, source, SETTERS).len() + running_statements(source)
}

/// The breaches in what the program ships of `source`.
fn shipped_breaches(source: &SourceText) -> usize {
    breaches(&source.without_test_items(&[]))
}

/// Code of the Paths panel that would hold a service of its own, past the job's ticket.
const PATHS_SERVICES: &[&str] = &["render_hold", "HoldReason", "auto_solve::activity"];

#[test]
fn the_paths_panel_holds_no_service_of_its_own() {
    for file in sources("src/gui/editor/explore/", "rs") {
        // Test modules may install the hold to read what the picture says.
        if file.path().ends_with("tests.rs") || file.path().contains("/tests/") {
            continue;
        }
        let shipped = file.without_test_items(&[]);
        let found = hits("PATHS_SERVICES", &shipped, PATHS_SERVICES);
        assert!(found.is_empty(), "{found:?}");
    }
    let breach = SourceText::new("a.rs", "fn x() { render_hold::begin(ui); }")
        .unwrap_or_else(|| panic!("read sample"));
    assert_eq!(hits("PATHS_SERVICES", &breach, PATHS_SERVICES).len(), 1);
}

/// Forms that list running jobs by hand.
const BY_HAND: &[&str] = &[
    "get_optimize_running(",
    "get_deep_solve_running(",
    "get_sweep_state(",
    "SweepModel>().get_running(",
    "PathsModel>().get_running(",
];

/// The one allowed reader: file, form and why.
const SHOWN_ONLY: (&str, &str, &str) = (
    "tune_panel/actions.rs",
    "get_sweep_state(",
    "is the chart drawn",
);

#[test]
fn the_strip_and_the_views_read_no_running_flag() {
    let (file, form, reason) = SHOWN_ONLY;
    let mut found = Vec::new();
    let mut allowed = 0;
    for folder in [
        "src/gui/editor/trials",
        "src/gui/editor/tune_panel",
        "src/gui/editor/baseline",
    ] {
        for source in sources(folder, "rs") {
            for hit in hits("running flag", &source, BY_HAND) {
                if hit.path.ends_with(file) && hit.text.contains(form) {
                    allowed += 1;
                } else {
                    found.push(format!("{}:{}: {}", hit.path, hit.line, hit.text));
                }
            }
        }
    }
    assert_eq!(found, Vec::<String>::new());
    assert_eq!(allowed, 1, "{file} reads it once: {reason}");
}

/// The Optimize button's state and hint are written by the tab's own refresh alone, which
/// knows the anchored tiers and the ticked rows.
#[test]
fn no_other_place_sets_the_optimize_button() {
    let shipped = production_sources();
    let found = |forms: &[&str]| -> Vec<String> {
        shipped
            .iter()
            .flat_map(|file| hits("OPTIMIZE_BUTTON", file, forms))
            .map(|hit| hit.path)
            .collect()
    };
    for setter in ["set_optimize_available(", "set_optimize_hint("] {
        assert_eq!(
            found(&[setter]),
            ["src/gui/editor/optimize_panel/mod.rs"],
            "{setter}"
        );
    }
    assert_eq!(
        found(&["configured_optimize_max_evaluations", "fn optimize_hint("]),
        Vec::<String>::new()
    );
}

/// One function ends a run of the planner: it alone takes the window out of the running state
/// and takes in the material list that waited for the end of the run.
#[test]
fn one_function_ends_the_running_state() {
    const ENDING: &[&str] = &["leave_running(", "run_over("];
    let run = source("src/gui/rough_plan/run/mod.rs");
    let start = source("src/gui/rough_plan/run/start.rs");
    let cut = |file: &SourceText, item: &str| {
        crate::settle::body(file, item).unwrap_or_else(|| panic!("{item} is gone"))
    };

    let cleared = hits(RULE, &run, &["set_running(false)"]).len()
        + hits(RULE, &start, &["set_running(false)"]).len();
    assert_eq!(cleared, 1);
    assert!(cut(&run, "fn leave_running(").contains("set_running(false)"));

    let end = cut(&run, "fn end_run(");
    for form in ENDING {
        assert!(end.contains(form), "end_run does not call {form}");
    }
    for (file, item) in [(&run, "fn apply_outcome("), (&start, "fn launch(")] {
        let body = cut(file, item);
        assert!(body.contains("end_run("), "{item} does not end the run");
    }
    for form in ENDING {
        let found: usize = production_sources()
            .iter()
            .map(|file| hits(RULE, file, &[*form]).len())
            .sum();
        // The call in `end_run` and the definition.
        assert_eq!(found, 2, "{form}");
    }
}

/// The folder name of a video and its export read the section in one place, so they cannot
/// differ.
#[test]
fn each_setting_of_the_video_is_read_in_one_function() {
    let files = sources("src/gui/tilt/video_export/", "rs");
    for getter in [
        "get_sample_exponent_raw(",
        "get_selected_bounce_index(",
        "get_custom_bounces(",
        "get_fps_index(",
        "get_selected_color_space_index(",
    ] {
        let found: Vec<(String, usize)> = files
            .iter()
            .filter_map(|file| {
                let count = file.code().matches(getter).count();
                (count > 0).then(|| (file.path().to_owned(), count))
            })
            .collect();
        assert_eq!(
            found,
            [("src/gui/tilt/video_export/settings.rs".to_owned(), 1)],
            "{getter}"
        );
    }
}

/// The end of the program waits for the two threads that write an export, so that a normal close
/// leaves no staged file and no encoder behind.
#[test]
fn both_export_threads_are_waited_for_at_the_end() {
    for path in [
        "src/gui/tilt/video_export/run.rs",
        "src/gui/render_jobs/controller/start.rs",
    ] {
        let code = pleochroma_rules::flat(&source(path).code());
        let inside = code
            .split_once("start_thread(")
            .and_then(|(_, call)| call.split_once("move || {"))
            .map_or_else(|| panic!("{path} starts no thread"), |(_, closure)| closure);
        let first = inside.split(';').next().unwrap_or_default();
        assert!(first.contains("export_run::writing()"), "{path}: {first}");
    }
    let main = source("src/gui/mod.rs");
    let run = crate::settle::body(&main, "fn run_gui_with_args(")
        .unwrap_or_else(|| panic!("run_gui_with_args is gone"));
    let released = run
        .find("release_window_state()")
        .unwrap_or_else(|| panic!("nothing is released"));
    assert!(run[released..].contains("wait_for_writers("), "{run}");
}

#[test]
fn only_the_registry_writes_a_running_flag() {
    for (text, expected) in [
        ("editor.set_optimize_running(true);", 1),
        ("ui.global::<SweepModel>().set_running(true);", 1),
        ("ui.global::<RiBatchModel>()\n    .set_running(false);", 1),
        ("let model = ui.global::<PathsModel>(); model.set_running(true);", 0),
        ("// editor.set_optimize_running(true)", 0),
    ] {
        let sample = SourceText::new("a.rs", text).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(breaches(&sample), expected, "{text}");
    }
    // The rough plan asks before the question and again after it.
    let start = source("src/gui/rough_plan/run/start.rs");
    let asked = hits(RULE, &start, &["long_jobs::refusal(LongJob::RoughPlan)"]);
    assert_eq!(asked.len(), 2);

    let found: Vec<String> = sources("src", "rs")
        .iter()
        .filter(|file| {
            file.path() != "src/gui/long_jobs.rs"
                && !file.path().starts_with("src/harness_support/")
        })
        .filter(|file| shipped_breaches(file) > 0)
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(found, Vec::<String>::new());

    // A test puts a flag on the window to read what the window shows under it.
    let tested = "#[cfg(test)]\nmod tests {\n    fn f() { editor.set_optimize_running(true); }\n}\n";
    let shipped = format!("fn f() {{ editor.set_optimize_running(true); }}\n{tested}");
    for (text, expected) in [(tested, 0), (shipped.as_str(), 1)] {
        let sample = SourceText::new("a.rs", text).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(shipped_breaches(&sample), expected, "{text}");
    }
}
