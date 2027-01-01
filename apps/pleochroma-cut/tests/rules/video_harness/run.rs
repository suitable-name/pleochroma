//! Rules of a video run: what it prints and refuses, how it waits, how it drags and how it
//! presses in a second window.

use pleochroma_cut_test_support::app_source::{app_root, source, sources};
use pleochroma_rules::{SourceText, flat};

use super::{VIDEOS, compact, compact_body, files_with, functions, names, occurrences};
use crate::settle::body;

/// Asserts that each of `forms` occurs in `code` and that their first places are in order.
fn in_order(code: &str, forms: &[&str]) {
    let places: Vec<usize> = forms
        .iter()
        .map(|form| {
            code.find(form)
                .unwrap_or_else(|| panic!("there is no {form}: {code}"))
        })
        .collect();
    assert!(places.is_sorted(), "{forms:?} stand at {places:?}");
}

#[test]
fn the_report_of_a_video_is_masked_by_the_runner() {
    let whole = |file: &str| compact(&source(&format!("{VIDEOS}{file}")).code());
    let config = whole("config.rs");
    for gone in [".display()", "PRIVATE_FRAGMENTS"] {
        assert!(!config.contains(gone), "config.rs holds {gone}");
    }
    for form in ["privacy::library_line(", "owner_words("] {
        assert!(config.contains(form), "config.rs has no {form}");
    }
    let main = whole("main.rs");
    assert!(main.contains("private_words:&config.private_words"), "{main}");
    for gone in ["check_health(", "Ctx{"] {
        assert!(!main.contains(gone), "main.rs holds {gone}");
    }
    let launch = compact_body("director.rs", "fn launch(");
    assert!(launch.contains("safe_text("), "{launch}");
    let configured = body(
        &source("src/harness_kit/library_source.rs"),
        "fn configured_source(",
    )
    .unwrap_or_else(|| panic!("there is no fn configured_source"));
    let configured = compact(&configured);
    assert!(configured.contains("no_file_note("), "{configured}");
    assert!(!configured.contains(".display()"), "{configured}");
}

fn target_source_problems(table: &SourceText) -> Vec<String> {
    let code = table.code();
    let literals = table.literals();
    let ui = app_root().join("ui/components");
    let mut problems = Vec::new();
    for (at, _) in code.match_indices("drawn_in") {
        let Some(files) = code[at + "drawn_in".len()..]
            .trim_start()
            .strip_prefix(':')
            .and_then(|value| value.trim_start().strip_prefix('&'))
            .and_then(|value| value.trim_start().strip_prefix('['))
        else {
            continue;
        };
        let start = code.len() - files.len();
        let end = start + files.find(']').expect("the target's source list closes");
        for file in literals.iter().filter(|file| (start..end).contains(&file.span.start)) {
            let path = std::path::Path::new(&file.text);
            if file.text.contains(':') {
                problems.push(format!("{}: omit the line suffix", file.text));
            } else if path.components().any(|part| {
                !matches!(part, std::path::Component::Normal(_))
            }) || !ui.join(path).is_file()
            {
                problems.push(format!("{}: missing target source under ui/components", file.text));
            }
        }
    }
    problems
}

#[test]
fn tutorial_target_sources_exist_without_line_suffixes() {
    let targets = source("src/harness_lessons/targets.rs");
    assert_eq!(target_source_problems(&targets), [] as [String; 0]);
    let path = "editor_inspector/tab_pills.slint";
    let tab = source(&format!("ui/components/{path}"));
    let line = tab
        .code()
        .lines()
        .position(|line| line.starts_with("component InspectorTabPill "))
        .expect("the Inspector tab pill") + 1;
    let cited = format!("{path}:{line}");
    let changed = targets.text().replacen(path, &cited, 1);
    let stale = SourceText::new(targets.path(), &changed).expect("a target table");
    assert_eq!(
        target_source_problems(&stale),
        [format!("{cited}: omit the line suffix")]
    );

    let changed = targets
        .text()
        .replacen(path, "editor_inspector/missing_tab_pills.slint", 1);
    let missing = SourceText::new(targets.path(), &changed).expect("a target table");
    assert_eq!(
        target_source_problems(&missing),
        ["editor_inspector/missing_tab_pills.slint: missing target source under ui/components"]
    );
}

