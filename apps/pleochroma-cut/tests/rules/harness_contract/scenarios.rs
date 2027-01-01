//! Source facts about the scenario files of the UI harness.

use std::path::Path;

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{Breach, SourceText, flat};

use super::CONTRACTS;
use crate::{
    hits,
    settle::{body, spoken_body},
};

/// The helpers for an open design, which stand in `design_helpers.rs` alone.
const HELPER_ITEMS: &[&str] = &[
    "fn angle_field_text(",
    "fn type_angle(app:",
    "fn tier_row(",
    "fn click_tier_row(",
    "fn open_tier_form(",
    "fn wait_for_masts(",
    "const TALL_INSPECTOR",
];

/// The files of `files` whose code holds `name`, one entry per place, without the folder of the
/// scenarios.
fn definitions(name: &str, files: &[SourceText]) -> Vec<String> {
    files
        .iter()
        .flat_map(|file| hits("harness_shared-helper", file, &[name]))
        .map(|breach| {
            breach
                .path
                .trim_start_matches("tests/ui_harness/scenarios/")
                .to_owned()
        })
        .collect()
}

#[test]
fn a_shared_helper_exists_once() {
    let sample = |code: &str| {
        SourceText::new("tests/ui_harness/scenarios/a.rs", code).expect("a Rust source sample")
    };
    let code = sample("fn tier_count(ui: &MainWindow) -> usize { 0 }");
    assert_eq!(definitions("fn tier_count(", &[code]), ["a.rs"]);
    let inert = sample("// fn tier_count(\nconst A: &str = \"fn tier_count(\";");
    assert_eq!(
        definitions("fn tier_count(", &[inert]),
        [] as [String; 0]
    );

    let scenarios = sources("tests/ui_harness/scenarios", "rs");
    let table: [(&str, &[&str]); 17] = [
        ("fn tier_count(", &["editor.rs"]),
        ("fn shown_design(", &["editor.rs"]),
        ("fn signed_angles(", &["editor.rs"]),
        ("fn template_design(", &["editor/setup.rs"]),
        ("fn try_template(", &["editor/setup.rs"]),
        ("fn in_dialog(", &["dialogs/sweep_shared.rs"]),
        ("fn design_signature(", &[]),
        ("fn angles() -> Vec<f64>", &[]),
        ("const RANGE_30", &[]),
        ("const RANGE_90", &[]),
        ("fn create_template_design(", &["tutorials.rs"]),
        ("fn make_template_design(", &[]),
        ("fn create_template(", &[]),
        ("fn request_create(", &[]),
        // A press is made through the driving kit, which asks for its effect.
        ("fn click(app", &[]),
        ("fn click_in(", &[]),
        ("fn pointer_click(", &[]),
    ];
    for (name, expected) in table {
        assert_eq!(definitions(name, &scenarios), expected, "{name}");
    }
}

/// The places where a helper for an open design is written a second time.
fn helper_copies(sources: &[SourceText]) -> Vec<Breach> {
    const RULE: &str = "harness_helper-copy";
    const FOLDER: &str = "tests/ui_harness/scenarios/";
    sources
        .iter()
        .filter(|file| !file.path().ends_with("scenarios/design_helpers.rs"))
        .flat_map(|file| {
            let mut found = hits(RULE, file, HELPER_ITEMS);
            let on_top = file
                .path()
                .strip_prefix(FOLDER)
                .is_some_and(|name| !name.contains('/'));
            if on_top {
                found.extend(hits(RULE, file, &["set_inspector_height(2400.0)"]));
            }
            found
        })
        .collect()
}

#[test]
fn a_shared_helper_is_not_copied() {
    let scenarios = sources("tests/ui_harness/scenarios", "rs");
    assert_eq!(helper_copies(&scenarios), [] as [Breach; 0]);

    let both = "fn tier_row(app: &HarnessApp, number: usize) {} editor.set_inspector_height(2400.0);";
    for (path, code, expected) in [
        ("tests/ui_harness/scenarios/a.rs", both, 2),
        ("tests/ui_harness/scenarios/design_helpers.rs", both, 0),
        (
            "tests/ui_harness/scenarios/coverage/a.rs",
            "editor.set_inspector_height(2400.0);",
            0,
        ),
    ] {
        let sample = SourceText::new(path, code).expect("a Rust source sample");
        assert_eq!(helper_copies(&[sample]).len(), expected, "{path}");
    }

    // A renamed helper must not switch the rule off.
    let shared = source("tests/ui_harness/scenarios/design_helpers.rs");
    for item in ["fn tier_row(", "fn open_tier_form(", "const TALL_INSPECTOR"] {
        assert_eq!(hits("harness_helper-copy", &shared, &[item]).len(), 1, "{item}");
    }
}

