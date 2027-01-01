//! What the harness seams take from the app instead of working it out again.

use std::{collections::BTreeSet, path::Path};

use pleochroma_cut_test_support::app_source::{app_root, source, sources};
use pleochroma_rules::{SourceText, flat, production_files};

use crate::{hits, name_character};

/// The seam files of the app.
fn seam_files() -> Vec<SourceText> {
    let mut files = sources("src/harness_support", "rs");
    files.push(source("src/harness_support.rs"));
    files
}

/// The names of the statics of `code` whose type is a flag or a slot that somebody has to clear.
fn bare_flags(code: &str) -> Vec<String> {
    let code = flat(code);
    let mut names = Vec::new();
    for (at, word) in code.match_indices("static ") {
        if code[..at]
            .chars()
            .next_back()
            .is_some_and(|before| before == '\'' || name_character(before))
        {
            continue;
        }
        let declaration = &code[at + word.len()..];
        let name_end = declaration
            .find(|ch| !name_character(ch))
            .unwrap_or(declaration.len());
        let (name, rest) = declaration.split_at(name_end);
        let Some(rest) = rest.trim_start().strip_prefix(':') else {
            continue;
        };
        let end = rest.find(['=', ';']).unwrap_or(rest.len());
        let kind: String = rest[..end].split_whitespace().collect();
        if kind.contains("AtomicBool") || kind.contains("Mutex<Option<") {
            names.push(name.to_owned());
        }
    }
    names
}

/// The flags that are right to stay, each with its reason.
const KEPT_FLAGS: &[(&str, &str)] = &[
    (
        "VIEWPORT_RENDERING_DISABLED",
        "set once for the whole run, on purpose without a way back",
    ),
    (
        "SEAMS_DISARMED",
        "set once for the whole run, on purpose without a way back",
    ),
    (
        "STARTUP_PREVIEW_SCAN",
        "the token of one launch, written by the app, not by a scenario",
    ),
    (
        "LAST_DEEP_SOLVE_END",
        "a receipt the app writes; no scenario sets it",
    ),
];

/// One message for each bare flag in `code` of the file `path` that the table does not hold.
fn flag_breaches(path: &str, code: &str) -> Vec<String> {
    bare_flags(code)
        .into_iter()
        .filter(|name| KEPT_FLAGS.iter().all(|&(kept, _)| kept != *name))
        .map(|name| {
            format!("{path}: {name}: a seam is a OneShot, a Switch or a gate, so that a guard owns it")
        })
        .collect()
}

#[test]
fn a_seam_keeps_no_flag_of_its_own() {
    for (code, expected) in [
        (
            "static HELD: AtomicBool = AtomicBool::new(false);",
            &["HELD"][..],
        ),
        (
            "static NEXT: Mutex<Option<(usize, f64)>> = Mutex::new(None);",
            &["NEXT"][..],
        ),
        (
            "static A:\n    Mutex<Option<u8>> = Mutex::new(None);",
            &["A"][..],
        ),
        ("static ONE: OneShot<()> = OneShot::new();", &[][..]),
        ("static S: Switch = Switch::new();", &[][..]),
        ("static N: AtomicUsize = AtomicUsize::new(0);", &[][..]),
        (
            "fn f(switch: &'static Switch) { let a = AtomicBool::new(false); }",
            &[][..],
        ),
        ("", &[][..]),
    ] {
        assert_eq!(bare_flags(code), expected, "{code}");
    }

    let table = "static SEAMS_DISARMED: AtomicBool = X;\nstatic HELD: AtomicBool = X;";
    assert_eq!(
        flag_breaches("a.rs", table),
        ["a.rs: HELD: a seam is a OneShot, a Switch or a gate, so that a guard owns it"]
    );

    let breaches: Vec<_> = seam_files()
        .iter()
        .flat_map(|file| flag_breaches(file.path(), &file.code()))
        .collect();
    assert_eq!(breaches, [] as [String; 0]);
}

/// The paths of `files` whose code names a `Condvar`.
fn condvar_users(files: &[SourceText]) -> Vec<&str> {
    files
        .iter()
        .filter(|file| file.code().contains("Condvar"))
        .map(SourceText::path)
        .collect()
}