#[test]
fn the_video_harness_keeps_no_copy_of_the_recorders_pacing() {
    const RECORDERS: [&str; 8] = [
        "reading_time",
        "glide_duration",
        "plain",
        "wrap",
        "cues",
        "word_count",
        "wait_real",
        "wait_lapse",
    ];
    let mut copies = Vec::new();
    let mut glides = Vec::new();
    for file in sources("tests/tutorial_videos", "rs") {
        let path = file.path().trim_start_matches(VIDEOS).to_owned();
        for (name, _) in functions(&file) {
            if RECORDERS.contains(&name.as_str()) {
                copies.push(format!("{path}: {name}"));
            }
            if name == "glide" {
                glides.push(path.clone());
            }
        }
    }
    assert_eq!(copies, [] as [String; 0]);
    assert_eq!(glides, ["operator.rs"]);
    assert_eq!(files_with("LAPSE_FRAME"), names(&[]));
    let pacing = source(&format!("{VIDEOS}pacing.rs")).code();
    assert!(!pacing.contains("fn "), "{pacing}");
    let pacing = compact(&pacing);
    assert!(pacing.contains("LAPSE_SPEED:f32=8.0"), "{pacing}");
    assert!(pacing.contains("pubusecrate::support::wait_real;"), "{pacing}");
}

#[test]
fn every_wait_of_a_video_goes_through_the_recorder() {
    // The formatter may break the call and add a trailing comma.
    let waits = compact_body("debug_rec.rs", "fn wait_while_recording(").replace(",)", ")");
    for form in [
        "guarded(",
        "rec.wait_while_recording(timeout,pacing::LAPSE_SPEED,pacing::LAPSE_MAX_VIDEO,condition)",
        "pacing::wait_real(timeout,condition)",
    ] {
        assert!(waits.contains(form), "{form}: {waits}");
    }
    assert_eq!(
        files_with("rec.wait_while_recording("),
        names(&[
            "debug_rec.rs",
            "director/advance.rs",
            "perform_routes.rs",
            "scripts/open_routes.rs",
            "scripts/render_jobs_routes.rs",
            "scripts/setup_routes.rs",
            "scripts/welcome_routes.rs",
        ])
    );
}

#[test]
fn a_video_and_a_debug_run_wait_by_the_same_rule() {
    assert_eq!(files_with("is_plain("), names(&[]));
    assert_eq!(
        occurrences("waited+="),
        [("director/advance.rs".to_owned(), 1)]
    );
    let released = compact_body("director/advance.rs", "fn advance_released_step(");
    assert!(released.contains("waited+="), "{released}");
    for item in ["fn wait_done(", "fn verify_advanced("] {
        let code = compact_body("director/advance.rs", item);
        assert_eq!(code.matches("wait_while_recording(").count(), 1, "{code}");
        assert!(!code.contains(".hold("), "{code}");
    }
    let verify = compact_body("director/advance.rs", "fn verify_advanced(");
    assert!(verify.contains("pacing::ADVANCE_TIMEOUT"), "{verify}");
}

/// The declaration of the constant `name` and its doc text.
fn constant(file: &SourceText, name: &str) -> (String, String) {
    let code = file.code();
    let declared = format!("const {name}:");
    let (at, line) = code
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains(&declared))
        .unwrap_or_else(|| panic!("there is no {declared}"));
    let comments = file.comments();
    let mut doc: Vec<String> = Vec::new();
    // `at` counts from 0 and comment lines from 1: it is the line above the declaration.
    let mut above = at;
    while let Some(comment) = comments
        .iter()
        .find(|comment| comment.doc && comment.line == above)
    {
        doc.insert(0, comment.text.trim().to_owned());
        above -= 1;
    }
    (line.to_owned(), flat(&doc.join(" ")))
}