#[test]
fn the_second_opening_of_the_angle_editor_is_checked() {
    let draft = source("tests/ui_harness/scenarios/tier_draft.rs");
    let keys = spoken_body(&draft, "fn inline_angle_keys_edit_the_draft(")
        .expect("the scenario of the inline angle keys");
    let keys = flat(&keys);
    assert!(keys.contains("\"inline-editor-opens-again\""));
    assert!(keys.contains("step_problem("));
    assert!(!keys.contains("if open_inline_editor("));
    let opening = spoken_body(&draft, "fn open_inline_editor(").expect("the opening of the cell");
    assert!(flat(&opening).contains("field_text(ctx.app, INLINE_ANGLE)"));
}

#[test]
fn a_deep_solve_is_prepared_in_one_place() {
    const RULE: &str = "harness_deep-solve-preparation";
    const APPLY: &[&str] = &[
        "invoke_apply_printed_proportions(",
        "invoke_commit_printed_proportion(",
    ];
    const SHARED: &str = "tests/ui_harness/scenarios/design_helpers.rs";
    for name in [
        "solver_gated.rs",
        "solver_gated/deep_solve.rs",
        "solver_compare.rs",
        "thread_refusals/design.rs",
        "retarget_races.rs",
    ] {
        let file = source(&format!("tests/ui_harness/scenarios/{name}"));
        assert_eq!(hits(RULE, &file, APPLY), [] as [Breach; 0], "{name}");
    }
    let shared = source(SHARED);
    assert_eq!(hits(RULE, &shared, APPLY).len(), 1);

    let helper = body(&shared, "fn allow_deep_solve(").expect("the preparation of a Deep Solve");
    let helper = flat(&helper);
    let at = |call: &str| helper.find(call).unwrap_or_else(|| panic!("no {call}"));
    let prepared = at("prepare_tier(");
    let applied = at("invoke_commit_printed_proportion(");
    let available = at("get_deep_solve_available()");
    assert!(prepared < applied && applied < available, "{helper}");

    let design = source("tests/ui_harness/scenarios/thread_refusals/design.rs");
    let run = body(&design, "fn deep_solve(").expect("the Deep Solve step");
    let run = flat(&run);
    let allowed = run.find("allow_deep_solve(").expect("the step prepares it");
    let row = run.find("Row {").expect("the row of the step");
    assert!(allowed < row, "{run}");
}

/// The files whose gates and switches are let go by the guards of the app's seams.
const GUARDED: [&str; 6] = [
    "solver_gated",
    "solver_compare",
    "solver_adopt",
    "retarget_races",
    "files",
    "open_supersede",
];

/// Whether the guard of a refused thread is bound before `start` and still lives after the wait.
fn guard_order(body: &str, start: &str) -> Result<(), &'static str> {
    const BOUND: &str = "let fault = harness_support::refuse_next_thread(";
    let Some(armed) = body.find(BOUND) else {
        return Err("no bound guard");
    };
    if body.find(start).is_some_and(|started| started < armed) {
        return Err("armed after the start");
    }
    let lives = body
        .find(".wait_for(")
        .is_some_and(|waited| body[waited..].contains("fault"));
    if lives {
        Ok(())
    } else {
        Err("dropped before the wait ended")
    }
}

#[test]
fn the_refusal_lives_until_it_is_told() {
    for (path, item, start) in [
        (
            "tests/ui_harness/scenarios/thread_refusals.rs",
            "fn refused(",
            "start();",
        ),
        (
            "tests/ui_harness/scenarios/thread_refusals/design.rs",
            "fn pattern_of_candidate(",
            ".invoke_optimize(",
        ),
    ] {
        let code = body(&source(path), item).expect("the function that arms the refusal");
        let code = flat(&code);
        assert!(code.contains(start), "{path}: {item} has no {start}");
        assert_eq!(guard_order(&code, start), Ok(()), "{path}: {item}");
    }

    for (code, expected) in [
        (
            "{ harness_support::refuse_next_thread(name); start(); ctx.wait_for(a); }",
            Err("no bound guard"),
        ),
        (
            "{ start(); let fault = harness_support::refuse_next_thread(name); \
             ctx.wait_for(a); fault.reached(); }",
            Err("armed after the start"),
        ),
        (
            "{ let fault = harness_support::refuse_next_thread(name); start(); \
             ctx.wait_for(a); }",
            Err("dropped before the wait ended"),
        ),
        (
            "{ let fault = harness_support::refuse_next_thread(name); start(); \
             ctx.wait_for(a); fault.reached(); }",
            Ok(()),
        ),
    ] {
        assert_eq!(guard_order(code, "start();"), expected, "{code}");
    }
}