#[test]
fn only_the_thread_gate_waits_on_a_condvar() {
    let sample = |code: &str| {
        [SourceText::new("src/harness_support/a.rs", code).expect("a Rust source sample")]
    };
    assert_eq!(
        condvar_users(&sample("use std::sync::Condvar;")),
        ["src/harness_support/a.rs"]
    );
    assert_eq!(
        condvar_users(&sample("// a Condvar would do")),
        [] as [&str; 0]
    );
    assert_eq!(
        condvar_users(&seam_files()),
        ["src/harness_support/thread_gate.rs"]
    );
}

/// Whether the file at `path`, compiled only with the harness feature, holds tests that the
/// filter of the step `ui-lib` does not select. `code` is the text without comments and strings.
fn missed_by_the_round(path: &str, code: &str) -> bool {
    code.contains("#[cfg(test)]") && !path.contains("/harness_")
}

/// The gate of a module that a plain test build compiles as well as the harness build.
const TEST_OR_HARNESS: &str = "#[cfg(any(test,feature=\"ui-harness\"))]";

/// Whether `code`, a file's text without comments, declares `module` behind [`TEST_OR_HARNESS`].
fn declared_for_tests_too(code: &str, module: &str) -> bool {
    let compact: String = code.split_whitespace().collect();
    compact.split(TEST_OR_HARNESS).skip(1).any(|after| {
        after
            .split_once(';')
            .and_then(|(declaration, _)| declaration.strip_suffix(module))
            .is_some_and(|head| head == "mod" || (head.starts_with("pub") && head.ends_with("mod")))
    })
}

/// Whether the file at `path`, or a folder above it, is a module of the plain test build too,
/// so that its tests run without the harness feature.
fn a_plain_test_build_compiles(path: &str, files: &[SourceText]) -> bool {
    let mut module_path = path
        .strip_suffix("/mod.rs")
        .or_else(|| path.strip_suffix(".rs"))
        .unwrap_or(path);
    while let Some((folder, name)) = module_path.rsplit_once('/') {
        let parents = [
            format!("{folder}/mod.rs"),
            format!("{folder}.rs"),
            format!("{folder}/lib.rs"),
        ];
        if files.iter().any(|file| {
            parents.iter().any(|parent| parent == file.path())
                && declared_for_tests_too(&file.code_and_strings(), name)
        }) {
            return true;
        }
        module_path = folder;
    }
    false
}

/// The modules of the app that a build with the features outside `off_features` compiles.
fn module_files(off_features: &[&str]) -> Vec<SourceText> {
    production_files(&app_root(), off_features)
        .unwrap_or_else(|error| panic!("cannot walk the modules of the app: {error}"))
        .iter()
        .map(|file| {
            let text = file
                .text()
                .unwrap_or_else(|| panic!("{} is not UTF-8", file.path));
            SourceText::new(&file.path, text)
                .unwrap_or_else(|| panic!("{}: unsupported source", file.path))
        })
        .collect()
}

/// The files of the app that only a build with the harness feature compiles.
fn harness_only_files() -> Vec<SourceText> {
    let shipped: BTreeSet<String> = module_files(&["ui-harness"])
        .iter()
        .map(|file| file.path().to_owned())
        .collect();
    let all = module_files(&[]);
    let elsewhere: BTreeSet<String> = all
        .iter()
        .map(SourceText::path)
        .filter(|&path| shipped.contains(path) || a_plain_test_build_compiles(path, &all))
        .map(str::to_owned)
        .collect();
    all.into_iter()
        .filter(|file| !elsewhere.contains(file.path()))
        .collect()
}