#[test]
fn the_limits_of_a_wait_say_which_time_they_count() {
    let pacing = source(&format!("{VIDEOS}pacing.rs"));
    for (name, value, says) in [
        ("STEP_TIMEOUT", "Duration::from_secs(30)", "real time"),
        ("ADVANCE_TIMEOUT", "Duration::from_secs(8)", "real time"),
        (
            "ADVANCE_LIMIT",
            "Duration::from_millis(1600)",
            "mock time, so also video time",
        ),
    ] {
        let (line, doc) = constant(&pacing, name);
        assert!(line.contains(value), "{name}: {line}");
        assert!(doc.contains(says), "{name}: {doc}");
    }
}

/// How many `for` loops over a range in `code` hold a glide of the cursor.
fn glide_loops(code: &str) -> usize {
    let in_name = |ch: char| ch.is_alphanumeric() || ch == '_';
    code.match_indices("for ")
        .filter(|&(at, _)| !code[..at].chars().next_back().is_some_and(in_name))
        .filter(|&(at, _)| {
            let rest = &code[at..];
            let Some(open) = rest.find('{') else {
                return false;
            };
            if !rest[..open].contains("..") {
                return false;
            }
            let mut depth = 0_usize;
            let end = rest[open..].char_indices().find_map(|(offset, ch)| {
                match ch {
                    '{' => depth += 1,
                    '}' => depth = depth.saturating_sub(1),
                    _ => return None,
                }
                (depth == 0).then_some(open + offset)
            });
            rest[..end.unwrap_or(rest.len())].contains("glide_to(")
        })
        .count()
}

#[test]
fn no_drag_of_a_video_is_a_row_of_glides() {
    assert_eq!(glide_loops("{ for i in 1..=16_u8 { self.glide_to(p)?; } }"), 1);
    assert_eq!(glide_loops("{ for line in lines { self.glide_to(p)?; } }"), 0);

    let mut breaches = Vec::new();
    for file in sources("tests/tutorial_videos", "rs") {
        let path = file.path().trim_start_matches(VIDEOS).to_owned();
        for (name, code) in functions(&file) {
            if glide_loops(&code) > 0 {
                breaches.push(format!("{path}: {name}"));
            }
        }
    }
    assert_eq!(breaches, [] as [String; 0]);

    for (file, item) in [
        ("operator.rs", "fn glide("),
        ("stage.rs", "fn drag_camera("),
        ("scripts/actions.rs", "fn gesture("),
        ("compare_capture.rs", "fn compare_drag("),
    ] {
        let code = compact_body(file, item);
        assert!(code.contains("drag_along("), "{file}: {code}");
    }
    let compare = compact_body("compare_capture.rs", "fn compare_drag(");
    assert!(compare.contains("held_pointer::held("), "{compare}");
    let drag = compact_body("director/drag.rs", "fn drag_along(");
    for form in ["uncover(", "DragPath::new(", "PointerMoved"] {
        assert!(drag.contains(form), "{form}: {drag}");
    }
}

#[test]
fn a_video_run_refuses_what_it_cannot_do() {
    let main = compact_body("main.rs", "fn main(");
    in_order(
        &main,
        &[
            "Config::from_env()",
            "unmatched(",
            "series::render_again(",
            "renumber(",
            "write_playlist(",
            "Harness::new()",
        ],
    );
    let words = main.find("unmatched(").unwrap_or_default();
    let renamed = main.find("renumber(").unwrap_or_default();
    assert!(main[words..renamed].contains("ExitCode::FAILURE"), "{main}");

    let config = compact(&source(&format!("{VIDEOS}config.rs")).code());
    assert!(config.contains("frame_rate("), "{config}");
    for gone in ["unwrap_or(DEFAULT_FPS)", "(24..=60)"] {
        assert!(!config.contains(gone), "config.rs holds {gone}");
    }
    let from_env = compact_body("config.rs", "fn from_env(");
    assert!(from_env.contains("Result<Self,String>"), "{from_env}");
}