#[test]
fn no_scenario_lets_go_of_a_seam_itself() {
    let scenarios = sources("tests/ui_harness/scenarios", "rs");
    let mut drops = Vec::new();
    let mut seams = Vec::new();
    for (place, name) in GUARDED.iter().enumerate() {
        let file = format!("tests/ui_harness/scenarios/{name}.rs");
        let folder = format!("tests/ui_harness/scenarios/{name}/");
        let parts: Vec<_> = scenarios
            .iter()
            .filter(|part| part.path() == file || part.path().starts_with(&folder))
            .collect();
        assert!(!parts.is_empty(), "no source of {name}");
        for part in parts {
            drops.extend(hits("harness_seam-drop", part, &["impl Drop for"]));
            // Only the first four files drive the solver and the Retarget seams.
            if place < 4 {
                seams.extend(hits("harness_seam-type", part, &["Seams"]));
            }
        }
    }
    assert_eq!(drops, [] as [Breach; 0]);
    assert_eq!(seams, [] as [Breach; 0]);

    let sample = SourceText::new(
        "tests/ui_harness/scenarios/a.rs",
        "impl Drop for Seams { fn drop(&mut self) {} }",
    )
    .expect("a Rust source sample");
    assert_eq!(hits("harness_seam-drop", &sample, &["impl Drop for"]).len(), 1);
    assert_eq!(hits("harness_seam-type", &sample, &["Seams"]).len(), 1);
}

/// The body of `item` in the file `path`, with its strings and its white space folded.
fn said(path: &str, item: &str) -> String {
    let body = spoken_body(&source(path), item)
        .unwrap_or_else(|| panic!("{path} has no {item}"));
    flat(&body)
}

/// Where `part` first stands in `body`.
fn place(body: &str, part: &str) -> usize {
    body.find(part).unwrap_or_else(|| panic!("no {part} in {body}"))
}

#[test]
fn the_wait_for_the_clicked_design_reports_what_it_judges() {
    const BUILD: &str = "tests/ui_harness/scenarios/tutorials/build.rs";
    assert!(said(BUILD, "fn wait_for_click_open(").contains("entry_problem("));
    let comments: Vec<String> = source(BUILD)
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    let comments = flat(&comments.join(" "));
    assert!(comments.contains("A design that does not open in time is a finding"));
    assert!(!comments.contains("is only a note"));
}

/// The files that restart the app through `Ctx`, which reports what the shutdown found.
const RESTART_THROUGH_CTX: [&str; 3] = [
    "tests/ui_harness/scenarios/thread_refusals/launch.rs",
    "tests/ui_harness/scenarios/stone_pattern_edits.rs",
    "tests/ui_harness/scenarios/stone_pattern_edits/material_section.rs",
];

#[test]
fn no_scenario_replaces_the_app_by_hand() {
    const RULE: &str = "harness_app-by-hand";
    const FORMS: &[&str] = &[
        "*ctx.app =",
        "HarnessApp::launch(",
        "ctx.app.shutdown(",
        "wipe_app_data(",
    ];
    for path in RESTART_THROUGH_CTX {
        assert_eq!(hits(RULE, &source(path), FORMS), [] as [Breach; 0], "{path}");
    }
    let sample = SourceText::new(
        "tests/ui_harness/scenarios/a.rs",
        "fn a() { *ctx.app = app; if *ctx.app.ui() == x {} }",
    )
    .expect("a Rust source sample");
    assert_eq!(hits(RULE, &sample, FORMS).len(), 1);

    let restart = said(RESTART_THROUGH_CTX[0], "fn restart_refused(");
    assert!(
        place(&restart, "ctx.restart(") < place(&restart, "refuse_next_thread("),
        "{restart}"
    );
}