#[test]
fn every_harness_only_test_module_matches_the_filter() {
    let tests = "#[cfg(test)]\nmod tests;";
    for (path, code, missed) in [
        ("src/harness_support/windows.rs", tests, false),
        (concat!("src/gui/rough_col", "our/wizard/harness_synth.rs"), tests, false),
        ("src/gui/color_pattern/harness.rs", tests, true),
        ("src/gui/color_pattern/harness.rs", "fn open() {}", false),
    ] {
        assert_eq!(missed_by_the_round(path, code), missed, "{path}: {code}");
    }
    for (code, expected) in [
        ("#[cfg(any(test, feature = \"ui-harness\"))]\nmod staged;", true),
        ("#[cfg(any(test, feature = \"ui-harness\"))]\npub(crate) mod staged;", true),
        ("#[cfg(feature = \"ui-harness\")]\nmod staged;", false),
        ("#[cfg(any(test, feature = \"ui-harness\"))]\nmod unstaged;", false),
        ("#[cfg(any(test, feature = \"ui-harness\"))]\nuse a::staged;", false),
        ("mod staged;", false),
    ] {
        assert_eq!(declared_for_tests_too(code, "staged"), expected, "{code}");
    }

    let files = harness_only_files();
    let paths: Vec<_> = files.iter().map(SourceText::path).collect();
    for held in [
        "src/harness_support.rs",
        "src/harness_kit/mod.rs",
        "src/gui/color_pattern/harness.rs",
    ] {
        assert!(paths.contains(&held), "{held}: {paths:?}");
    }
    assert!(!paths.contains(&"src/gui/mod.rs"), "{paths:?}");

    let missed: Vec<_> = files
        .iter()
        .filter(|file| missed_by_the_round(file.path(), &file.code()))
        .map(|file| {
            format!(
                "{}: its tests run in no step of the round; name the module harness_... or widen \
                 the filter of ui-lib in scripts/run_all_checks.sh",
                file.path()
            )
        })
        .collect();
    assert_eq!(missed, [] as [String; 0]);
}

/// Comment lines that follow each other, joined.
struct CommentBlock {
    first: usize,
    last: usize,
    text: String,
}

/// The first lines of the comments of `source` that claim to have no feature gate.
fn claims_every_build(source: &SourceText) -> Vec<usize> {
    let mut blocks: Vec<CommentBlock> = Vec::new();
    for comment in source.comments() {
        match blocks.last_mut() {
            Some(block) if block.last + 1 == comment.line => {
                block.last = comment.line;
                block.text.push(' ');
                block.text.push_str(&comment.text);
            }
            _ => blocks.push(CommentBlock {
                first: comment.line,
                last: comment.line,
                text: comment.text,
            }),
        }
    }
    blocks
        .into_iter()
        .filter(|block| {
            let said = flat(&block.text).to_lowercase();
            said.contains("no feature gate") || said.contains("without a feature gate")
        })
        .map(|block| block.first)
        .collect()
}

#[test]
fn no_harness_module_says_that_every_build_has_it() {
    for (code, expected) in [
        ("//! Plain data with no feature gate and no window.", &[1][..]),
        (
            "//! It lives there without a\n//! feature gate, so tests judge it.",
            &[1][..],
        ),
        ("/// No feature gate, unit-tested.", &[1][..]),
        ("/// Compiled for tests and the harness.", &[][..]),
        ("const A: &str = \"no feature gate\";", &[][..]),
    ] {
        let sample = SourceText::new("src/a.rs", code).expect("a Rust source sample");
        assert_eq!(claims_every_build(&sample), expected, "{code}");
    }

    for path in [
        "src/lib.rs",
        "src/harness_effects.rs",
        "src/harness_lessons.rs",
        "src/harness_privacy.rs",
        "src/harness_kit/effects.rs",
    ] {
        assert_eq!(claims_every_build(&source(path)), [] as [usize; 0], "{path}");
    }
}

/// How often the comments of `source`, or its literals, hold one of `claims`.
fn stale_claims(source: &SourceText, claims: &[&str]) -> usize {
    let comments: Vec<String> = source.comments().into_iter().map(|c| c.text).collect();
    let literals: Vec<String> = source.literals().into_iter().map(|l| l.text).collect();
    [comments, literals]
        .iter()
        .map(|texts| {
            let said = flat(&texts.join(" "));
            claims
                .iter()
                .map(|claim| said.matches(claim).count())
                .sum::<usize>()
        })
        .sum()
}

#[test]
fn no_text_claims_that_the_library_is_never_opened() {
    const CLAIMS: [&str; 3] = ["never opened", "never opens that file", "its `-wal`/`-shm`"];
    let wrapped = "//! The harness has never\n//! opened the file.";
    let sample = SourceText::new("src/a.rs", wrapped).expect("a Rust source sample");
    assert_eq!(stale_claims(&sample, &CLAIMS), 1);

    for path in [
        "src/harness_kit/library_source.rs",
        "tests/tutorial_videos/config.rs",
        "tests/tutorial_videos/main.rs",
        "tests/ui_screens/config.rs",
        "tests/ui_screens/main.rs",
    ] {
        assert_eq!(stale_claims(&source(path), &CLAIMS), 0, "{path}");
    }
    let build = source("tests/ui_harness/scenarios/tutorials/build.rs");
    assert_eq!(stale_claims(&build, &["only read by the file copy"]), 0);
}