#[test]
fn verification_branches_before_recording_configuration_and_credits_only_a_completed_run() {
    let main = compact_body("main.rs", "fn main(");
    in_order(&main, &["verification::run_if_requested()", "enable_gpu_pipeline_cache()", "Config::from_env()"]);
    assert!(main.contains("verification::run_if_requested(){returnstatus;}"), "{main}");

    let entry = compact_body("verification.rs", "fn run_if_requested(");
    assert!(entry.contains("Verification::from_args(Target::Videos,&names)"), "{entry}");
    let run = compact_body("verification.rs", "fn run(");
    in_order(&run, &[
        "verification.dir()", "Config::verification(", ".jobs(Jobs::Serial)",
        "ifverification.includes(&name)", ".run()", "scrub_report(",
        "status!=ExitCode::SUCCESS", "!clean.get()", "verification.finish()",
    ]);
    for forbidden in ["renumber(", "write_playlist(", "render_again(", "Config::from_env(", "Recorder::start("] {
        assert!(!run.contains(forbidden), "{forbidden}: {run}");
    }
    let config = compact_body("config.rs", "fn verification(");
    for form in ["debug:true", "LibrarySource::Fixtures", "remote:None", "series:None", "series_render:false"] {
        assert!(config.contains(form), "{form}: {config}");
    }
    let register = compact_body("main.rs", "fn register(");
    in_order(&register, &["run_scenario(", "job.film(", "debug_log::finish(", "outcome.and(written)",
        "completed.set(outcome.is_ok())", "ScenarioEnd::Passed", "!completed.get()", ".passed(&name)"]);
    let log_source = compact(&source(&format!("{VIDEOS}debug_log.rs")).code());
    assert!(log_source.contains("usepleochroma_cut_test_support::verify_steps;"));
    let finish = compact_body("debug_log.rs", "fn finish(");
    in_order(&finish, &["verify_steps::completed_steps(", "sink.finalize_logs()", "checked.and(written)"]);
}

#[test]
fn verification_rejects_missing_repeated_failed_or_unsettled_steps() {
    use pleochroma_cut_test_support::{debug_model::{GuideState, Record}, verify_steps::completed_steps};

    let state = |step| GuideState {
        open: step > 0,
        step,
        total: 2,
        ..GuideState::default()
    };
    let record = |index, before, after| {
        let mut step = Record::new(Some(index), "step", String::new(), 0);
        step.before = Some(state(before));
        step.after = Some(state(after));
        step.finished = true;
        step
    };
    let one = record(1, 1, 2);
    let two = record(2, 2, 0);
    assert_eq!(completed_steps(&[one.clone(), two.clone()], 2), Ok(()));
    assert!(completed_steps(std::slice::from_ref(&one), 2).is_err());
    assert!(completed_steps(&[one.clone(), one.clone()], 2).is_err());
    assert!(completed_steps(&[one.clone(), record(2, 2, 2)], 2).is_err());
    assert!(completed_steps(&[one.clone(), record(2, 1, 0)], 2).is_err());
    assert!(completed_steps(&[one.clone(), Record { finished: false, ..two.clone() }], 2).is_err());
    assert!(completed_steps(&[one, Record { error: Some("script failed".to_owned()), ..two }], 2).is_err());
    assert!(completed_steps(&[], 0).is_err());
}

#[test]
fn a_window_that_is_drawn_into_the_video_is_the_active_one() {
    in_order(
        &compact_body("attached.rs", "fn attach_component<"),
        &["set_window_size(", "WindowActiveChanged(true)"],
    );
    in_order(
        &compact_body("attached.rs", "fn type_secondary("),
        &[
            "Spot::of",
            "click_in_window(",
            "keyboard_holder(",
            "press_keys(",
            "type_text(",
        ],
    );
    in_order(
        &compact_body("director.rs", "fn press_next("),
        &[
            "close_reading_popup(",
            "KeyboardHolder::Popup",
            "click_aimed(",
        ],
    );
}