#[test]
fn a_late_answer_is_waited_for_and_not_timed() {
    let closing = said(
        "tests/ui_harness/scenarios/solver_gated/closing.rs",
        "fn closing_the_window_tells_each_waiting_save_once(",
    );
    let released = place(&closing, "release_window_state();");
    assert!(closing[released..].contains("write_solve_answers() == answers + 1"));
    assert!(!closing[released..].contains("pump("), "{closing}");
    assert!(
        place(
            &closing,
            "let answers = harness_support::write_solve_answers();"
        ) < place(&closing, "submit_panicking_solve(")
    );

    let launch = RESTART_THROUGH_CTX[0];
    let quiet = said(launch, "fn a_refused_launch_thread_is_told_and_the_app_runs(");
    assert!(quiet.contains("stays(") && !quiet.contains("pump("), "{quiet}");
    let view = said(launch, "fn refused_view_worker(");
    assert!(view.contains("preview_job_generation()"), "{view}");
    assert!(view.contains("if !ctx.wait_for("), "{view}");

    let service = said(
        "src/gui/editor/native_io/solve.rs",
        "fn ensure_solve_service(",
    );
    let answered = &service[place(&service, "|ui, result|")..];
    assert!(
        place(answered, "note_write_solve_answer()") < place(answered, "return"),
        "{answered}"
    );
}

#[test]
fn the_guide_driver_judges_every_press() {
    const RULE: &str = "harness_driver-credit";
    const DRIVE: &str = "tests/ui_harness/scenarios/tutorials/drive.rs";
    for path in [
        DRIVE,
        "tests/ui_harness/scenarios/tutorials/drive/press.rs",
        "tests/ui_harness/scenarios/tutorials/drive/events.rs",
    ] {
        let forms = [
            "record_callback(",
            "record_activation(",
            "record_wrappers(",
        ];
        assert_eq!(hits(RULE, &source(path), &forms), [] as [Breach; 0], "{path}");
    }

    let step = said(DRIVE, "fn drive_step(");
    assert_eq!(step.matches(".settle(").count(), 1, "{step}");
    let judged = step.rfind("verify_advanced(").expect("the look at the guide");
    assert!(judged < place(&step, ".settle("), "{step}");
    assert!(!step.contains("return"), "{step}");
    assert!(step.contains("drives(\"GuideModel.go_on\")"), "{step}");

    let settle = said(DRIVE, "fn settle(");
    assert!(settle.contains("press_worked(PressFor::Goal, met, advanced)"));
    assert!(settle.contains("press_worked(PressFor::Advance, met, advanced)"));
    assert!(said(DRIVE, "fn press_next(").contains("drives(\"GuideModel.next\")"));
}

#[test]
fn no_table_of_slots_limits_the_lessons() {
    const RULE: &str = "harness_lesson-table";
    const TUTORIALS: &str = "tests/ui_harness/scenarios/tutorials.rs";
    const BUILD: &str = "tests/ui_harness/scenarios/tutorials/build.rs";
    for path in [TUTORIALS, BUILD] {
        let file = source(path);
        let forms = ["macro_rules!", "Box::leak(", "<const SLOT"];
        assert_eq!(hits(RULE, &file, &forms), [] as [Breach; 0], "{path}");
        assert!(!file.text().to_lowercase().contains("slot"), "{path}");
    }
    let pieces = said(TUTORIALS, "fn lesson_pieces(");
    assert!(pieces.contains("lesson_names(") && pieces.contains("Piece::new("));
    assert!(
        said(BUILD, "fn choose_design(")
            .contains("ctx.skip(Skip::NotOnThisMachine(too_few_designs(")
    );
}

/// The scenario files whose harness lists stay empty, as path prefixes below the scenarios.
const CONVERTED: [&str; 12] = [
    "solver_compare.rs",
    "solver_gated.rs",
    "solver_gated/",
    "solver_robustness.rs",
    "stone_pattern_edits.rs",
    "thread_refusals",
    "tier_draft.rs",
    "tier_table_keys.rs",
    "tilt_dialog_",
    "trials_tune.rs",
    "tutorials",
    "variant_apply.rs",
];

/// The files of `tsv` that stand below the scenarios and start with one of `prefixes`.
fn listed(tsv: &str, prefixes: &[&str]) -> Vec<String> {
    const FOLDER: &str = "tests/ui_harness/scenarios/";
    tsv.lines()
        .filter_map(|row| row.split('\t').next())
        .filter(|path| {
            path.strip_prefix(FOLDER)
                .is_some_and(|name| prefixes.iter().any(|prefix| name.starts_with(prefix)))
        })
        .map(str::to_owned)
        .collect()
}