/// The message of the window has one reader, so that no host reads the toast on its own.
#[test]
fn the_message_of_the_window_has_one_reader() {
    let reads = |file: &SourceText| hits("harness_message", file, &["get_toast_type("]).len();
    for (code, expected) in [
        ("// ui.get_toast_type() would read it", 0),
        ("fn f() { ui.get_toast_type(); }", 1),
    ] {
        let sample = SourceText::new("src/a.rs", code).expect("a Rust source sample");
        assert_eq!(reads(&sample), expected, "{code}");
    }

    let mut files = sources("src/harness_kit", "rs");
    files.push(source("tests/ui_harness/scenarios/coverage/overlays.rs"));
    files.push(source(
        "tests/ui_harness/scenarios/coverage/windows_reach.rs",
    ));
    let readers: Vec<_> = files
        .iter()
        .filter(|file| reads(file) > 0)
        .map(SourceText::path)
        .collect();
    assert_eq!(readers, [] as [&str; 0]);
    assert_eq!(reads(&source("src/harness_support/message_seams.rs")), 1);
}

fn closing_code(body: &str) -> String {
    body.chars().filter(|ch| !ch.is_whitespace()).collect()
}

fn reports_before_retiring(body: &str) -> bool {
    let code = closing_code(body);
    let Some((before, after)) = code.split_once("harness_support::retire_main_window(&handle);") else {
        return false;
    };
    let before = before.replace(",)", ")");
    before.ends_with(concat!(
        "self.shutdown_problems.extend(harness_support::close_all_windows(&handle)",
        ".into_iter().map(left_open_problem));",
        "self.shutdown_problems.extend(window_work_finding(&harness_support::take_window_thread_work()));",
    )) && before.matches("close_all_windows(").count() == 1
        && !after.contains("close_all_windows(")
        && after.starts_with("drop(handle);")
}

/// Application Close is requested and its outcome recorded before the harness retires its handle.
#[test]
fn the_harness_closes_no_window_for_the_app() {
    const CLOSES: [&str; 6] = [
        "close_help_window(",
        "close_planner_window(",
        "close_compare_window(",
        "close_popout_for_app(",
        "close_window(",
        ".hide(",
    ];
    let closes = |file: &SourceText| hits("harness_closing", file, &CLOSES).len();
    for (code, expected) in [
        ("crate::gui::help::close_help_window();", 1),
        ("// close_help_window() is the app's job", 0),
        ("fn unrelated() { dialog.hide(); }", 1),
    ] {
        let sample = SourceText::new("src/a.rs", code).expect("a Rust source sample");
        assert_eq!(closes(&sample), expected, "{code}");
    }
    let closing = source("src/harness_support/closing.rs");
    let requested = crate::settle::body(&closing, "fn close_all_windows(")
        .expect("the application Close request");
    let code = closing_code(&requested);
    let requested_at = code.find("ui.window().dispatch_event(WindowEvent::CloseRequested);")
        .expect("the app receives a title-bar Close");
    assert!(code[requested_at..].contains(concat!(
        "letothers=SecondaryWindow::ALL.map(|which|(which.label(),is_window_open(which)));",
        "windows_left(ui.window().is_visible(),&others,injected)",
    )), "{code}");
    let requested_source = SourceText::new("src/a.rs", &requested).expect("the Close body");
    assert_eq!(closes(&requested_source), 0);

    let teardown_body = crate::settle::body(&closing, "fn retire_main_window(")
        .expect("the harness teardown after Close");
    let retired = closing_code(&teardown_body);
    assert!(retired.ends_with(concat!(
        "{super::windows::stop_registered_viewport();",
        "ifhandle.ui.window().is_visible(){let_=handle.ui.hide();}}",
    )), "{retired}");
    assert_eq!(closes(&closing), 1, "only the reported main window may be hidden");

    let app = source("src/harness_kit/app.rs");
    let use_of_close = crate::settle::body(&app, "fn retire(").expect("the one teardown caller");
    assert!(reports_before_retiring(&use_of_close));
    assert!(!reports_before_retiring(&use_of_close.replace(
        "self.shutdown_problems.extend(", "drop(",
    )));
    assert!(!reports_before_retiring(&use_of_close.replace(
        "harness_support::retire_main_window(&handle);", "",
    )));
    assert!(!reports_before_retiring(&format!(
        "harness_support::retire_main_window(&handle); {use_of_close}"
    )));
    assert_eq!(closes(&app), 0);
    let files = super::harness_sources();
    for call in ["retire_main_window(", "close_all_windows("] {
        let filenames: Vec<_> = files.iter()
            .flat_map(|file| {
                let code = file.code();
                let count = code.match_indices(call).filter(|(at, _)| {
                    let before = &code[..*at];
                    !before.ends_with("fn ") && !before.ends_with(name_character)
                }).count();
                std::iter::repeat_n(file.path(), count)
            })
            .collect();
        assert_eq!(filenames, [app.path()], "{call}");
    }
}