#[test]
fn this_lane_has_no_row_in_the_harness_lists() {
    let known = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/rules/known");
    let names = CONTRACTS
        .iter()
        .map(|contract| contract.name)
        .chain(["harness_printed-error", "harness_spaces"]);
    for name in names {
        // A list that is gone counts as empty.
        let tsv = std::fs::read_to_string(known.join(format!("{name}.tsv"))).unwrap_or_default();
        assert_eq!(listed(&tsv, &CONVERTED), [] as [String; 0], "{name}");
    }
    let sample = "tests/ui_harness/scenarios/tutorials/build.rs\t2\n\
                  tests/ui_harness/scenarios/library.rs\t1\n";
    assert_eq!(
        listed(sample, &["tutorials"]),
        ["tests/ui_harness/scenarios/tutorials/build.rs"]
    );
    assert_eq!(listed("", &["tutorials"]), [] as [String; 0]);
}

/// The places that move the run's report out of its `Ctx`, where a panic would drop it.
fn report_swaps(sources: &[SourceText]) -> Vec<Breach> {
    const RULE: &str = "harness_report-swap";
    const FORMS: &[&str] = &[
        "mem::replace(ctx.report",
        "mem::swap(ctx.report",
        "mem::replace(self.report",
        "*ctx.report =",
    ];
    sources
        .iter()
        .flat_map(|file| hits(RULE, file, FORMS))
        .collect()
}

#[test]
fn no_code_swaps_the_report() {
    for (code, expected) in [
        ("let old = std::mem::replace(ctx.report, scratch);", 1),
        ("let old = std::mem::replace(\n    ctx.report, scratch);", 1),
        ("*ctx.report = scratch;", 1),
        ("std::mem::swap(ctx.report, &mut scratch);", 1),
        ("let old = std::mem::replace(self.report, scratch);", 1),
        ("// *ctx.report = scratch;", 0),
        ("ctx.report.add(finding);", 0),
    ] {
        let sample =
            SourceText::new("tests/ui_harness/a.rs", code).expect("a Rust source sample");
        assert_eq!(report_swaps(&[sample]).len(), expected, "{code}");
    }

    let mut read: Vec<SourceText> = [
        "tests/ui_harness",
        "tests/ui_screens",
        "tests/tutorial_videos",
    ]
    .into_iter()
    .flat_map(|dir| sources(dir, "rs"))
    .collect();
    read.extend(
        sources("src", "rs")
            .into_iter()
            .filter(|file| file.path().starts_with("src/harness_")),
    );
    assert_eq!(report_swaps(&read), [] as [Breach; 0]);

    let routes = source("tests/ui_harness/scenarios/tutorials/route_checks.rs");
    let walk = body(&routes, "fn a_disabled_control_is_no_strict_completion(")
        .expect("the check of the disabled control");
    assert!(flat(&walk).contains("ctx.with_scratch_report("), "{walk}");
}

#[test]
fn a_lesson_callback_is_credited_after_its_check() {
    const SHOW: &str = "tests/ui_harness/scenarios/tutorials/show_me_where.rs";
    const BUILD: &str = "tests/ui_harness/scenarios/tutorials/build.rs";
    let run = said(SHOW, "fn run(");
    assert!(
        place(&run, "check_after_transition(") < place(&run, "credit.judge("),
        "{run}"
    );
    assert!(
        said(SHOW, "fn press_show_me_where(").contains(".drives(\"GuideModel.show_me_where\")")
    );

    let select = said(BUILD, "fn select_and_check_asc(");
    let credited = place(&select, "Credit::callback(\"LibraryModel.select_diagram\")");
    let invoked = place(&select, ".invoke_select_diagram(");
    assert!(
        credited < invoked && invoked < place(&select, "credit.judge(selected)"),
        "{select}"
    );

    let start = said(BUILD, "fn start_lesson(");
    let credited = place(&start, "Credit::callback(\"BuildDesignModel.start_selected\")");
    let invoked = place(&start, ".invoke_start_selected()");
    assert!(
        credited < invoked && invoked < place(&start, "credit.judge("),
        "{start}"
    );
    assert_eq!(start[..credited].matches("return None;").count(), 1, "{start}");
}