/// The verdicts hold no text of Deep Solve or the planner, and both routes judge the typed end.
#[test]
fn no_verdict_reads_a_sentence_of_the_app() {
    let verdicts = source("src/harness_support/verdicts.rs")
        .code_and_strings()
        .to_lowercase();
    for text in ["deep solv", "cancelled"] {
        assert!(!verdicts.contains(text), "verdicts.rs compares {text:?}");
    }
    for (path, call) in [
        // With the bracket that closes the call: the name alone also stands in the `use`.
        ("src/harness_routes/solving/solve.rs", "deep_solve_failure)"),
        ("src/harness_routes/planner.rs", "plan_failure("),
        ("src/harness_routes/planner.rs", "capture_plan_dispatch("),
        ("src/harness_routes/planner.rs", "planner_plan_state("),
    ] {
        assert!(source(path).code().contains(call), "{path}: {call}");
    }
}

/// The module doc of the counters does not deny that a log keeps whole plan documents.
#[test]
fn the_result_logs_say_that_they_keep_plans() {
    let texts: Vec<String> = source("src/harness_support/generations.rs")
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    let said = flat(&texts.join(" "));
    assert!(!said.contains("hold no design state"), "{said}");
    for sentence in [
        "keeps each saved plan with its document",
        "earlier scenarios included",
    ] {
        assert!(said.contains(sentence), "{sentence}: {said}");
    }
}

/// The list query waits at its gate on the worker, before it reads the library.
#[test]
fn the_gate_counts_the_waiting_searches() {
    let file = source("src/gui/library/search/dispatch.rs");
    let code = file.code();
    assert_eq!(code.matches("LIBRARY_SEARCHES").count(), 1);
    let (_, body) = code
        .split_once("fn list_worker(")
        .expect("the file has `list_worker`");
    let gate = body.find("LIBRARY_SEARCHES").expect("inside `list_worker`");
    let read = body.find("handle(&job").expect("the worker reads the library");
    assert!(gate < read, "the gate stands before the library is read");

    let compact: String = file
        .code_and_strings()
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    assert!(compact.contains(
        "#[cfg(feature=\"ui-harness\")]crate::harness_support::LIBRARY_SEARCHES.wait();"
    ));

    let replaced =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/gui/library/search/tests.rs");
    assert!(!replaced.exists(), "{}", replaced.display());
}

/// A press of the orientation switch before a plan is shown returns at once and covers nothing.
#[test]
fn the_rows_that_prove_nothing_are_gone() {
    let code = source("tests/ui_harness/scenarios/coverage/rows_startup.rs").code();
    assert_eq!(code.matches("invoke_pose_option_changed(").count(), 0);
}

/// The reason for hidden handles is the one the placement gives.
#[test]
fn the_harness_repeats_no_check_of_the_placement() {
    let code = source("src/gui/editor/manipulate/harness_explain.rs").code();
    let body = code
        .split_once("fn handles_hidden_reason(")
        .and_then(|(_, rest)| rest.split_once("\n}"))
        .map(|(body, _)| body)
        .expect("the harness has `handles_hidden_reason`");
    assert!(body.contains("handles::place("), "{body}");
    for check in ["is_diagram_view", "get_slice_mode", "is_armed"] {
        assert!(!body.contains(check), "{check}: {body}");
    }
}
